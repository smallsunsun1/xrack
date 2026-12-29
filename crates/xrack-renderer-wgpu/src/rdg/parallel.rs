//! The coverage atlas consumes uploads and is independent of opaque scene
//! recording. Keep the same timing provider when handing off this packet.
use crate::image::image_coverage::CoverageDraw;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{OnceLock, mpsc};
use xrack_painter::renderer::timing;
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
fn worker() -> Option<&'static rayon_core::ThreadPool> {
    static ENABLE: OnceLock<bool> = OnceLock::new();
    if !ENABLE.get_or_init(|| std::env::var("XRACK_RDG_PARALLEL").as_deref() == Ok("1")) {
        return None;
    }
    let pool = super::workers::pool()?;
    if pool.current_thread_index().is_some() {
        return None;
    }
    IN_FLIGHT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 2).then_some(n + 1)
        })
        .ok()?;
    Some(pool)
}
pub(crate) enum Recording {
    Inline(CoverageDraw),
    Worker(mpsc::Receiver<wgpu::CommandBuffer>),
}
impl Recording {
    pub(crate) fn finish(self, d: &wgpu::Device, q: &wgpu::Queue) -> wgpu::CommandBuffer {
        match self {
            Self::Inline(draw) => draw.encode(d, q),
            Self::Worker(rx) => match rx.recv() {
                Ok(cmd) => cmd,
                Err(_) => panic!("coverage recording failed"),
            },
        }
    }
}
pub(crate) fn start_coverage(
    draw: CoverageDraw,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    busy: bool,
) -> Recording {
    let Some(worker) = busy.then(worker).flatten() else {
        return Recording::Inline(draw);
    };
    let d = device.clone();
    let q = queue.clone();
    let timing = timing::snapshot();
    let (tx, rx) = mpsc::sync_channel(1);
    worker.spawn(move || {
        struct Retire;
        impl Drop for Retire {
            fn drop(&mut self) {
                IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
            }
        }
        let _permit = Retire;
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _scope = timing.enter();
            let _ = tx.send(draw.encode(&d, &q));
        }));
    });
    Recording::Worker(rx)
}
