//! Scene-referred exposure. One bounded reduction writes the tone-map
//! uniform directly. History belongs only to consecutive submitted views.
use std::time::Duration;

use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::Node;

use super::{
    append_floats, buffer,
    effect_history::{Owner, ViewKey},
};
use crate::GpuPaintContext;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Settings {
    target: f32,
    min: f32,
    max: f32,
    rate: f32,
}

impl Settings {
    pub fn from_node(node: &Node) -> Option<Self> {
        if !node.boolean("scene-auto-exposure", false) {
            return None;
        }
        let finite = |key, default| node.float(key).filter(|v| v.is_finite()).unwrap_or(default);
        let min = finite("scene-exposure-min", 0.5).clamp(1. / 64., 64.);
        Some(Self {
            min,
            max: finite("scene-exposure-max", 2.).clamp(min, 64.),
            target: finite("scene-exposure-target", 0.18).clamp(1. / 4096., 16.),
            rate: finite("scene-exposure-rate", 3.).clamp(0., 100.),
        })
    }

    fn response(self, dt: Option<Duration>) -> f32 {
        match dt {
            Some(dt) if self.rate > 0. => -(-self.rate * dt.as_secs_f32()).exp_m1(),
            _ => 1.,
        }
    }
}

struct History {
    key: ViewKey,
    revision: i64,
    size: [u32; 2],
    at: Duration,
    uniform: wgpu::Buffer,
}

struct Kernel {
    pipeline: wgpu::ComputePipeline,
    empty: wgpu::Buffer,
}

impl Kernel {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack scene exposure"),
            source: wgpu::ShaderSource::Wgsl(include_str!("exposure.wgsl").into()),
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("XRack exposure histogram"),
            layout: None,
            module: &module,
            entry_point: Some("meter"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pipeline,
            empty: buffer(
                device,
                "XRack initial exposure",
                &[0; 128],
                wgpu::BufferUsages::STORAGE,
            ),
        }
    }
}

#[derive(Default)]
pub(super) struct Meter {
    now: Duration,
    kernel: Option<Kernel>,
    previous: Vec<History>,
    pending: Vec<History>,
}

impl Meter {
    pub fn begin_frame(&mut self, now: Duration) {
        self.now = now;
        self.pending.clear();
    }
    pub fn finish_frame(&mut self, submitted: bool) {
        if submitted {
            std::mem::swap(&mut self.previous, &mut self.pending);
        }
        self.pending.clear();
    }

    pub fn record(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        source: &wgpu::TextureView,
        owner: Option<Owner<'_>>,
        settings: Settings,
        display: &[u8],
    ) -> Option<wgpu::Buffer> {
        let limits = ctx.device.limits();
        if limits.max_storage_buffers_per_shader_stage < 2
            || limits.max_compute_invocations_per_workgroup < 64
            || limits.max_compute_workgroup_size_x < 64
            || limits.max_compute_workgroup_storage_size < 512
        {
            return None;
        }
        let previous = owner.and_then(|view| {
            self.previous
                .iter()
                .find(|h| h.size == ctx.size && h.revision == view.revision && h.key.matches(view))
        });
        let blend = settings.response(previous.and_then(|h| self.now.checked_sub(h.at)));
        debug_assert_eq!(display.len(), 96);
        let mut bytes = Vec::with_capacity(128);
        bytes.extend_from_slice(display);
        append_floats(
            &mut bytes,
            [settings.target, settings.min, settings.max, blend],
        );
        append_floats(&mut bytes, [1., 0., 0., 0.]);
        let uniform = buffer(
            ctx.device,
            "XRack metered tone map",
            &bytes,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::UNIFORM,
        );
        let kernel = self.kernel.get_or_insert_with(|| Kernel::new(ctx.device));
        let prior = previous.map_or(&kernel.empty, |h| &h.uniform);
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack exposure view"),
            layout: &kernel.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: prior.as_entire_binding(),
                },
            ],
        });
        let mut pass = ctx
            .encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("XRack automatic exposure"),
                timestamp_writes: None,
            });
        pass.set_pipeline(&kernel.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        drop(pass);
        // A thumbnail wall can exceed the temporal cache. Every view still
        // gets a current measurement, even when it cannot keep a history.
        if let Some(owner) = owner
            && self.pending.len() < 64
            && settings.rate > 0.
        {
            self.pending.push(History {
                key: ViewKey::new(owner),
                revision: owner.revision,
                size: ctx.size,
                at: self.now,
                uniform: uniform.clone(),
            });
        }
        Some(uniform)
    }
}

#[test]
fn metering_uses_elapsed_time_and_handles_camera_cuts() {
    let mut meter = Settings {
        min: 0.5,
        max: 2.,
        target: 0.18,
        rate: 3.,
    };
    let remain = |time| 1. - meter.response(Some(Duration::from_secs_f32(time)));
    assert!((remain(0.2) - remain(0.1) * remain(0.1)).abs() < 1e-6);
    assert_eq!(meter.response(None), 1.);
    assert_eq!(meter.response(Some(Duration::ZERO)), 0.);
    meter.rate = 0.;
    assert_eq!(meter.response(Some(Duration::ZERO)), 1.);
}
