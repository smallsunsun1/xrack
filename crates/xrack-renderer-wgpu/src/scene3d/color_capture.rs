//! Named, viewport-local, scene-linear inputs to the effect chain.
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
    sync::{Arc, Weak},
};

use xrack_runtime::{
    Color, Node, RowKey, Value,
    material_shader::{MaterialHooks, capture_augment_has_output, link_capture_outputs},
    scene_effect::{
        Capture, CaptureAttachment, CaptureAttachmentBlend, CaptureAugment, CaptureDepthFormat,
        CaptureInputs, CaptureModels, CaptureOutput, CapturePipelineState, CaptureRead,
        CaptureRenderables, CaptureRequest, CaptureRetention, CaptureShaderConstants,
        CaptureStencilOp, CaptureSubpass, Captures, Chain, MATERIAL_DATA_ATTACHMENTS, MAX_BUFFERS,
        viewport_models,
    },
    scene3d::{CaptureMaterial, Mesh3D, MeshDepthDraw, ReflectionSource, SceneCamera, SceneModel},
};

use super::{
    Attachment, HDR_FORMAT, append_floats, buffer,
    capture_region::CaptureRegion,
    capture_stencil,
    custom_effect::{OutputFormats, effect_size, texture_bytes},
    effect_history::{History, Owner},
    environment::SKYBOX_PROPERTIES,
    extensions::{self, ExtensionVersions},
    item_textures::{
        ItemTextureVersions, ItemTextureViews, is_published_attachment, is_published_request,
        material_item_sources, published_capture, published_capture_request,
    },
    material::{
        BASE_MATERIAL_TEXTURES, FULL_MATERIAL_TEXTURES, augment_texture_slots,
        capture_material_texture_count, shader_texture_slots,
    },
    particles::ParticleDraw,
    pipeline::{NAMED_GEOMETRY_ATTACHMENTS, uses_material_prepass},
    retained_view::Sampling,
    supersampling::{mip_count, mip_extent, mip_views},
};

pub(super) type CaptureMask = u16;
pub(super) type DataFormats = [wgpu::TextureFormat; MATERIAL_DATA_ATTACHMENTS.len()];

pub(crate) type CaptureViews = BTreeMap<CaptureRead, CapturedTexture>;

pub(super) fn capture_view<'a>(
    views: &'a CaptureViews,
    request: &CaptureRequest,
) -> Option<(&'a CapturedTexture, CaptureAttachment)> {
    match &request.output {
        CaptureOutput::Builtin(attachment) => {
            if *attachment == CaptureAttachment::Stencil {
                return None;
            }
            let read = request.builtin_read()?;
            Some((views.get(&read)?, *attachment))
        }
        CaptureOutput::Named(name) => [CaptureAttachment::Color, CaptureAttachment::Depth]
            .into_iter()
            .chain(MATERIAL_DATA_ATTACHMENTS)
            .find_map(|attachment| {
                let view = views.get(&CaptureRead {
                    name: request.name.clone(),
                    attachment,
                })?;
                (view.output_name.as_ref() == Some(name)).then_some((view, attachment))
            }),
    }
}

#[derive(Clone)]
pub(crate) struct CapturedTexture {
    pub view: wgpu::TextureView,
    pub allocation: u64,
    pub revision: u64,
    pub(super) output_name: Option<Arc<str>>,
    pub(super) projection: Option<Arc<CaptureProjection>>,
    pub(super) retains_hardware_depth: bool,
    image: Weak<CaptureAllocation>,
    pub mip_views: Option<Arc<[wgpu::TextureView]>>,
}

impl CapturedTexture {
    pub(super) fn has_projection(&self, camera: SceneCamera) -> bool {
        self.projection
            .as_ref()
            .is_some_and(|projection| Some(projection.rows) == camera.inverse_clip_rows())
    }
    pub(super) fn pin(&self) -> Option<Arc<CaptureAllocation>> {
        self.image.upgrade()
    }
    pub fn render_view(&self) -> &wgpu::TextureView {
        self.mip_views
            .as_deref()
            .and_then(|levels| levels.first())
            .unwrap_or(&self.view)
    }
}

pub(super) struct CaptureAllocation {
    attachment: Attachment,
    mip_views: Option<Arc<[wgpu::TextureView]>>,
    bytes: u64,
    id: u64,
}

/// A probe keeps these images immutable until its base faces are submitted.
pub(super) struct FrozenCaptureViews {
    pub views: CaptureViews,
    _images: Vec<Arc<CaptureAllocation>>,
}

impl FrozenCaptureViews {
    pub fn new(views: &CaptureViews) -> Self {
        Self {
            views: views.clone(),
            _images: views
                .values()
                .filter_map(|view| view.image.upgrade())
                .collect(),
        }
    }
}

pub(super) struct CaptureProjection {
    pub rows: [[f32; 4]; 4],
    pub clip: [[f32; 4]; 4],
    pub revision: u64,
}

pub(super) type SharedProjectionBuffers = Rc<RefCell<ProjectionBuffers>>;

#[derive(Default)]
pub(super) struct ProjectionBuffers {
    entries: VecDeque<ProjectionBuffer>,
    pub uploads: u64,
}

struct ProjectionBuffer {
    revisions: [u64; MAX_BUFFERS],
    count: usize,
    projective: bool,
    gpu: wgpu::Buffer,
}

impl ProjectionBuffers {
    pub fn get<'a>(
        &mut self,
        device: &wgpu::Device,
        count: usize,
        projections: impl Iterator<Item = Option<&'a CaptureProjection>>,
    ) -> wgpu::Buffer {
        self.bind(device, count, projections, false)
    }

    pub fn projective<'a>(
        &mut self,
        device: &wgpu::Device,
        count: usize,
        projections: impl Iterator<Item = Option<&'a CaptureProjection>>,
    ) -> wgpu::Buffer {
        self.bind(device, count, projections, true)
    }

    fn bind<'a>(
        &mut self,
        device: &wgpu::Device,
        count: usize,
        projections: impl Iterator<Item = Option<&'a CaptureProjection>>,
        projective: bool,
    ) -> wgpu::Buffer {
        let mut projections = projections.chain(std::iter::repeat(None)).take(count);
        let slots: [_; MAX_BUFFERS] = std::array::from_fn(|_| projections.next().flatten());
        let revisions = slots.map(|slot| slot.map_or(0, |projection| projection.revision));
        let index = self.entries.iter().position(|entry| {
            entry.count == count && entry.revisions == revisions && entry.projective == projective
        });
        let entry = index
            .and_then(|index| self.entries.remove(index))
            .unwrap_or_else(|| {
                let mut bytes = Vec::with_capacity(count * if projective { 128 } else { 64 });
                for projection in slots.into_iter().take(count) {
                    let rows = projection.map_or([[0.0; 4]; 4], |projection| projection.rows);
                    append_floats(&mut bytes, rows.into_iter().flatten());
                    if projective {
                        let clip = projection.map_or([[0.0; 4]; 4], |projection| projection.clip);
                        append_floats(&mut bytes, clip.into_iter().flatten());
                    }
                }
                self.uploads += 1;
                ProjectionBuffer {
                    revisions,
                    count,
                    projective,
                    gpu: buffer(
                        device,
                        "XRack captured camera matrices",
                        &bytes,
                        wgpu::BufferUsages::UNIFORM,
                    ),
                }
            });
        let gpu = entry.gpu.clone();
        self.entries.truncate(31);
        self.entries.push_front(entry);
        gpu
    }
}

const IDLE_FRAMES: u64 = 120;
const BYTE_BUDGET: u64 = 128 * 1024 * 1024;

#[derive(Default)]
pub(super) struct ColorCaptures {
    entries: VecDeque<Entry>,
    frame: u64,
    next_slot: usize,
    next_allocation: u64,
    next_revision: u64,
}

struct Entry {
    path: Vec<usize>,
    generation: u64,
    scope: [Option<RowKey>; 2],
    id: Option<String>,
    name: String,
    slot: usize,
    frame: u64,
    rendered_frame: u64,
    input: CaptureInput,
    images: [Option<Arc<CaptureAllocation>>; CaptureAttachment::ALL.len()],
    retained_depth: Option<Arc<CaptureAllocation>>,
    retained_geometry_samples: [Option<Arc<CaptureAllocation>>; CaptureAttachment::ALL.len()],
    retained_effect_input: Option<Arc<CaptureAllocation>>,
    projection: Option<Arc<CaptureProjection>>,
    revision: u64,
    valid: bool,
    recorded: bool,
}

impl Entry {
    fn matches_owner(&self, owner: Owner<'_>) -> bool {
        self.path == owner.path
            && self.generation == owner.generation
            && self.scope == owner.scope
            && self.id.as_deref() == owner.id
    }
}

pub(super) struct CaptureInput {
    pub camera: SceneCamera,
    pub scene: Node,
    pub size: [u32; 2],
    pub color_format: wgpu::TextureFormat,
    pub mipmaps: bool,
    pub material_data_formats: DataFormats,
    pub cubes: Vec<(super::reflection_capture::ProbeKey, u64)>,
    pub dependencies: Vec<(CaptureRead, u64, Option<Arc<str>>)>,
    pub composition: CaptureInputs,
    pub subpasses: Arc<[CaptureSubpass]>,
    pub shader_constants: CaptureShaderConstants,
    pub models: CaptureModels,
    pub attachment_blends: Arc<[CaptureAttachmentBlend]>,
    pub override_material: Option<Arc<CaptureMaterial>>,
    pub items: ItemTextureVersions,
    pub augments: CaptureAugments,
    pub effects: Option<Arc<Chain>>,
    pub effect_revision: Option<i64>,
    pub panels: Vec<super::spatial_capture::PanelStamp>,
    pub extension_versions: ExtensionVersions,
    pub extension_revision: i64,
    pub renderables: CaptureRenderables,
    pub pipeline_state: CapturePipelineState,
    pub region: CaptureRegion,
    pub depth_clear: f32,
    pub stencil_clear: u8,
    pub attachments: CaptureMask,
    pub sampled_depth: bool,
    pub retention: CaptureRetention,
    pub depth_format: wgpu::TextureFormat,
    pub samples: super::multisampling::SampleCount,
}

#[derive(Clone, Copy, Default)]
pub(super) struct CaptureLoads {
    pub color: bool,
    pub depth_stencil: bool,
}

