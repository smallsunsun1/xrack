//! Cached half-resolution depth and screen-space ambient occlusion.
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::{
    Node,
    scene_effect::{CaptureRenderables, CaptureShaderConstants},
    scene3d::{SceneCamera, SceneObject, SceneVisibility},
};

use super::{
    DEPTH_FORMAT, append_floats, attachment_view, buffer,
    deform::DeformationBinding,
    depth::DepthPipelines,
    instances::InstanceSet,
    item_textures::{ItemTextureVersions, ItemTextureViews, depth_item_versions},
    screen_depth,
};

mod pair;
#[cfg(test)]
thread_local! {pub(in crate::scene3d) static TEST_BATCH:std::cell::Cell<Option<bool>>=const{std::cell::Cell::new(None)};}
const AO_HEADER_BYTES: u64 = 16;
const AO_SAMPLE_BYTES: u64 = 8;
const MAX_RESIDENT_VIEWS: usize = 3;

#[derive(Clone, Copy)]
pub(super) struct OcclusionSettings {
    pub strength: f32,
    pub radius: f32,
    bias: f32,
    pub samples: u32,
    dither: bool,
    softness: f32,
}

impl OcclusionSettings {
    fn parameters(self) -> [f32; 4] {
        [
            self.radius,
            self.bias,
            self.samples as f32,
            f32::from(u8::from(self.dither)),
        ]
    }

    pub fn from_node(node: &Node) -> Option<Self> {
        if !node.boolean("ambient-occlusion", false) {
            return None;
        }
        let radius = node.float("ao-distance").unwrap_or(1.0);
        let strength = node.float("ao-strength").unwrap_or(0.8).clamp(0.0, 1.0);
        let bias = node.float("ao-bias").unwrap_or(0.025).max(0.0);
        let samples = node.int("ao-sample-rate").unwrap_or(2).clamp(2, 4) as u32 * 8;
        let softness = node
            .float("ao-softness")
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 50.0)
            / 50.0;
        (strength > 0.0 && radius.is_finite() && radius > bias).then_some(Self {
            strength,
            radius,
            bias,
            samples,
            dither: node.boolean("ao-dither", false),
            softness,
        })
    }
}

struct Comparison {
    period: f32,
    key: Option<([u32; 2], [u32; 4], usize, [u32; 4])>,
    schedule: crate::viewport_gpu_timing::profile::Pair,
}

pub(super) struct AmbientOcclusion {
    comparison: Option<Box<Comparison>>,
    pub decisions: u64,
    pub medians: [u64; 2],
    entries: VecDeque<Entry>,
    incremental: Option<incremental::History>,
    evaluators: [Option<Evaluator>; screen_depth::MODES],
    softener: Option<Evaluator>,
    #[cfg(xrg_live)]
    windows: Option<Windows>,
    pub depth_pipeline: Option<DepthPipelines>,
    pub fallback: wgpu::Buffer,
}

pub(super) struct OcclusionFrame {
    pub depth_dirty: bool,
    pub occlusion_dirty: bool,
    pub softening_dirty: bool,
    pub size: [u32; 2],
    pub area: [u32; 4],
    pub depth: wgpu::TextureView,
    pub map: wgpu::Buffer,
    raw: wgpu::Buffer,
}

pub(super) struct OcclusionSource<'a> {
    pub projection: Option<&'a Arc<xrack_runtime::scene3d::TableProjection>>,
    pub scissor: Option<[f64; 4]>,
    pub instances: &'a Arc<InstanceSet>,
    pub visibility: Option<&'a Arc<SceneVisibility>>,
    pub objects: &'a Arc<[SceneObject]>,
    pub deformation: &'a [Option<DeformationBinding>],
    pub items: &'a ItemTextureViews,
    pub renderables: CaptureRenderables,
    pub shader_constants: &'a CaptureShaderConstants,
}

impl OcclusionSource<'_> {
    fn pose_groups(&self) -> impl Iterator<Item = (u32, &wgpu::BindGroup)> {
        self.deformation
            .iter()
            .enumerate()
            .filter_map(|(index, binding)| {
                let binding = binding.as_ref()?;
                let slot = index as u32;
                (self.visibility.is_none_or(|mask| mask.contains(slot))
                    && self.objects[index].mesh.has_auxiliary_depth())
                .then_some((slot, &binding.group))
            })
    }
}

