//! Measure complete commands on the primary queue before comparing compute
//! sets. Diagnostic timestamps never participate in the whole-submission race.
//! Only handle-free templates and nonblocking receipts cross submissions.
use super::{
    automatic,
    routes::{Options, Template},
    *,
};
use std::sync::{Arc, Mutex};

const SAMPLES: usize = 5;
const MAX_AGE: u8 = 120;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleFeedback {
    pub workload: u64,
    pub profiles: usize,
    pub rejected: u32,
    pub last_error: Option<String>,
    pub candidates: Vec<Vec<usize>>,
    pub medians_ns: [Option<u64>; 3],
    /// Best overlapping set. A primary winner executes set zero in its original order.
    pub winner: usize,
    pub active: Option<usize>,
    pub settled: bool,
    pub compiling: bool,
    pub epochs: u32,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Probe {
    #[default]
    Normal,
    Profile,
    Compare,
    Policy(QueuePolicy, bool),
    Busy,
}

impl Probe {
    pub fn policy(self, requested: QueuePolicy) -> QueuePolicy {
        match self {
            Self::Normal => requested,
            Self::Compare => QueuePolicy::Overlap,
            Self::Policy(policy, _) => policy,
            Self::Busy | Self::Profile => QueuePolicy::Serial,
        }
    }
}

struct PendingSample {
    receipt: QueueTiming,
    index: usize,
    age: u8,
    probe: Probe,
}

enum Phase {
    Learning(Vec<Vec<u64>>),
    Building(mpsc::Receiver<Result<Vec<Template>, String>>),
    Comparing(Box<crate::specialization::QueueTrial>),
    Fixed,
}
struct State {
    plans: Vec<Arc<Template>>,
    // When a new set wins offload, compare its two submission orders
    // against the original serial executor, including the original order.
    joint: Option<Box<crate::specialization::QueueTrial>>,
    phase: Phase,
    pending: Option<PendingSample>,
    leased: bool,
    warmed: bool,
    profiles: usize,
    rejected: u32,
    last_error: Option<String>,
    invalid: u8,
    epochs: u32,
    held: u16,
}

#[derive(Clone)]
pub(super) struct Study {
    key: u64,
    opt: Options,
    state: Arc<Mutex<State>>,
}

fn durations(plan: &Plan, graph: &FrameGraph, sample: &QueueMeasurement) -> Option<Vec<u64>> {
    if sample.command_error.is_some() || sample.summary.policy != QueuePolicy::Serial {
        return None;
    }
    // Clock each producer individually. A merged raster scope contributes
    // one duration to the overlap window. A terminal transition has no
    // shader/copy command and therefore never contributes a duration.
    let mut values = vec![0; graph.tasks.len()];
    let mut expected = plan.passes.iter().filter(|p| {
        !matches!(
            &graph.tasks[p.index].program,Some(Program::Transfer(t)) if t.is_final()
        )
    });
    for group in &sample.commands {
        let &head = group.passes.first()?;
        let ns = group.range[1].checked_sub(group.range[0])?;
        if group.independent
            || ns > 1_000_000_000
            || (group.pipe != Pipe::Copy && ns == 0)
            || (group.pipe != Pipe::Graphics && group.passes.len() > 1)
        {
            return None;
        }
        for &id in &group.passes {
            let pass = expected.next()?;
            if pass.index != id || pass.pipe != group.pipe {
                return None;
            }
        }
        *values.get_mut(head)? = ns;
    }
    expected.next().is_none().then_some(values)
}

impl State {
    fn next(&mut self) -> (Probe, usize) {
        if self.leased || self.pending.is_some() {
            (
                Probe::Busy,
                self.pending.as_ref().map_or(0, |ticket| ticket.index),
            )
        } else if self.settled() {
            let index = self.winner();
            // Periodically remeasure pass costs to detect a changed bottleneck
            // even when the same shader and grid remain selected.
            if matches!(self.phase, Phase::Comparing(_)) && self.held >= 480 {
                self.held = 0;
                self.epochs = self.epochs.saturating_add(1);
                self.phase = Phase::Learning(Vec::new());
                self.joint = None;
                self.profiles = 0;
                self.warmed = false;
                (Probe::Profile, 0)
            } else {
                self.held = self.held.saturating_add(1);
                if let Some(trial) = &mut self.joint {
                    let sample = trial.next();
                    let policy = OverlapArena::policies()[sample.unwrap_or_else(|| trial.winner())];
                    (
                        Probe::Policy(policy, sample.is_some()),
                        if policy == QueuePolicy::Serial {
                            0
                        } else {
                            index
                        },
                    )
                } else {
                    (Probe::Normal, index)
                }
            }
        } else {
            match &mut self.phase {
                Phase::Comparing(trial) => match trial.next() {
                    Some(i) => (Probe::Compare, i),
                    None => (Probe::Normal, trial.winner()),
                },
                Phase::Learning(_) => (Probe::Profile, 0),
                Phase::Building(_) => (Probe::Busy, 0),
                Phase::Fixed => (Probe::Normal, 0),
            }
        }
    }

    fn winner(&self) -> usize {
        match &self.phase {
            Phase::Comparing(trial) => trial.winner(),
            _ => 0,
        }
    }
    fn settled(&self) -> bool {
        match &self.phase {
            Phase::Fixed => true,
            Phase::Comparing(trial) => trial.settled(),
            _ => false,
        }
    }
    fn reject(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        event(|| serde_json::json!({"type":"schedule_sample_rejected","reason":reason}));
        self.last_error = Some(reason);
        self.rejected = self.rejected.saturating_add(1);
        self.invalid = self.invalid.saturating_add(1);
        if let Some(joint) = &mut self.joint {
            joint.complete(None);
        } else if let Phase::Comparing(trial) = &mut self.phase {
            trial.complete(None);
        }
        if self.invalid >= 3 {
            self.joint = None;
            self.phase = Phase::Fixed;
        }
    }
    fn build(&mut self, graph: &FrameGraph, opt: Options, ns: Vec<u64>) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.phase = Phase::Building(rx);
        let seed = self.plans[0].clone();
        let g = graph.clone();
        let work = move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                automatic::contenders(&g, &ns, opt, &seed)
            }))
            .unwrap_or_else(|_| Err("RDG scheduling worker panicked".into()));
            let _ = tx.try_send(result);
        };
        #[cfg(not(target_family = "wasm"))]
        if let Some(pool) = workers::pool() {
            pool.spawn(work);
            return;
        }
        work();
    }

    fn poll(&mut self, g: &FrameGraph, opt: Options) {
        if let Some(ticket) = self.pending.as_mut() {
            let sample = match ticket.receipt.poll() {
                Ok(Some(sample)) => Ok(sample),
                Ok(None) if ticket.age < MAX_AGE => {
                    ticket.age += 1;
                    return;
                }
                Ok(None) => Err("schedule timestamp readback timed out".into()),
                Err(e) => Err(e),
            };
            let probe = ticket.probe;
            self.pending = None;
            let measured = match sample {
                Ok(m) => m,
                Err(e) => {
                    self.reject(e);
                    return;
                }
            };
            match (&mut self.phase, probe) {
                (Phase::Learning(rows), Probe::Profile) => {
                    let Some(row) = durations(&self.plans[0].plan, g, &measured) else {
                        let details = measured
                            .commands
                            .iter()
                            .take(16)
                            .map(|c| (&c.passes, c.range))
                            .collect::<Vec<_>>();
                        self.reject(
                            measured
                                .command_error
                                .clone()
                                .unwrap_or_else(|| format!("unusable command times {details:?}")),
                        );
                        return;
                    };
                    self.invalid = 0;
                    if !std::mem::replace(&mut self.warmed, true) {
                        return;
                    }
                    rows.push(row);
                    self.profiles = rows.len();
                    if rows.len() == SAMPLES {
                        let ns = (0..g.tasks.len())
                            .map(|i| {
                                let mut column: [u64; SAMPLES] =
                                    std::array::from_fn(|j| rows[j][i]);
                                column.sort_unstable();
                                column[SAMPLES / 2]
                            })
                            .collect();
                        self.build(g, opt, ns);
                    }
                }
                (Phase::Comparing(trial), Probe::Compare)
                    if measured.summary.policy == QueuePolicy::Overlap
                        && (1..=1_000_000_000).contains(&measured.summary.gpu_ns) =>
                {
                    self.invalid = 0;
                    trial.complete(Some(measured.summary.gpu_ns));
                }
                (_, Probe::Policy(expected, true))
                    if measured.summary.policy == expected
                        && (1..=1_000_000_000).contains(&measured.summary.gpu_ns) =>
                {
                    if let Some(joint) = &mut self.joint {
                        self.invalid = 0;
                        joint.complete(Some(measured.summary.gpu_ns));
                    }
                }
                _ => self.reject("unexpected queue or invalid GPU sample"),
            }
        }
        if let Phase::Building(receiver) = &self.phase {
            match receiver.try_recv() {
                Ok(Ok(contenders)) if !contenders.is_empty() => {
                    self.plans.truncate(1);
                    self.plans
                        .extend(contenders.into_iter().take(2).map(Arc::new));
                    self.phase = Phase::Comparing(Box::new(
                        crate::specialization::QueueTrial::schedules(self.plans.len()),
                    ));
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => self.phase = Phase::Fixed,
            }
        }
    }
}

