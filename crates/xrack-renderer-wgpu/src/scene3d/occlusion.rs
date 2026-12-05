//! Cached half-resolution depth and screen-space ambient occlusion.
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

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

pub(super) struct AmbientOcclusion {
    entries: VecDeque<Entry>,
    evaluators: [Option<Evaluator>; screen_depth::MODES],
    softener: Option<Evaluator>,
    pub depth_pipeline: Option<DepthPipelines>,
    pub fallback: wgpu::Buffer,
}

pub(super) struct OcclusionFrame {
    pub depth_dirty: bool,
    pub occlusion_dirty: bool,
    pub softening_dirty: bool,
    pub size: [u32; 2],
    pub depth: wgpu::TextureView,
    pub map: wgpu::Buffer,
    raw: wgpu::Buffer,
}

pub(super) struct OcclusionSource<'a> {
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
                    && before.lod_coverage() == after.lod_coverage()
                    && before.same_vertex_program_instance(after)
                    && before.color.0 as u8 == after.color.0 as u8
            })
}

struct Entry {
    source: Weak<InstanceSet>,
    objects: Arc<[SceneObject]>,
    visibility: Option<Arc<SceneVisibility>>,
    pose_groups: Vec<(u32, wgpu::BindGroup)>,
    items: ItemTextureVersions,
    renderables: CaptureRenderables,
    shader_constants: CaptureShaderConstants,
    camera: SceneCamera,
    parameters: [f32; 4],
    size: [u32; 2],
    depth: wgpu::TextureView,
    map: wgpu::Buffer,
    softened: Option<(f32, wgpu::Buffer)>,
}

impl AmbientOcclusion {
    pub fn discard_recorded_maps(&mut self) {
        self.entries.clear();
    }

    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            entries: VecDeque::new(),
            evaluators: [const { None }; screen_depth::MODES],
            softener: None,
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
                && entry.items == items
                && entry.renderables == source.renderables
                && entry.shader_constants == *source.shader_constants
                && entry.camera.same_frustum(&camera)
                && entry.visibility.as_deref() == source.visibility.map(Arc::as_ref)
                && (entry.source.as_ptr() == Arc::as_ptr(source.instances)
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
            let evicted = (self.entries.len() == MAX_RESIDENT_VIEWS)
                .then(|| self.entries.pop_back())
                .flatten();
            let (depth, map) = evicted.filter(|entry| entry.size == size).map_or_else(
                || {
                    let depth = attachment_view(
                        device,
                        size,
                        DEPTH_FORMAT,
                        1,
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        "XRack half-resolution ambient occlusion depth",
                    );
                    let map = occlusion_buffer(
                        device,
                        map_bytes,
                        "XRack half-resolution ambient occlusion samples",
                    );
                    (depth, map)
                },
                |entry| (entry.depth, entry.map),
            );
            Entry {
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
                size,
                depth,
                map,
                softened: None,
            }
        });
        let occlusion_dirty = depth_dirty || entry.parameters != parameters;
        entry.parameters = parameters;
        entry.source = Arc::downgrade(source.instances);
        entry.objects = source.objects.clone();
        let (map, softening_dirty) = if settings.softness > 0.0 {
            let invalid = entry
                .softened
                .as_ref()
                .is_none_or(|(amount, _)| *amount != settings.softness);
            let (amount, filtered) = entry.softened.get_or_insert_with(|| {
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
            entry.softened = None;
            (entry.map.clone(), false)
        };
        let frame = OcclusionFrame {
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
        append_floats(&mut bytes, [settings.softness, 0.0, 0.0, 0.0]);
        let uniform = buffer(
            device,
            "XRack ambient occlusion settings",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        let inputs = wgpu::BindGroupEntry {
            binding: 1,
            resource: uniform.as_entire_binding(),
        };
        if frame.occlusion_dirty {
            let mode = screen_depth::mode(camera);
            let evaluator = self.evaluators[mode as usize]
                .get_or_insert_with(|| Evaluator::new(device, mode, "compute"));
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
                frame.size,
                "XRack screen-space ambient occlusion",
            );
        }
        if frame.softening_dirty {
            let softener = self
                .softener
                .get_or_insert_with(|| Evaluator::new(device, screen_depth::Mode::Flat, "soften"));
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
        }
    }
}

fn occlusion_buffer(device: &wgpu::Device, bytes: u64, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

struct Evaluator {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl Evaluator {
    fn new(device: &wgpu::Device, mode: screen_depth::Mode, entry: &'static str) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack screen-space ambient occlusion"),
            source: wgpu::ShaderSource::Wgsl(
                [screen_depth::SHADER, include_str!("occlusion.wgsl")]
                    .join("\n")
                    .into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("XRack screen-space ambient occlusion"),
            layout: None,
            module: &shader,
            entry_point: Some(entry),
            compilation_options: screen_depth::compilation(mode),
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        Self { pipeline, layout }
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
        pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
    }
}
