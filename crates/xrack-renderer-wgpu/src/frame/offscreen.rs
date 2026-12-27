//! Bounded native offscreen submissions. Each target and any aliased viewport
//! lease remain live until the corresponding submission has retired.
use super::super::{
    Interaction, LayoutNode, Node, OffscreenFrame, PaintFrame, Renderer, StackTransitions,
    indicator_phase, validate_extent,
};
use std::{collections::VecDeque, time::Duration};
use web_time::Instant;

fn frame_targets(
    renderer: &Renderer,
    [width, height]: [u32; 2],
    depth: usize,
) -> Result<(Vec<wgpu::Texture>, bool), String> {
    let max = renderer.device.limits().max_texture_dimension_2d;
    if !(1..=3).contains(&depth) || width == 0 || height == 0 || width > max || height > max {
        return Err("expected a valid offscreen extent and one to three frame slots".into());
    }
    // Only our own textures are certified for a second view format.
    // A caller-supplied texture or a surface may not have this usage.
    static DIRECT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let srgb_view = matches!(
        renderer.device.adapter_info().backend,
        wgpu::Backend::Metal | wgpu::Backend::Dx12 | wgpu::Backend::Vulkan
    ) && *DIRECT
        .get_or_init(|| std::env::var_os("XRACK_WINDOW_RESOLVE").is_none_or(|v| v != "0"));
    let targets = (0..depth)
        .map(|_| {
            renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("XRack offscreen queue"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: if srgb_view {
                    &[wgpu::TextureFormat::Rgba8UnormSrgb]
                } else {
                    &[]
                },
            })
        })
        .collect();
    Ok((targets, srgb_view))
}

struct Pending<T> {
    complete: bool,
    tag: T,
    fence: Option<wgpu::SubmissionIndex>,
    frame: OffscreenFrame,
}