impl Study {
    pub fn new(key: u64, opt: Options, initial: Arc<Template>) -> Self {
        Self {
            key,
            opt,
            state: Arc::new(Mutex::new(State {
                plans: vec![initial],
                joint: None,
                phase: Phase::Learning(Vec::new()),
                pending: None,
                leased: false,
                warmed: false,
                profiles: 0,
                rejected: 0,
                last_error: None,
                invalid: 0,
                epochs: 1,
                held: 0,
            })),
        }
    }

    fn reserve(&self, g: &FrameGraph, d: &wgpu::Device) -> Option<Turn> {
        if self.state.try_lock().ok()?.pending.is_some() {
            let _ = d.poll(wgpu::PollType::Poll);
        }
        let mut state = self.state.lock().ok()?;
        state.poll(g, self.opt);
        if !state.leased
            && state.pending.is_none()
            && state.settled()
            && state.winner() != 0
            && state.joint.is_none()
        {
            let winner = state.plans[state.winner()].clone();
            let signature = crate::scene3d::xrs_profile::hash((
                "RDG joint policy v1",
                self.key,
                &winner.offload,
                winner
                    .plan
                    .passes
                    .iter()
                    .map(|p| p.index)
                    .collect::<Vec<_>>(),
                self.opt.budget.compute,
                self.opt.budget.transient,
                self.opt.budget.total,
            ));
            state.leased = true;
            drop(state);
            let mut joint = crate::specialization::QueueTrial::new();
            joint.select(d, signature, ());
            state = self.state.lock().ok()?;
            state.leased = false;
            state.joint = Some(Box::new(joint));
        }
        let (probe, index) = state.next();
        let plan = state.plans.get(index)?.clone();
        let leased = matches!(
            probe,
            Probe::Profile | Probe::Compare | Probe::Policy(_, true)
        );
        if leased {
            state.leased = true;
        }
        Some(Turn {
            study: self.clone(),
            probe,
            index,
            plan,
            leased,
        })
    }

