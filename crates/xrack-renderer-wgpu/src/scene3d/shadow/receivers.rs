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
    fn encode(&self, [offset, stride]: [u32; 2]) -> Vec<u8> {
        let mut data = Vec::with_capacity(96 + 64 * MAX_SHADOW_VIEWS);
        append_floats(&mut data, self.inverse.into_iter().flatten());
        data.extend(
            self.area
                .into_iter()
                .chain([self.clear.to_bits(), offset, stride, 0])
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
// Viewport reduction packs successive ceil-halves without gaps. A reversed
// value near zero can round to a clear 1-z, so use exact forward depth only.
fn tile_layout(v: &View, depth: &super::super::world::ViewDepth) -> Option<[u32; 2]> {
    let [x, y, w, h] = v.area;
    if depth.reverse
        || v.clear != 1.
        || depth.size != v.size
        || depth.view.texture().sample_count() != 1
        || !x.is_multiple_of(32)
        || !y.is_multiple_of(32)
        || x.checked_add(w)? > v.size[0]
        || y.checked_add(h)? > v.size[1]
        || w == 0
        || h == 0
        || v.size[0].max(v.size[1]) <= 16
    {
        return None;
    }
    let mut dim = v.size;
    let mut offset = 0u64;
    for _ in 0..4 {
        dim = dim.map(|n| n.div_ceil(2));
        offset += u64::from(dim[0]) * u64::from(dim[1]);
    }
    let [stride, rows] = dim.map(|n| n.div_ceil(2));
    let end = offset + u64::from(stride) * u64::from(rows);
    (end <= depth.intervals.size() / 8).then_some([u32::try_from(offset).ok()?, stride])
}
pub(super) struct Demand {
    shader: wgpu::ShaderModule,
    hiz: Option<wgpu::ComputePipeline>,
    pipeline: wgpu::ComputePipeline,
    counts: wgpu::Buffer,
    result: wgpu::Buffer,
    pending: Option<Pending>,
    prior: Option<(View, Cells)>,
    stale: bool,
}
impl Demand {
    pub fn new(d: &wgpu::Device) -> Self {
        let module = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Directional shadow page requests"),
            source: wgpu::ShaderSource::Wgsl(include_str!("receivers.wgsl").into()),
        });
        let pipeline = d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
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
            shader: module,
            hiz: None,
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

    fn record(
        &mut self,
        d: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        view: &View,
        receiver: &super::super::world::ViewDepth,
        layout: Option<[u32; 2]>,
    ) {
        let pipeline = if layout.is_some() {
            self.hiz.get_or_insert_with(|| {
                d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("Hi-Z shadow receiver histogram"),
                    layout: None,
                    module: &self.shader,
                    entry_point: Some("vote_hiz"),
                    compilation_options: Default::default(),
                    cache: None,
                })
            })
        } else {
            &self.pipeline
        };
        let info = buffer(
            d,
            "Shadow view and light projections",
            &view.encode(layout.unwrap_or_default()),
            Use::UNIFORM,
        );
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&receiver.view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: info.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: self.counts.as_entire_binding(),
            },
        ];
        if layout.is_some() {
            entries.push(wgpu::BindGroupEntry {
                binding: 3,
                resource: receiver.intervals.as_entire_binding(),
            });
        }
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Shadow page requests"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        encoder.clear_buffer(&self.counts, 0, None);
        use crate::rdg::Access;
        crate::rdg::sample_images([&receiver.view]);
        crate::rdg::compute_buffers(
            [
                (&info, Access::Uniform),
                (&self.counts, Access::StorageReadWrite),
            ]
            .into_iter()
            .chain(
                layout
                    .is_some()
                    .then_some((&receiver.intervals, Access::StorageRead)),
            ),
        );
        {
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some("Directional shadow receiver demand"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(
                view.area[2].div_ceil(32),
                view.area[3].div_ceil(32),
                view.lights.len() as u32,
            );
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
        let layout = tile_layout(&view, receiver)
            .filter(|_| ctx.device.limits().max_storage_buffers_per_shader_stage >= 2);
        let decision = layout.and_then(|_| {
            crate::specialization::Family::new(
                "Hi-Z shadow demand",
                1,
                ("depth", false),
                ("shared intervals", true),
            )
            .measure(view.size, (view.area, view.lights.len()), [1, 1, 0])
        });
        let selected = layout.filter(|_| decision.as_ref().is_some_and(|v| v.value));
        self.record(ctx.device, ctx.encoder, &view, receiver, selected);
        if let Some(probe) = decision.and_then(|v| v.probe) {
            probe.finish(ctx.encoder);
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

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a graphics adapter"]
fn shared_hiz_preserves_receiver_histograms() -> Result<(), Box<dyn std::error::Error>> {
    use crate::scene3d::{DEPTH_FORMAT, attachment_view, world::ScenePyramid};
    let r = pollster::block_on(crate::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let d = &r.device;
    let mut demand = Demand::new(d);
    let size = [97, 67];
    let depth = attachment_view(
        d,
        size,
        DEPTH_FORMAT,
        1,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        "vote depth",
    );
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            r#"
        @vertex fn plane(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
            let p=array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.));
            return vec4f(p[i],0.4,1.);
        }"#
            .into(),
        ),
    });
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("plane"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: None,
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let identity = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1. } else { 0. }));
    let mut v = View {
        path: vec![],
        inverse: identity,
        lights: vec![(0, identity), (1, identity)],
        area: [0, 0, size[0], size[1]],
        size,
        clear: 1.,
    };
    let mut slot = None;
    for extent in [[0, 0, 97, 67], [32, 0, 65, 67]] {
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_scissor_rect(42, 34, 55, 33);
            pass.draw(0..3, 0..1);
        }
        let mut receiver = ScenePyramid::record(&mut slot, d, &mut enc, &depth, size, false)
            .ok_or("missing Hi-Z")?;
        v.area = [1, 0, 95, 67];
        assert!(tile_layout(&v, &receiver).is_none());
        v.area = extent;
        receiver.reverse = true;
        assert!(tile_layout(&v, &receiver).is_none());
        receiver.reverse = false;
        let layout = tile_layout(&v, &receiver).ok_or("missing tile range")?;
        let bytes = demand.counts.size();
        let output = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes * 2,
            usage: Use::COPY_DST | Use::MAP_READ,
            mapped_at_creation: false,
        });
        for (i, plan) in [None, Some(layout)].into_iter().enumerate() {
            demand.record(d, &mut enc, &v, &receiver, plan);
            enc.copy_buffer_to_buffer(&demand.counts, 0, &output, i as u64 * bytes, bytes);
        }
        r.queue.submit([enc.finish()]);
        let (tx, rx) = mpsc::channel();
        output.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = output.slice(..).get_mapped_range()?;
        let (a, b) = data.split_at(bytes as usize);
        assert!(a.iter().any(|&v| v != 0));
        assert_eq!(a, b);
    }
    Ok(())
}
