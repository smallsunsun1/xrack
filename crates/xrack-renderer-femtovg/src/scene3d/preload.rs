//! Warm the existing scene GPU caches without drawing the prepared model.
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

use xrack_layout::LayoutNode;
use xrack_runtime::{
    Node, SceneFeature,
    scene_effect::{ExternalTexture, PreloadTextures},
    scene3d::{Mesh3D, SceneModel, ScenePreloadCursor, ScenePreloadStep},
};

use super::{SceneGpu, SceneRenderer, item_textures::visit, material::Images};

const UPLOAD_STEPS_PER_FRAME: usize = 2;
const ROWS_PER_FRAME: usize = 512;
const LOD_POSES_PER_FRAME: usize = 1;

#[derive(Default)]
pub(super) struct Preloads {
    jobs: HashMap<usize, Job>,
    textures: Vec<TextureJob>,
}

struct Job {
    model: Weak<SceneModel>,
    meshes: ScenePreloadCursor,
    requested: bool,
}

struct TextureJob {
    textures: Arc<PreloadTextures>,
    next: usize,
    failed: bool,
    requested: bool,
}

impl SceneRenderer {
    pub(crate) fn preload_resources(
        &mut self,
        root: &Node,
        layout: &LayoutNode,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> bool {
        let feature = SceneFeature::ScenePreload;
        if !root.contains_scene_feature(feature) {
            self.preloads.jobs.clear();
            self.preloads.textures.clear();
            return false;
        }

        let mut work = false;
        let mut uploads = UPLOAD_STEPS_PER_FRAME;
        let mut rows = ROWS_PER_FRAME;
        let mut lod_poses = LOD_POSES_PER_FRAME;
        visit(root, layout, &mut Vec::new(), feature, &mut |node, _, _| {
            let (model, textures) = node.preload_requests();
            if model.is_none() && textures.is_none() {
                return;
            }
            let mesh_pending = model.is_some_and(|model| {
                self.preload_model(
                    model,
                    device,
                    queue,
                    &mut uploads,
                    &mut rows,
                    &mut lod_poses,
                )
            });
            let texture_job = if let Some(textures) = textures {
                Some(self.preload_textures(textures, device, queue, &mut uploads, &mut rows))
            } else {
                None
            };
            let pending = mesh_pending
                || texture_job.is_some_and(|job| job.next < job.textures.inputs().len());
            let failed = texture_job.is_some_and(|job| job.failed);
            let textures = texture_job.map(|job| &job.textures);
            work |= pending;
            for handle in node
                .geometry_targets()
                .filter_map(|target| target.resolve())
            {
                work |= handle.publish_preload_ready(model, textures, !pending && !failed);
            }
        });
        self.preloads
            .jobs
            .retain(|_, job| std::mem::take(&mut job.requested) && job.model.strong_count() != 0);
        self.preloads
            .textures
            .retain_mut(|job| std::mem::take(&mut job.requested));
        work
    }

    fn preload_model(
        &mut self,
        model: &Arc<SceneModel>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &mut usize,
        rows: &mut usize,
        lod_poses: &mut usize,
    ) -> bool {
        let job = self
            .preloads
            .jobs
            .entry(Arc::as_ptr(model) as usize)
            .or_insert_with(|| Job {
                model: Arc::downgrade(model),
                meshes: ScenePreloadCursor::default(),
                requested: false,
            });
        let process = !std::mem::replace(&mut job.requested, true);
        if process {
            while *uploads != 0 && *rows != 0 {
                let mesh = match job.meshes.advance(model, lod_poses) {
                    Some(ScenePreloadStep::Mesh(mesh)) => Some(mesh),
                    Some(ScenePreloadStep::Skipped) => None,
                    Some(ScenePreloadStep::Deferred) | None => break,
                };
                *rows -= 1;
                let Some(mesh @ Mesh3D::Imported(data)) = mesh else {
                    continue;
                };
                let scene = self.scene.get_or_insert_with(|| {
                    SceneGpu::new(
                        device,
                        queue,
                        &self.item_textures,
                        (
                            self.postprocess.effects.images.clone(),
                            self.postprocess.effects.projections.clone(),
                            self.native_anisotropy,
                        ),
                    )
                });
                let key = (Arc::as_ptr(data) as usize, false);
                if scene.meshes.imported.contains_key(&key) {
                    continue;
                }
                // Captures and live item textures are resolved by the consumer
                // when it draws. Warm the static buffers and texture data here.
                scene.meshes.materials.captures.clear();
                scene.meshes.materials.items.clone_from(&self.item_textures);
                let images = &self.postprocess.effects.images;
                let image_uploads = images.borrow().uploads;
                let meshes = scene.meshes.uploads;
                scene.meshes.get(device, queue, mesh);
                // A rebuilt SceneModel can have new material bindings with
                // the same vertex streams and images. Budget only transfers.
                if meshes != scene.meshes.uploads || image_uploads != images.borrow().uploads {
                    *uploads -= 1;
                    self.stats.preloaded_meshes += 1;
                }
            }
        }
        job.meshes.pending(model)
    }

    fn preload_textures(
        &mut self,
        textures: &Arc<PreloadTextures>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &mut usize,
        rows: &mut usize,
    ) -> &TextureJob {
        let jobs = &mut self.preloads.textures;
        let index = jobs
            .iter()
            .position(|job| Arc::ptr_eq(&job.textures, textures) || job.textures == *textures)
            .unwrap_or_else(|| {
                jobs.push(TextureJob {
                    textures: textures.clone(),
                    next: 0,
                    failed: false,
                    requested: false,
                });
                jobs.len() - 1
            });
        let job = &mut jobs[index];
        if !std::mem::replace(&mut job.requested, true) {
            let mut images = self.postprocess.effects.images.borrow_mut();
            while *uploads != 0 && *rows != 0 {
                let Some(texture) = job.textures.inputs().get(job.next) else {
                    break;
                };
                let before = images.uploads;
                job.failed |= !upload_texture(&mut images, texture, device, queue);
                job.next += 1;
                *rows -= 1;
                if images.uploads != before {
                    *uploads -= 1;
                    self.stats.preloaded_textures += 1;
                }
            }
        }
        job
    }
}

fn upload_texture(
    images: &mut Images,
    input: &xrack_runtime::scene_effect::BufferInput,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> bool {
    match input.external_texture() {
        Some(ExternalTexture::Image(image)) => {
            let limit = device.limits().max_texture_dimension_2d;
            if image.image.size().into_iter().any(|side| side > limit) {
                return false;
            }
            images.sampled_input_view(device, queue, &image.image, image.color, input.sampling);
            true
        }
        Some(ExternalTexture::Volume(volume)) => images
            .volume_view(device, queue, volume, input.sampling)
            .is_some(),
        Some(ExternalTexture::Cubemap(cube)) => images.cubemap_view(device, queue, cube).is_some(),
        _ => false,
    }
}
