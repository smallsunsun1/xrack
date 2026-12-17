//! Sparse receiver feedback. Never wait on the CPU for this frame's depth.
use super::*;
use std::sync::mpsc;
use wgpu::BufferUsages as Use;

const SIZE: u64 = MAX_SHADOW_VIEWS as u64 * 4;
pub(super) type Cells = [Option<[u32; 2]>; MAX_SHADOW_VIEWS];

#[derive(PartialEq)]
struct View {
    path: Vec<usize>,
    inverse: ClipRows,
    lights: Vec<(usize, ClipRows)>,
    area: [u32; 4],
    size: [u32; 2],
    clear: f32,
}
impl View {
    fn compatible(&self, next: &Self) -> bool {
        self.path == next.path
            && self.area == next.area
            && self.size == next.size
            && self.clear == next.clear
            && self.lights.len() == next.lights.len()
            && self
                .lights
                .iter()
                .zip(&next.lights)
                .all(|((a, l), (b, r))| {
                    // A translated orthographic cascade may shift by at most a
                    // quarter cell. Never reuse indices across rotations or splits.
                    a == b
                        && l[3] == r[3]
                        // Depth range changes do not change XY page identity.
                        && (0..2).all(|i| l[i][..3].iter().zip(&r[i][..3]).all(|(x,y)| (x-y).abs()<=1e-6) && (l[i][3] - r[i][3]).abs() <= 0.125)
                })
    }
    fn encode(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(96 + 64 * MAX_SHADOW_VIEWS);
        append_floats(&mut data, self.inverse.into_iter().flatten());
        data.extend(
            self.area
                .into_iter()
                .chain([self.clear.to_bits(), 0, 0, 0])
                .flat_map(u32::to_ne_bytes),
        );
        for (_, rows) in &self.lights {
            append_floats(&mut data, rows.iter().flatten().copied());
        }
        data.resize(96 + 64 * MAX_SHADOW_VIEWS, 0);
        data
    }
}
struct Pending {
    view: View,
    done: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}
pub(super) struct Demand {
    pipeline: wgpu::ComputePipeline,
    counts: wgpu::Buffer,
    result: wgpu::Buffer,
    pending: Option<Pending>,
    prior: Option<(View, Cells)>,
    stale: bool,
}
impl Demand {
    pub fn new(d: &wgpu::Device) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Directional shadow page requests"),
            source: wgpu::ShaderSource::Wgsl(include_str!("receivers.wgsl").into()),
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Visible receiver histogram"),
            layout: None,
            module: &module,
            entry_point: Some("vote"),
            compilation_options: Default::default(),
            cache: None,
        });
        let make = |label, size, usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            pipeline,
            counts: make(
                "Shadow page histogram",
                SIZE * 17,
                Use::STORAGE | Use::COPY_DST | Use::COPY_SRC,
            ),
            result: make(
                "Shadow request readback",
                SIZE,
                Use::COPY_DST | Use::MAP_READ,
            ),
            pending: None,
            prior: None,
            stale: false,
        }
    }

    fn poll(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        match pending.done.try_recv() {
            Ok(Ok(())) => {
                let bytes = self.result.slice(..).get_mapped_range();
                if let Ok(data) = bytes {
                    let mut cells = [None; MAX_SHADOW_VIEWS];
                    for ((index, _), word) in
                        pending.view.lights.iter().zip(data.as_chunks::<4>().0)
                    {
                        let rank = u32::from_ne_bytes(*word);
                        if rank >= 16 {
                            let cell = 15 - rank % 16;
                            cells[*index] = Some([cell % 4, cell / 4]);
                        }
                    }
                    self.prior = Some((pending.view, cells));
                }
                self.result.unmap();
            }
            Err(mpsc::TryRecvError::Empty) => self.pending = Some(pending),
            _ => self.prior = None,
        }
    }
    pub fn sample(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        path: &[usize],
        source: &super::super::extensions::PreparedExtensions<'_>,
        plan: &ShadowPlan<'_>,
        lights: LightSlots,
    ) -> Cells {
        let Some(receiver) = &source.receiver_depth else {
            return [None; MAX_SHADOW_VIEWS];
        };
        let f = source.frame;
        let Some(inverse) = f.camera.inverse_clip_rows() else {
            return [None; MAX_SHADOW_VIEWS];
        };
        let mut active = vec![];
        for v in &plan.views {
            if lights[v.slot].is_some_and(|l| {
                matches!(l.source, ShadowLight::Directional(_))
                    && l.max_views() + v.face < CUBE_FACES
            }) && plan.sizes[v.slot] >= 2 * MIN_SHADOW_SIZE
            {
                active.push((v.key(), v.rows));
            }
        }
        if active.is_empty() {
            return [None; MAX_SHADOW_VIEWS];
        }
        let view = View {
            path: path.to_vec(),
            inverse,
            lights: active,
            area: f.scissor,
            size: f.size,
            clear: f.camera.depth_clear(),
        };
        self.poll();
        let depth = &receiver.view;
        self.stale |= receiver.dirty;
        let mut cells = [None; MAX_SHADOW_VIEWS];
        let mut exact = false;
        if let Some((prior, hits)) = &self.prior
            && prior.compatible(&view)
        {
            cells = *hits;
            exact = prior == &view;
        }
        if self.pending.is_some() {
            f.request_redraw();
            return cells;
        }
        if !self.stale && exact {
            return cells;
        }
        let d = ctx.device;
        let info = buffer(
            d,
            "Shadow view and light projections",
            &view.encode(),
            Use::UNIFORM,
        );
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Shadow page requests"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: info.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.counts.as_entire_binding(),
                },
            ],
        });
        ctx.encoder.clear_buffer(&self.counts, 0, None);
        {
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                ctx.encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some("Directional shadow receiver demand"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(
                view.area[2].div_ceil(32),
                view.area[3].div_ceil(32),
                view.lights.len() as u32,
            );
        }
        ctx.encoder
            .copy_buffer_to_buffer(&self.counts, 0, &self.result, 0, SIZE);
        let (tx, done) = mpsc::sync_channel(1);
        ctx.encoder
            .map_buffer_on_submit(&self.result, wgpu::MapMode::Read, .., move |r| {
                let _ = tx.send(r);
            });
        self.pending = Some(Pending { view, done });
        self.stale = false;
        f.request_redraw();
        cells
    }
}