    fn feedback(&self, active: &Arc<Template>) -> Option<ScheduleFeedback> {
        let s = self.state.lock().ok()?;
        let medians_ns = match &s.phase {
            Phase::Comparing(trial) => trial.medians().map(|v| (v > 0).then_some(v)),
            _ => [None; 3],
        };
        Some(ScheduleFeedback {
            workload: self.key,
            profiles: s.profiles,
            rejected: s.rejected,
            last_error: s.last_error.clone(),
            candidates: s.plans.iter().map(|p| p.offload.clone()).collect(),
            medians_ns,
            winner: s.winner(),
            active: s.plans.iter().position(|p| Arc::ptr_eq(p, active)),
            settled: s.settled() && s.joint.as_ref().is_none_or(|p| p.settled()),
            compiling: matches!(s.phase, Phase::Building(_)),
            epochs: s.epochs,
        })
    }
}

struct Turn {
    study: Study,
    probe: Probe,
    index: usize,
    plan: Arc<Template>,
    leased: bool,
}

impl Turn {
    fn complete(&mut self, receipt: Option<QueueTiming>, used: bool) {
        if !self.leased {
            return;
        }
        if let Ok(mut s) = self.study.state.lock() {
            if let Some(receipt) = receipt
                .filter(|_| used == (self.probe.policy(QueuePolicy::Serial) != QueuePolicy::Serial))
            {
                s.pending = Some(PendingSample {
                    receipt,
                    index: self.index,
                    probe: self.probe,
                    age: 0,
                });
            } else {
                s.reject("missing timestamp receipt or queue fallback");
            }
            s.leased = false;
        }
        self.leased = false;
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // A failed bind or an abandoned recording must never strand a key.
        if self.leased
            && let Ok(mut s) = self.study.state.lock()
        {
            s.leased = false;
            s.reject("recording aborted");
        }
    }
}