fn same_depth_inputs(
    before: &[SceneObject],
    after: &[SceneObject],
    visibility: Option<&SceneVisibility>,
) -> bool {
    before.len() == after.len()
        && before
            .iter()
            .zip(after)
            .enumerate()
            .all(|(index, (before, after))| {
                if visibility.is_some_and(|visible| !visible.contains(index as u32)) {
                    return true;
                }
                let previous_depth = before.mesh.has_auxiliary_depth();
                let next_depth = after.mesh.has_auxiliary_depth();
                if !previous_depth && !next_depth {
                    return true;
                }
                previous_depth == next_depth
                    && before.mesh.has_opaque_parts() == after.mesh.has_opaque_parts()
                    && before.mesh.same_shadow_mesh(&after.mesh)
                    && before.transform_rows() == after.transform_rows()
                    && before.skin_palette() == after.skin_palette()
                    && before.morph_weights() == after.morph_weights()
                    && before.lod_coverage() == after.lod_coverage()
                    && before.same_vertex_program_instance(after)
                    && before.color.0 as u8 == after.color.0 as u8
            })
}

struct Entry {
    // A resident buffer is rewritten in place. Its address and the template
    // objects alone cannot establish that we rendered the same poses.
    projection: Option<Weak<xrack_runtime::scene3d::TableProjection>>,
    source: Weak<InstanceSet>,
    objects: Arc<[SceneObject]>,
    visibility: Option<Arc<SceneVisibility>>,
    pose_groups: Vec<(u32, wgpu::BindGroup)>,
    items: ItemTextureVersions,
    renderables: CaptureRenderables,
    shader_constants: CaptureShaderConstants,
    camera: SceneCamera,
    parameters: [f32; 4],
    area: [u32; 4],
    size: [u32; 2],
    depth: wgpu::TextureView,
    map: wgpu::Buffer,
    filter: FilterCache,
}

/// Owned by the resident AO entry. At most one immutable input and one
/// pair of groups per entry survive between frames. Camera motion changes
/// the depth contents more often than it changes the projection constants.
#[derive(Default)]
struct FilterCache {
    softened: Option<(f32, wgpu::Buffer)>,
    uniform: Option<crate::rdg::Parameters>,
    bindings: crate::rdg::KernelGroups<2>,
}

impl AmbientOcclusion {
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(super) fn fixed_incremental(&mut self) {
        self.comparison = None;
    }
    pub fn discard_recorded_maps(&mut self) {
        self.entries.clear();
        if let Some(c) = self.comparison.as_mut() {
            c.key = None;
            c.schedule = Default::default();
        }
        if let Some(history) = &mut self.incremental {
            history.invalidate();
        }
    }