/// A ring of reusable RGBA8 outputs for native hosts. Deeper queues trade
/// latency and memory for overlap. This queue never presents to a window.
pub struct OffscreenQueue<T> {
    targets: Vec<wgpu::Texture>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pending: VecDeque<Pending<T>>,
    next: usize,
    srgb_view: bool,
}
impl<T> OffscreenQueue<T> {
    pub fn new(
        renderer: &Renderer,
        [width, height]: [u32; 2],
        depth: usize,
    ) -> Result<Self, String> {
        let (targets, srgb_view) = frame_targets(renderer, [width, height], depth)?;
        Ok(Self {
            targets,
            device: renderer.device.clone(),
            queue: renderer.queue.clone(),
            pending: VecDeque::with_capacity(depth),
            next: 0,
            srgb_view,
        })
    }
    pub fn is_full(&self) -> bool {
        self.pending.len() == self.targets.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Record one frame. Retire the oldest before submitting to a full ring.
    pub fn submit(
        &mut self,
        renderer: &mut Renderer,
        scene: &Node,
        scale: f32,
        input: &Interaction,
        tag: T,
    ) -> Result<(), String> {
        self.push(renderer, tag, |renderer, target| {
            renderer
                .draw_offscreen(scene, target, scale, input)
                .map(|(_, frame)| frame)
        })
    }

    /// Share the prepared interactive scene layout across rendering and input.
    /// No second layout pass is needed when the host already has a layout.
    pub fn submit_with_layout(
        &mut self,
        renderer: &mut Renderer,
        scene: &Node,
        layout: &LayoutNode,
        scale: f32,
        input: &Interaction,
        tag: T,
    ) -> Result<(), String> {
        self.push(renderer, tag, |renderer, target| {
            let size = target.size();
            validate_extent(
                size.width,
                size.height,
                scale,
                renderer.device.limits().max_texture_dimension_2d,
            )?;
            renderer.paint_offscreen_frame(
                scene,
                layout,
                target,
                PaintFrame {
                    input,
                    scale,
                    theme: renderer.palette(scene),
                    transitions: Some(&StackTransitions::default()),
                    indicator_phase: Some(indicator_phase(renderer.clock.elapsed())),
                    cleared_background: None,
                    damage: None,
                    prepared_layout: None,
                },
            )
        })
    }

    fn push(
        &mut self,
        renderer: &mut Renderer,
        tag: T,
        draw: impl FnOnce(&mut Renderer, &wgpu::Texture) -> Result<OffscreenFrame, String>,
    ) -> Result<(), String> {
        if self.is_full() {
            return Err("offscreen queue is full".into());
        }
        if self.device != renderer.device || self.queue != renderer.queue {
            return Err("different rendering device or queue".into());
        }
        let target = &self.targets[self.next];
        renderer.queue_underlay = self.srgb_view.then(|| target.clone());
        let frame = draw(renderer, target);
        renderer.queue_underlay = None;
        let frame = frame?;
        // The renderer records the last submission writing the current output.
        // For an elided frame, poll the queue conservatively on retirement.
        let fence = renderer.offscreen_submission.take();
        self.pending.push_back(Pending {
            tag,
            fence,
            frame,
            complete: false,
        });
        self.next = (self.next + 1) % self.targets.len();
        Ok(())
    }

    /// Check only the oldest output, without sleeping for unfinished GPU work.
    /// A pending frame keeps its slot, tag, and any viewport lease.
    pub fn try_retire<U>(
        &mut self,
        consume: impl FnOnce(T, &OffscreenFrame) -> U,
    ) -> Result<Option<U>, String> {
        self.retire_inner(Duration::ZERO, true, consume)
    }

    /// Consume completed output in submission order. On timeout the entry
    /// stays queued. Finish all reads inside the callback before slot reuse.
    pub fn retire<U>(
        &mut self,
        timeout: Duration,
        consume: impl FnOnce(T, &OffscreenFrame) -> U,
    ) -> Result<Option<U>, String> {
        self.retire_inner(timeout, false, consume)
    }
    fn retire_inner<U>(
        &mut self,
        timeout: Duration,
        probe: bool,
        consume: impl FnOnce(T, &OffscreenFrame) -> U,
    ) -> Result<Option<U>, String> {
        let Some(item) = self.pending.front() else {
            return Ok(None);
        };
        if !item.complete {
            match self.device.poll(wgpu::PollType::Wait {
                submission_index: item.fence.clone(),
                timeout: Some(timeout),
            }) {
                Ok(wgpu::PollStatus::QueueEmpty) => {
                    // This only proves completion of the frames already in
                    // this FIFO. Later submissions start unconfirmed.
                    for frame in &mut self.pending {
                        frame.complete = true;
                    }
                }
                Ok(_) => {}
                Err(wgpu::PollError::Timeout) if probe => return Ok(None),
                Err(e) => return Err(e.to_string()),
            }
        }
        let item = self.pending.pop_front().ok_or("missing submitted frame")?;
        Ok(Some(consume(item.tag, &item.frame)))
    }
}

struct PendingSnapshot<T> {
    slot: usize,
    tag: T,
    layout: LayoutNode,
    readback: crate::PixelReadback,
}

/// Bounded CPU snapshots for native hosts. Drawing and RGBA readback
/// are submitted together. A pending result keeps its texture and mapped
/// buffer slot until consumption in submission order.
pub struct SnapshotQueue<T> {
    device: wgpu::Device,
    targets: Vec<wgpu::Texture>,
    buffers: Vec<Option<wgpu::Buffer>>,
    pending: VecDeque<PendingSnapshot<T>>,
    next: usize,
}

impl<T> SnapshotQueue<T> {
    /// Allocate one to three texture slots. Readback buffers are allocated
    /// on first use and recycled after the mapped view is released.
    pub fn new(renderer: &Renderer, extent: [u32; 2], depth: usize) -> Result<Self, String> {
        let [width, height] = extent;
        let limits = renderer.device.limits();
        validate_extent(width, height, 1., limits.max_texture_dimension_2d)?;
        let pitch = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        if u64::from(pitch) * u64::from(height) > limits.max_buffer_size {
            return Err("snapshot exceeds device readback buffer limit".into());
        }
        let (targets, _) = frame_targets(renderer, extent, depth)?;
        Ok(Self {
            device: renderer.device.clone(),
            targets,
            buffers: vec![None; depth],
            pending: VecDeque::with_capacity(depth),
            next: 0,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
    pub fn is_full(&self) -> bool {
        self.pending.len() == self.targets.len()
    }

    /// Record the current scene and layout without waiting for GPU completion.
    pub fn submit(
        &mut self,
        renderer: &mut Renderer,
        scene: &Node,
        scale: f32,
        input: &Interaction,
        tag: T,
    ) -> Result<(), String> {
        if self.is_full() {
            return Err("snapshot queue is full".into());
        }
        if self.device != renderer.device || renderer.window_handoff {
            return Err("expected the snapshot device outside a window handoff".into());
        }
        let slot = self.next;
        let texture = &self.targets[slot];
        let (w, h) = (texture.width(), texture.height());
        validate_extent(w, h, scale, self.device.limits().max_texture_dimension_2d)?;
        let layout = renderer.layout_with_input(
            scene,
            crate::Size::new(w as f32 / scale, h as f32 / scale),
            input,
        );
        let frame = PaintFrame {
            input,
            scale,
            theme: renderer.palette(scene),
            transitions: Some(&StackTransitions::default()),
            indicator_phase: Some(indicator_phase(renderer.clock.elapsed())),
            cleared_background: None,
            damage: None,
            prepared_layout: None,
        };
        let readback =
            renderer.snapshot_into(scene, &layout, texture, frame, self.buffers[slot].take())?;
        self.pending.push_back(PendingSnapshot {
            slot,
            tag,
            layout,
            readback,
        });
        self.next = (slot + 1) % self.targets.len();
        Ok(())
    }

    /// Poll once without sleeping. An incomplete mapping stays queued.
    pub fn try_retire(&mut self) -> Result<Option<(T, crate::Snapshot)>, String> {
        self.finish(None)
    }

    /// Wait only for the oldest result. A timeout returns None and leaves
    /// the result in place for a later poll.
    pub fn retire(&mut self, timeout: Duration) -> Result<Option<(T, crate::Snapshot)>, String> {
        self.finish(Some(timeout))
    }

    fn finish(
        &mut self,
        timeout: Option<Duration>,
    ) -> Result<Option<(T, crate::Snapshot)>, String> {
        let Some(front) = self.pending.front() else {
            return Ok(None);
        };
        let readback = &front.readback;
        let mut result = readback.try_pixels();
        if matches!(result, Ok(None)) {
            let started = Instant::now();
            let poll = match timeout {
                Some(limit) if !limit.is_zero() => wgpu::PollType::Wait {
                    submission_index: readback.fence.clone(),
                    timeout: Some(limit),
                },
                _ => wgpu::PollType::Poll,
            };
            match self.device.poll(poll) {
                Err(wgpu::PollError::Timeout) => return Ok(None),
                Err(error) => return Err(error.to_string()),
                Ok(_) => {
                    result = match timeout {
                        Some(limit) if !limit.is_zero() => {
                            readback.wait_pixels(limit.saturating_sub(started.elapsed()))
                        }
                        _ => readback.try_pixels(),
                    }
                }
            }
        }
        if matches!(result, Ok(None)) {
            return Ok(None);
        }
        // Drop failed maps too. A broken slot must not block later results.
        let item = self.pending.pop_front().ok_or("missing snapshot")?;
        let rgba = result?.ok_or("missing snapshot pixels")?;
        let crate::PixelReadback {
            width,
            height,
            buffer,
            ..
        } = item.readback;
        self.buffers[item.slot] = Some(buffer);
        Ok(Some((
            item.tag,
            crate::Snapshot {
                width,
                height,
                layout: item.layout,
                rgba,
            },
        )))
    }
}

/// Optional late input sampling for a two-slot producer. Call `observe` after
/// submitting a frame and retiring its predecessor. While one frame remains
/// in flight, service events until `input_deadline` and sample the latest
/// state before preparing the next frame. The pacer never blocks the caller.
/// Reset to `default()` when draining or switching rendering workloads.
#[derive(Debug, Default)]
pub struct OffscreenPacer {
    last: Option<Instant>,
    intervals: [Duration; 8],
    costs: [Duration; 8],
    cursor: usize,
    ready: bool,
    delay: Duration,
}

impl OffscreenPacer {
    /// None during warm-up, after a discontinuity or when CPU-bound.
    pub fn input_deadline(&self) -> Option<Instant> {
        if self.delay.is_zero() {
            return None;
        }
        self.last?.checked_add(self.delay)
    }

    /// Times are from the same monotonic clock. `sampled` and `submitted`
    /// belong to the new frame. `retired` is the observed completion of the
    /// preceding frame, including the time spent polling its fence.
    pub fn observe(&mut self, sampled: Instant, submitted: Instant, retired: Instant) {
        let previous = self.last.replace(retired);
        let Some(previous) = previous else { return };
        let interval = retired.saturating_duration_since(previous);
        if sampled < previous
            || submitted < sampled
            || retired < submitted
            || interval.is_zero()
            || interval > Duration::from_millis(50)
        {
            *self = Self::default();
            return;
        }
        self.intervals[self.cursor] = interval;
        self.costs[self.cursor] = submitted - sampled;
        self.cursor = (self.cursor + 1) % self.intervals.len();
        self.ready |= self.cursor == 0;
        if !self.ready {
            return;
        }
        // A short service interval and a high preparation cost leave room
        // for timer jitter. Don't feed a delayed wakeup back into the next
        // prediction as extra GPU time. Recover headroom gradually.
        let mut intervals = self.intervals;
        let mut costs = self.costs;
        intervals.sort_unstable();
        costs.sort_unstable();
        // A busy simulation can make completions alternate between short
        // and long intervals. Reserve their spread without reacting to a
        // single outlier. Give the margin back as soon as service settles.
        let spread = intervals[6] - intervals[1];
        let guard = spread
            .min(intervals[1] / 3)
            .max(Duration::from_micros(1500));
        let target = intervals[1].saturating_sub(costs[6] + guard);
        let limit = if retired - submitted < Duration::from_micros(400) {
            self.delay.saturating_sub(Duration::from_millis(2))
        } else {
            self.delay + Duration::from_millis(1)
        };
        self.delay = target.min(limit).min(Duration::from_millis(16));
    }
}

#[test]
fn scheduled_layers_keep_screen_order_and_recycled_texture_versions()
-> Result<(), Box<dyn std::error::Error>> {
    use super::transient_textures::create_render_texture;
    use xrack_painter::{Color, ImageFlags, ImageInfo, Paint, Path, PixelFormat, RenderTarget};
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let texture = |n| {
        create_render_texture(
            &renderer.device,
            [n, n],
            wgpu::TextureFormat::Rgba8Unorm,
            "ordered UI layers",
        )
    };
    let output = texture(1024);
    let source = texture(32);
    let canvas = &mut renderer.canvas;
    canvas.set_size(1024, 1024, 1.);
    let info = ImageInfo::new(ImageFlags::PREMULTIPLIED, 32, 32, PixelFormat::Rgba8);
    let a = canvas.create_image_from_native_texture(source.clone(), info)?;
    let alias = canvas.create_image_from_native_texture(source, info)?;
    let b = canvas.create_image_from_native_texture(texture(32), info)?;
    let white = Color::rgb(255, 255, 255);
    canvas.clear_rect(0, 0, 1024, 1024, white);
    let mut draw = |target, sample, x: f32, tint| {
        canvas.set_render_target(RenderTarget::Image(target));
        canvas.clear_rect(0, 0, 32, 32, tint);
        canvas.set_render_target(RenderTarget::Screen);
        let mut path = Path::new();
        path.rect(x, 20., 32., 32.);
        canvas.fill_path(&path, &Paint::image(sample, x, 20., 32., 32., 0., 1.));
    };
    draw(a, alias, 0., Color::rgb(255, 0, 0));
    draw(b, b, 20., Color::rgb(0, 255, 0));
    draw(a, a, 40., Color::rgb(0, 0, 255));
    renderer.queue.submit(canvas.flush_to_output(&output));
    let pixels = crate::PixelReadback::begin(&renderer.device, &renderer.queue, &output)
        .wait(&renderer.device)?;
    for (x, color) in [
        (12, [255, 0, 0, 255]),
        (25, [0, 255, 0, 255]),
        (45, [0, 0, 255, 255]),
        (84, [255; 4]),
    ] {
        let at = (30 * 1024 + x) * 4;
        assert_eq!(pixels[at..at + 4], color);
    }
    Ok(())
}

#[test]
fn on_screen_clear_replacement_requires_a_plain_opaque_destination()
-> Result<(), Box<dyn std::error::Error>> {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let c = &mut renderer.canvas;
    c.set_size(128, 64, 1.);
    assert!(!c.take_opaque_background([128, 64]));
    c.clear_rect(0, 0, 128, 64, xrack_painter::Color::black());
    c.save();
    c.scissor(1., 0., 127., 64.);
    assert!(!c.take_opaque_background([128, 64]));
    c.restore();
    c.set_global_alpha(0.9);
    assert!(!c.take_opaque_background([128, 64]));
    c.set_global_alpha(1.);
    assert!(!c.take_opaque_background([120, 64]));
    assert!(c.take_opaque_background([128, 64]));
    assert!(!c.take_opaque_background([128, 64]));
    Ok(())
}

#[test]
fn ui_groups_follow_reallocation_and_uniform_buffer_growth()
-> Result<(), Box<dyn std::error::Error>> {
    use super::transient_textures::create_render_texture;
    use xrack_painter::{Color, ImageFlags, Paint, Path, PixelFormat, RenderTarget};
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let output = create_render_texture(
        &renderer.device,
        [48, 32],
        wgpu::TextureFormat::Rgba8Unorm,
        "reused canvas groups",
    );
    let canvas = &mut renderer.canvas;
    let flags = ImageFlags::PREMULTIPLIED;
    let image = canvas.create_image_empty(32, 32, PixelFormat::Rgba8, flags)?;
    for (frame, color) in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 0, 255]]
        .into_iter()
        .enumerate()
    {
        if frame == 2 {
            canvas.realloc_image(image, 64, 32, PixelFormat::Rgba8, flags)?;
        }
        let size = if frame < 2 { 32 } else { 64 };
        let initial = crate::PipelineActivity::current();
        canvas.set_size(48, 32, 1.);
        canvas.set_render_target(RenderTarget::Image(image));
        canvas.clear_rect(0, 0, size, 32, Color::rgb(color[0], color[1], color[2]));
        canvas.set_render_target(RenderTarget::Screen);
        canvas.clear_rect(0, 0, 48, 32, Color::black());
        let mut path = Path::new();
        path.rect(0., 0., 48., 32.);
        let paint = Paint::image(image, 0., 0., 48., 32., 0., 1.);
        for _ in 0..if frame == 3 { 1024 } else { 1 } {
            canvas.fill_path(&path, &paint);
        }
        renderer.queue.submit(canvas.flush_to_output(&output));
        let counts = crate::PipelineActivity::current().since(initial);
        if frame == 1 && std::env::var_os("XRACK_UI_BIND_CACHE").is_none_or(|v| v != "0") {
            assert!(counts.ui_group_hits > 0);
        }
        if frame == 2 {
            assert!(counts.ui_group_builds > 0);
        }
        let pixels = crate::PixelReadback::begin(&renderer.device, &renderer.queue, &output)
            .wait(&renderer.device)?;
        let at = (13 * 48 + 10) * 4;
        assert_eq!(pixels[at..at + 3], color);
    }
    Ok(())
}