pub(super) struct Participant {
    study: Study,
    graph: Option<Arc<FrameGraph>>,
    active: Arc<Template>,
    turn: Option<Turn>,
}

impl Participant {
    pub fn prepare<'a>(
        study: Study,
        graph: &'a FrameGraph,
        lane: &ComputeLane,
        once: bool,
    ) -> Option<(Self, automatic::Selection<'a>)> {
        let turn = once.then(|| study.reserve(graph, &lane.device)).flatten();
        let active = match &turn {
            Some(t) => t.plan.clone(),
            None => study.state.lock().ok()?.plans[0].clone(),
        };
        let selection = active.bind(graph)?;
        let graph = (!once).then(|| Arc::new(graph.clone()));
        Some((
            Self {
                study,
                graph,
                active,
                turn,
            },
            selection,
        ))
    }
    pub fn probing(&self) -> bool {
        self.turn.as_ref().is_some_and(|t| t.probe != Probe::Normal)
    }
    pub fn settled(&self) -> bool {
        self.study.state.lock().is_ok_and(|s| s.settled())
    }
    pub fn joint<T>(&self, f: impl FnOnce(&crate::specialization::QueueTrial) -> T) -> Option<T> {
        let state = self.study.state.lock().ok()?;
        state.joint.as_deref().map(f)
    }
}

impl OverlapArena {
    /// Independent from the policy feedback for the selected compute set.
    pub fn schedule_feedback(&self) -> Option<ScheduleFeedback> {
        let p = self.tuning.as_ref()?;
        p.study.feedback(&p.active)
    }

    // Install a different executable only at a submission boundary. Imports,
    // staged upload edits, frame leases and exported handles remain valid.
    fn switch(&mut self, g: &FrameGraph, plan: &Template, opt: Options) -> Result<(), String> {
        let selection = plan.bind(g).ok_or("cannot bind XRG schedule")?;
        let mut next = Self::prepare(
            self.lane.clone(),
            Some(Backing::Shared(&self.arena)),
            g,
            selection,
            opt.budget,
            None,
        )?;
        if !next.independent() {
            return Err("compute set unavailable".into());
        }
        next.io.copy_uploads(&self.io)?;
        next.frames = std::mem::take(&mut self.frames);
        next.readback = self.readback.take();
        *self = next;
        Ok(())
    }

    pub(super) fn managed_turn(
        &mut self,
        policy: QueuePolicy,
        width: Option<usize>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        let mut participant = self.tuning.take();
        let mut reserved = None;
        if policy == QueuePolicy::Auto
            && let Some(p) = &mut participant
        {
            reserved = p
                .turn
                .take()
                .or_else(|| p.study.reserve(p.graph.as_deref()?, &self.lane.device));
            if let Some(t) = &reserved
                && !Arc::ptr_eq(&p.active, &t.plan)
                && let Some(g) = p.graph.as_deref()
            {
                match self.switch(g, &t.plan, p.study.opt) {
                    Ok(()) => p.active = t.plan.clone(),
                    Err(reason) => {
                        event(|| serde_json::json!({"type":"schedule_rejected","reason":reason}));
                        reserved = None;
                        // A retained arena cannot migrate a caller-visible
                        // binding or reuse storage behind an unretired reader.
                        participant = None;
                    }
                }
            }
        }
        let probe = reserved.as_ref().map_or(Probe::Normal, |t| t.probe);
        self.tuning = participant;
        let result = self.submit_inner(probe.policy(policy), width, probe, |p, _, _| {
            Err(format!("missing registered command for {}", p.name))
        });
        if result.is_ok()
            && let Some(mut t) = reserved
        {
            t.complete(self.submitted_timing.clone(), self.used);
            event(|| {
                serde_json::json!({"type":"schedule_trial","workload":format!("{:016x}",t.study.key),
                "variant":t.index,"probe":format!("{probe:?}"),"compute":t.plan.offload,
                "timing_id":self.submitted_timing.as_ref().map(QueueTiming::id)})
            });
        }
        result
    }
}