pub(super) struct CaptureWork {
    pub slot: usize,
    pub views: [Option<CapturedTexture>; CaptureAttachment::ALL.len()],
    pub render: bool,
    pub allocated_bytes: u64,
    pub retained_depth: Option<wgpu::TextureView>,
    pub retained_geometry_samples: [Option<wgpu::TextureView>; CaptureAttachment::ALL.len()],
    pub retained_effect_input: Option<wgpu::TextureView>,
    pub loads: CaptureLoads,
}

impl ColorCaptures {
    pub fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    pub fn finish_frame(&mut self, submitted: bool) {
        let mut bytes = 0u64;
        self.entries.retain_mut(|entry| {
            if std::mem::take(&mut entry.recorded) {
                entry.valid = submitted;
            }
            let storage: u64 = entry
                .images
                .iter()
                .flatten()
                .chain(&entry.retained_depth)
                .chain(entry.retained_geometry_samples.iter().flatten())
                .chain(&entry.retained_effect_input)
                .map(|image| image.bytes)
                .sum();
            let next_bytes = bytes.saturating_add(storage);
            if self.frame.wrapping_sub(entry.frame) > IDLE_FRAMES || next_bytes > BYTE_BUDGET {
                return false;
            }
            bytes = next_bytes;
            true
        });
    }

    pub fn keep_effect_history(
        &mut self,
        owner: Owner<'_>,
        captures: &Captures,
        history: &mut History,
    ) {
        for entry in &mut self.entries {
            if entry.input.effect_revision == Some(owner.revision)
                && entry.matches_owner(owner)
                && captures
                    .get(&entry.name)
                    .is_some_and(|capture| capture.effects == entry.input.effects)
            {
                entry.frame = self.frame;
                history.visit(
                    Owner {
                        capture: Some(&entry.name),
                        ..owner
                    },
                    true,
                );
            }
        }
    }

    pub fn prepare(
        &mut self,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        owner: Owner<'_>,
        name: &str,
        input: CaptureInput,
        advance: bool,
    ) -> CaptureWork {
        let previous = self
            .entries
            .iter()
            .position(|entry| {
                entry.matches_owner(owner)
                    && entry.name == name
                    && entry.input.sampled_depth == input.sampled_depth
                    && attachment_class(entry.input.attachments)
                        == attachment_class(input.attachments)
                    && (!(input.retention.enabled() || entry.input.retention.enabled())
                        || entry.input.attachments & input.attachments != 0)
            })
            .and_then(|index| self.entries.remove(index));
        let mut allocated_bytes = 0;
        let next_allocation = &mut self.next_allocation;
        let mut create_image = |size: [u32; 2], format, levels, copyable, samples| {
            *next_allocation = next_allocation.wrapping_add(1);
            let bytes: u64 = (0..levels)
                .map(|level| {
                    texture_bytes(mip_extent(size, level as usize), format) * u64::from(samples)
                })
                .sum();
            allocated_bytes += bytes;
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("XRack named scene capture"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | if samples == 1 && (copyable || format == capture_stencil::FORMAT) {
                        wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST
                    } else {
                        wgpu::TextureUsages::empty()
                    },
                view_formats: &[],
            });
            Arc::new(CaptureAllocation {
                attachment: Attachment {
                    size,
                    view: texture.create_view(&Default::default()),
                },
                mip_views: (levels > 1).then(|| mip_views(&texture).into()),
                bytes,
                id: *next_allocation,
            })
        };
        let mut entry = previous.unwrap_or_else(|| {
            let slot = self.next_slot;
            self.next_slot = self.next_slot.wrapping_add(1);
            Entry {
                path: owner.path.to_vec(),
                generation: owner.generation,
                scope: owner.scope,
                id: owner.id.map(str::to_owned),
                name: name.to_owned(),
                slot,
                frame: self.frame,
                rendered_frame: self.frame,
                input: CaptureInput {
                    scene: input.scene.clone(),
                    cubes: Vec::new(),
                    dependencies: Vec::new(),
                    composition: CaptureInputs::default(),
                    models: CaptureModels::default(),
                    subpasses: Arc::default(),
                    shader_constants: CaptureShaderConstants::default(),
                    attachment_blends: Arc::default(),
                    override_material: None,
                    augments: CaptureAugments::default(),
                    items: ItemTextureVersions::default(),
                    panels: Vec::new(),
                    effects: None,
                    extension_versions: ExtensionVersions::default(),
                    ..input
                },
                images: Default::default(),
                retained_depth: None,
                retained_geometry_samples: Default::default(),
                retained_effect_input: None,
                projection: None,
                revision: 0,
                valid: false,
                recorded: false,
            }
        });
        let input_mask = input.attachments;
        let has_effect_input =
            input.retention.color && input.effects.is_some() && input_mask & COLOR_ATTACHMENT != 0;
        let compatible_history = input.retention.enabled()
            && (entry.valid || entry.recorded)
            && entry.input.retention == input.retention
            && entry.input.size == input.size
            && entry.input.color_format == input.color_format
            && entry.input.mipmaps == input.mipmaps
            && entry.input.material_data_formats == input.material_data_formats
            && entry.input.attachments == input.attachments
            && entry.input.region == input.region
            && entry.input.depth_format == input.depth_format
            && entry.input.samples == input.samples
            && entry.input.camera.same_frustum(&input.camera)
            && entry.retained_effect_input.is_some() == has_effect_input;
        let loads = CaptureLoads {
            color: compatible_history && input.retention.color,
            depth_stencil: compatible_history && input.retention.depth_stencil,
        };
        let render = !(entry.valid || entry.recorded)
            || advance && entry.rendered_frame != self.frame
            || entry.input.camera != input.camera
            || entry.input.retention != input.retention
            || entry.input.depth_format != input.depth_format
            || entry.input.samples != input.samples
            || input.retention.enabled() && !compatible_history
            || entry.input.cubes != input.cubes
            || entry.input.dependencies != input.dependencies
            || entry.input.composition != input.composition
            || !same_subpasses(&entry.input.subpasses, &input.subpasses)
            || entry.input.shader_constants != input.shader_constants
            || entry.input.models != input.models
            || entry.input.attachment_blends != input.attachment_blends
            || entry.input.override_material != input.override_material
            || entry.input.items != input.items
            || entry.input.panels != input.panels
            || entry.input.augments != input.augments
            || entry.input.pipeline_state != input.pipeline_state
            || entry.input.region != input.region
            || entry.input.effects != input.effects
            || entry.input.effect_revision != input.effect_revision
            || entry.input.extension_versions != input.extension_versions
            || entry.input.extension_revision != input.extension_revision
            || entry.input.depth_clear != input.depth_clear
            || entry.input.stencil_clear != input.stencil_clear
            || entry.input.renderables != input.renderables
            || entry.input.size != input.size
            || entry.input.color_format != input.color_format
            || input_mask & COLOR_ATTACHMENT != 0 && entry.input.mipmaps != input.mipmaps
            || MATERIAL_DATA_ATTACHMENTS
                .into_iter()
                .enumerate()
                .any(|(slot, attachment)| {
                    input_mask & (1 << attachment.index()) != 0
                        && entry.input.material_data_formats[slot]
                            != input.material_data_formats[slot]
                })
            || input.attachments & !entry.input.attachments != 0
            // Declarative children can rebuild an equivalent projected model
            // when only capture settings change. Its value describes the draws.
            || entry.input.scene.properties != input.scene.properties;
        if render {
            let mut update_private = |slot: &mut Option<Arc<CaptureAllocation>>,
                                      format: Option<wgpu::TextureFormat>,
                                      samples| {
                *slot = format.map(|format| {
                    slot.take()
                        .filter(|image| {
                            image.attachment.size == input.size
                                && image.attachment.view.texture().format() == format
                                && image.attachment.view.texture().sample_count() == samples
                        })
                        .unwrap_or_else(|| create_image(input.size, format, 1, false, samples))
                });
            };
            update_private(
                &mut entry.retained_depth,
                (input.retention.depth_stencil && input_mask & STENCIL_ATTACHMENT == 0)
                    .then_some(input.depth_format),
                input.samples.get(),
            );
            let sampled_mask = if input.sampled_depth && input.samples.multisampled() {
                sampled_geometry_mask(input_mask)
            } else {
                0
            };
            for attachment in CaptureAttachment::ALL {
                let retained = if attachment == CaptureAttachment::Depth {
                    input.retention.depth_stencil
                } else {
                    input.retention.enabled()
                };
                update_private(
                    &mut entry.retained_geometry_samples[attachment.index()],
                    (retained && sampled_mask & (1 << attachment.index()) != 0)
                        .then(|| geometry_format(attachment, input.material_data_formats)),
                    input.samples.get(),
                );
            }
            update_private(
                &mut entry.retained_effect_input,
                has_effect_input.then_some(input.color_format),
                1,
            );
            for attachment in CaptureAttachment::ALL {
                let slot = &mut entry.images[attachment.index()];
                if input.attachments & (1 << attachment.index()) == 0 {
                    // An attachment not updated with the other outputs is stale.
                    *slot = None;
                } else {
                    let format = match attachment {
                        CaptureAttachment::Color => input.color_format,
                        _ => attachment.material_data_slot().map_or_else(
                            || attachment_format(attachment),
                            |index| input.material_data_formats[index],
                        ),
                    };
                    let levels = if attachment == CaptureAttachment::Color && input.mipmaps {
                        mip_count(input.size)
                    } else {
                        1
                    };
                    let samples = if attachment == CaptureAttachment::Stencil {
                        input.samples.get()
                    } else {
                        1
                    };
                    let (copyable, load) = match attachment {
                        CaptureAttachment::Depth => {
                            (input.retention.depth_stencil, loads.depth_stencil)
                        }
                        CaptureAttachment::Stencil => (samples == 1, loads.depth_stencil),
                        CaptureAttachment::Color if has_effect_input => (false, false),
                        _ => (input.retention.color, loads.color),
                    };
                    if slot.as_ref().is_none_or(|image| {
                        Arc::strong_count(image) > 1
                            || image.attachment.size != input.size
                            || image.attachment.view.texture().format() != format
                            || image.attachment.view.texture().mip_level_count() != levels
                            || image.attachment.view.texture().sample_count() != samples
                            || copyable
                                && !image
                                    .attachment
                                    .view
                                    .texture()
                                    .usage()
                                    .contains(wgpu::TextureUsages::COPY_DST)
                    }) {
                        let image = create_image(input.size, format, levels, copyable, samples);
                        if load && let Some(source) = slot.as_ref() {
                            // Probe snapshots pin public outputs. Copy level zero
                            // into the new target and regenerate mips after drawing.
                            encoder.copy_texture_to_texture(
                                source.attachment.view.texture().as_image_copy(),
                                image.attachment.view.texture().as_image_copy(),
                                image.attachment.view.texture().size(),
                            );
                        }
                        *slot = Some(image);
                    }
                }
            }
            self.next_revision = self.next_revision.wrapping_add(1);
            entry.revision = self.next_revision;
            if (input.region.is_empty() && input.depth_clear == 1.0)
                || input_mask
                    & ((1 << CaptureAttachment::Depth.index())
                        | (1 << CaptureAttachment::Color.index()))
                    == 0
            {
                entry.projection = None;
            } else if entry.projection.is_none() || !entry.input.camera.same_frustum(&input.camera)
            {
                entry.projection = input.camera.inverse_clip_rows().map(|rows| {
                    entry
                        .projection
                        .as_ref()
                        .filter(|projection| {
                            projection.rows == rows && projection.clip == input.camera.clip_rows()
                        })
                        .cloned()
                        .unwrap_or_else(|| {
                            Arc::new(CaptureProjection {
                                rows,
                                clip: input.camera.clip_rows(),
                                revision: entry.revision,
                            })
                        })
                });
            }
            entry.input = input;
            entry.rendered_frame = self.frame;
            entry.valid = false;
            entry.recorded = true;
        }
        entry.frame = self.frame;
        let work = CaptureWork {
            slot: entry.slot,
            views: std::array::from_fn(|index| {
                if input_mask & (1 << index) == 0 {
                    return None;
                }
                let image = entry.images[index].as_ref()?;
                Some(CapturedTexture {
                    view: image.attachment.view.clone(),
                    allocation: image.id,
                    revision: entry.revision,
                    output_name: None,
                    projection: if index == CaptureAttachment::Depth.index()
                        || index == CaptureAttachment::Color.index()
                    {
                        entry.projection.clone()
                    } else {
                        None
                    },
                    retains_hardware_depth: entry.input.retention.depth_stencil,
                    image: Arc::downgrade(image),
                    mip_views: image.mip_views.clone(),
                })
            }),
            render,
            allocated_bytes,
            retained_depth: entry
                .retained_depth
                .as_ref()
                .map(|image| image.attachment.view.clone()),
            retained_geometry_samples: std::array::from_fn(|index| {
                entry.retained_geometry_samples[index]
                    .as_ref()
                    .map(|image| image.attachment.view.clone())
            }),
            retained_effect_input: entry
                .retained_effect_input
                .as_ref()
                .map(|image| image.attachment.view.clone()),
            loads,
        };
        self.entries.push_front(entry);
        work
    }
}

