//! At most one submitted drawable per window may outlive the UI sync point.
//! The producer owns every component, layout and callback. The consumer owns
//! only the detached encoder, its GPU resources and the drawable.
use std::{
    sync::mpsc::{self, Receiver},
    time::Instant,
};
use xrack_renderer_wgpu::Renderer;

#[derive(Clone, Copy)]
pub(crate) struct Timing {
    pub frame: u64,
    pub work: xrack_renderer_wgpu::CanvasWork,
    pub pipelines: xrack_renderer_wgpu::PipelineActivity,
    pub handed_off: Instant,
    pub render_start: Instant,
    pub submitted: Instant,
    pub presented: Instant,
    pub next_prepare: Option<(Instant, Instant)>,
}

impl Timing {
    pub fn overlap(&self) -> std::time::Duration {
        self.next_prepare
            .map_or(std::time::Duration::ZERO, |(start, end)| {
                end.min(self.submitted)
                    .saturating_duration_since(start.max(self.render_start))
            })
    }
}

struct Pending {
    done: Receiver<Result<Timing, String>>,
    next_prepare: Option<(Instant, Instant)>,
}

#[derive(Default)]
pub(crate) struct WindowPipeline {
    pending: Option<Pending>,
}

impl WindowPipeline {
    pub fn dispatch(
        &mut self,
        renderer: &mut Renderer,
        frame: u64,
        present: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        self.dispatch_with_tail(renderer, frame, || ([None, None], ()), move |()| present());
    }

    pub fn dispatch_with_tail<T: 'static>(
        &mut self,
        renderer: &mut Renderer,
        frame: u64,
        prepare: impl FnOnce() -> ([Option<wgpu::CommandBuffer>; 2], T) + Send + 'static,
        present: impl FnOnce(T) -> Result<(), String> + Send + 'static,
    ) {
        debug_assert!(self.pending.is_none());
        let (send, done) = mpsc::sync_channel(1);
        let handed_off = Instant::now();
        renderer.dispatch_window_with_tail(
            prepare,
            move |render_start, submitted, work, pipelines, token| {
                #[cfg(target_os = "macos")]
                let result = objc2::rc::autoreleasepool(|_| present(token));
                #[cfg(not(target_os = "macos"))]
                let result = present(token);
                let _ = send.send(result.map(|()| Timing {
                    frame,
                    handed_off,
                    work,
                    pipelines,
                    render_start,
                    submitted,
                    presented: Instant::now(),
                    next_prepare: None,
                }));
            },
        );
        self.pending = Some(Pending {
            done,
            next_prepare: None,
        });
    }

    pub fn prepared(&mut self, start: Instant, end: Instant) {
        if let Some(pending) = &mut self.pending {
            pending.next_prepare = Some((start, end));
        }
    }

    /// Presentation was scheduled, not necessarily displayed. The surface
    /// cannot be resized or acquired again before this point.
    pub fn drain(&mut self) -> Result<Option<Timing>, String> {
        let Some(pending) = self.pending.take() else {
            return Ok(None);
        };
        let mut timing = pending
            .done
            .recv()
            .map_err(|_| "window render thread disconnected")??;
        timing.next_prepare = pending.next_prepare;
        Ok(Some(timing))
    }
}

impl Drop for WindowPipeline {
    fn drop(&mut self) {
        if let Err(error) = self.drain() {
            eprintln!("XRack window render did not complete. {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn only_actual_worker_and_gui_work_overlap() {
        let t = Instant::now();
        let at = |n| t + Duration::from_micros(n);
        let mut timing = Timing {
            frame: 1,
            work: Default::default(),
            pipelines: Default::default(),
            handed_off: t,
            render_start: at(8),
            submitted: at(50),
            presented: at(95),
            next_prepare: Some((at(3), at(25))),
        };
        assert_eq!(timing.overlap(), Duration::from_micros(17));
        timing.next_prepare = Some((at(60), at(80)));
        assert_eq!(timing.overlap(), Duration::ZERO);
    }
}
