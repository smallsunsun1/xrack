//! The coverage atlas consumes uploads and is independent of opaque scene
//! recording. Keep the same timing provider when handing off this packet.
use super::{PreparedSubmission, workers};
use crate::image::image_coverage::CoverageDraw;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Instant;
use xrack_painter::renderer::timing;
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
fn worker() -> Option<&'static rayon_core::ThreadPool> {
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
type Encoded = (wgpu::CommandBuffer, u64);
enum Work {
    Inline(Encoded),
    Worker(mpsc::Receiver<Encoded>),
}
struct Trial {
    costs: Arc<workers::Costs>,
    schedule: workers::Recording,
    begin: Instant,
    other: Instant,
}
pub(crate) struct Recording {
    work: Work,
    trial: Option<Trial>,
}

impl Recording {
    pub(crate) fn finish(self) -> wgpu::CommandBuffer {
        let other = self
            .trial
            .as_ref()
            .map(|t| t.other.elapsed().as_nanos() as u64);
        let parallel = matches!(self.work, Work::Worker(_));
        let (command, coverage) = match self.work {
            Work::Inline(cmd) => cmd,
            Work::Worker(rx) => match rx.recv() {
                Ok(cmd) => cmd,
                Err(_) => panic!("coverage recording failed"),
            },
        };
        if let Some(t) = self.trial
            && let Some(other) = other
        {
            let ns = t.begin.elapsed().as_nanos() as u64;
            t.costs.observe(0, coverage);
            t.costs.observe(1, other);
            t.costs.finish(&t.schedule, ns);
            super::event(|| {
                serde_json::json!({"type":"coverage_recording",
                "parallel":parallel, "atlas_cpu_ns":coverage,"other_cpu_ns":other,"total_cpu_ns":ns})
            });
        }
        command
    }
}

fn encode(draw: CoverageDraw, d: &wgpu::Device, q: &wgpu::Queue) -> Encoded {
    let start = Instant::now();
    (draw.encode(d, q), start.elapsed().as_nanos() as u64)
}

pub(crate) fn start_coverage(
    draw: CoverageDraw,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    busy: bool,
    plan: &PreparedSubmission,
) -> Recording {
    static FORCE: OnceLock<Option<bool>> = OnceLock::new();
    let force = *FORCE.get_or_init(|| match std::env::var("XRACK_RDG_PARALLEL").as_deref() {
        Ok("0") => Some(false),
        Ok("1") => Some(true),
        _ => None,
    });
    let eligible = busy.then(|| plan.recording()).flatten();
    let mut trial = if force.is_none() && super::adaptive() {
        eligible.as_ref().map(|costs| Trial {
            costs: costs.clone(),
            schedule: costs.schedule(0),
            begin: Instant::now(),
            other: Instant::now(),
        })
    } else {
        None
    };
    let request = eligible.is_some()
        && force.unwrap_or_else(|| trial.as_ref().is_some_and(|t| t.schedule.ranges.len() > 1));
    let work = if let Some(worker) = request.then(worker).flatten() {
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
                let _ = tx.send(encode(draw, &d, &q));
            }));
        });
        Work::Worker(rx)
    } else {
        // A saturated or nested pool cannot supply a valid parallel sample.
        if request {
            trial = None;
        }
        Work::Inline(encode(draw, device, queue))
    };
    if let Some(t) = &mut trial {
        t.other = Instant::now();
    }
    Recording { work, trial }
}

#[test]
#[ignore = "requires a GPU and a coverage atlas"]
fn rdg_parallel_packet_records_only_after_a_valid_atlas_plan() -> Result<(), String> {
    use super::{Attachments, Stage, Submissions};
    use crate::image::image_coverage::{Coverage, CoverageAtlas};
    use xrack_layout::Rect;
    let mut renderer = super::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    let mut atlas = CoverageAtlas::new(d, &mut renderer.canvas).ok_or("coverage unsupported")?;
    let source = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 32,
            height: 32,
            depth_or_array_layers: 1,
        },
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        mip_level_count: 1,
        sample_count: 1,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let mut cache = Submissions::default();
    let mut worker_samples = 0;
    for i in 0..10 {
        atlas.begin_frame();
        let rect = Rect::new(2.25, 2.25, 12.5, 12.5);
        let clip = Rect::new(0., 0., 32., 32.);
        let shape = Coverage::new(
            crate::canvas_transform(&renderer.canvas),
            rect,
            clip,
            rect,
            clip,
            1.,
            1.,
        )
        .ok_or("invalid antialiasing bounds")?;
        atlas
            .push(&renderer.canvas, shape, [0; 2], [16; 2], 32)
            .ok_or("full atlas")?;
        let draw = atlas
            .prepare(&source, &std::rc::Rc::new(()))
            .ok_or("missing coverage")?;
        let targets = Attachments {
            coverage: Some(draw.atlas()),
            ..Default::default()
        };
        let packet = cache.prepare(
            &[(Stage::Coverage, true), (Stage::Canvas, true)],
            targets,
            false,
            None,
        );
        let cost = packet.recording().ok_or("unresolved coverage input")?;
        if i > 0 {
            // Exercise the auto schedule independently of driver speed.
            cost.observe(0, 1_000_000);
            cost.observe(1, 1_000_000);
        }
        let work = start_coverage(draw, d, q, true, &packet);
        worker_samples += usize::from(matches!(work.work, Work::Worker(_)));
        q.submit([work.finish()]);
    }
    d.poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    if super::adaptive()
        && std::env::var_os("XRACK_RDG_PARALLEL").is_none()
        && workers::pool().is_some()
    {
        assert!(worker_samples > 0 && worker_samples < 10);
    }
    println!("window atlas parallel recording samples={worker_samples}");
    Ok(())
}
