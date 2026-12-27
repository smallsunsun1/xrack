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

#[cfg(windows)]
mod worker;
#[cfg(windows)]
use worker::{Flight, Stream, Transfer};

#[cfg(windows)]
impl crate::Renderer {
    /// Opt in to bounded background preparation of the explicit 3D preload
    /// lists. This does not alter the on-demand path for visible objects.
    pub fn set_streaming_uploads(&mut self, enabled: bool) {
        let queues = &mut self.scene3d.preloads;
        if queues.stream.is_some() != enabled {
            queues.jobs.clear();
            queues.textures.clear();
            queues.stream = enabled.then(Stream::new);
        }
    }
}

const UPLOAD_STEPS_PER_FRAME: usize = 2;
const ROWS_PER_FRAME: usize = 512;
const LOD_POSES_PER_FRAME: usize = 1;

#[derive(Default)]
pub(super) struct Preloads {
    jobs: HashMap<usize, Job>,
    textures: Vec<TextureJob>,
    #[cfg(windows)]
    stream: Option<Stream>,
}

#[derive(Default)]
struct Job {
    model: Weak<SceneModel>,
    meshes: ScenePreloadCursor,
    requested: bool,
    #[cfg(windows)]
    held: Option<Mesh3D>,
    #[cfg(windows)]
    flight: Option<Flight<super::MeshBuffers>>,
}

struct TextureJob {
    textures: Arc<PreloadTextures>,
    next: usize,
    failed: bool,
    requested: bool,
    #[cfg(windows)]
    flight: Option<Flight<Images>>,
}

impl SceneRenderer {
    pub(crate) fn preload_resources(
        &mut self,
        root: &Node,
        layout: &LayoutNode,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> bool {
        #[cfg(windows)]
        if let Some(stream) = &mut self.preloads.stream {
            stream.poll();
        }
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
            let mut requests = node.preload_requests();
            if requests.model.is_none() && requests.meshes.is_none() && requests.textures.is_none()
            {
                return;
            }
            let mut preload = |model| {
                self.preload_model(
                    model,
                    device,
                    queue,
                    &mut uploads,
                    &mut rows,
                    &mut lod_poses,
                )
            };
            let model_pending = requests.model.is_some_and(&mut preload);
            let mesh_pending = requests.meshes.is_some_and(|meshes| preload(&meshes.model));
            let texture_job = if let Some(textures) = requests.textures {
                Some(self.preload_textures(textures, device, queue, &mut uploads, &mut rows))
            } else {
                None
            };
            let pending = model_pending
                || mesh_pending
                || texture_job.is_some_and(|job| job.next < job.textures.inputs().len());
            let failed = requests.meshes.is_some_and(|meshes| !meshes.valid)
                || texture_job.is_some_and(|job| job.failed);
            requests.textures = texture_job.map(|job| &job.textures);
            work |= pending;
            for handle in node
                .geometry_targets()
                .filter_map(|target| target.resolve())
            {
                work |= handle.publish_preload_ready(requests, !pending && !failed);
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
                ..Job::default()
            });
        let process = !std::mem::replace(&mut job.requested, true);
        if process {
            while *uploads != 0 && *rows != 0 {
                #[cfg(windows)]
                let held = job.held.take();
                #[cfg(not(windows))]
                let held: Option<Mesh3D> = None;
                let step = held
                    .as_ref()
                    .map(ScenePreloadStep::Mesh)
                    .or_else(|| job.meshes.advance(model, lod_poses));
                let mesh = match step {
                    Some(ScenePreloadStep::Mesh(mesh)) => Some(mesh),
                    Some(ScenePreloadStep::Skipped) => None,
                    Some(ScenePreloadStep::Deferred) | None => break,
                };
                *rows -= 1;
                let Some(mesh) = mesh else {
                    continue;
                };
                let vertices = self
                    .scene
                    .as_ref()
                    .map_or(0, |scene| scene.meshes.transfers.vertex_bytes);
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
                        (self.compute_instances, self.storage_geometry),
                    )
                });
                if let Mesh3D::Imported(data) = mesh
                    && scene
                        .meshes
                        .imported
                        .contains_key(&(Arc::as_ptr(data) as usize, false))
                {
                    #[cfg(windows)]
                    {
                        job.flight = None;
                    }
                    continue;
                }
                #[cfg(windows)]
                if let Some(stream) = &mut self.preloads.stream {
                    let started = job.flight.is_some();
                    match stream.mesh(&mut job.flight, &scene.meshes, device, mesh) {
                        Transfer::Queued(flight) => {
                            if !started {
                                *uploads -= 1;
                            }
                            job.flight = Some(flight);
                            job.held = Some(mesh.clone());
                            break;
                        }
                        Transfer::Busy => {
                            job.held = Some(mesh.clone());
                            break;
                        }
                        Transfer::Ready(buffers) => {
                            if let Mesh3D::Imported(data) = mesh {
                                let streams = data.vertex_streams();
                                let key = (Arc::as_ptr(streams) as usize, false, None, None);
                                if let std::collections::hash_map::Entry::Vacant(slot) =
                                    scene.meshes.geometry.entry(key)
                                {
                                    scene.meshes.transfers.upload(&buffers);
                                    scene.meshes.uploads += 1;
                                    slot.insert((Arc::downgrade(streams), Arc::new(buffers)));
                                }
                            }
                        }
                        Transfer::Inline => {}
                    }
                }
                // Captures and live item textures are resolved by the consumer
                // when it draws. Warm the static buffers and texture data here.
                scene.meshes.materials.captures.clear();
                scene.meshes.materials.items.clone_from(&self.item_textures);
                let images = &self.postprocess.effects.images;
                let image_uploads = images.borrow().uploads;
                scene.meshes.get(device, queue, mesh);
                // A rebuilt SceneModel can have new material bindings with
                // the same vertex streams and images. Budget only transfers.
                if vertices != scene.meshes.transfers.vertex_bytes
                    || image_uploads != images.borrow().uploads
                {
                    *uploads -= 1;
                    self.stats.preloaded_meshes += 1;
                }
            }
        }
        #[cfg(windows)]
        if job.held.is_some() {
            return true;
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
                    #[cfg(windows)]
                    flight: None,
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
                #[cfg(windows)]
                if let Some(stream) = &mut self.preloads.stream {
                    let started = job.flight.is_some();
                    match stream.image(&mut job.flight, &images, device, queue, texture) {
                        Transfer::Queued(flight) => {
                            if !started {
                                *uploads -= 1;
                            }
                            job.flight = Some(flight);
                            break;
                        }
                        Transfer::Busy => break,
                        Transfer::Ready(staged) => images.adopt_image(staged),
                        Transfer::Inline => {}
                    }
                }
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
