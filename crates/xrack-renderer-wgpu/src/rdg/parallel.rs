//! The coverage atlas consumes uploads and is independent of opaque scene
//! recording. Keep the same timing provider when handing off this packet.
use crate::image::image_coverage::CoverageDraw;
use std::sync::{OnceLock, mpsc};
use xrack_painter::renderer::timing;
type Job = Box<dyn FnOnce() + Send>;
fn worker() -> Option<&'static mpsc::SyncSender<Job>> {
    static WORKER: OnceLock<Option<mpsc::SyncSender<Job>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            if std::env::var("XRACK_RDG_PARALLEL").as_deref() != Ok("1") {
                return None;
            }
            let (tx, rx) = mpsc::sync_channel::<Job>(2);
            std::thread::Builder::new()
                .name("xrack-rdg-coverage".into())
                .spawn(move || {
                    for job in rx {
                        job();
                    }
                })
                .ok()?;
            Some(tx)
        })
        .as_ref()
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
    let job: Job = Box::new(move || {
        let _scope = timing.enter();
        let _ = tx.send(draw.encode(&d, &q));
    });
    if let Err(mpsc::TrySendError::Disconnected(job) | mpsc::TrySendError::Full(job)) =
        worker.try_send(job)
    {
        job();
    }
    Recording::Worker(rx)
}