    pub fn new(device: &wgpu::Device, _queue: &wgpu::Queue) -> Self {
        Self {
            comparison: (std::env::var("XRACK_INCREMENTAL_AO")
                .map_or_else(|_| crate::rdg::adaptive(), |v| v == "auto")
                && device.features().contains(wgpu::Features::TIMESTAMP_QUERY))
            .then(|| {
                Box::new(Comparison {
                    period: _queue.get_timestamp_period(),
                    key: None,
                    schedule: Default::default(),
                })
            }),
            decisions: 0,
            medians: [0; 2],
            entries: VecDeque::new(),
            incremental: std::env::var_os("XRACK_INCREMENTAL_AO")
                .is_none_or(|value| value != "0")
                .then(incremental::History::default),
            evaluators: [const { None }; screen_depth::MODES],
            softener: None,
            #[cfg(xrg_live)]
            windows: Windows::selected(device, _queue),
            depth_pipeline: None,
            fallback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRack disabled ambient occlusion"),
                size: AO_HEADER_BYTES + AO_SAMPLE_BYTES,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        source: OcclusionSource<'_>,
        camera: SceneCamera,
        settings: OcclusionSettings,
    ) -> OcclusionFrame {
        let mut size = size.map(|side| side.div_ceil(2).max(1));
        let bytes = |[width, height]: [u32; 2]| {
            AO_HEADER_BYTES + AO_SAMPLE_BYTES * u64::from(width) * u64::from(height)
        };
        let limits = device.limits();
        let budget = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        // Very large viewports continue to use AO at a smaller raster size.
        while bytes(size) > budget {
            size = size.map(|side| side.div_ceil(2));
        }
        let map_bytes = bytes(size);
        // AO reads the full depth texture. Only the four reconstruction
        // samples around each shaded pixel are consumed by the color pass.
        let area = evaluation_area(size, source.scissor, settings.softness > 0.);
        let parameters = settings.parameters();
        let meshes = source
            .objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| {
                source
                    .visibility
                    .is_none_or(|visible| visible.contains(index as u32))
                    .then_some(&object.mesh)
            });
        let items = depth_item_versions(source.items, meshes, source.renderables);
        let hit = self.entries.iter().position(|entry| {
            entry.size == size
                && match (&entry.projection, source.projection) {
                    (Some(last), Some(current)) => last.as_ptr() == Arc::as_ptr(current),
                    (None, None) => true,
                    _ => false,
                }
                && entry.items == items
                && entry.renderables == source.renderables
                && entry.shader_constants == *source.shader_constants
                && entry.camera.same_frustum(&camera)
                && entry.visibility.as_deref() == source.visibility.map(Arc::as_ref)
                && (Arc::ptr_eq(&entry.objects, source.objects)
                    || (entry.pose_groups.is_empty()
                        && entry.source.as_ptr() == Arc::as_ptr(source.instances))
                    || same_depth_inputs(
                        &entry.objects,
                        source.objects,
                        entry.visibility.as_deref(),
                    ))
                && entry
                    .pose_groups
                    .iter()
                    .map(|(slot, group)| (*slot, group))
                    .eq(source.pose_groups())
        });
        let cached = hit.and_then(|index| self.entries.remove(index));
        let depth_dirty = cached.is_none();
        let mut entry = cached.unwrap_or_else(|| {
            let reusable = self.incremental.as_ref().and_then(|_| {
                self.entries.iter().position(|e| {
                    e.size == size
                        && e.camera.same_frustum(&camera)
                        && incremental::eligible(device, size, settings)
                })
            });
            let evicted = reusable
                .and_then(|index| self.entries.remove(index))
                .or_else(|| {
                    (self.entries.len() == MAX_RESIDENT_VIEWS)
                        .then(|| self.entries.pop_back())
                        .flatten()
                });
            let (depth, map, filter) = evicted.filter(|entry| entry.size == size).map_or_else(
                || {
                    let depth = attachment_view(
                        device,
                        size,
                        DEPTH_FORMAT,
                        1,
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_SRC,
                        "XRack half-resolution ambient occlusion depth",
                    );
                    let map = occlusion_buffer(
                        device,
                        map_bytes,
                        "XRack half-resolution ambient occlusion samples",
                    );
                    (depth, map, FilterCache::default())
                },
                |entry| {
                    // A different view may recycle the filtered buffer
                    // only when both dispatches overwrite the full map.
                    let filter = if settings.softness > 0. && area == [0, 0, size[0], size[1]] {
                        entry.filter
                    } else {
                        FilterCache::default()
                    };
                    (entry.depth, entry.map, filter)
                },
            );
            Entry {
                projection: source.projection.map(Arc::downgrade),
                source: Arc::downgrade(source.instances),
                objects: source.objects.clone(),
                visibility: source.visibility.cloned(),
                pose_groups: source
                    .pose_groups()
                    .map(|(slot, group)| (slot, group.clone()))
                    .collect(),
                items,
                renderables: source.renderables,
                shader_constants: source.shader_constants.clone(),
                camera,
                parameters,
                area,
                size,
                depth,
                map,
                filter,
            }
        });
        let occlusion_dirty = depth_dirty || entry.parameters != parameters || entry.area != area;
        entry.area = area;
        entry.parameters = parameters;
        entry.source = Arc::downgrade(source.instances);
        entry.objects = source.objects.clone();
        let (map, softening_dirty) = if settings.softness > 0.0 {
            let invalid = entry
                .filter
                .softened
                .as_ref()
                .is_none_or(|(amount, _)| *amount != settings.softness);
            let (amount, filtered) = entry.filter.softened.get_or_insert_with(|| {
                (
                    settings.softness,
                    occlusion_buffer(
                        device,
                        map_bytes,
                        "XRack softened ambient occlusion samples",
                    ),
                )
            });
            *amount = settings.softness;
            (filtered.clone(), invalid || occlusion_dirty)
        } else {
            entry.filter = FilterCache::default();
            (entry.map.clone(), false)
        };
        let frame = OcclusionFrame {
            area,
            depth_dirty,
            occlusion_dirty,
            softening_dirty,
            size,
            depth: entry.depth.clone(),
            raw: entry.map.clone(),
            map,
        };
        self.entries.push_front(entry);
        frame
    }