pub(super) fn attachment_format(attachment: CaptureAttachment) -> wgpu::TextureFormat {
    match attachment {
        CaptureAttachment::Depth => wgpu::TextureFormat::R32Float,
        CaptureAttachment::Stencil => capture_stencil::FORMAT,
        _ => HDR_FORMAT,
    }
}

const COLOR_ATTACHMENT: CaptureMask = 1 << CaptureAttachment::Color.index();
const STENCIL_ATTACHMENT: CaptureMask = 1 << CaptureAttachment::Stencil.index();
const DEPTH_ATTACHMENT: CaptureMask = 1 << CaptureAttachment::Depth.index();

pub(super) fn sampled_geometry_mask(mask: CaptureMask) -> CaptureMask {
    (mask & !(COLOR_ATTACHMENT | STENCIL_ATTACHMENT)) | DEPTH_ATTACHMENT
}

pub(super) fn geometry_format(
    attachment: CaptureAttachment,
    data: DataFormats,
) -> wgpu::TextureFormat {
    attachment
        .material_data_slot()
        .map_or_else(|| attachment_format(attachment), |slot| data[slot])
}

const MATERIAL_DATA_MASK: CaptureMask = 0b111 << CaptureAttachment::MaterialData.index();

fn geometry_attachments(mask: CaptureMask) -> bool {
    mask & !(COLOR_ATTACHMENT | STENCIL_ATTACHMENT) != 0
}

#[derive(PartialEq, Eq)]
enum CapturePassKind {
    Color,
    Geometry,
    MaterialData(CaptureMask),
    Combined,
}

