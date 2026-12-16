//! Pass the same resident pose and geometry streams to native shadow atlases.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
struct Culling {
    pipeline: wgpu::ComputePipeline,
    visible: Buffer,
    args: Buffer,
    ranges: Buffer,
    groups: u32,
}
impl Culling {
    fn new(resources: &Resources) -> Self {
        let d = &resources.device;
        let pipeline = Compute::new(
            d,
            &shader(
                d,
                "Light-space culling",
                concat!(
                    include_str!("../geometry.wgsl"),
                    "\n",
                    include_str!("../caster.wgsl")
                ),
            ),
            "cull_casters",
            &[],
        )
        .pipeline;
        let alloc = |label, size, usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let groups = resources.groups;
        let visible = alloc(
            "Shadow actor bins",
            resources.actors.size() / 80 * 4 * u64::from(groups),
            Use::STORAGE,
        );
        let args = alloc(
            "Shadow commands",
            32 * u64::from(groups),
            Use::STORAGE | Use::INDIRECT | Use::COPY_DST,
        );
        Self {
            pipeline,
            visible,
            args,
            ranges: resources.ranges.clone(),
            groups,
        }
    }
}
#[derive(Clone)]
pub(crate) struct ShadowBatch {
    pub bounds: [[f32; 3]; 2],
    pub revision: u64,
    pub count: u32,
    buffers: [Buffer; 5],
    actor_count: u32,
    cull: Rc<Culling>,
    indices: Option<Buffer>,
    pipelines: Rc<RefCell<Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>>>,
}
impl ShadowBatch {
    pub fn prepare_view(
        &self,
        device: &Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Buffer,
    ) {
        let c = &self.cull;
        encoder.clear_buffer(&c.args, 0, None);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Light-space actor selection"),
            layout: &c.pipeline.get_bind_group_layout(0),
            entries: &[
                (0, &self.buffers[0]),
                (1, &self.buffers[1]),
                (4, camera),
                (6, &c.ranges),
                (7, &c.visible),
                (8, &c.args),
            ]
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }),
        });
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("cull_casters"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(&c.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(self.actor_count.div_ceil(64), 1, 1);
    }
    pub fn draw(
        &self,
        device: &Device,
        pass: &mut crate::viewport_gpu_timing::RecordedRenderPass<'_>,
        camera: &Buffer,
        format: wgpu::TextureFormat,
    ) {
        let mut cache = self.pipelines.borrow_mut();
        let idx = cache
            .iter()
            .position(|(f, _)| *f == format)
            .unwrap_or_else(|| {
                let module = shader(
                    device,
                    "World native shadows",
                    concat!(
                        include_str!("../geometry.wgsl"),
                        "\n",
                        include_str!("../caster.wgsl")
                    ),
                );
                let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("World native shadow caster"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("shadow_vertex"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    primitive: Default::default(),
                    fragment: None,
                    multisample: Default::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: wgpu::DepthBiasState {
                            constant: 1,
                            slope_scale: 0.5,
                            clamp: 0.,
                        },
                    }),
                    multiview_mask: None,
                    cache: None,
                });
                let i = cache.len();
                cache.push((format, pipeline));
                i
            });
        let pipeline = &cache[idx].1;
        let [frame, actors, mesh, poses, owners] = &self.buffers;
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("World shadow geometry"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                (0, frame),
                (1, actors),
                (2, mesh),
                (3, poses),
                (4, camera),
                (5, &self.cull.visible),
                (14, owners),
            ]
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }),
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        let pass = pass.untracked_mut();
        if let Some(indices) = &self.indices {
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        }
        for level in 0..self.cull.groups {
            let offset = u64::from(level) * 32;
            if self.indices.is_some() {
                pass.draw_indexed_indirect(&self.cull.args, offset);
            } else {
                pass.draw_indirect(&self.cull.args, offset);
            }
        }
    }
}
impl Resources {
    pub(super) fn prepare_shadows(
        &mut self,
        f: &Frame,
        bindings: &[Instance],
        catalog: &Catalog,
        changed: bool,
    ) -> Option<ShadowBatch> {
        if !catalog.native_shadows || f.actors.is_empty() {
            self.shadow = None;
            return None;
        }
        if !changed && self.shadow.is_some() {
            return self.shadow.clone();
        }
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        let mut count = 0;
        let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
        for (actor, binding) in f.actors.iter().zip(bindings) {
            if !binding.voxelize {
                continue;
            }
            count += 1;
            let r = actor.radius * actor.scale;
            for (k, &p) in actor.position.iter().enumerate() {
                bounds[0][k] = bounds[0][k].min(p - r);
                bounds[1][k] = bounds[1][k].max(p + r);
            }
        }
        if count == 0 || !bounds.iter().flatten().all(|v| v.is_finite()) {
            self.shadow = None;
            return None;
        }
        self.shadow = Some(ShadowBatch {
            revision: SERIAL.fetch_add(1, Ordering::Relaxed),
            bounds,
            buffers: [
                self.uniforms.clone(),
                self.actors.clone(),
                self.mesh.clone(),
                self.poses.clone(),
                self.pose_map.clone(),
            ],
            count,
            actor_count: f.actors.len() as u32,
            indices: self.indices.as_ref().map(|i| i.buffer.clone()),
            cull: self
                .shadow
                .as_ref()
                .map_or_else(|| Rc::new(Culling::new(self)), |s| s.cull.clone()),
            pipelines: self
                .shadow
                .as_ref()
                .map_or_else(Default::default, |s| s.pipelines.clone()),
        });
        self.shadow.clone()
    }
}
