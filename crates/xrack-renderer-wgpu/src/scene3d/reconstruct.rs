//! Each eligible viewport owns a pair of reduced linear targets. They
//! exchange roles only after successful submission of the complete frame.
use super::motion::{MotionHistory, MotionInputs};
use super::{
    COLOR_FORMAT, CaptureRegion, HDR_FORMAT, SceneCamera,
    effect_history::{Owner, ViewKey},
};
use crate::RenderQuality;
use crate::{GpuPaintContext, viewport_gpu_timing};
use std::{cell::RefCell, rc::Rc, sync::mpsc};
use xrack_painter::renderer::programs::DevicePrograms as _;

struct Feedback {
    tx: mpsc::SyncSender<(u64, u64, usize)>,
    rx: mpsc::Receiver<(u64, u64, usize)>,
    display_frame: u64,
    gpu_frame: u64,
    misses: u8,
    samples: u64,
    receipts: u64,
    last_ns: u64,
    switches: u64,
    target: u64,
    filtered: Option<u64>,
    high: u8,
    low: u8,
    cooldown: u8,
}
impl Feedback {
    fn new(target: u64) -> Self {
        let (tx, rx) = mpsc::sync_channel(4);
        Self {
            tx,
            rx,
            display_frame: 0,
            gpu_frame: 0,
            misses: 0,
            samples: 0,
            receipts: 0,
            last_ns: 0,
            switches: 0,
            target,
            filtered: None,
            high: 0,
            low: 0,
            cooldown: 0,
        }
    }
    fn drain(&mut self, current: u64, total: u64, scale: &mut u32) -> bool {
        let old = *scale;
        while let Ok((frame, ns, count)) = self.rx.try_recv() {
            if frame <= self.gpu_frame || frame > current || current - frame > 8 || count == 0 {
                continue;
            }
            self.gpu_frame = frame;
            let target = (total / count as u64).max(1);
            if self.target != target {
                self.filtered = None;
                self.high = 0;
                self.low = 0;
                self.target = target;
            }
            self.observe(ns, scale);
        }
        old != *scale
    }
    fn presented(&mut self, frame: u64, us: u64) {
        if frame <= self.display_frame {
            return;
        }
        if frame.saturating_sub(self.display_frame) > 8 {
            self.misses = 0;
        }
        self.display_frame = frame;
        if !(1_000..=100_000).contains(&us) {
            self.misses = 0;
            return;
        }
        self.receipts += 1;
        // A lone missed refresh or a capped display should not lower
        // quality when GPU time is comfortably under budget.
        self.misses = if us * 1000 > self.target * 10 / 9 {
            self.misses.saturating_add(3).min(12)
        } else {
            self.misses.saturating_sub(1)
        };
    }
    fn observe(&mut self, ns: u64, scale: &mut u32) {
        if !(1..=1_000_000_000).contains(&ns) {
            return;
        }
        self.last_ns = ns;
        self.samples += 1;
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return;
        }
        let avg = self.filtered.map_or(ns, |old| (old * 3 + ns) / 4);
        self.filtered = Some(avg);
        let pressure = self.misses >= 4 && avg > self.target * 85 / 100;
        self.high = if avg > self.target || pressure {
            self.high.saturating_add(1)
        } else {
            0
        };
        self.low = if avg < self.target * 7 / 10 && self.misses < 4 {
            self.low.saturating_add(1)
        } else {
            0
        };
        if (self.high >= 3 && *scale > 65) || (self.low >= 16 && *scale < 100) {
            *scale = if self.high >= 3 {
                scale.saturating_sub(5).max(65)
            } else {
                (*scale + 5).min(100)
            };
            self.filtered = None;
            self.high = 0;
            self.low = 0;
            self.cooldown = 8;
            self.switches += 1;
            self.misses = 0;
        }
    }
}
struct History {
    groups: crate::render_feature::NativeGroups,
    vendor: bool,
    revision: i64,
    camera: SceneCamera,
    size: [u32; 2],
    region: CaptureRegion,
    offset: [f32; 2],
}