    pub fn evaluate(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &OcclusionFrame,
        camera: SceneCamera,
        settings: OcclusionSettings,
    ) {
        let mut bytes = Vec::with_capacity(screen_depth::UNIFORM_BYTES + 32);
        screen_depth::write(&mut bytes, camera);
        append_floats(&mut bytes, settings.parameters());
        append_floats(
            &mut bytes,
            [
                settings.softness,
                frame.area[0] as f32,
                frame.area[1] as f32,
                0.0,
            ],
        );
        let mut probe = None;
        if let Some(history) = self.incremental.as_mut() {
            if incremental::eligible(device, frame.size, settings) && !frame.softening_dirty {
                if !frame.occlusion_dirty {
                    return;
                }
                let mode = screen_depth::mode(camera);
                let mut path = 0;
                if let Some(c) = self.comparison.as_mut() {
                    let key = (
                        frame.size,
                        frame.area,
                        mode as usize,
                        settings.parameters().map(f32::to_bits),
                    );
                    if c.key != Some(key) {
                        c.schedule = Default::default();
                        c.key = Some(key);
                    }
                    let delta_passes = if history.ready(frame, mode, &bytes) {
                        if crate::rdg::adaptive() { 1 } else { 2 }
                    } else {
                        0
                    };
                    let family = crate::specialization::Family::new(
                        "ambient occlusion",
                        2,
                        ("incremental", 0),
                        ("full", 1),
                    );
                    let (choice, timer, result) = c.schedule.managed(
                        device,
                        c.period,
                        family,
                        frame.size,
                        key,
                        [delta_passes, 1],
                    );
                    if let Some(times) = result {
                        self.medians = times;
                        self.decisions += 1;
                    }
                    probe = timer;
                    path = choice;
                }
                if path == 0 {
                    let _stage = crate::viewport_gpu_timing::deferred::group(
                        crate::rdg::PassKind::View(
                            xrack_runtime::scene3d::forward_view::Pass::Evaluate,
                        ),
                        &[crate::rdg::PassKind::View(
                            xrack_runtime::scene3d::forward_view::Pass::Soften,
                        )],
                    );
                    history.run(device, encoder, frame, mode, bytes);
                    if let Some(probe) = probe {
                        probe.finish(encoder);
                    }
                    return;
                }
                history.forget_samples();
            } else {
                history.invalidate();
            }
        }
        let cached = self
            .entries
            .iter_mut()
            .find(|entry| entry.map == frame.raw)
            .map(|entry| &mut entry.filter);
        let parameters = if let Some(p) = cached.as_ref().and_then(|c| c.uniform.as_ref())
            && p.matches(device, &bytes)
        {
            p.clone()
        } else {
            let fresh =
                crate::rdg::Parameters::new(device, "XRack ambient occlusion settings", bytes);
            if let Some(c) = cached {
                c.bindings = Default::default();
                c.uniform = Some(fresh.clone());
            }
            fresh
        };
        if frame.occlusion_dirty
            && frame.softening_dirty
            && probe.is_none()
            && self.record_pair(device, encoder, frame, camera, settings, &parameters)
        {
            return;
        }
        let uniform = parameters.buffer();
        let inputs = wgpu::BindGroupEntry {
            binding: 1,
            resource: uniform.as_entire_binding(),
        };
        if frame.occlusion_dirty {
            let mode = screen_depth::mode(camera);
            let evaluator = self.evaluators[mode as usize]
                .get_or_insert_with(|| Evaluator::new(device, mode, "compute"));
            crate::rdg::sample_images([&frame.depth]);
            crate::rdg::compute_buffers([
                (&frame.raw, crate::rdg::Access::StorageWrite),
                (uniform, crate::rdg::Access::Uniform),
            ]);
            let _stage = crate::viewport_gpu_timing::deferred::Producer::Evaluate.enter();
            evaluator.dispatch(
                device,
                encoder,
                &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&frame.depth),
                    },
                    inputs.clone(),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: frame.raw.as_entire_binding(),
                    },
                ],
                [frame.area[2], frame.area[3]],
                "XRack screen-space ambient occlusion",
            );
            if let Some(probe) = probe {
                probe.finish(encoder);
            }
        }
        if frame.softening_dirty {
            #[cfg(xrg_live)]
            let (specialized, probe) = self
                .windows
                .as_mut()
                .and_then(|w| w.get(device, frame.size, settings.softness, None))
                .map_or((None, None), |(p, probe)| (Some(p), probe));
            #[cfg(not(xrg_live))]
            let specialized: Option<&Evaluator> = None;
            let softener = specialized.unwrap_or_else(|| {
                self.softener.get_or_insert_with(|| {
                    Evaluator::new(device, screen_depth::Mode::Flat, "soften")
                })
            });
            crate::rdg::compute_buffers([
                (&frame.raw, crate::rdg::Access::StorageRead),
                (&frame.map, crate::rdg::Access::StorageWrite),
                (uniform, crate::rdg::Access::Uniform),
            ]);
            let _stage = crate::viewport_gpu_timing::deferred::Producer::Soften.enter();
            softener.dispatch(
                device,
                encoder,
                &[
                    inputs,
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: frame.map.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: frame.raw.as_entire_binding(),
                    },
                ],
                frame.size,
                "XRack ambient occlusion softening",
            );
            #[cfg(xrg_live)]
            if let Some(probe) = probe {
                probe.finish(encoder);
            }
        }
    }
}

