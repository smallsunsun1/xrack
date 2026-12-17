//! Bounded native offscreen submissions. Each target and any aliased viewport
//! lease remain live until the corresponding submission has retired.
use super::super::{
    Interaction, LayoutNode, Node, OffscreenFrame, PaintFrame, Renderer, StackTransitions,
    indicator_phase, validate_extent,
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

struct Pending<T> {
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
}
impl<T> OffscreenQueue<T> {
    pub fn new(
        renderer: &Renderer,
        [width, height]: [u32; 2],
        depth: usize,
    ) -> Result<Self, String> {
        let max = renderer.device.limits().max_texture_dimension_2d;
        if !(1..=3).contains(&depth) || width == 0 || height == 0 || width > max || height > max {
            return Err("expected a valid offscreen extent and one to three frame slots".into());
        }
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
                    view_formats: &[],
                })
            })
            .collect();
        Ok(Self {
            targets,
            device: renderer.device.clone(),
            queue: renderer.queue.clone(),
            pending: VecDeque::with_capacity(depth),
            next: 0,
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
        let frame = draw(renderer, target)?;
        // The renderer records the last submission writing the current output.
        // For an elided frame, poll the queue conservatively on retirement.
        let fence = renderer.offscreen_submission.take();
        self.pending.push_back(Pending { tag, fence, frame });
        self.next = (self.next + 1) % self.targets.len();
        Ok(())
    }

    /// Consume completed output in submission order. On timeout the entry
    /// stays queued. Finish all reads inside the callback before slot reuse.
    pub fn retire<U>(
        &mut self,
        timeout: Duration,
        consume: impl FnOnce(T, &OffscreenFrame) -> U,
    ) -> Result<Option<U>, String> {
        let Some(item) = self.pending.front() else {
            return Ok(None);
        };
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: item.fence.clone(),
                timeout: Some(timeout),
            })
            .map_err(|e| e.to_string())?;
        let item = self.pending.pop_front().ok_or("missing submitted frame")?;
        Ok(Some(consume(item.tag, &item.frame)))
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
        let target = intervals[1].saturating_sub(costs[6] + Duration::from_micros(1500));
        let limit = if retired - submitted < Duration::from_micros(400) {
            self.delay.saturating_sub(Duration::from_millis(2))
        } else {
            self.delay + Duration::from_millis(1)
        };
        self.delay = target.min(limit).min(Duration::from_millis(16));
    }
}