struct ViewState {
    key: ViewKey,
    active: bool,
    index: usize,
    motion: Option<Rc<RefCell<MotionHistory>>>,
    targets: Option<([u32; 2], [wgpu::TextureView; 2])>,
    previous: Option<History>,
    pending: Option<History>,
}

impl ViewState {
    fn new(owner: Owner<'_>) -> Self {
        Self {
            key: ViewKey::new(owner),
            active: false,
            index: 0,
            motion: None,
            targets: None,
            previous: None,
            pending: None,
        }
    }
}

struct AutoView {
    key: ViewKey,
    controller: Feedback,
    scale: u32,
    seen: bool,
}

#[derive(Default)]
pub(crate) struct Reconstruction {
    initialized: bool,
    upscaler: super::upscaler::Upscaler,
    quality: Option<RenderQuality>,
    scale: u32,
    target_ns: Option<u64>,
    automatic: Vec<AutoView>,
    vendor_claimed: bool,
    views: Vec<ViewState>,
    programs: [Option<Program>; 4],
}
pub(super) struct Plan {
    slot: usize,
    pub vendor: bool,
    pub linear_output: bool,
    pub size: [u32; 2],
    pub offset: [f32; 2],
    pub motion: Option<Rc<RefCell<MotionHistory>>>,
    history: History,
    previous: Option<[f32; 2]>,
}
fn reproject(old: [[f32; 4]; 4], new: [[f32; 4]; 4]) -> Option<[f32; 2]> {
    if old == new {
        return Some([0.; 2]);
    }
    // Orthographic pan has an exact depth-independent displacement.
    // Reject perspective movement, camera cuts, zoom and rotation.
    if old[3] != [0., 0., 0., 1.] || new[3] != old[3] || (0..3).any(|i| new[i][..3] != old[i][..3])
    {
        return None;
    }
    let d = [(old[0][3] - new[0][3]) * 0.5, (new[1][3] - old[1][3]) * 0.5];
    d.iter().all(|v| v.abs() <= 0.04).then_some(d)
}

// Both camera matrices are available to the vendor motion path. A slow
// zoom can reuse its vectors, but a new lens center, aspect ratio or a
// large focal jump still invalidates the previous image.
fn continuous_lens(old: [f32; 4], new: [f32; 4]) -> bool {
    if old == new {
        return true;
    }
    if old[2..] != new[2..] {
        return false;
    }
    let x = new[0] / old[0];
    let y = new[1] / old[1];
    (x - 1.).abs() <= 0.015 && (y - 1.).abs() <= 0.015 && (x - y).abs() <= 1e-5
}

// Perspective motion is carried by the per-pixel vector pass. Reset on
// projection discontinuities, teleports or camera cuts.
fn continuous_view(old: &SceneCamera, new: &SceneCamera) -> bool {
    let dot = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let [a, b, c, _] = old.depth_row();
    let [x, y, z, _] = new.depth_row();
    let eye = old.eye_position();
    let displacement = std::array::from_fn(|i| new.eye_position()[i] - eye[i]);
    !old.is_orthographic()
        && !new.is_orthographic()
        && !old.has_custom_projection()
        && !new.has_custom_projection()
        && continuous_lens(old.clip_lens(), new.clip_lens())
        && old.depth_projection() == new.depth_projection()
        && old.reverse_depth() == new.reverse_depth()
        && old.sections().same_clip(new.sections())
        && dot([a, b, c], [x, y, z]) > 0.9659
        && dot(old.lateral_axes()[1], new.lateral_axes()[1]) > 0.9659
        && dot(displacement, displacement) <= 1.
}