fn evaluation_area(size: [u32; 2], scissor: Option<[f64; 4]>, soften: bool) -> [u32; 4] {
    let full = [0, 0, size[0], size[1]];
    if soften || scissor.is_none() {
        return full;
    }
    let Some([x, y, w, h]) =
        super::capture_region::CaptureRegion::scissor(scissor, size).pixels(size)
    else {
        return full;
    };
    // One neighbor for bilinear reconstruction plus rounding at the two
    // independent raster resolutions. Never shift the noise coordinate.
    let left = x.saturating_sub(2);
    let top = y.saturating_sub(2);
    [
        left,
        top,
        (x + w + 2).min(size[0]) - left,
        (y + h + 2).min(size[1]) - top,
    ]
}

fn occlusion_buffer(device: &wgpu::Device, bytes: u64, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

mod incremental;
fn occlusion_source() -> String {
    [screen_depth::SHADER, include_str!("../occlusion.wgsl")].join("\n")
}

#[cfg(xrg_live)]
mod windows;
#[cfg(xrg_live)]
use windows::Windows;

pub(super) struct Evaluator {
    group: [u32; 2],
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl Evaluator {
    pub(super) fn new(
        device: &wgpu::Device,
        mode: screen_depth::Mode,
        entry: &'static str,
    ) -> Self {
        Self::from_source(
            device,
            mode,
            entry,
            wgpu::ShaderSource::Wgsl(occlusion_source().into()),
        )
    }

    fn from_source(
        device: &wgpu::Device,
        mode: screen_depth::Mode,
        entry: &'static str,
        source: wgpu::ShaderSource<'_>,
    ) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack screen-space ambient occlusion"),
            source,
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("XRack screen-space ambient occlusion"),
            layout: None,
            module: &shader,
            entry_point: Some(entry),
            compilation_options: screen_depth::compilation(mode),
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        Self {
            pipeline,
            layout,
            group: [8, 8],
        }
    }

    fn dispatch(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        entries: &[wgpu::BindGroupEntry<'_>],
        size: [u32; 2],
        label: &str,
    ) {
        let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.layout,
            entries,
        });
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some(label),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &inputs, &[]);
        pass.dispatch_workgroups(
            size[0].div_ceil(self.group[0]),
            size[1].div_ceil(self.group[1]),
            1,
        );
    }
}