#[cfg(test)]
fn fixture(
    variant: u32,
    merged: bool,
) -> Result<(FrameGraph, Resource, [usize; 3], usize), String> {
    let mut g = FrameGraph::default();
    let buf = Kind::Buffer { bytes: 4096 };
    let left = g.resource("left", buf, false);
    let right = g.resource("right", buf, false);
    let source = g.resource("dynamic upload", Kind::Buffer { bytes: 4 }, false);
    let color = g.resource(
        "independent raster",
        Kind::Image {
            size: [128, 128],
            mips: 1,
            layers: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        false,
    );
    let kernel = |n| {
        format!("@group(0) @binding(0) var<storage,read_write> v:array<u32>;
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)id:vec3u){{ v[id.x]=id.x+{n}u; }}")
    };
    g.storage_kernel("A", &kernel(1), &[left], [16, 1, 1])?;
    g.storage_kernel("B", &kernel(variant), &[right], [16, 1, 1])?;
    let frag = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position) vec4f {
        return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
    } @fragment fn f()->@location(0)vec4f{return vec4f(1.);}";
    let colors = [ColorOutput {
        plane: color.plane(0, 0),
        clear: Some(wgpu::Color::BLACK),
        blend: None,
        resolve: None,
    }];
    g.raster("independent", Raster::fullscreen(frag, "v", "f", &colors))?;
    if merged {
        let loads = [ColorOutput {
            plane: color.plane(0, 0),
            clear: None,
            blend: None,
            resolve: None,
        }];
        g.raster("load", Raster::fullscreen(frag, "v", "f", &loads))?;
        g.export_as(color, Access::CopySrc)?;
    } else {
        g.export(color)?;
    }
    let upload = g.upload_buffer("value", source, 0, vec![0; 4])?;
    let reads = [
        g.read_buffer("A result", left, 0..4)?,
        g.read_buffer("B result", right, 0..4)?,
        g.read_buffer("value result", source, 0..4)?,
    ];
    Ok((g, color, reads, upload))
}

#[test]
fn rdg_schedule_profiles_require_whole_commands_and_separate_programs() -> Result<(), String> {
    let (g, _, _, _) = fixture(2, false)?;
    let routes = routes::Routes::default();
    let opt = Options {
        budget: GraphBudget::with_compute(4096),
        independent: true,
        optimize: true,
    };
    let (choice, study) = routes.choose(&g, opt, true)?;
    if !adaptive() {
        assert!(study.is_none());
        return Ok(());
    }
    let a = study.ok_or("missing schedule trial")?;
    let seed = Template::new(&choice).ok_or("invalid template")?;
    let contenders = automatic::contenders(&g, &[1, 15, 50, 3, 4, 5, 6], opt, &seed)?;
    assert_eq!(contenders.len(), 1);
    assert_ne!(contenders[0].offload, seed.offload);
    assert_eq!(contenders[0].offload.len(), 1);
    let same = routes
        .choose(&fixture(2, false)?.0, opt, true)?
        .1
        .ok_or("lost trial")?;
    let other = routes
        .choose(&fixture(7, false)?.0, opt, true)?
        .1
        .ok_or("lost fresh trial")?;
    assert!(Arc::ptr_eq(&a.state, &same.state));
    assert!(!Arc::ptr_eq(&a.state, &other.state));
    let mut measurement = QueueMeasurement {
        summary: QueueSample {
            policy: QueuePolicy::Serial,
            independent: false,
            gpu_ns: 700,
            compute_ns: 0,
            graphics_ns: 700,
            overlap_ns: 0,
            compute_range: [0; 2],
            graphics_range: [0, 700],
            join_range: [0; 2],
        },
        intervals: Vec::new(),
        command_error: None,
        commands: choice
            .plan
            .passes
            .iter()
            .map(|p| QueueCommand {
                passes: vec![p.index],
                labels: vec![],
                pipe: p.pipe,
                independent: false,
                range: [0, 10 + p.index as u64],
            })
            .collect(),
    };
    assert_eq!(
        durations(&seed.plan, &g, &measurement).unwrap(),
        [10, 11, 12, 13, 14, 15, 16]
    );
    measurement.commands[0].passes.push(1);
    assert!(durations(&seed.plan, &g, &measurement).is_none());
    measurement.commands[0].passes.pop();
    let copy = measurement
        .commands
        .iter()
        .position(|c| c.pipe == Pipe::Copy)
        .ok_or("no transfer")?;
    measurement.commands[copy].range = [8, 8];
    assert!(durations(&seed.plan, &g, &measurement).is_some());
    let old = measurement.commands[copy].passes[0];
    measurement.commands[copy].passes[0] = 0;
    assert!(durations(&seed.plan, &g, &measurement).is_none());
    measurement.commands[copy].passes[0] = old;
    measurement.commands[1].range = [8, 8];
    assert!(durations(&seed.plan, &g, &measurement).is_none());
    Ok(())
}
#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a GPU"]
fn rdg_schedule_race_preserves_uploads_and_retained_outputs() -> Result<(), String> {
    let renderer = crate::rdg::tests::renderer()?;
    for retained in [true, false] {
        let b = if retained { 3 } else { 7 };
        let (g, color, reads, upload) = fixture(b, retained)?;
        let mut exec = renderer.prepare_graph(&g, GraphBudget::with_compute(4096))?;
        if !exec.can_compare() {
            return Ok(());
        }
        let output = exec
            .arena()
            .output_texture(color)
            .ok_or("no output")?
            .clone();
        let mut visited = BTreeSet::new();
        let mut last = None;
        for i in 0u32..100 {
            let (result, feedback) = if retained {
                exec.update_upload(upload, i.to_ne_bytes().to_vec())?;
                exec.submit_managed(QueuePolicy::Auto)?;
                if i == 0 {
                    assert_eq!(exec.shader_batches().raster, 1);
                }
                assert_eq!(exec.arena().output_texture(color), Some(&output));
                visited.insert(exec.compute_candidates().collect::<Vec<_>>());
                (exec.take_readback(), exec.schedule_feedback())
            } else {
                let submission = renderer.submit_graph(
                    &g,
                    &[],
                    GraphBudget {
                        compute: 4096,
                        ..Default::default()
                    },
                    QueuePolicy::Auto,
                )?;
                assert!(submission.outputs.texture(color).is_some());
                (submission.readback, submission.schedule)
            };
            let data = result.ok_or("missing trial readback")?.wait()?;
            for (id, n) in reads.into_iter().zip([1, b, if retained { i } else { 0 }]) {
                assert_eq!(data[&id], n.to_ne_bytes(), "frame {i}");
            }
            let current = feedback.ok_or("missing schedule feedback")?;
            let done = current.settled;
            last = Some(current);
            if done {
                break;
            }
        }
        let report = last.ok_or("no schedule sample")?;
        println!("retained={retained} choices={visited:?} {report:?}");
        assert!(report.settled && report.profiles == SAMPLES);
        assert_eq!(report.candidates.len(), 2);
        assert!(report.medians_ns[0].is_some() && report.medians_ns[1].is_some());
        if retained {
            assert_eq!(visited.len(), 2);
        }
    }
    Ok(())
}