impl Reconstruction {
    pub(crate) fn quality(&self) -> RenderQuality {
        self.quality.unwrap_or_else(RenderQuality::environment)
    }
    pub(crate) fn set_quality(&mut self, quality: RenderQuality) {
        if self.quality != Some(quality) {
            *self = Self {
                quality: Some(quality),
                programs: std::mem::take(&mut self.programs),
                ..Default::default()
            };
        }
    }

    pub(crate) fn begin(
        &mut self,
        device: &wgpu::Device,
        timer: &mut viewport_gpu_timing::ViewportGpuTimer,
        collector: &super::viewport_statistics::ViewportCollector,
        stats: &mut super::SceneDrawStats,
    ) {
        if !self.initialized {
            self.initialized = true;
            let configured = self.quality.is_some()
                || std::env::var_os("XRACK_RENDER_QUALITY").is_some()
                || std::env::var_os("XRACK_RENDER_SCALE").is_some();
            let quality = self.upscaler.start(device, self.quality(), configured);
            self.quality = Some(quality);
            if quality == RenderQuality::Auto
                && device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
            {
                let us = std::env::var("XRACK_SCALE_TARGET_US")
                    .ok()
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|n| (1000..=100_000).contains(n))
                    .unwrap_or(10000);
                self.target_ns = Some(us * 1000);
                self.scale = 100;
            } else {
                self.scale = match quality {
                    RenderQuality::Native | RenderQuality::Auto => 0,
                    q => q.initial_percent(),
                };
            }
        }
        if let Some(target) = self.target_ns {
            let current = collector.frame();
            if !self.automatic.is_empty() {
                timer.measure_frame(current);
            }
            let mut latest = 0;
            let mut presented = false;
            for view in &mut self.automatic {
                view.seen = false;
                let controller = &mut view.controller;
                let (samples, switches, receipts) =
                    (controller.samples, controller.switches, controller.receipts);
                if let Some((frame, us)) = collector
                    .display_interval()
                    .filter(|(id, _)| current.saturating_sub(*id) <= 12)
                {
                    controller.presented(frame, us);
                } else if current.saturating_sub(controller.display_frame) > 12 {
                    controller.misses = 0;
                }
                if controller.drain(current, target, &mut view.scale) {
                    timer.resolution_changed();
                }
                if controller.samples != samples {
                    stats.scale_samples += controller.samples - samples;
                    latest = latest.max(controller.last_ns);
                }
                stats.scale_switches += controller.switches - switches;
                presented |= controller.receipts != receipts;
            }
            if latest > 0 {
                stats.scale_feedback_ns = latest;
            }
            stats.scale_presentations += u64::from(presented);
        }
        self.vendor_claimed = false;
        // An abandoned recording may already have changed its motion buffers.
        self.views.retain(|v| !v.active);
        self.upscaler.prefix = None;
    }
    pub(super) fn finish(&mut self, ok: bool) {
        if !ok {
            self.automatic.clear();
            self.views.clear();
            return;
        }
        // A view missed in this submission must restart with a fresh history.
        self.automatic.retain(|v| v.seen);
        self.views.retain_mut(|v| {
            let Some(pending) = v.pending.take() else {
                return false;
            };
            v.previous = Some(pending);
            v.active = false;
            v.index ^= 1;
            true
        });
    }

    pub(crate) fn history_bytes(&self) -> u64 {
        self.views
            .iter()
            .map(|view| {
                let color = view
                    .targets
                    .iter()
                    .flat_map(|(_, pair)| pair)
                    .map(|t| super::resource_statistics::texture_bytes(t.texture()))
                    .sum::<u64>();
                let motion = view
                    .motion
                    .as_ref()
                    .map_or(0, |m| m.borrow().tracked_bytes());
                color.saturating_add(motion)
            })
            .sum()
    }

    // Only completed histories can be retired. Recording plans use stable
    // indices until finish(). Prefer the primary view and fixed presets.
    pub(crate) fn trim_history(&mut self, allowance: u64) -> u64 {
        let mut bytes = self.history_bytes();
        if bytes <= allowance || self.views.iter().any(|v| v.active || v.pending.is_some()) {
            return bytes;
        }
        for fixed in [false, true] {
            for i in (1..self.views.len()).rev() {
                let pinned = self.views[i].previous.as_ref().is_some_and(|h| {
                    !matches!(h.groups.reconstruction, None | Some(RenderQuality::Auto))
                });
                if pinned != fixed {
                    continue;
                }
                self.views.remove(i);
                bytes = self.history_bytes();
                if bytes <= allowance {
                    return bytes;
                }
            }
        }
        if bytes > allowance {
            self.views.clear();
            bytes = 0;
        }
        bytes
    }
    fn view_scale(&self, quality: Option<RenderQuality>) -> u32 {
        match quality {
            Some(RenderQuality::Native) => 0,
            Some(RenderQuality::Auto) | None => self.scale,
            Some(q) => q.initial_percent(),
        }
    }
    pub(super) fn enabled_for(&self, quality: Option<RenderQuality>) -> bool {
        self.view_scale(quality) != 0
    }
    pub(super) fn allows_postprocessing(&self) -> bool {
        self.upscaler.allow_postprocessing
    }
    pub(super) fn plan(
        &mut self,
        owner: Owner<'_>,
        camera: SceneCamera,
        size: [u32; 2],
        region: CaptureRegion,
        linear_output: bool,
        groups: crate::render_feature::NativeGroups,
    ) -> Option<Plan> {
        if !self.enabled_for(groups.reconstruction) || size[0] < 1280 || size[1] < 720 {
            return None;
        }
        let scale = if let Some(target) = self.target_ns
            && matches!(groups.reconstruction, None | Some(RenderQuality::Auto))
        {
            let index = self
                .automatic
                .iter()
                .position(|v| v.key.matches(owner))
                .unwrap_or_else(|| {
                    self.automatic.push(AutoView {
                        key: ViewKey::new(owner),
                        scale: 100,
                        controller: Feedback::new(target),
                        seen: false,
                    });
                    self.automatic.len() - 1
                });
            let view = &mut self.automatic[index];
            if view.seen {
                return None;
            }
            view.seen = true;
            viewport_gpu_timing::track_resolution(view.controller.tx.clone());
            view.scale
        } else {
            self.view_scale(groups.reconstruction)
        };
        if scale == 100 {
            return None;
        }
        let slot = self
            .views
            .iter()
            .position(|v| v.key.matches(owner))
            .unwrap_or_else(|| {
                self.views.push(ViewState::new(owner));
                self.views.len() - 1
            });
        // Repeated recording of one owner must never overwrite its pending pair.
        if self.views[slot].active {
            return None;
        }
        // The optional native bridge can splice one prefix per submission.
        // Other views always have an independent portable reconstruction path.
        let vendor = !self.vendor_claimed
            && self.upscaler.available()
            && region == CaptureRegion::Full
            && groups
                .reconstruction
                .is_none_or(|q| q == RenderQuality::Auto || q == self.quality());
        self.vendor_claimed |= vendor;
        let quality = groups
            .reconstruction
            .filter(|q| *q != RenderQuality::Auto)
            .unwrap_or_else(|| self.quality());
        let raster = size.map(|n| {
            if vendor {
                self.upscaler.vendor_raster(n)
            } else {
                (n * scale / 100).max(1)
            }
        });
        let view = &mut self.views[slot];
        view.active = true;
        let offset = if view.index == 0 {
            [-0.25, 0.25]
        } else {
            [0.25, -0.25]
        };
        let previous = view
            .previous
            .as_ref()
            .filter(|h| {
                h.vendor == vendor
                    && h.groups == groups
                    && h.revision == owner.revision
                    && h.size == size
                    && h.region == region
            })
            .filter(|_| {
                view.targets
                    .as_ref()
                    .is_some_and(|(extent, _)| *extent == raster)
            })
            .and_then(|h| {
                let delta = reproject(h.camera.clip_rows(), camera.clip_rows()).or_else(|| {
                    (vendor && continuous_view(&h.camera, &camera)).then_some([0.; 2])
                })?;
                Some([
                    delta[0] + h.offset[0] / raster[0] as f32,
                    delta[1] + h.offset[1] / raster[1] as f32,
                ])
            });
        if previous.is_none() {
            view.motion = None;
        }
        let motion = (vendor || quality.motion()).then(|| {
            view.motion
                .get_or_insert_with(|| Rc::new(RefCell::new(MotionHistory::tracking_depth())))
                .clone()
        });
        Some(Plan {
            slot,
            vendor,
            linear_output,
            motion,
            size: raster,
            offset,
            previous,
            history: History {
                vendor,
                groups,
                revision: owner.revision,
                camera,
                size,
                region,
                offset,
            },
        })
    }
    pub(super) fn target(&mut self, device: &wgpu::Device, plan: &Plan) -> wgpu::TextureView {
        let view = &mut self.views[plan.slot];
        if view
            .targets
            .as_ref()
            .is_some_and(|(size, _)| *size != plan.size)
        {
            view.targets = None;
        }
        let (_, targets) = view.targets.get_or_insert_with(|| {
            (
                plan.size,
                std::array::from_fn(|_| {
                    super::postprocess::color_target(
                        device,
                        plan.size,
                        HDR_FORMAT,
                        "XRack temporal source",
                    )
                }),
            )
        });
        targets[view.index].clone()
    }
    pub(crate) fn take_prefix(&mut self) -> Option<Box<[wgpu::CommandBuffer; 2]>> {
        self.upscaler.prefix.take()
    }

    pub(super) fn rr_available(&self) -> bool {
        self.upscaler.rr_available()
    }
    pub(super) fn used_rr(&self) -> bool {
        self.upscaler.used_rr
    }
    pub(super) fn used_dlss(&self) -> bool {
        self.upscaler.used
    }
    pub(super) fn resolve(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        plan: Plan,
        clear: wgpu::Color,
        reinhard: Option<f32>,
        motion: Option<&MotionInputs>,
        depth: Option<&super::FocusDepth>,
        guides: Option<&super::upscaler::RayGuides>,
    ) -> bool {
        self.upscaler.used = false;
        self.upscaler.used_rr = false;
        let view = &mut self.views[plan.slot];
        let Some((_, targets)) = &view.targets else {
            return false;
        };
        let vendor_history = plan.previous.is_some()
            && motion.is_some_and(|m| m.previous_vectors.is_some())
            && !guides.is_some_and(|g| g.reset);
        let enhanced = if plan.vendor
            && let (Some(m), Some(depth)) = (motion, depth)
        {
            self.upscaler.resolve(
                ctx,
                &targets[view.index],
                &m.vectors,
                depth,
                plan.offset,
                !vendor_history,
                guides,
            )
        } else {
            None
        };
        let motion = motion
            .filter(|_| enhanced.is_none())
            .and_then(|m| Some((m, m.previous_vectors.as_ref()?)));
        let slot = usize::from(motion.is_some()) + 2 * usize::from(plan.linear_output);
        let program = self.programs[slot]
            .get_or_insert_with(|| Program::new(ctx.device, motion.is_some(), plan.linear_output));
        let use_history = enhanced.is_none()
            && plan.previous.is_some()
            && (plan.motion.is_none() || motion.is_some());
        let previous = plan.previous.unwrap_or_default();
        let [w, h] = ctx.size.map(|v| v as f32);
        let values = [
            1. / w,
            1. / h,
            if enhanced.is_some() {
                0.
            } else {
                plan.offset[0]
            },
            if enhanced.is_some() {
                0.
            } else {
                plan.offset[1]
            },
            previous[0],
            previous[1],
            f32::from(use_history),
            reinhard.unwrap_or(-1.),
        ];
        let params = super::buffer(
            ctx.device,
            "Temporal reconstruction",
            values.map(f32::to_ne_bytes).as_flattened(),
            wgpu::BufferUsages::UNIFORM,
        );
        let history = if use_history {
            view.index ^ 1
        } else {
            view.index
        };
        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    enhanced.as_ref().unwrap_or(&targets[view.index]),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&targets[history]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&program.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: params.as_entire_binding(),
            },
        ];
        let bindings = motion.map(|(m, old)| {
            let mut all = Vec::with_capacity(9);
            all.extend(entries.iter().cloned());
            for (binding, view) in [(4, &m.vectors), (5, old), (6, &m.ids), (7, &m.previous_ids)] {
                all.push(wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                });
            }
            all.push(wgpu::BindGroupEntry {
                binding: 8,
                resource: m.instances.as_entire_binding(),
            });
            all
        });
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Temporal input"),
            layout: &program.layout,
            entries: bindings.as_deref().unwrap_or(&entries),
        });
        let mut pass = viewport_gpu_timing::render_pass(
            ctx.encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("Temporal HDR reconstruction"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ctx.target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        if plan.history.region.clip(&mut pass) {
            pass.set_pipeline(&program.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        let reused = use_history || (enhanced.is_some() && vendor_history);
        view.pending = Some(History {
            vendor: enhanced.is_some(),
            ..plan.history
        });
        reused
    }
}
struct Program {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
}

impl Program {
    fn new(device: &wgpu::Device, motion: bool, linear_output: bool) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Temporal reconstruction"),
            source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Temporal HDR reconstruction"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if motion { "resolve_motion" } else { "resolve" }),
                targets: &[Some(
                    if linear_output {
                        HDR_FORMAT
                    } else {
                        COLOR_FORMAT
                    }
                    .into(),
                )],
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[("LINEAR_OUTPUT", f64::from(linear_output))],
                    ..Default::default()
                },
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            layout,
            sampler,
            pipeline,
        }
    }
}
const SOURCE: &str = r#"
override LINEAR_OUTPUT: bool = false;
struct Params { scale: vec2f, jitter: vec2f, old_uv: vec2f, valid: f32, exposure: f32 }
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var history: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<uniform> params: Params;
@vertex fn vertex(@builtin(vertex_index) id: u32)->@builtin(position) vec4f {
    let p = array<vec2f, 3>(vec2f(-1., -1.),vec2f(3., -1.),vec2f(-1.,3.));
    return vec4f(p[id], 0., 1.);
}
fn current(uv:vec2f)->vec3f { return textureSampleLevel(image,linear_sampler,uv,0.).rgb; }
// Separable Catmull-Rom. The two nonnegative middle coefficients use
// bilinear filtering. Negative exterior lobes stay separate.
// Preserve scene-linear highlights for the full-resolution effect stack.
fn finish_reconstruction(value:vec3f)->vec4f {
    if LINEAR_OUTPUT {
        return vec4f(value, 1.);
    }
    if params.exposure>=0. {
        let e=max(vec3f(0.),value*params.exposure);
        return vec4f(e/(1.+max(e.x,max(e.y,e.z))),1.);
    }
    return vec4f(clamp(value,vec3f(0.),vec3f(1.)),1.);
}
fn reconstruct(p:vec4f, prior:vec4f)->vec4f {
    let uv = p.xy*params.scale;
    let extent = vec2f(textureDimensions(image));
    // A vendor reconstruction already produced display-resolution pixels.
    if all(params.jitter==vec2f(0.)) && params.valid==0. {
        return finish_reconstruction(textureLoad(image,vec2i(p.xy),0).rgb);
    }
    let v = uv*extent + params.jitter;
    let center = floor(v-0.5)+0.5;
    let t = v-center;
    let a = t*(-0.5+t*(1.-0.5*t));
    let b = 1.+t*t*(-2.5+1.5*t);
    let c = t*(0.5+t*(2.-1.5*t));
    let d = 0.5*t*t*(t-1.);
    let w = b+c;
    let lo = (center-1.)/extent;
    let mid = (center+c/w)/extent;
    let hi = (center+2.)/extent;
    let l=current(vec2f(lo.x,mid.y));
    let m=current(mid);
    let r=current(vec2f(hi.x,mid.y));
    let u=current(vec2f(mid.x,lo.y));
    let down=current(vec2f(mid.x,hi.y));
    let top=a.x*current(lo)+w.x*u+d.x*current(vec2f(hi.x,lo.y));
    let bottom=a.x*current(vec2f(lo.x,hi.y))+w.x*down+d.x*current(hi);
    let fresh=a.y*top + w.y*(a.x*l+w.x*m+d.x*r) + d.y*bottom;
    let lower=min(m,min(min(l,r),min(u,down)));
    let upper=max(m,max(max(l,r),max(u,down)));
    let sharp=clamp(fresh,lower,upper);
    var value=sharp;
    if prior.a>0. {
        let old=prior.rgb;
        let delta=abs(old-sharp);
        let change=max(delta.x,max(delta.y,delta.z));
        let mix_weight=prior.a*0.42*(1.-smoothstep(0.025,0.19,change));
        value=mix(sharp,clamp(old,lower,upper),mix_weight);
    }
    return finish_reconstruction(value);
}
@fragment fn resolve(@builtin(position) p: vec4f)->@location(0) vec4f {
    let uv=p.xy*params.scale+params.old_uv;
    var prior=vec4f(0.);
    if params.valid>0. && all(uv>=vec2f(0.)) && all(uv<=vec2f(1.)) {
        prior=vec4f(textureSampleLevel(history,linear_sampler,uv,0.).rgb,1.);
    }
    return reconstruct(p,prior);
}
// The motion pass supplies an 80-byte record for each current object.
struct PreviousTransform {
    rows:array<vec4f,3>, identity:vec4u, data:vec4f,
}
@group(0) @binding(4) var vectors:texture_2d<f32>;
@group(0) @binding(5) var old_vectors:texture_2d<f32>;
@group(0) @binding(6) var ids:texture_2d<u32>;
@group(0) @binding(7) var old_ids:texture_2d<u32>;
@group(0) @binding(8) var<storage,read> correspondence:array<PreviousTransform>;
fn previous_color(position:vec2f)->vec4f {
    let size=textureDimensions(image);
    let current_pixel=position*params.scale*vec2f(size)+params.jitter;
    let pixel=clamp(vec2i(floor(current_pixel)),vec2i(0),vec2i(size)-1);
    let id=textureLoad(ids,pixel,0).x;
    let mv=textureLoad(vectors,pixel,0);
    if params.valid==0. || id==0u || mv.z< -32. || id>arrayLength(&correspondence) {
        return vec4f(0.);
    }
    let expected=correspondence[id-1u].identity.x;
    if expected==0u {return vec4f(0.);}
    // Both clip transforms include their respective jitter.
    let at=current_pixel + mv.xy*vec2f(size) - 0.5;
    let base=vec2i(floor(at));
    let f=fract(at);
    var total=vec4f(0.);
    for (var i=0; i<4; i+=1) {
        let delta=vec2i(i&1,i>>1);
        let q=base+delta;
        if any(q<vec2i(0)) || any(q>=vec2i(size)) {continue;}
        if textureLoad(old_ids,q,0).x!=expected {continue;}
        // Reject disocclusions and unrelated surfaces on the same object.
        if abs(textureLoad(old_vectors,q,0).w-mv.z)>0.025 {continue;}
        let a=select(1.-f,f,delta!=vec2i(0));
        total+=vec4f(textureLoad(history,q,0).rgb,1.)*(a.x*a.y);
    }
    if total.a<0.001{return vec4f(0.);}
    return vec4f(total.rgb/total.a,total.a);
}
@fragment fn resolve_motion(@builtin(position) p:vec4f)->@location(0) vec4f {
    return reconstruct(p,previous_color(p.xy));
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_feature_resolution_controllers_are_independent() {
        let (mut a, mut b) = (Feedback::new(10_000_000), Feedback::new(10_000_000));
        let (mut x, mut y) = (100, 100);
        for frame in 1..=3 {
            a.tx.try_send((frame, 7_000_000, 2)).unwrap();
            b.tx.try_send((frame, 1_000_000, 2)).unwrap();
            a.drain(frame, 10_000_000, &mut x);
            b.drain(frame, 10_000_000, &mut y);
        }
        assert_eq!((x, y), (95, 100));
        a.tx.try_send((2, 9_000_000, 2)).unwrap();
        a.tx.try_send((4, 9_000_000, 2)).unwrap();
        a.drain(18, 10_000_000, &mut x);
        assert_eq!(a.samples, 3);
    }

    #[test]
    fn budget_changes_slowly_and_recovers() {
        let mut f = Feedback::new(8000);
        let mut scale = 100;
        for _ in 0..2 {
            f.observe(10000, &mut scale);
        }
        assert_eq!(scale, 100);
        f.observe(11000, &mut scale);
        assert_eq!(scale, 95);
        for _ in 0..8 {
            f.observe(15000, &mut scale);
        }
        assert_eq!(scale, 95);
        for _ in 0..300 {
            f.observe(12000, &mut scale);
        }
        assert_eq!(scale, 65);
        for _ in 0..300 {
            f.observe(3500, &mut scale);
        }
        assert_eq!(scale, 100);
    }
    #[test]
    fn repeated_receipts_are_ignored_and_a_slow_display_alone_does_not_reduce_resolution() {
        let mut f = Feedback::new(10_000_000);
        let mut scale = 100;
        f.presented(1, 16_667);
        f.presented(1, 16_667);
        assert_eq!(f.receipts, 1);
        for i in 2..21 {
            f.presented(i, 16_667);
            f.observe(5_000_000, &mut scale);
        }
        assert_eq!(scale, 100);
        for i in 21..41 {
            f.presented(i, 16_667);
            f.observe(9_500_000, &mut scale);
        }
        assert!(scale < 100);
        f.presented(42, 150_000);
        assert_eq!(f.misses, 0);
    }
    #[test]
    fn dlss_accepts_small_turns_but_resets_on_cuts_and_projection_changes() {
        let camera = |yaw, width| SceneCamera::new(yaw, 0., 9., [width, 720.]).unwrap();
        let old = camera(0., 1280.);
        assert!(continuous_view(&old, &camera(1., 1280.)));
        assert!(!continuous_view(&old, &camera(52., 1280.)));
        assert!(!continuous_view(&old, &camera(1., 1600.)));
    }

    #[test]
    fn motion_vectors_support_a_smooth_zoom_but_not_a_new_projection() {
        let lens = [1., 2., 0., 0.];
        assert!(continuous_lens(lens, [1.01, 2.02, 0., 0.]));
        assert!(continuous_lens(lens, [0.99, 1.98, 0., 0.]));
        assert!(!continuous_lens(lens, [1.02, 2.04, 0., 0.]));
        assert!(!continuous_lens(lens, [1.01, 2., 0., 0.]));
        assert!(!continuous_lens(lens, [1., 2., 0.001, 0.]));
        assert!(!continuous_lens(lens, [f32::NAN, 2., 0., 0.]));
    }

    #[test]
    fn camera_cuts_and_projection_changes_reset_history() {
        let mut m = [[0.; 4]; 4];
        m[3][3] = 1.;
        let mut pan = m;
        pan[0][3] = 0.04;
        assert_eq!(reproject(m, pan), Some([-0.02, 0.]));
        pan[1][3] = 0.4;
        assert!(reproject(m, pan).is_none());
        pan = m;
        pan[0][0] = 1.;
        assert!(reproject(m, pan).is_none());
    }
}
