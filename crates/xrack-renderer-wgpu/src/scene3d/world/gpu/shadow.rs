//! Pass the same resident pose and geometry streams to native shadow atlases.
use super::*;
use crate::scene3d::render_world::draws::DrawTable;
use std::sync::atomic::{AtomicU64, Ordering};
// One persistent leaf per 64 physical slots. Time-only frames reuse
// conservative motion envelopes. A membership change alone rebuilds the
// GPU indirection. Never use camera visibility for a light-space selection.
#[derive(Default)]
pub(super) struct CasterIndex {
    leaves: Vec<Leaf>,
    count: usize,
    offset: Float3,
    slots: Option<Buffer>,
}
#[derive(Default, Clone, Copy, PartialEq)]
struct Leaf {
    mask: u64,
    bounds: [[f32; 3]; 2],
}

impl CasterIndex {
    fn update(
        &mut self,
        inputs: &Inputs<'_>,
        stats: &mut Statistics,
    ) -> Option<(u32, [[f32; 3]; 2])> {
        let n = inputs.frame.actors.len();
        let changes = inputs.changes;
        let full = self.count != n || self.offset != changes.actor_offset;
        if full {
            self.leaves.resize(n.div_ceil(64), Leaf::default());
            self.count = n;
            self.offset = changes.actor_offset;
            self.slots = None;
        }
        let mut count = 0;
        let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
        for (page, leaf) in self.leaves.iter_mut().enumerate() {
            let begin = page * 64;
            let end = (begin + 64).min(n);
            if full
                || changes.fragmented.get(page).copied().unwrap_or(0) != 0
                || changes
                    .actors
                    .iter()
                    .any(|r| r.start < end && r.end > begin)
                || changes.segments.range(begin..end).next().is_some()
            {
                stats.caster_rows_scanned += (end - begin) as u64;
                let mut next = Leaf {
                    mask: 0,
                    bounds: [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]],
                };
                for i in begin..end {
                    if !inputs.bindings[i].voxelize {
                        continue;
                    }
                    next.mask |= 1u64 << (i - begin);
                    let a = &inputs.frame.actors[i];
                    for k in 0..3 {
                        let mut lo = 0.;
                        let mut hi = 0.;
                        if let Some(seg) = inputs.catalog.segments.get(i) {
                            lo = seg.offsets[0][k].min(seg.offsets[1][k]);
                            hi = seg.offsets[0][k].max(seg.offsets[1][k]);
                        } else if let Some(track) = inputs.catalog.motion.get(i) {
                            hi = track
                                .waves
                                .iter()
                                .map(|w| w.sine[k].abs() + w.cosine[k].abs())
                                .sum();
                            lo = -hi;
                        }
                        let r = a.radius * a.scale;
                        next.bounds[0][k] = next.bounds[0][k].min(a.position[k] + lo - r);
                        next.bounds[1][k] = next.bounds[1][k].max(a.position[k] + hi + r);
                    }
                }
                if next.mask != leaf.mask {
                    self.slots = None;
                }
                *leaf = next;
            }
            count += leaf.mask.count_ones();
            for k in 0..3 {
                bounds[0][k] = bounds[0][k].min(leaf.bounds[0][k]);
                bounds[1][k] = bounds[1][k].max(leaf.bounds[1][k]);
            }
        }
        (count != 0 && bounds.iter().flatten().all(|x| x.is_finite())).then_some((count, bounds))
    }
    fn slots(&mut self, device: &Device, count: u32, stats: &mut Statistics) -> Buffer {
        self.slots
            .get_or_insert_with(|| {
                let dense = count as usize == self.count;
                let mut data = Vec::new();
                words(&mut data, [if dense { 0 } else { count }]);
                if !dense {
                    for (page, leaf) in self.leaves.iter().enumerate() {
                        let mut mask = leaf.mask;
                        while mask != 0 {
                            words(&mut data, [page as u32 * 64 + mask.trailing_zeros()]);
                            mask &= mask - 1;
                        }
                    }
                }
                stats.caster_list_uploads += 1;
                buffer(device, "World shadow candidates", &data, Use::STORAGE)
            })
            .clone()
    }
}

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
    candidates: Buffer,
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
            (5, &self.candidates),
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
            self.count
        } else {
            self.count.div_ceil(64)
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
        inputs: &Inputs<'_>,
        stats: &mut Statistics,
        changed: bool,
        detail_changed: bool,
    ) -> Option<ShadowBatch> {
        let catalog = inputs.catalog;
        if !catalog.native_shadows || inputs.frame.actors.is_empty() {
            self.caster_index = Default::default();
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
        let Some((count, bounds)) = self.caster_index.update(inputs, stats) else {
            self.shadow = None;
            return None;
        };
        let candidates = self.caster_index.slots(&self.device, count, stats);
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
            candidates,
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