fn attachment_class(mask: CaptureMask) -> CapturePassKind {
    if !geometry_attachments(mask) {
        CapturePassKind::Color
    } else if mask & COLOR_ATTACHMENT != 0 {
        CapturePassKind::Combined
    } else if mask & !MATERIAL_DATA_MASK == 0 {
        CapturePassKind::MaterialData(mask)
    } else {
        CapturePassKind::Geometry
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct CaptureTarget {
    pub camera: SceneCamera,
    pub size: [u32; 2],
    pub background: Color,
    pub skybox: bool,
    pub color_format: wgpu::TextureFormat,
    pub mipmaps: bool,
    pub material_data_formats: DataFormats,
    pub geometry: bool,
    material_data: bool,
    combine_attachments: bool,
    pub retention: CaptureRetention,
    pub renderables: CaptureRenderables,
    pub discard_depth_stencil: bool,
    pub sampled_depth: bool,
    pub requested_samples: super::multisampling::SampleCount,
    depth_format: CaptureDepthFormat,
    pub pipeline_state: CapturePipelineState,
    pub region: CaptureRegion,
    pub depth_clear: f32,
    pub stencil_clear: u8,
}

impl CaptureTarget {
    pub fn raster_camera(self) -> SceneCamera {
        self.region.camera(self.camera)
    }

    pub fn hardware_depth_format(self, uses_stencil: bool) -> wgpu::TextureFormat {
        if uses_stencil {
            return capture_stencil::FORMAT;
        }
        match self.depth_format {
            CaptureDepthFormat::Depth16 => wgpu::TextureFormat::Depth16Unorm,
            CaptureDepthFormat::Depth24 => wgpu::TextureFormat::Depth24Plus,
            CaptureDepthFormat::Depth24Stencil8 => capture_stencil::FORMAT,
            CaptureDepthFormat::Auto | CaptureDepthFormat::Depth32 => super::DEPTH_FORMAT,
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct CaptureAugments(Arc<[Option<CaptureAugment>]>);

impl CaptureAugments {
    fn at(&self, index: usize) -> Option<&CaptureAugment> {
        self.0.get(index).and_then(Option::as_ref)
    }

    fn iter(&self) -> impl Iterator<Item = &CaptureAugment> {
        self.0.iter().flatten()
    }

    fn capture_sources(&self) -> impl Iterator<Item = &CaptureRequest> {
        self.iter()
            .flat_map(|augment| augment.capture_sources(augment.textures.len()))
    }

    fn merge_geometry(&mut self, geometry: Self) {
        if self.0.is_empty() {
            *self = geometry;
        } else if !geometry.0.is_empty() {
            self.0 = (0..self.0.len().max(geometry.0.len()))
                .map(|index| geometry.at(index).or_else(|| self.at(index)).cloned())
                .collect();
        }
    }
}

fn same_subpasses(left: &Arc<[CaptureSubpass]>, right: &Arc<[CaptureSubpass]>) -> bool {
    Arc::ptr_eq(left, right)
        || left.len() == right.len()
            && left
                .iter()
                .zip(right.iter())
                .all(|(left, right)| left.same_draw_configuration(right))
}

pub(super) struct CaptureStage {
    pub target: CaptureTarget,
    pub outputs: Vec<CaptureRead>,
    pub composition: CaptureInputs,
    pub subpasses: Arc<[CaptureSubpass]>,
    pub shader_constants: CaptureShaderConstants,
    pub models: CaptureModels,
    pub attachment_blends: Arc<[CaptureAttachmentBlend]>,
    pub override_material: Option<Arc<CaptureMaterial>>,
    pub augments: CaptureAugments,
    pub effects: Option<Arc<Chain>>,
    pub extensions: Arc<[String]>,
    pub native_models: bool,
    native_mrt: bool,
    pub extension_revision: i64,
    pub feeds_viewport: bool,
    reads: Vec<(CaptureRead, usize)>,
    published_reads: Vec<CaptureRequest>,
    removed_feedback: bool,
}

pub(super) struct CaptureDrawStage<'a> {
    pub camera: SceneCamera,
    pub renderables: CaptureRenderables,
    pub material: Option<&'a Arc<CaptureMaterial>>,
    pub augment: Option<&'a CaptureAugment>,
    pub shader_constants: &'a CaptureShaderConstants,
    pub pipeline_state: CapturePipelineState,
    pub attachment_blends: &'a Arc<[CaptureAttachmentBlend]>,
    pub models: &'a CaptureModels,
}

impl CaptureStage {
    pub fn renderable_stages(&self) -> impl Iterator<Item = CaptureDrawStage<'_>> {
        let target = self.target;
        std::iter::once(CaptureDrawStage {
            camera: target.camera,
            renderables: target.renderables,
            material: self.override_material.as_ref(),
            augment: self.augments.at(0),
            shader_constants: &self.shader_constants,
            pipeline_state: target.pipeline_state,
            attachment_blends: &self.attachment_blends,
            models: &self.models,
        })
        .chain(
            self.subpasses
                .iter()
                .enumerate()
                .map(move |(index, stage)| {
                    let renderables = if target.geometry {
                        if stage.writes_geometry() {
                            CaptureRenderables::Opaque
                        } else {
                            CaptureRenderables::None
                        }
                    } else {
                        stage.renderables
                    };
                    CaptureDrawStage {
                        camera: target.camera.with_layer_mask(stage.layers),
                        renderables,
                        material: stage.material_override(self.override_material.as_ref()),
                        augment: self.augments.at(index + 1),
                        shader_constants: &stage.shader_constants,
                        pipeline_state: stage.pipeline_state,
                        attachment_blends: &stage.attachment_blends,
                        models: stage.models.as_ref().unwrap_or(&self.models),
                    }
                }),
        )
    }

    fn plan_augments(
        &self,
        capture: &Capture,
        node: &Node,
        model: Option<&SceneModel>,
        device: &wgpu::Device,
        guaranteed_slots: usize,
    ) -> CaptureAugments {
        let parent = capture.augment.as_ref();
        let primary = capture
            .color_attachments
            .name(CaptureAttachment::Color)
            .map(Arc::as_ref);
        if self.target.region.is_empty()
            || parent.is_none()
                && self
                    .subpasses
                    .iter()
                    .all(|pass| pass.local_augment().is_none())
        {
            return CaptureAugments::default();
        }
        let augments: Vec<_> = self
            .renderable_stages()
            .enumerate()
            .map(|(index, draw)| {
                let native = index == 0 && self.native_models;
                if !native && !draw.renderables.includes_3d() {
                    return None;
                }
                let subpass = index.checked_sub(1).and_then(|i| self.subpasses.get(i));
                let selected = match subpass {
                    None => parent,
                    Some(pass) if pass.inherits_augment() => parent,
                    Some(pass) => pass.local_augment(),
                }?;
                let writes_color =
                    primary.is_some_and(|name| capture_augment_has_output(&selected.source, name));
                if !self.target.material_data && !writes_color {
                    return None;
                }
                let requested = selected
                    .textures
                    .len()
                    .min(xrack_runtime::material_shader::MAX_TEXTURES);
                let offered = if requested <= guaranteed_slots || native {
                    guaranteed_slots
                } else {
                    capture_augment_texture_slots(
                        node,
                        model,
                        device,
                        CaptureTarget {
                            camera: draw.camera,
                            renderables: draw.renderables,
                            ..self.target
                        },
                        (draw.material, draw.models),
                    )
                };
                let mut augment = selected.clone();
                if let Some(uniforms) = subpass.and_then(CaptureSubpass::augment_uniforms) {
                    augment.apply_uniforms(uniforms);
                }
                augment.writes_color = writes_color;
                augment.textures.truncate(requested.min(offered));
                augment.source = link_capture_outputs(
                    &augment.source,
                    MATERIAL_DATA_ATTACHMENTS
                        .map(|slot| capture.color_attachments.name(slot).map(Arc::as_ref))
                        .into_iter()
                        .chain([primary]),
                );
                Some(augment)
            })
            .collect();
        if augments.iter().any(Option::is_some) {
            CaptureAugments(augments.into())
        } else {
            CaptureAugments::default()
        }
    }

    pub fn draws_materials(&self) -> bool {
        !self.target.region.is_empty()
            && (self.native_models
                || self
                    .renderable_stages()
                    .any(|stage| stage.renderables.includes_3d()))
    }

    pub fn attachments(&self) -> CaptureMask {
        self.outputs
            .iter()
            .fold(0, |mask, output| mask | (1 << output.attachment.index()))
    }

    pub fn has_geometry(&self) -> bool {
        geometry_attachments(self.attachments())
    }

    pub fn has_effect_clock(&self) -> bool {
        self.effects
            .as_ref()
            .is_some_and(|effects| effects.uses_effect_clock())
    }

    pub fn has_effect_feedback(&self) -> bool {
        self.has_effect_clock() || self.has_effect_history()
    }

    pub fn has_effect_history(&self) -> bool {
        self.effects
            .as_ref()
            .is_some_and(|effects| !effects.history_writers().is_empty())
    }

    pub fn item_versions(
        &self,
        items: &ItemTextureViews,
        model_sources: &BTreeSet<&str>,
        has_particle_instances: bool,
    ) -> ItemTextureVersions {
        ItemTextureVersions::select(items, |name| {
            !self.target.region.is_empty()
                && (self.native_models && model_sources.contains(name)
                    || self.renderable_stages().any(|stage| {
                        stage.renderables.includes_3d()
                            && stage.material.map_or_else(
                                || has_particle_instances || model_sources.contains(name),
                                |style| {
                                    material_item_sources(style.material())
                                        .any(|input| input == name)
                                },
                            )
                    }))
                || self
                    .effects
                    .as_ref()
                    .is_some_and(|effects| effects.item_sources().any(|input| input == name))
                || self.augments.iter().any(|augment| {
                    augment
                        .item_sources(augment.textures.len())
                        .any(|input| input == name)
                })
                || self
                    .published_reads
                    .iter()
                    .any(|read| read.name.as_ref() == name)
        })
    }

    fn samples_materials(&self) -> bool {
        self.native_models
            || !self.composition.is_empty()
            || self
                .outputs
                .iter()
                .any(|output| output.attachment != CaptureAttachment::Depth)
    }

    pub fn inputs<'a>(
        &'a self,
        ready: &CaptureViews,
        items: &ItemTextureViews,
        extension_reads: impl Iterator<Item = &'a CaptureRead>,
    ) -> CaptureViews {
        self.reads
            .iter()
            .filter_map(|(name, _)| Some((name.clone(), ready.get(name)?.clone())))
            .chain(
                self.composition
                    .iter()
                    .chain(extension_reads)
                    .cloned()
                    .filter_map(|read| {
                        Some((read.clone(), published_capture(items, &read)?.clone()))
                    }),
            )
            .chain(self.published_reads.iter().filter_map(|request| {
                let (read, view) = published_capture_request(items, request)?;
                Some((read, view.clone()))
            }))
            .collect()
    }
}

#[derive(Default)]
pub(super) struct CapturePlan {
    pub stages: Vec<CaptureStage>,
    pub feedback_edges: u64,
}

impl CapturePlan {
    pub fn for_view(
        node: &Node,
        (device, formats, items): (&wgpu::Device, OutputFormats, &ItemTextureViews),
        (size, logical): ([u32; 2], [f32; 2]),
        camera: Option<SceneCamera>,
        additional: &BTreeSet<CaptureRead>,
        sampling: (&super::multisampling::SampleSupport, bool),
    ) -> Self {
        let Some(Value::SceneCaptures(captures)) = node.properties.get("scene-captures") else {
            return Self::default();
        };
        if captures.is_empty() {
            return Self::default();
        }
        let model = match node.properties.get("model") {
            Some(Value::SceneObjects(model)) => Some(model.as_ref()),
            _ => None,
        };
        let limits = device.limits();
        let default_augment_slots = augment_texture_slots(device, FULL_MATERIAL_TEXTURES);
        let mut capture_augments = BTreeMap::<_, CaptureAugments>::new();
        let capture_extensions: BTreeMap<_, _> = captures
            .iter()
            .filter(|(_, capture)| !capture.render_extensions.is_empty())
            .filter_map(|(name, capture)| {
                Some((
                    name.as_str(),
                    extensions::capture_extensions(&capture.render_extensions)?,
                ))
            })
            .collect();
        let target_for = |read: &CaptureRead| {
            if is_published_attachment(&read.name, read.attachment) {
                return None;
            }
            let feed = captures.get(read.name.as_ref())?;
            let geometry = !matches!(
                read.attachment,
                CaptureAttachment::Color | CaptureAttachment::Stencil
            );
            let material_data = read.attachment.material_data_slot().is_some();
            let native_models = capture_extensions
                .get(read.name.as_ref())
                .is_some_and(|extensions| !extensions.geometry.is_empty());
            if read.attachment == CaptureAttachment::Depth
                && !native_models
                && feed.pipeline_state.depth_write == Some(false)
                && feed
                    .subpasses
                    .iter()
                    .all(|pass| pass.pipeline_state.depth_write == Some(false))
            {
                return None;
            }
            let draws_geometry = feed.renderables.includes(false)
                && feed.override_material.as_ref().is_none_or(|style| {
                    let material = style.material();
                    !material.is_blended()
                        && material.transmission_blur().is_none()
                        && (material.depth_coverage().is_some()
                            || feed.pipeline_state.depth_write == Some(true))
                });
            let subpass_geometry = feed.subpasses.iter().any(CaptureSubpass::writes_geometry);
            if geometry
                && !native_models
                && !draws_geometry
                && !subpass_geometry
                && !(read.attachment == CaptureAttachment::Depth
                    && (feed.depth_clear != 1.0 || feed.inputs.depth.is_some()))
            {
                return None;
            }
            let renderables = if !geometry {
                feed.renderables
            } else if draws_geometry
                && (feed.subpasses.is_empty() || feed.pipeline_state.depth_write != Some(false))
            {
                CaptureRenderables::Opaque
            } else {
                CaptureRenderables::None
            };
            let mut pipeline_state = feed.pipeline_state;
            if renderables == CaptureRenderables::None {
                pipeline_state = CapturePipelineState::default();
            } else if geometry {
                pipeline_state.blend = None;
                if feed.attachment_blends.is_empty() {
                    pipeline_state.blend_constant = None;
                }
                pipeline_state.color_write_mask = 15;
            }
            let mut size = effect_size(size, feed.scale);
            // The viewport size is already cropped to its camera's content.
            // Reuse that frustum so render-scale rounding changes only the
            // texture dimensions, never the world rays of the same camera.
            let extent = if node.text("input-capture") == Some(read.name.as_ref()) {
                logical.map(f64::from)
            } else {
                size.map(f64::from)
            };
            let camera = feed.camera_for_view(model, camera, node, &read.name, extent)?;
            if !feed.uses_view_camera(node, model) {
                let [_, _, width, height] = camera.content_rect();
                size = std::array::from_fn(|axis| {
                    ([width, height][axis] * (f64::from(size[axis]) / extent[axis]))
                        .round()
                        .max(1.0) as u32
                });
            }
            let skybox = !geometry
                && feed.renderables != CaptureRenderables::Skybox
                && feed.skybox.unwrap_or_else(|| {
                    node.boolean("environment-skybox", false)
                        && !feed
                            .subpasses
                            .iter()
                            .any(|stage| stage.renderables == CaptureRenderables::Skybox)
                });
            Some(CaptureTarget {
                camera,
                size,
                geometry,
                material_data,
                combine_attachments: feed.combine_attachments,
                retention: feed.retention,
                discard_depth_stencil: feed.discard_depth_stencil,
                sampled_depth: geometry && feed.multisample_count > 1 && !native_models,
                requested_samples: super::multisampling::SampleCount::from_count(
                    feed.multisample_count,
                ),
                depth_format: feed.depth_stencil_attachment.format,
                pipeline_state,
                skybox,
                region: if !skybox
                    && !native_models
                    && renderables == CaptureRenderables::None
                    && feed.subpasses.is_empty()
                {
                    CaptureRegion::Full
                } else {
                    CaptureRegion::new(feed.raster, size)
                },
                renderables,
                depth_clear: feed.depth_clear,
                stencil_clear: feed.stencil_clear,
                background: if geometry { Color(0) } else { feed.background },
                color_format: if geometry {
                    HDR_FORMAT
                } else {
                    if renderables == CaptureRenderables::None
                        && !native_models
                        && feed.inputs.color.is_none()
                        && feed.subpasses.is_empty()
                    {
                        formats.sampled(feed.color_format)
                    } else {
                        formats.blended(feed.color_format)
                    }
                },
                mipmaps: read.attachment == CaptureAttachment::Color && feed.mipmaps,
                material_data_formats: if material_data {
                    std::array::from_fn(|index| {
                        let attachment = MATERIAL_DATA_ATTACHMENTS[index];
                        let blended = feed
                            .attachment_blends
                            .iter()
                            .chain(
                                feed.subpasses
                                    .iter()
                                    .flat_map(|stage| stage.attachment_blends.iter()),
                            )
                            .any(|blend| blend.attachment == attachment && blend.blending());
                        let requested = feed.material_data_formats[index];
                        if blended {
                            formats.blended(requested)
                        } else {
                            formats.sampled(requested)
                        }
                    })
                } else {
                    [HDR_FORMAT; MATERIAL_DATA_ATTACHMENTS.len()]
                },
            })
        };
        let depth_matches = |read: &CaptureRead, camera: SceneCamera| {
            if is_published_attachment(&read.name, read.attachment) {
                return published_capture(items, read)
                    .is_some_and(|capture| capture.has_projection(camera));
            }
            target_for(read).is_some_and(|target| {
                (!target.region.is_empty() || target.depth_clear != 1.0)
                    && target.raster_camera().clip_rows() == camera.clip_rows()
            })
        };
        let internal_passes = !node.scene_internal_passes_disabled();
        let mut roots = camera
            .filter(|_| internal_passes)
            .map_or_else(BTreeSet::new, |camera| {
                material_sources(
                    node,
                    model,
                    device,
                    camera,
                    (CaptureRenderables::All, false),
                    MaterialSourceModels::Viewport,
                    None,
                )
            });
        if let Some(Value::SceneEffects(effects)) = node.properties.get("scene-effects") {
            roots.extend(effects.capture_sources().cloned());
        }
        roots.retain(|request| {
            request
                .resolve(captures)
                .is_none_or(|read| read.attachment != CaptureAttachment::Stencil)
        });
        let inputs = super::composite_input::capture_reads(node);
        if camera.is_some() || !internal_passes {
            roots.extend(inputs.color.map(CaptureRequest::from));
        }
        if let Some(camera) = camera.filter(|_| internal_passes) {
            roots.extend(
                inputs
                    .depth
                    .filter(|read| depth_matches(read, camera))
                    .map(CaptureRequest::from),
            );
            extensions::visit_capture_inputs(node.strings("render-extensions"), |_, read| {
                roots.insert(read.clone().into());
            });
        }
        let mut roots: BTreeSet<_> = roots
            .iter()
            .filter_map(|read| read.resolve(captures))
            .collect();
        let mut viewport_reads = (!additional.is_empty()
            && captures
                .values()
                .any(|capture| !capture.render_extensions.is_empty()))
        .then(|| roots.clone());
        roots.extend(additional.iter().cloned());
        let mut stages = Vec::<CaptureStage>::new();
        let mut discovered = BTreeMap::<CaptureRead, Option<usize>>::new();
        let mut discover = |read: CaptureRead,
                            stages: &mut Vec<CaptureStage>,
                            pending: &mut VecDeque<usize>| {
            *discovered.entry(read.clone()).or_insert_with(|| {
                let target = target_for(&read)?;
                let definition = captures.get(read.name.as_ref())?;
                let inputs = definition.inputs.resolve(captures);
                let color = read.attachment == CaptureAttachment::Color;
                let effects = color.then(|| definition.effects.clone()).flatten();
                let registered = capture_extensions.get(read.name.as_ref());
                let extensions = registered
                    .map(|extensions| {
                        if color {
                            &extensions.color
                        } else {
                            &extensions.geometry
                        }
                    })
                    .cloned()
                    .unwrap_or_default();
                let native_models =
                    registered.is_some_and(|extensions| !extensions.geometry.is_empty());
                let subpasses = definition.subpasses.clone();
                let override_material = (target.renderables.includes_3d() || !subpasses.is_empty())
                    .then(|| definition.override_material.clone())
                    .flatten();
                let composition = CaptureInputs {
                    color: if target.geometry {
                        None
                    } else {
                        inputs.color.clone().filter(|source| {
                            target_for(source).is_some()
                                || published_capture(items, source).is_some()
                        })
                    },
                    depth: inputs
                        .depth
                        .clone()
                        .filter(|source| depth_matches(source, target.raster_camera())),
                    stencil: inputs.stencil.clone().filter(|source| {
                        (target_for(source).is_some_and(|producer| producer.size == target.size)
                            || published_capture(items, source).is_some_and(|capture| {
                                let texture = capture.view.texture();
                                [texture.width(), texture.height()] == target.size
                            }))
                            && capture_stencil::can_copy(device, target.size)
                    }),
                };
                let mut candidate = CaptureStage {
                    target,
                    outputs: vec![read.clone()],
                    composition,
                    subpasses,
                    shader_constants: definition.shader_constants.clone(),
                    models: definition.models.clone(),
                    attachment_blends: definition.attachment_blends.clone(),
                    override_material,
                    augments: CaptureAugments::default(),
                    effects,
                    extensions,
                    native_models,
                    native_mrt: registered.is_some_and(|extensions| extensions.model_mrt),
                    extension_revision: if color || native_models {
                        definition.render_extension_revision
                    } else {
                        0
                    },
                    feeds_viewport: false,
                    reads: Vec::new(),
                    published_reads: Vec::new(),
                    removed_feedback: false,
                };
                if target.material_data
                    || color
                        && definition
                            .color_attachments
                            .name(CaptureAttachment::Color)
                            .is_some()
                {
                    candidate.augments = capture_augments
                        .entry((read.name.clone(), target.material_data))
                        .or_insert_with(|| {
                            candidate.plan_augments(
                                definition,
                                node,
                                model,
                                device,
                                default_augment_slots,
                            )
                        })
                        .clone();
                }
                // A stage that declares inputs keeps its name while resolving
                // cycles. Merging a self-referencing stage with a consumer
                // could incorrectly turn the consumer's valid read into a loop.
                // Each named history starts when its own output is first requested.
                let matching = if target.geometry && native_models {
                    // A registered model extension can prepare once for all
                    // compatible geometry outputs of this same capture.
                    stages.iter().position(|stage| {
                        stage.target == target
                            && stage
                                .outputs
                                .first()
                                .is_some_and(|output| output.name == read.name)
                            && (!target.material_data
                                || attachment_limits_match(
                                    &limits,
                                    None,
                                    target.material_data_formats,
                                    stage.attachments() | (1 << read.attachment.index()),
                                ))
                    })
                } else if candidate.composition.is_empty()
                    && candidate.override_material.is_none()
                    && candidate.extensions.is_empty()
                    && candidate.augments.capture_sources().next().is_none()
                    && candidate
                        .effects
                        .as_ref()
                        .is_none_or(|effects| effects.history_writers().is_empty())
                {
                    stages.iter().position(|stage| {
                        stage.target == target
                            && (!target.retention.enabled()
                                || stage
                                    .outputs
                                    .first()
                                    .is_some_and(|output| output.name == read.name))
                            && same_subpasses(&stage.subpasses, &candidate.subpasses)
                            && stage.shader_constants == candidate.shader_constants
                            && stage.models == definition.models
                            && stage.attachment_blends == definition.attachment_blends
                            && stage.composition.is_empty()
                            && stage.override_material == candidate.override_material
                            && stage.augments == candidate.augments
                            && stage.effects == candidate.effects
                            && stage.extensions.is_empty()
                            && (!target.material_data
                                || attachment_limits_match(
                                    &limits,
                                    None,
                                    target.material_data_formats,
                                    stage.attachments() | (1 << read.attachment.index()),
                                ))
                    })
                } else {
                    None
                };
                let index = if let Some(index) = matching {
                    let stage = &mut stages[index];
                    let before = stage.samples_materials();
                    stage.outputs.push(read);
                    if !before && stage.samples_materials() {
                        pending.push_back(index);
                    }
                    index
                } else {
                    let index = stages.len();
                    if candidate.samples_materials() {
                        pending.push_back(index);
                    }
                    stages.push(candidate);
                    index
                };
                Some(index)
            })
        };
        let mut pending = VecDeque::new();
        let root_stages: Vec<_> = roots
            .iter()
            .cloned()
            .filter_map(|read| discover(read, &mut stages, &mut pending))
            .collect();
        while let Some(index) = pending.pop_front() {
            let target = stages[index].target;
            let mut dependencies = BTreeSet::new();
            if !target.region.is_empty() {
                let stage = &stages[index];
                for draw in stage.renderable_stages() {
                    dependencies.extend(material_sources(
                        node,
                        model,
                        device,
                        draw.camera,
                        (
                            draw.renderables,
                            stage.attachments() & MATERIAL_DATA_MASK != 0 && draw.augment.is_none(),
                        ),
                        MaterialSourceModels::Capture(draw.material, draw.models),
                        None,
                    ));
                }
                if stage.native_models && !target.renderables.includes(false) {
                    dependencies.extend(material_sources(
                        node,
                        model,
                        device,
                        target.camera,
                        (
                            CaptureRenderables::Opaque,
                            stage.attachments() & MATERIAL_DATA_MASK != 0
                                && stage.augments.at(0).is_none(),
                        ),
                        MaterialSourceModels::Capture(None, &stage.models),
                        None,
                    ));
                }
            }
            dependencies.extend(stages[index].augments.capture_sources().cloned());
            if let Some(effects) = &stages[index].effects {
                dependencies.extend(effects.capture_sources().cloned());
            }
            dependencies.retain(|request| {
                request
                    .resolve(captures)
                    .is_none_or(|read| read.attachment != CaptureAttachment::Stencil)
            });
            dependencies.extend(
                stages[index]
                    .composition
                    .iter()
                    .cloned()
                    .map(CaptureRequest::from),
            );
            if !target.region.is_empty() {
                extensions::visit_capture_inputs(&stages[index].extensions, |_, read| {
                    dependencies.insert(read.clone().into());
                });
            }
            let (published, local): (Vec<_>, Vec<_>) =
                dependencies.into_iter().partition(is_published_request);
            let reads = local
                .into_iter()
                .filter_map(|read| read.resolve(captures))
                .filter_map(|read| Some((read.clone(), discover(read, &mut stages, &mut pending)?)))
                .collect();
            stages[index].reads = reads;
            stages[index].published_reads = published;
        }
        let (order, feedback_edges) = capture_order(&mut stages, &root_stages);
        for &index in order.iter().rev() {
            let stage = &mut stages[index];
            stage.feeds_viewport = viewport_reads.as_mut().is_none_or(|reads| {
                let feeds = stage.outputs.iter().any(|read| reads.contains(read));
                if feeds {
                    reads.extend(stage.reads.iter().map(|(read, _)| read.clone()));
                }
                feeds
            });
        }
        let mut active = roots;
        for &index in &order {
            active.extend(stages[index].reads.iter().map(|(read, _)| read.clone()));
        }
        for &index in &order {
            stages[index].outputs.retain(|read| active.contains(read));
        }
        let mut stages: Vec<_> = stages.into_iter().map(Some).collect();
        let mut ordered = Vec::<CaptureStage>::with_capacity(order.len());
        for index in order {
            let Some(mut stage) = stages[index].take() else {
                continue;
            };
            if (!stage.composition.is_empty()
                || stage.override_material.is_some()
                || stage.augments.capture_sources().next().is_some() && !stage.removed_feedback)
                && !stage.has_effect_history()
                && stage.extensions.is_empty()
                && let Some(previous) = ordered.iter_mut().find(|previous| {
                    previous.target == stage.target
                        && (!stage.target.retention.enabled()
                            || previous
                                .outputs
                                .first()
                                .zip(stage.outputs.first())
                                .is_some_and(|(left, right)| left.name == right.name))
                        && same_subpasses(&previous.subpasses, &stage.subpasses)
                        && previous.shader_constants == stage.shader_constants
                        && previous.models == stage.models
                        && previous.attachment_blends == stage.attachment_blends
                        && previous.composition == stage.composition
                        && previous.override_material == stage.override_material
                        && previous.augments == stage.augments
                        && (stage.augments.capture_sources().next().is_none()
                            || !previous.removed_feedback && !stage.removed_feedback)
                        && previous.effects == stage.effects
                        && previous.extensions.is_empty()
                        && previous.reads == stage.reads
                        && previous.published_reads == stage.published_reads
                        && (!stage.target.material_data
                            || attachment_limits_match(
                                &limits,
                                None,
                                stage.target.material_data_formats,
                                previous.attachments() | stage.attachments(),
                            ))
                })
            {
                previous.removed_feedback |= stage.removed_feedback;
                previous.outputs.append(&mut stage.outputs);
            } else {
                ordered.push(stage);
            }
        }
        Self {
            stages: combine_capture_stages(ordered, node, model, limits, sampling),
            feedback_edges,
        }
    }

    /// Pull the named inputs and their producers into the probe phase, keeping
    /// the relative order within both phases.
    pub fn take_dependencies(&mut self, roots: &BTreeSet<CaptureRead>) -> Vec<CaptureStage> {
        let mut needed = roots.clone();
        let mut early = vec![false; self.stages.len()];
        for (index, stage) in self.stages.iter().enumerate().rev() {
            if stage.outputs.iter().any(|read| needed.contains(read)) {
                early[index] = true;
                needed.extend(stage.reads.iter().map(|(name, _)| name.clone()));
            }
        }
        let (early, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.stages)
            .into_iter()
            .zip(early)
            .partition(|(_, early)| *early);
        self.stages = later.into_iter().map(|(stage, _)| stage).collect();
        early.into_iter().map(|(stage, _)| stage).collect()
    }
}

fn combine_capture_stages(
    ordered: Vec<CaptureStage>,
    node: &Node,
    model: Option<&SceneModel>,
    limits: wgpu::Limits,
    (sample_support, per_sample_shading): (&super::multisampling::SampleSupport, bool),
) -> Vec<CaptureStage> {
    if !ordered.iter().any(|stage| stage.target.combine_attachments)
        || node.boolean("environment-skybox", false)
        || xrack_runtime::scene3d::has_viewport_fog_volumes(node)
    {
        return ordered;
    }
    let eligible = |stage: &CaptureStage| {
        stage.target.combine_attachments
            && (stage.target.renderables == CaptureRenderables::Opaque
                || !stage.target.renderables.includes_3d()
                    && (stage.native_mrt || !stage.subpasses.is_empty()))
            && stage.target.pipeline_state.depth_write != Some(false)
            && (stage.extensions.is_empty() || stage.native_mrt)
            && !stage.target.region.is_empty()
            && !stage.removed_feedback
    };
    let stencil_captures: BTreeSet<_> = ordered
        .iter()
        .flat_map(|stage| &stage.outputs)
        .filter(|output| output.attachment == CaptureAttachment::Stencil)
        .map(|output| output.name.clone())
        .collect();
    let has_dependencies = ordered.iter().any(|stage| !stage.reads.is_empty());
    let mut owners: BTreeMap<_, _> = if has_dependencies {
        ordered
            .iter()
            .enumerate()
            .flat_map(|(index, stage)| stage.outputs.iter().cloned().map(move |read| (read, index)))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut stages: Vec<_> = ordered.into_iter().map(Some).collect();
    let mut merged = false;
    for index in 0..stages.len() {
        let Some(stage) = stages[index].as_ref().filter(|stage| eligible(stage)) else {
            continue;
        };
        let previous = stages[..index]
            .iter()
            .enumerate()
            .find_map(|(candidate, previous)| {
                let previous = previous.as_ref()?;
                if !eligible(previous)
                    || previous.target.geometry == stage.target.geometry
                    || previous.attachments() & stage.attachments() != 0
                {
                    return None;
                }
                let (color, geometry) = if stage.target.geometry {
                    (previous, stage)
                } else {
                    (stage, previous)
                };
                (can_combine(&limits, color, geometry)
                    && (!color.target.requested_samples.multisampled()
                        || can_combine_multisampled_depth(
                            node,
                            &limits,
                            sample_support,
                            per_sample_shading,
                            &stencil_captures,
                            color,
                            geometry,
                        ))
                    && !depends_on(&stages, &owners, index, candidate)
                    && !depends_on(&stages, &owners, candidate, index)
                    && supports_combined_geometry(node, model, color))
                .then_some(candidate)
            });
        let Some(previous) = previous else {
            continue;
        };
        let (earlier, later) = stages.split_at_mut(index);
        let (Some(previous_stage), Some(mut stage)) = (earlier[previous].as_mut(), later[0].take())
        else {
            continue;
        };
        if previous_stage.target.geometry {
            std::mem::swap(previous_stage, &mut stage);
        }
        previous_stage.target.material_data_formats = merged_data_formats(previous_stage, &stage);
        previous_stage.target.sampled_depth |= stage.target.sampled_depth;
        if stage.attachments() & MATERIAL_DATA_MASK != 0 {
            previous_stage.augments.merge_geometry(stage.augments);
        }
        previous_stage.feeds_viewport |= stage.feeds_viewport;
        previous_stage.outputs.append(&mut stage.outputs);
        previous_stage.reads.append(&mut stage.reads);
        previous_stage.reads.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        previous_stage.reads.dedup_by(|a, b| a.0 == b.0);
        previous_stage
            .published_reads
            .append(&mut stage.published_reads);
        previous_stage.published_reads.sort_unstable();
        previous_stage.published_reads.dedup();
        if has_dependencies {
            for output in &previous_stage.outputs {
                owners.insert(output.clone(), previous);
            }
        }
        merged = true;
    }
    if !merged || !has_dependencies {
        return stages.into_iter().flatten().collect();
    }
    // A joint pass can move after an input required by just one of its
    // outputs. Follow the new owners so neither inputs nor consumers race it.
    capture_postorder(stages.len(), |stage, next| {
        let (read, _) = stages[stage].as_ref()?.reads.get(next)?;
        owners.get(read).copied()
    })
    .into_iter()
    .filter_map(|index| stages[index].take())
    .collect()
}

fn depends_on(
    stages: &[Option<CaptureStage>],
    owners: &BTreeMap<CaptureRead, usize>,
    from: usize,
    target: usize,
) -> bool {
    if stages[from]
        .as_ref()
        .is_none_or(|stage| stage.reads.is_empty())
    {
        return false;
    }
    let mut pending = vec![from];
    let mut visited = vec![false; stages.len()];
    while let Some(index) = pending.pop() {
        if index == target {
            return true;
        }
        if !std::mem::replace(&mut visited[index], true)
            && let Some(stage) = &stages[index]
        {
            pending.extend(
                stage
                    .reads
                    .iter()
                    .filter_map(|(read, _)| owners.get(read).copied()),
            );
        }
    }
    false
}

fn can_combine(limits: &wgpu::Limits, color: &CaptureStage, geometry: &CaptureStage) -> bool {
    let color_target = color.target;
    let mut pipeline_state = color_target.pipeline_state;
    pipeline_state.blend = None;
    if color.attachment_blends.is_empty() {
        pipeline_state.blend_constant = None;
    }
    pipeline_state.color_write_mask = 15;
    let geometry_target = CaptureTarget {
        geometry: true,
        material_data: geometry.target.material_data,
        sampled_depth: geometry.target.sampled_depth,
        background: Color(0),
        skybox: false,
        color_format: HDR_FORMAT,
        mipmaps: false,
        material_data_formats: geometry.target.material_data_formats,
        pipeline_state,
        ..color_target
    };
    // The first draw must initialize the data outputs. Later explicit sky
    // stages can use the color attachment and the shared hardware depth.
    !color_target.skybox
        && color_target.renderables != CaptureRenderables::Skybox
        && geometry_target == geometry.target
        && color.native_mrt == geometry.native_mrt
        && same_subpasses(&color.subpasses, &geometry.subpasses)
        && color.shader_constants == geometry.shader_constants
        && color.override_material == geometry.override_material
        && color.models == geometry.models
        && color.attachment_blends == geometry.attachment_blends
        && (color.attachments() & MATERIAL_DATA_MASK == 0
            || geometry.attachments() & MATERIAL_DATA_MASK == 0
            || color.augments == geometry.augments)
        && color.composition.stencil == geometry.composition.stencil
        && color.composition.depth == geometry.composition.depth
        && color.outputs.iter().any(|source| {
            geometry
                .outputs
                .iter()
                .any(|output| source.name == output.name)
        })
        && attachment_limits_match(
            limits,
            Some(color_target.color_format),
            merged_data_formats(color, geometry),
            color.attachments() | geometry.attachments(),
        )
}

fn can_combine_multisampled_depth(
    node: &Node,
    limits: &wgpu::Limits,
    sample_support: &super::multisampling::SampleSupport,
    per_sample_shading: bool,
    stencil_captures: &BTreeSet<Arc<str>>,
    color: &CaptureStage,
    geometry: &CaptureStage,
) -> bool {
    if !per_sample_shading || !geometry.target.sampled_depth || !color.extensions.is_empty() {
        return false;
    }
    let publishes_stencil = |stage: &CaptureStage| {
        stage
            .outputs
            .iter()
            .any(|output| stencil_captures.contains(&output.name))
    };
    let stencil_required = color
        .renderable_stages()
        .any(|draw| draw.pipeline_state.stencil.is_some());
    let color_stencil = publishes_stencil(color);
    let depth_stencil = publishes_stencil(geometry);
    if (color_stencil || depth_stencil) && color.target.retention.depth_stencil
        || color_stencil != depth_stencil && !stencil_required
    {
        return false;
    }
    let target = color.target;
    let weighted = node.boolean("order-independent-transparency", false)
        && color
            .renderable_stages()
            .any(|draw| draw.renderables.includes(true));
    // Imported and exported stencil can change the hardware depth format.
    // Check both possibilities so merging does not reduce either output's sample count.
    let possible_stencil = color.composition.stencil.is_some() || color_stencil;
    std::iter::once(stencil_required)
        .chain((possible_stencil && !stencil_required).then_some(true))
        .all(|uses_stencil| {
            let depth = target.hardware_depth_format(uses_stencil);
            let color_samples = if color.target.sampled_depth {
                geometry_samples(limits, sample_support, depth, target, color.attachments())
            } else {
                sample_support.select_capture(
                    target.requested_samples,
                    target.color_format,
                    depth,
                    weighted,
                )
            };
            let geometry_samples_count = geometry_samples(
                limits,
                sample_support,
                depth,
                geometry.target,
                geometry.attachments(),
            );
            let merged_target = CaptureTarget {
                material_data_formats: merged_data_formats(color, geometry),
                ..target
            };
            let combined_samples = geometry_samples(
                limits,
                sample_support,
                depth,
                merged_target,
                color.attachments() | geometry.attachments(),
            );
            color_samples == geometry_samples_count && color_samples == combined_samples
        })
}

pub(super) fn geometry_samples(
    limits: &wgpu::Limits,
    support: &super::multisampling::SampleSupport,
    depth: wgpu::TextureFormat,
    target: CaptureTarget,
    mask: CaptureMask,
) -> super::multisampling::SampleCount {
    let color = (mask & COLOR_ATTACHMENT != 0).then_some(target.color_format);
    let sampled = sampled_geometry_mask(mask);
    // Sampled geometry uses the same output locations as combined capture,
    // including the slot for color when only custom data needs resolving.
    let data_slots = MATERIAL_DATA_ATTACHMENTS
        .iter()
        .rposition(|&attachment| sampled & (1 << attachment.index()) != 0)
        .map_or(0, |index| index + 1);
    let target_slots = NAMED_GEOMETRY_ATTACHMENTS.len()
        + usize::from(color.is_some() || data_slots != 0)
        + data_slots;
    if limits.max_color_attachments < target_slots as u32
        || !attachment_limits_match(limits, color, target.material_data_formats, sampled)
    {
        return super::multisampling::SampleCount::Single;
    }
    support.select_geometry_capture(
        target.requested_samples,
        depth,
        CaptureAttachment::ALL
            .into_iter()
            .filter(move |attachment| sampled & (1 << attachment.index()) != 0)
            .map(|attachment| geometry_format(attachment, target.material_data_formats)),
    )
}

fn merged_data_formats(color: &CaptureStage, geometry: &CaptureStage) -> DataFormats {
    let mask = geometry.attachments();
    std::array::from_fn(|slot| {
        if mask & (1 << MATERIAL_DATA_ATTACHMENTS[slot].index()) != 0 {
            geometry.target.material_data_formats[slot]
        } else {
            color.target.material_data_formats[slot]
        }
    })
}

fn attachment_limits_match(
    limits: &wgpu::Limits,
    color: Option<wgpu::TextureFormat>,
    data: DataFormats,
    mask: CaptureMask,
) -> bool {
    let present = |attachment: CaptureAttachment| mask & (1 << attachment.index()) != 0;
    let data_slots = MATERIAL_DATA_ATTACHMENTS
        .iter()
        .rposition(|&attachment| present(attachment))
        .map_or(0, |index| index + 1);
    let color_slots = if color.is_some() {
        NAMED_GEOMETRY_ATTACHMENTS.len() + 1
    } else {
        0
    };
    limits.max_color_attachments >= (color_slots + data_slots) as u32
        && NAMED_GEOMETRY_ATTACHMENTS
            .into_iter()
            .filter(|&attachment| present(attachment))
            .map(attachment_format)
            .chain(color)
            .chain(
                MATERIAL_DATA_ATTACHMENTS
                    .into_iter()
                    .zip(data)
                    .filter_map(|(attachment, format)| present(attachment).then_some(format)),
            )
            .try_fold(0u32, |bytes, format| {
                let cost = format.target_pixel_byte_cost()?;
                let alignment = format.target_component_alignment()?;
                Some(bytes.next_multiple_of(alignment) + cost)
            })
            .is_some_and(|bytes| bytes <= limits.max_color_attachment_bytes_per_sample)
}

fn capture_augment_texture_slots(
    node: &Node,
    model: Option<&SceneModel>,
    device: &wgpu::Device,
    target: CaptureTarget,
    (override_material, models): (Option<&Arc<CaptureMaterial>>, &CaptureModels),
) -> usize {
    if !target.renderables.includes_3d() || target.region.is_empty() {
        return 0;
    }
    if let Some(material) = override_material {
        return augment_texture_slots(
            device,
            capture_material_texture_count(device, material.material()),
        );
    }

    // The capture uses these projected meshes. Include every section in the
    // selected layers so clipping and alpha coverage can only lower the cost.
    let mut used = BASE_MATERIAL_TEXTURES;
    let mut include_mesh = |mesh: &Mesh3D| {
        for (_, material) in mesh.sections() {
            if let Some(material) = material {
                used = used.max(capture_material_texture_count(device, material));
            }
        }
    };
    let geometry = model.map(|model| {
        model.render_geometry(
            &target.camera,
            xrack_runtime::scene3d::SceneLodFade::from_node(node),
        )
    });
    if let Some((model, geometry)) = model.zip(geometry.as_ref()) {
        let includes = model.capture_model_filter(models);
        for object in geometry
            .objects()
            .iter()
            .filter(|object| object.layers & target.camera.layer_mask() != 0 && includes(object))
        {
            include_mesh(&object.mesh);
        }
    }
    if models.includes_particles()
        && let Some(particles) = ParticleDraw::sample_with_capture_material(
            node,
            &target.camera,
            geometry.as_deref(),
            target.renderables,
            None,
        )
    {
        for mesh in particles.model_meshes() {
            include_mesh(mesh);
        }
    }
    augment_texture_slots(device, used)
}

fn supports_combined_geometry(
    node: &Node,
    model: Option<&SceneModel>,
    stage: &CaptureStage,
) -> bool {
    stage.renderable_stages().enumerate().all(|(index, draw)| {
        if !draw.renderables.includes_3d() && (index != 0 || !stage.native_models) {
            return true;
        }
        if index != 0 && draw.pipeline_state.depth_write == Some(false) {
            // The separate geometry run skips this pass entirely. Sharing
            // depth is equivalent only if the pass leaves stencil unchanged.
            return draw.pipeline_state.stencil.is_none_or(|stencil| {
                stencil.write_mask == 0
                    || [stencil.fail, stencil.depth_fail, stencil.pass]
                        == [CaptureStencilOp::Keep; 3]
            });
        }
        (draw.renderables == CaptureRenderables::Opaque || index == 0 && stage.native_mrt)
            && can_share_depth(node, model, draw)
    })
}

fn can_share_depth(node: &Node, model: Option<&SceneModel>, draw: CaptureDrawStage<'_>) -> bool {
    let camera = &draw.camera;
    let state = draw.pipeline_state;
    let material_prepass = uses_material_prepass(state);
    let writes_depth = |material: &xrack_runtime::scene3d::MeshMaterial| {
        material.transmission_blur().is_none()
            && (material.depth_coverage().is_some() || state.depth_write == Some(true))
            && !(material_prepass && material.depth_draw_mode == MeshDepthDraw::OpaquePrepass)
    };
    if let Some(style) = draw.material {
        let material = style.material();
        return !material.is_blended() && writes_depth(material);
    }
    let compatible = |mesh: &Mesh3D| {
        mesh.sections()
            .filter_map(|(_, material)| material)
            .filter(|material| !material.is_blended())
            .all(writes_depth)
    };
    let geometry = model.map(|model| {
        model.render_geometry(
            camera,
            xrack_runtime::scene3d::SceneLodFade::from_node(node),
        )
    });
    model
        .zip(geometry.as_ref())
        .is_none_or(|(model, geometry)| {
            let includes = model.capture_model_filter(draw.models);
            let eye = camera.eye_position();
            geometry.objects().iter().all(|object| {
                object.layers & camera.layer_mask() == 0
                    || !includes(object)
                    || !object.visible_at_distance(eye)
                    || compatible(&object.mesh)
            })
        })
        && (!draw.models.includes_particles()
            || ParticleDraw::sample_with_capture_material(
                node,
                camera,
                geometry.as_deref(),
                CaptureRenderables::Opaque,
                None,
            )
            .is_none_or(|draw| {
                draw.model_meshes_with_fading()
                    .all(|(mesh, fading)| fading || compatible(mesh))
            }))
}

pub(super) enum MaterialSourceModels<'a> {
    Viewport,
    Capture(Option<&'a Arc<CaptureMaterial>>, &'a CaptureModels),
    Reflection,
}

pub(super) fn material_sources(
    node: &Node,
    model: Option<&SceneModel>,
    device: &wgpu::Device,
    camera: SceneCamera,
    (renderables, material_data): (CaptureRenderables, bool),
    source_models: MaterialSourceModels<'_>,
    mut item_names: Option<&mut BTreeSet<String>>,
) -> BTreeSet<CaptureRequest> {
    let mut sources = BTreeSet::new();
    if !renderables.includes_3d() {
        return sources;
    }
    let all_models = CaptureModels::default();
    let (override_material, models) = match source_models {
        MaterialSourceModels::Capture(material, models) => (material, models),
        _ => (None, &all_models),
    };
    let reflecting = matches!(source_models, MaterialSourceModels::Reflection);
    let effective_filter = if override_material.is_some() {
        CaptureRenderables::All
    } else {
        renderables
    };
    let collect_items = item_names.is_some();
    let uses_textures = |data: &xrack_runtime::scene3d::MeshData| {
        !data.capture_sources().is_empty() || collect_items && data.uses_item_textures()
    };
    let mut collect = |mesh: &Mesh3D, fading| {
        let Mesh3D::Imported(data) = mesh else { return };
        if !uses_textures(data) {
            return;
        }
        for (_, material) in mesh.sections() {
            let Some(material) = material else {
                continue;
            };
            if !effective_filter.includes(fading || material.is_blended()) {
                continue;
            }
            if let Some(names) = &mut item_names
                && let Some(item) = &material.base_item
            {
                names.insert(item.source().to_owned());
            }
            let Some(shader) = material.shader.as_ref() else {
                continue;
            };
            if !MaterialHooks::from_source(&shader.source).uses_fragment(material_data) {
                continue;
            }
            if let Some(names) = &mut item_names {
                names.extend(shader.item_sources().map(str::to_owned));
            }
            let coated = material
                .pbr
                .as_ref()
                .and_then(|pbr| pbr.clearcoat.as_ref())
                .is_some_and(|coat| coat.amount > 0.0);
            sources.extend(
                shader
                    .capture_sources(shader_texture_slots(device, coated))
                    .cloned(),
            );
        }
    };
    let geometry = model.map(|model| {
        let geometry = model.render_geometry(
            &camera,
            xrack_runtime::scene3d::SceneLodFade::from_node(node),
        );
        geometry.for_capture(
            model,
            camera.layer_mask(),
            renderables,
            override_material,
            models,
        )
    });
    if let Some(geometry) = &geometry {
        let objects = geometry.objects();
        let eye = camera.eye_position();
        let selection = if matches!(source_models, MaterialSourceModels::Viewport) {
            model
                .zip(viewport_models(node))
                .and_then(|(model, models)| geometry.model_visibility(model, models))
        } else {
            None
        };
        let candidates = objects.iter().enumerate().filter(|(index, object)| {
            object.layers & camera.layer_mask() != 0
                && selection
                    .as_ref()
                    .is_none_or(|mask| mask.contains(*index as u32))
                && object.visible_at_distance(eye)
                && (!reflecting || object.casts_reflections)
                && matches!(&object.mesh, Mesh3D::Imported(data) if uses_textures(data))
        });
        // The viewport can still jitter after capture planning. Keep the
        // layer-only demand in that mode to cover objects near clip edges.
        let visible = (!reflecting
            && node.boolean("frustum-culling", true)
            && !Sampling::from_node(node).is_active()
            && candidates.clone().next().is_some())
        .then(|| geometry.visibility(&camera));
        for (index, object) in candidates {
            if visible
                .as_ref()
                .is_none_or(|visible| visible.contains(index as u32))
            {
                collect(&object.mesh, false);
            }
        }
    }
    if models.includes_particles()
        && let Some(particles) = ParticleDraw::sample_with_capture_material(
            node,
            &camera,
            geometry.as_deref(),
            renderables,
            override_material,
        )
    {
        for (mesh, fading) in particles.model_meshes_with_fading() {
            collect(mesh, fading);
        }
    }
    sources
}

pub(super) fn capture_postorder(
    len: usize,
    dependency: impl Fn(usize, usize) -> Option<usize>,
) -> Vec<usize> {
    let mut order = Vec::with_capacity(len);
    let mut visited = vec![false; len];
    let mut stack = Vec::new();
    for root in 0..len {
        if visited[root] {
            continue;
        }
        visited[root] = true;
        stack.push((root, 0));
        while let Some((stage, next)) = stack.last_mut() {
            if let Some(dependency) = dependency(*stage, *next) {
                *next += 1;
                if !visited[dependency] {
                    visited[dependency] = true;
                    stack.push((dependency, 0));
                }
            } else {
                order.push(*stage);
                stack.pop();
            }
        }
    }
    order
}

fn capture_order(stages: &mut [CaptureStage], roots: &[usize]) -> (Vec<usize>, u64) {
    let mut order = capture_postorder(stages.len(), |stage, next| {
        stages[stage]
            .reads
            .get(next)
            .map(|(_, dependency)| *dependency)
    });

    // Label strongly connected components along the reversed edges. Remove
    // all internal reads, so a cycle's behavior is independent of root order.
    let mut consumers = vec![Vec::new(); stages.len()];
    for (stage, data) in stages.iter().enumerate() {
        for (_, dependency) in &data.reads {
            consumers[*dependency].push(stage);
        }
    }
    let mut components = vec![None; stages.len()];
    let mut pending = Vec::new();
    for &root in order.iter().rev() {
        if components[root].is_some() {
            continue;
        }
        components[root] = Some(root);
        pending.push(root);
        while let Some(stage) = pending.pop() {
            for &consumer in &consumers[stage] {
                if components[consumer].is_none() {
                    components[consumer] = Some(root);
                    pending.push(consumer);
                }
            }
        }
    }
    let mut feedback_edges = 0;
    for (index, stage) in stages.iter_mut().enumerate() {
        let before = stage.reads.len();
        stage
            .reads
            .retain(|(_, dependency)| components[*dependency] != components[index]);
        stage.removed_feedback = before != stage.reads.len();
        feedback_edges += (before - stage.reads.len()) as u64;
    }
    // Removing feedback edges can leave producers with no surviving consumer.
    let mut visited = vec![false; stages.len()];
    pending.extend_from_slice(roots);
    while let Some(stage) = pending.pop() {
        if !std::mem::replace(&mut visited[stage], true) {
            pending.extend(
                stages[stage]
                    .reads
                    .iter()
                    .map(|(_, dependency)| *dependency),
            );
        }
    }
    order.retain(|&stage| visited[stage]);
    (order, feedback_edges)
}

fn particle_inputs(view: &Node) -> impl Iterator<Item = &'static str> {
    let active = super::particles::has_active_emitters(view);
    super::particles::PARTICLE_INPUTS
        .into_iter()
        .filter(move |_| active)
}

pub(super) fn geometry_scene(view: &Node) -> Node {
    let mut scene = Node::new("SceneView3D", None);
    for name in [
        "model",
        "lod-fade-width",
        "lod-fade-distance",
        "frustum-culling",
        "section-normal",
        "section-point",
    ]
    .into_iter()
    .chain(particle_inputs(view))
    {
        if let Some(value) = view.properties.get(name) {
            scene.properties.insert(name, value.clone());
        }
    }
    scene
}

pub(super) fn capture_scene(view: &Node, target: CaptureTarget, static_probes: bool) -> Node {
    let mut scene = Node::new("SceneView3D", None);
    // Use the same projected data and material passes as a viewport. Project
    // only inputs consumed by this offscreen stage so effect changes can reuse it.
    for name in [
        "model",
        "lod-fade-width",
        "lod-fade-distance",
        "lights",
        "imported-lights",
        "environment",
        "environment-sky",
        "environment-yaw",
        "environment-pitch",
        "environment-roll",
        "environment-horizon",
        "environment-intensity",
        "ambient-color",
        "ambient-intensity",
        "light-yaw",
        "light-elevation",
        "shadows",
        "shadow-map-size",
        "shadow-map-precision",
        "shadow-bias",
        "shadow-cascades",
        "shadow-distance",
        "shadow-cascade-blend",
        "shadow-split-balance",
        "order-independent-transparency",
        "frustum-culling",
        "specular-aa",
        "ambient-occlusion",
        "ao-strength",
        "ao-distance",
        "ao-bias",
        "ao-dither",
        "ao-sample-rate",
        "ao-softness",
        "fog-color",
        "fog-near",
        "fog-far",
        "fog-density",
        "fog-depth-enabled",
        "fog-height-enabled",
        "fog-transmit-enabled",
        "fog-depth-curve",
        "fog-height-start",
        "fog-height-end",
        "fog-height-curve",
        "fog-transmit-curve",
        "fog-volumes",
        "fog-volume-scattering",
        "fog-volume-anisotropy",
        "fog-volume-samples",
        "fog-volume-density-samples",
    ]
    .into_iter()
    .chain(SKYBOX_PROPERTIES)
    .chain(particle_inputs(view))
    {
        if let Some(value) = view.properties.get(name) {
            scene.properties.insert(name, value.clone());
        }
    }
    if let Some(Value::SceneReflections(probes)) = view.properties.get("reflection-probes") {
        let probes = if static_probes || probes.iter().any(|probe| probe.debug_view) {
            probes
                .iter()
                .filter(|probe| {
                    !static_probes || !matches!(probe.source, ReflectionSource::Scene(_))
                })
                .cloned()
                .map(|probe| probe.with_debug_view(false))
                .collect()
        } else {
            probes.clone()
        };
        if !probes.is_empty() {
            scene
                .properties
                .insert("reflection-probes", Value::SceneReflections(probes));
        }
    }
    scene
        .properties
        .insert("scene-background", Value::Color(target.background));
    scene
        .properties
        .insert("environment-skybox", Value::Bool(target.skybox));
    scene
}
