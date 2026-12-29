//! One bounded background queue. GPU objects are published to the owner
//! renderer only on poll. No graph handles or borrowed scene data cross threads.
use super::*;
use std::sync::{Arc, OnceLock, mpsc};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Source,
    Raster,
    Compute,
}
type Request = (Arc<str>, Kind);
type ResultSet = (VecDeque<Pipeline>, VecDeque<OfflineKernel>);
pub(super) struct Job {
    requests: Arc<[Request]>,
    result: mpsc::Receiver<ResultSet>,
}
impl Job {
    pub(super) fn contains(&self, source: &Arc<str>) -> bool {
        self.requests.iter().any(|(s, _)| s == source)
    }
}

fn compile(device: &wgpu::Device, requests: &[Request]) -> ResultSet {
    let mut result = ResultSet::default();
    let mut stats = EffectStats::default();
    for (source, kind) in requests {
        let input = match kind {
            Kind::Compute => {
                let pipeline =
                    neighborhood_pipeline(device, wgpu::ShaderSource::Wgsl(Cow::Borrowed(source)))
                        .map_err(|error| tracing::warn!(%error,"offline compute prewarm failed"))
                        .ok();
                result.1.push_back(OfflineKernel {
                    source: source.clone(),
                    pipeline,
                });
                continue;
            }
            Kind::Raster => ShaderInput::Compiled(source),
            Kind::Source => ShaderInput::Authored(source),
        };
        effect_program(
            &mut result.0,
            device,
            input,
            (DepthInput::None, false),
            (0, 0, ShaderTextureKinds::PLANAR),
            HDR_FORMAT,
            requests.len(),
            &mut stats,
        );
    }
    result
}

impl Effects {
    fn enqueue_programs(
        &mut self,
        device: &wgpu::Device,
        requests: Vec<Request>,
    ) -> Result<(), String> {
        let requests: Arc<[Request]> = requests.into();
        let work = requests.clone();
        let device = device.clone();
        let (tx, result) = mpsc::sync_channel(1);
        worker()
            .ok_or("no effect compiler thread")?
            .try_send(Box::new(move || {
                let _ = tx.try_send(compile(&device, &work));
            }))
            .map_err(|_| "effect prewarm queue busy")?;
        self.warming.push(Job { requests, result });
        Ok(())
    }
    // Never put a challenger's first pipeline build on the recording thread.
    // The incumbent can keep drawing while this job is in flight.
    pub(super) fn prepare_challenger(&mut self, d: &wgpu::Device, run: &CompiledRun) -> bool {
        let kind = if run.group.is_some() {
            if self.kernels.iter().any(|p| p.source == run.wgsl) {
                return false;
            }
            Kind::Compute
        } else {
            if self
                .pipelines
                .iter()
                .any(|p| matches_draw(p, &run.wgsl, true))
            {
                return false;
            }
            Kind::Raster
        };
        if !self.warming.iter().any(|j| j.contains(&run.wgsl)) {
            let _ = self.enqueue_programs(d, vec![(run.wgsl.clone(), kind)]);
        }
        true
    }

    pub(super) fn collect_warm(&mut self) {
        self.warming.retain(|j| {
            let (draw, compute) = match j.result.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            };
            for p in draw {
                if !self
                    .pipelines
                    .iter()
                    .any(|other| matches_draw(other, &p.source, p.compiled))
                {
                    self.pipelines.push_front(p);
                }
            }
            for p in compute {
                if !self.kernels.iter().any(|other| other.source == p.source) {
                    self.kernels.push_front(p);
                }
            }
            self.pipelines.truncate(64);
            self.kernels.truncate(64);
            false
        });
    }
}
fn matches_draw(p: &Pipeline, source: &str, compiled: bool) -> bool {
    p.source.as_ref() == source
        && p.compiled == compiled
        && p.depth == DepthInput::None
        && !p.reverse_depth
        && p.buffers == 0
        && p.format == HDR_FORMAT
}

type Task = Box<dyn FnOnce() + Send + 'static>;
fn worker() -> Option<&'static mpsc::SyncSender<Task>> {
    static WORKER: OnceLock<Option<mpsc::SyncSender<Task>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<Task>(16);
            std::thread::Builder::new()
                .name("xrack-effect-prewarm".into())
                .spawn(move || {
                    for task in rx {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
                    }
                })
                .ok()?;
            Some(tx)
        })
        .as_ref()
}
impl crate::Renderer {
    /// Schedule eligible fullscreen pipelines before first use. The caller
    /// may render immediately. Pending offline ranges use original shaders.
    pub fn prewarm_render_feature(
        &mut self,
        feature: &crate::RenderFeature,
    ) -> Result<usize, String> {
        let Some(chain) = feature.image_chain() else {
            return Ok(0);
        };
        let fx = &mut self.scene3d.postprocess.effects;
        fx.collect_warm();
        fx.trials.open(&self.device);
        let mut requests = Vec::new();
        let mut add = |s: &Arc<str>, kind: Kind| {
            let ready = if kind == Kind::Compute {
                fx.kernels.iter().any(|p| p.source == *s)
            } else {
                fx.pipelines
                    .iter()
                    .any(|p| matches_draw(p, s, kind == Kind::Raster))
            };
            if !ready
                && requests.len() < 64
                && !fx.warming.iter().any(|j| j.contains(s))
                && !requests.iter().any(|(src, k)| src == s && *k == kind)
            {
                requests.push((s.clone(), kind));
            }
        };
        if let Some(program) = feature.compiled()
            && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
            && program.metal == (self.device.adapter_info().backend == wgpu::Backend::Metal)
        {
            for run in program.runs.iter().filter(|r| r.matches(chain)) {
                for variant in run.variants().into_iter().flatten() {
                    add(
                        &variant.wgsl,
                        if variant.group.is_some() {
                            Kind::Compute
                        } else {
                            Kind::Raster
                        },
                    );
                }
            }
        }
        for (i, p) in chain.passes().iter().enumerate() {
            if !p.depth
                && p.format == OutputFormat::Rgba16Float
                && chain.route(i).is_none_or(|r| r.buffers.is_empty())
            {
                add(&p.source, Kind::Source);
            }
        }
        let count = requests.len();
        if count == 0 {
            return Ok(0);
        }
        fx.enqueue_programs(&self.device, requests)?;
        Ok(count)
    }
    /// Publish completed work and return the number of batches still in flight.
    pub fn poll_render_features(&mut self) -> usize {
        let fx = &mut self.scene3d.postprocess.effects;
        fx.collect_warm();
        fx.warming.len()
    }
}
