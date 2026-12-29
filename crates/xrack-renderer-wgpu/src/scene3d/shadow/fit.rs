//! Directional light fitting on the current, unpermuted instance stream.
//! No queue wait or readback between parent composition and shadow depth.
use super::*;
use crate::rdg::{Argument::Buffer, ComputeChain, Kernel, Launch};
use wgpu::BufferUsages as Use;

static FIT: ComputeChain<4, 2> = ComputeChain::new(
    "directional shadow fitting",
    || include_str!("fit.wgsl").to_owned(),
    [
        "caster ranges",
        "instances",
        "light-space bounds",
        "shadow atlas projections",
    ],
    [
        Kernel {
            entry: "bounds",
            label: "Project resident shadow bounds",
            bindings: &[(0, 0), (1, 1), (2, 2)],
        },
        Kernel {
            entry: "finish",
            label: "Fit directional shadow maps",
            bindings: &[(0, 0), (2, 2), (3, 3)],
        },
    ],
);

const TILE: usize = 128;
pub(super) const CAMERA_BASE: usize = 176 * 16;
pub(super) const CAMERA_STRIDE: usize = 256;
const _: () = assert!(64 + super::super::SECTION_UNIFORM_BYTES <= CAMERA_STRIDE);
const _: () = assert!(MAX_SHADOW_MAPS == 4 && MAX_SHADOW_VIEWS == 24 && CUBE_FACES == 6);
pub(super) struct Dispatch {
    params: Vec<u8>,
    tiles: u32,
    pub(super) lights: u32,
}
impl Dispatch {
    pub(super) fn plan<'a>(
        (live, seed): LiveTables<'a>,
        objects: &'a [SceneObject],
        lights: LightSlots,
        sizes: [u32; MAX_SHADOW_MAPS],
        device: &wgpu::Device,
    ) -> Option<ShadowPlan<'a>> {
        let limits = device.limits();
        if limits.min_uniform_buffer_offset_alignment > CAMERA_STRIDE as u32
            || limits.max_compute_invocations_per_workgroup < 64
            || limits.max_compute_workgroup_size_x < 64
            || limits.max_storage_buffers_per_shader_stage < 3
            || limits.max_compute_workgroup_storage_size < 2048
        {
            return None;
        }
        let mut plan = ShadowPlan {
            objects,
            sizes,
            ..Default::default()
        };
        let mut params = Vec::new();
        for (slot, light) in lights.iter().flatten().enumerate() {
            let ShadowLight::Directional(axis) = light.source else {
                return None;
            };
            if light.cascades.is_some() {
                return None;
            }
            let resolution = if light.lock_single {
                sizes[slot] as f32
            } else {
                0.
            };
            for row in DirectionalShadowSpace::new(axis).axes() {
                append_floats(&mut params, row.into_iter().chain([resolution]));
            }
        }
        params.resize(48 * MAX_SHADOW_MAPS, 0);
        let mut draws = Vec::new();
        let mut tiles = 0;
        for ((_, count, head), (base, _, template)) in live.runs().zip(seed.runs()) {
            if head.instance_shadow_bounds().is_some() {
                return None;
            }
            let first = base
                + head
                    .table_parent()
                    .zip(template.table_parent())
                    .map_or(0, |(a, b)| (a.1 - b.1) as usize);
            let end = first + count;
            let (min, max) = head.render_bounds();
            for start in (first..end).step_by(TILE) {
                params.extend(
                    [start as u32, (start + TILE).min(end) as u32, 0, 0]
                        .into_iter()
                        .flat_map(u32::to_ne_bytes),
                );
                append_floats(&mut params, min.into_iter().chain([0.]));
                append_floats(&mut params, max.into_iter().chain([0.]));
                tiles += 1;
            }
            if !head.casts_shadow || !head.mesh.has_auxiliary_depth() {
                continue;
            }
            let mut start = first;
            while start < end {
                let object = &objects[start];
                // Pose pools validate positive scales. Authored tables can
                // contain mirrored rows with different front-face winding.
                let mut stop = if head.instance_edits().is_some() {
                    end
                } else {
                    start + 1
                };
                while stop < end && objects[stop].is_reflected() == object.is_reflected() {
                    stop += 1;
                }
                draws.push((object, start as u32..stop as u32));
                start = stop;
            }
        }
        if draws.is_empty()
            || tiles > limits.max_compute_workgroups_per_dimension
            || params.len() as u64 > limits.max_storage_buffer_binding_size
            || u64::from(tiles) * 32 * MAX_SHADOW_MAPS as u64
                > limits.max_storage_buffer_binding_size
        {
            return None;
        }
        for (slot, light) in lights.into_iter().flatten().enumerate() {
            // Only the device reads these rows. The CPU plans tile addresses.
            plan.push(ShadowView {
                slot,
                face: 0,
                rows: [[0.; 4]; 4],
                draws: draws.clone(),
                particle_batches: Vec::new(),
            });
            plan.slots[light.index] = slot as u8 + 1;
        }
        plan.fit = Some(Self {
            params,
            tiles,
            lights: plan.views.len() as u32,
        });
        Some(plan)
    }

    pub(super) fn encode(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        instances: &wgpu::Buffer,
        atlas: &ShadowAtlas,
    ) {
        let device = ctx.device;
        let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Directional caster bounds"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fit.wgsl").into()),
        });
        let input = buffer(device, "Live shadow tiles", &self.params, Use::STORAGE);
        let partial = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Light-space extrema"),
            size: u64::from(self.tiles) * u64::from(self.lights) * 32,
            usage: Use::STORAGE,
            mapped_at_creation: false,
        });
        let matrices = atlas.matrices(device);
        let stages = [
            (
                "bounds",
                "Project resident shadow bounds",
                self.tiles,
                self.lights,
            ),
            ("finish", "Fit directional shadow maps", self.lights, 1),
        ]
        .map(|(entry, label, x, y)| {
            let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            });
            let layout = pipeline.get_bind_group_layout(0);
            (entry, label, pipeline, layout, [x, y, 1])
        });
        match FIT.prepare([
            Buffer(&input),
            Buffer(instances),
            Buffer(&partial),
            Buffer(&matrices),
        ]) {
            Ok(region) => {
                let adaptive = crate::rdg::adaptive();
                let choice = if adaptive {
                    crate::specialization::Family::new(
                        "shadow fit recording",
                        1,
                        ("combined", true),
                        ("split", false),
                    )
                    .measure(
                        [self.tiles.next_power_of_two(), self.lights],
                        self.lights,
                        [1, 2, 0],
                    )
                } else {
                    None
                };
                let merge = adaptive && choice.as_ref().is_none_or(|c| c.value);
                region.record(
                    device,
                    ctx.encoder,
                    "Fit directional shadow maps",
                    merge,
                    stages
                        .each_ref()
                        .map(|(_, _, pipeline, layout, grid)| Launch {
                            pipeline,
                            layout,
                            grid: *grid,
                        }),
                );
                if let Some(probe) = choice.and_then(|c| c.probe) {
                    probe.finish(ctx.encoder);
                }
                return;
            }
            Err(error) => tracing::warn!(%error,"unable to prepare shadow fitting graph"),
        }
        for (entry, label, pipeline, layout, [x, y, _]) in stages {
            let bindings = if entry == "bounds" {
                [(0, &input), (1, instances), (2, &partial)]
            } else {
                [(0, &input), (2, &partial), (3, &matrices)]
            };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layout,
                entries: &bindings.map(|(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                }),
            });
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                ctx.encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some(label),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
    }
}