#[cfg(all(test, xrg_live, not(target_arch = "wasm32")))]
#[test]
fn occlusion_reuses_two_specializations_and_renders_while_compiling()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use xrg_plans::graph::naga_ir::WindowPass;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let size = [65, 49];
    let depth = attachment_view(
        &device,
        size,
        DEPTH_FORMAT,
        1,
        wgpu::TextureUsages::TEXTURE_BINDING,
        "test depth",
    );
    let mut raw = Vec::new();
    for n in [size[0], size[1], 0u32, 0] {
        raw.extend(n.to_le_bytes());
    }
    for n in 0..size[0] * size[1] {
        append_floats(
            &mut raw,
            [
                (n % 23) as f32 / 23.,
                if n % 11 == 2 {
                    0.
                } else {
                    1. + (n % 13) as f32 * 0.01
                },
            ],
        );
    }
    let make = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: raw.len() as u64,
            usage,
            mapped_at_creation: false,
        })
    };
    let frame = OcclusionFrame {
        area: [0, 0, size[0], size[1]],
        depth_dirty: false,
        occlusion_dirty: false,
        softening_dirty: true,
        size,
        depth,
        raw: buffer(&device, "test occlusion", &raw, wgpu::BufferUsages::STORAGE),
        map: make(
            wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
        ),
    };
    let staging = make(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let camera = SceneCamera::reflection_face([0.; 3], 0, u64::MAX).ok_or("missing test camera")?;
    let render =
        |ao: &mut AmbientOcclusion, softness: f32| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            let mut enc = device.create_command_encoder(&Default::default());
            enc.clear_buffer(&frame.map, 0, None);
            ao.evaluate(
                &device,
                &mut enc,
                &frame,
                camera,
                OcclusionSettings {
                    strength: 0.8,
                    radius: 1.5,
                    bias: 0.025,
                    samples: 16,
                    dither: false,
                    softness,
                },
            );
            enc.copy_buffer_to_buffer(&frame.map, 0, &staging, 0, frame.map.size());
            queue.submit([enc.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            staging
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
            device.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            let data = staging.slice(..).get_mapped_range()?.to_vec();
            staging.unmap();
            assert_eq!(&data[0..8], &raw[0..8]);
            Ok(data)
        };
    let mut baseline = AmbientOcclusion::new(&device, &queue);
    baseline.windows = None;
    for background in [false, true] {
        let mut ao = AmbientOcclusion::new(&device, &queue);
        ao.windows = Some(Windows::fixed(WindowPass::Predicate, background));
        for amount in [0.25, 0.8, 0.1, 1., 0.25] {
            let expected = render(&mut baseline, amount)?;
            let start = Instant::now();
            let mut calls = 0;
            loop {
                let actual = render(&mut ao, amount)?;
                calls += 1;
                for (before, after) in expected[16..]
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .zip(actual[16..].as_chunks::<8>().0)
                {
                    assert_eq!(&before[4..], &after[4..]);
                    let delta = f32::from_le_bytes(before[..4].try_into()?)
                        - f32::from_le_bytes(after[..4].try_into()?);
                    assert!(delta.abs() <= 1e-6);
                }
                let slot = &ao.windows.as_ref().unwrap().slots[usize::from(amount > 1. / 3.)][0];
                if let Some(result) = slot.get() {
                    assert!(result.is_some());
                    break;
                }
                assert!(background && start.elapsed() < Duration::from_secs(20));
            }
            if !background {
                assert!(ao.softener.is_none());
            }
            println!("host amount={amount} background={background} calls={calls}");
        }
        assert!(
            ao.windows
                .as_ref()
                .unwrap()
                .slots
                .iter()
                .all(|s| matches!(s[0].get(), Some(Some(_))))
        );
        // Discard the fallback. Any new compilation or failure would recreate it.
        ao.softener = None;
        for amount in [0.2, 0.75] {
            render(&mut ao, amount)?;
        }
        assert!(ao.softener.is_none());
    }
    Ok(())
}