#[test]
fn rdg_total_budget_checks_padding_and_overflow() {
    let budget = GraphBudget {
        total: Some(512),
        transient: Some(256),
        compute: 128,
        transfer: Some(200),
    };
    assert_eq!(budget.remaining(32, 96, 64).unwrap(), Some(256));
    assert_eq!(budget.remaining(80, 120, 128).unwrap(), Some(184));
    assert!(budget.remaining(120, 81, 16).is_err());
    assert!(budget.remaining(0, 0, 129).is_err());
    assert!(GraphBudget::default().remaining(u64::MAX, 1, 0).is_err());
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a GPU"]
fn rdg_total_budget_adapts_before_any_submission() -> Result<(), String> {
    let r = crate::rdg::tests::renderer()?;
    let (g, _, reads, _) = fixture(9, false)?;
    let primary = r.prepare_graph(&g, GraphBudget::with_compute(0))?;
    let min = primary.allocation().total();
    assert_eq!(primary.allocation().download, 36);
    assert_eq!(primary.allocation().upload, 4);
    let budget = |cap| GraphBudget {
        total: Some(cap),
        ..Default::default()
    };
    let (bad, trace) = capture(|| r.submit_graph(&g, &[], budget(min - 1), QueuePolicy::Overlap));
    assert!(bad.is_err());
    assert!(!trace.events.iter().any(|e| e["type"] == "queue_plan"));
    for extra in [0, 4096, 8192] {
        let cap = min + extra;
        let plan = r.prepare_graph(&g, budget(cap))?;
        assert!(plan.allocation().total() <= cap);
        if r.compute.independent() && adaptive() {
            assert_eq!(plan.private_bytes(), extra);
        }
        let submission = r.submit_graph(&g, &[], budget(cap), QueuePolicy::Overlap)?;
        assert!(submission.allocation.total() <= cap);
        let bytes = submission
            .readback
            .ok_or("missing budgeted downloads")?
            .wait()?;
        assert_eq!(bytes[&reads[1]], 9u32.to_ne_bytes());
    }
    Ok(())
}

#[test]
fn rdg_joint_policy_restores_original_serial_order() {
    use crate::specialization::QueueTrial;
    fn winner(count: usize, preferred: usize) -> Box<QueueTrial> {
        let mut trial = QueueTrial::schedules(count);
        for _ in 0..100 {
            if trial.settled() {
                break;
            }
            if let Some(i) = trial.next() {
                trial.complete(Some(if i == preferred { 100_000 } else { 500_000 }));
            }
        }
        assert!(trial.settled());
        assert_eq!(trial.winner(), preferred);
        Box::new(trial)
    }
    for (policy, set) in [(0, 0), (1, 1), (2, 1)] {
        let mut s = State {
            plans: Vec::new(),
            phase: Phase::Comparing(winner(2, 1)),
            joint: Some(winner(3, policy)),
            pending: None,
            leased: false,
            warmed: true,
            profiles: SAMPLES,
            rejected: 0,
            last_error: None,
            invalid: 0,
            epochs: 1,
            held: 0,
        };
        let (probe, id) = s.next();
        assert_eq!(id, set);
        assert_eq!(
            probe.policy(QueuePolicy::Auto),
            OverlapArena::policies()[policy]
        );
        s.held = 480;
        assert_eq!(s.next(), (Probe::Profile, 0));
        assert!(s.joint.is_none() && !s.settled());
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires native queues and placement"]
fn rdg_schedule_switch_rebinds_alias_heaps_and_external_handles() -> Result<(), String> {
    let r = crate::rdg::tests::renderer()?;
    if !r.compute.independent() || !adaptive() {
        return Ok(());
    }
    let (mut g, color, reads, upload) = fixture(23, false)?;
    let raw = g.resource("import", Kind::Buffer { bytes: 16 }, true);
    let ext = r.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    r.queue.write_buffer(&ext, 0, &[73; 16]);
    let observed = g.read_buffer("imported", raw, 0..16)?;
    let mut previous = None;
    let mut results = Vec::new();
    for width in [256, 128] {
        let id = g.resource(
            "placed",
            Kind::Image {
                size: [width, 256],
                mips: 1,
                layers: 1,
                format: wgpu::TextureFormat::Rgba8Unorm,
            },
            false,
        );
        let plane = id.plane(0, 0);
        let writer = g.upload_image("seed", plane, vec![7; width as usize * 256 * 4])?;
        if let Some(before) = previous {
            g.depends_on(writer, before)?;
        }
        let download = g.read_image("verify", plane)?;
        results.push(download);
        previous = Some(download);
    }
    let budget = GraphBudget::with_compute(4096);
    let mut exec = r.prepare_graph(&g, budget)?;
    if !exec.can_compare() {
        return Ok(());
    }
    assert!(exec.heap_report().heap_bytes > 0);
    let target = exec
        .arena()
        .output_texture(color)
        .ok_or("expected visible texture")?
        .clone();
    exec.import_buffer(raw, &ext)?;
    let opt = Options {
        budget,
        independent: true,
        optimize: true,
    };
    let (base, _) = r.compute.routes.choose(&g, opt, false)?;
    let seed = Template::new(&base).ok_or("missing retained template")?;
    let variants = automatic::contenders(&g, &vec![5; g.tasks.len()], opt, &seed)?;
    let alt = variants.first().ok_or("missing alternate schedule")?;
    for (i, plan) in [alt, &seed, alt].into_iter().enumerate() {
        exec.update_upload(upload, vec![i as u8; 4])?;
        exec.switch(&g, plan, opt)?;
        assert_eq!(exec.arena().output_texture(color), Some(&target));
        assert!(exec.heap_report().heap_bytes > 0);
        exec.submit_managed(QueuePolicy::Overlap)?;
        let data = exec.take_readback().ok_or("expected readback")?.wait()?;
        assert_eq!(data[&observed], vec![73; 16]);
        assert_eq!(data[&reads[2]], vec![i as u8; 4]);
        assert_eq!(data[&reads[1]], 23u32.to_ne_bytes());
        for read in &results {
            assert!(data[read].iter().all(|&n| n == 7));
        }
    }
    Ok(())
}
