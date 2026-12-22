//! Pass the same resident pose and geometry streams to native shadow atlases.
use super::*;
use crate::scene3d::render_world::draws::DrawTable;
use std::sync::atomic::{AtomicU64, Ordering};
struct Detail {
    pipeline: wgpu::ComputePipeline,
    nodes: Buffer,
    table: Buffer,
}
struct Culling {
    detail: Option<Detail>,
    pipeline: wgpu::ComputePipeline,
    visible: Buffer,
    args: Buffer,
    ranges: Buffer,
    groups: u32,
}
impl Culling {
    fn new(resources: &Resources, virtual_shadows: bool) -> Self {
        let d = &resources.device;
        let module = shader(
            d,
            "Light-space culling",
            concat!(
                include_str!("../geometry.wgsl"),
                "\n",
                include_str!("../caster.wgsl")
            ),
        );
        let pipeline = Compute::new(d, &module, "cull_casters", &[]).pipeline;
        let pages = resources
            .paging
            .as_ref()
            .filter(|_| virtual_shadows)
            .and_then(|r| r.shadow_pages());
        let words = pages
            .as_ref()
            .map_or(u64::from(resources.groups), |(_, _, stride)| stride * 3);
        let detail = pages.map(|(nodes, table, _)| Detail {
            nodes,
            table,
            pipeline: Compute::new(d, &module, "cull_light_cut", &[]).pipeline,
        });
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
            resources.actors.size() / 80 * 4 * words,
            Use::STORAGE,
        );
        let args = alloc(
            "Shadow commands",
            DrawTable::CASTERS.offset(groups.into()),
            Use::STORAGE | Use::INDIRECT | Use::COPY_DST,
        );
        Self {
            detail,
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
    pub detail_revision: u64,
    pub focus: Option<Float3>,
    pub(super) fine_draws: Rc<std::cell::Cell<u64>>,
    pub receiver_pages: Rc<std::cell::Cell<u64>>,
    pub count: u32,
    buffers: [Buffer; 5],
    actor_count: u32,
    cull: Rc<Culling>,
    indices: Option<(Buffer, wgpu::IndexFormat)>,
    pipelines: Rc<RefCell<Vec<((wgpu::TextureFormat, bool), wgpu::RenderPipeline)>>>,
}
impl ShadowBatch {
    /// Each independent batch writes its own selection and indirect counts.
    /// Clear them first, then share a single compute pass per light view.
    pub fn prepare_view<'a>(
        batches: impl Iterator<Item = &'a Self>,
        device: &Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Buffer,
        detail: bool,
    ) {
        let mut selected = std::collections::HashSet::new();
        let mut work = Vec::new();
        for batch in batches {
            if !selected.insert(Rc::as_ptr(&batch.cull)) {
                continue;
            }
            encoder.clear_buffer(&batch.cull.args, 0, None);
            work.push(batch.selection(device, camera, detail));
        }
        if work.is_empty() {
            return;
        }
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("cull_casters"),
                timestamp_writes: None,
            },
        );
        for (pipeline, group, groups) in work {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
    }
    fn selection(
        &self,
        device: &Device,
        camera: &Buffer,
        detail: bool,
    ) -> (&wgpu::ComputePipeline, wgpu::BindGroup, u32) {
        let c = &self.cull;
        let cut = c.detail.as_ref().filter(|_| detail);
        let pipeline = cut.map_or(&c.pipeline, |p| &p.pipeline);
        let mut inputs = vec![
            (0, &self.buffers[0]),
            (1, &self.buffers[1]),
            (4, camera),
            (6, &c.ranges),
            (7, &c.visible),
            (8, &c.args),
        ];
        if let Some(p) = cut {
            inputs.extend([(9, &p.nodes), (10, &p.table)]);
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Light-space actor selection"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &inputs
                .into_iter()
                .map(|(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                })
                .collect::<Vec<_>>(),
        });
        let groups = if cut.is_some() {
            self.actor_count
        } else {
            self.actor_count.div_ceil(64)
        };
        (pipeline, group, groups)
    }
    pub fn draw(
        &self,
        device: &Device,
        pass: &mut crate::viewport_gpu_timing::RecordedRenderPass<'_>,
        camera: &Buffer,
        format: wgpu::TextureFormat,
        detail: bool,
    ) {
        let detail = detail && self.cull.detail.is_some();
        if detail {
            self.fine_draws.set(self.fine_draws.get().saturating_add(1));
        }
        let key = (format, detail);
        let mut cache = self.pipelines.borrow_mut();
        let idx = cache
            .iter()
            .position(|(f, _)| *f == key)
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
                let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("World native shadow caster"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some(if detail {
                            "shadow_piece"
                        } else {
                            "shadow_vertex"
                        }),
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
                cache.push((key, pipeline));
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
        if let Some((indices, format)) = &self.indices {
            pass.set_index_buffer(indices.slice(..), *format);
        }
        DrawTable::CASTERS.draw(
            pass,
            &self.cull.args,
            self.cull.groups,
            self.indices.is_some(),
        );
    }
}
impl Resources {
    pub(super) fn prepare_shadows(
        &mut self,
        f: &Frame,
        bindings: &[Instance],
        catalog: &Catalog,
        changed: bool,
        detail_changed: bool,
    ) -> Option<ShadowBatch> {
        if !catalog.native_shadows || f.actors.is_empty() {
            self.shadow = None;
            return None;
        }
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        if !changed && let Some(batch) = &mut self.shadow {
            if detail_changed && catalog.virtual_shadows {
                batch.detail_revision = SERIAL.fetch_add(1, Ordering::Relaxed);
            }
            return Some(batch.clone());
        }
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
            detail_revision: 0,
            receiver_pages: self
                .shadow
                .as_ref()
                .map(|s| s.receiver_pages.clone())
                .unwrap_or_default(),
            focus: None,
            fine_draws: self
                .shadow
                .as_ref()
                .map(|s| s.fine_draws.clone())
                .unwrap_or_default(),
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
            indices: self
                .shadow_indices
                .as_ref()
                .or(self.indices.as_ref())
                .map(|i| (i.buffer.clone(), i.format)),
            cull: self.shadow.as_ref().map_or_else(
                || Rc::new(Culling::new(self, catalog.virtual_shadows)),
                |s| s.cull.clone(),
            ),
            pipelines: self
                .shadow
                .as_ref()
                .map_or_else(Default::default, |s| s.pipelines.clone()),
        });
        self.shadow.clone()
    }
}
