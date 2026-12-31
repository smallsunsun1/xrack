//! Reuse validated graph schedules, never program data or GPU handles.
//! Keys compare the exact topology after XRG lowering. A hit still binds
//! today's shader, sampler, upload payload and resource generation.
use super::*;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Options {
    pub budget: GraphBudget,
    pub independent: bool,
    pub optimize: bool,
}
#[derive(PartialEq, Eq)]
enum Op {
    External,
    Kernel,
    Shader,
    Draw,
    ReadPlane,
    WritePlane,
    Transfer,
    HostUpload,
    Terminal,
}
impl Op {
    fn of(task: &Task) -> Self {
        match &task.program {
            None => Self::External,
            Some(Program::Compute { .. }) => Self::Kernel,
            Some(Program::Transfer(t)) if t.is_final() => Self::Terminal,
            Some(Program::Transfer(t)) if t.direct_upload() => Self::HostUpload,
            Some(Program::Transfer(_)) => Self::Transfer,
            Some(Program::Shader(_)) => Self::Shader,
            Some(Program::StorageDraw(_)) => Self::Draw,
            Some(Program::ReadImage(_)) => Self::ReadPlane,
            Some(Program::WriteImage(_)) => Self::WritePlane,
        }
    }
}

#[derive(PartialEq, Eq)]
struct Step {
    class: Op,
    pipe: Pipe,
    eligible: bool,
    recorded: bool,
    keep: bool,
    dependencies: Vec<usize>,
    discard: Vec<usize>,
    resolves: Vec<(usize, usize)>,
    uses: Vec<(usize, Access, Range<u64>)>,
}
#[derive(PartialEq, Eq)]
struct ResourceShape {
    kind: Kind,
    imported: bool,
    exported: bool,
    dedicated: bool,
    sized: bool,
}
#[derive(PartialEq, Eq)]
struct Key {
    options: Options,
    resources: Vec<ResourceShape>,
    steps: Vec<Step>,
}

impl Key {
    fn new(g: &FrameGraph, options: Options) -> Option<Self> {
        // Large captures can have a quadratic number of edges. Compile
        // those normally without retaining a second copy.
        let mut room = 8192usize.checked_sub(g.resources.len() + g.tasks.len())?;
        let mut resources = Vec::with_capacity(g.resources.len());
        for (i, r) in g.resources.iter().enumerate() {
            if r.id.0 != i || r.name.trim().is_empty() {
                return None;
            }
            resources.push(ResourceShape {
                kind: r.kind,
                imported: r.imported,
                exported: r.exported,
                dedicated: r.dedicated,
                sized: r.sized_binding,
            });
        }
        let index = |id: Resource| g.resources.get(id.0).filter(|r| r.id == id).map(|_| id.0);
        let mut steps = Vec::with_capacity(g.tasks.len());
        for t in &g.tasks {
            if t.name.trim().is_empty() {
                return None;
            }
            room = room.checked_sub(
                t.uses.len() + t.dependencies.len() + t.discard.len() + t.resolves.len(),
            )?;
            steps.push(Step {
                class: Op::of(t),
                pipe: t.pipe,
                eligible: t.async_eligible,
                recorded: t.recorded,
                keep: t.keep,
                dependencies: t.dependencies.clone(),
                discard: t
                    .discard
                    .iter()
                    .map(|&id| index(id))
                    .collect::<Option<_>>()?,
                resolves: t
                    .resolves
                    .iter()
                    .map(|&(a, b)| Some((index(a)?, index(b)?)))
                    .collect::<Option<_>>()?,
                uses: t
                    .uses
                    .iter()
                    .map(|u| Some((index(u.resource)?, u.access, u.range.clone())))
                    .collect::<Option<_>>()?,
            });
        }
        Some(Self {
            options,
            resources,
            steps,
        })
    }
}

struct Saved {
    key: Key,
    template: Arc<Template>,
    bytes: u64,
    study: Mutex<Option<(u64, tuning::Study)>>,
}

pub(super) struct Template {
    pub plan: Plan,
    pub offload: Vec<usize>,
    primary: Vec<usize>,
}
impl Template {
    pub fn new(choice: &automatic::Selection<'_>) -> Option<Self> {
        let p = &choice.plan;
        let mut room = 16384usize;
        for task in &p.passes {
            room = room.checked_sub(
                task.barriers.len() + task.dependencies.len() + task.uses.len() + task.waits.len(),
            )?;
        }
        let mut plan = p.clone();
        // Debug names are not part of the schedule, and can be generated
        // dynamically by the application. Never pin them in the cache.
        for (_, name) in &mut plan.culled {
            *name = String::new();
        }
        for r in plan.resources.iter_mut().flatten() {
            r.name = String::new();
        }
        for p in &mut plan.passes {
            p.name = String::new();
        }
        Some(Self {
            plan,
            offload: choice.async_kernels.iter().map(|k| k.pass).collect(),
            primary: choice.primary.iter().map(|k| k.pass).collect(),
        })
    }
    pub fn bind<'a>(&self, g: &'a FrameGraph) -> Option<automatic::Selection<'a>> {
        let mut plan = self.plan.clone();
        for (i, name) in &mut plan.culled {
            name.clone_from(&g.tasks[*i].name)
        }
        for r in plan.resources.iter_mut().flatten() {
            let d = &g.resources[r.id.0];
            r.id = d.id;
            r.name.clone_from(&d.name);
        }
        for p in &mut plan.passes {
            let task = &g.tasks[p.index];
            p.name.clone_from(&task.name);
            p.uses.clone_from(&task.uses);
            p.resolves.clone_from(&task.resolves);
            p.discard.clone_from(&task.discard);
            for b in &mut p.barriers {
                b.resource = g.resources[b.resource.0].id;
                b.alias = b.alias.map(|id| g.resources[id.0].id);
            }
        }
        let current = |&pass: &usize| {
            let (wgsl, grid) = g.tasks[pass].kernel()?;
            Some(ProducerSpec { pass, wgsl, grid })
        };
        Some(automatic::Selection {
            async_kernels: self.offload.iter().map(current).collect::<Option<_>>()?,
            primary: self.primary.iter().map(current).collect::<Option<_>>()?,
            plan,
        })
    }
}

#[derive(Default, Clone)]
pub(in crate::rdg) struct Routes(Arc<Mutex<VecDeque<Arc<Saved>>>>);
impl Routes {
    fn lookup(&self, key: &Key) -> Option<Arc<Saved>> {
        let mut cache = self.0.lock().ok()?;
        let i = cache.iter().position(|v| v.key == *key)?;
        let saved = cache.remove(i)?;
        cache.push_front(saved.clone());
        Some(saved)
    }
    #[cfg(test)]
    pub(super) fn select<'a>(
        &self,
        g: &'a FrameGraph,
        opt: Options,
    ) -> Result<automatic::Selection<'a>, String> {
        Ok(self.choose(g, opt, false)?.0)
    }
    pub(super) fn choose<'a>(
        &self,
        g: &'a FrameGraph,
        opt: Options,
        tune: bool,
    ) -> Result<(automatic::Selection<'a>, Option<tuning::Study>), String> {
        let started = capturing().then(std::time::Instant::now);
        let key = Key::new(g, opt);
        let (choice, bytes, cached, saved) = if let Some(key) = &key
            && let Some(saved) = self.lookup(key)
            && let Some(choice) = saved.template.bind(g)
        {
            (choice, saved.bytes, true, Some(saved))
        } else {
            let serial = if opt.optimize {
                g.compile_packed(false, None)?
            } else {
                g.compile(false)?
            };
            let cap = opt
                .budget
                .transient
                .unwrap_or(u64::MAX)
                .max(serial.allocated_bytes);
            let kernels = g.kernels().collect::<Vec<_>>();
            let parallel =
                (!kernels.is_empty() && opt.independent && opt.budget.compute > 0).then(|| {
                    g.compile_packed(true, Some(cap))
                        .unwrap_or_else(|_| serial.clone())
                });
            let choice = automatic::choose(
                g,
                &serial,
                parallel.as_ref(),
                &kernels,
                None,
                cap,
                opt.budget.compute,
            )?;
            let saved = if let Some(key) = key
                && let Some(template) = Template::new(&choice)
                && let Ok(mut cache) = self.0.lock()
            {
                let saved = Arc::new(Saved {
                    key,
                    template: Arc::new(template),
                    bytes: serial.allocated_bytes,
                    study: Default::default(),
                });
                cache.retain(|v| v.key != saved.key);
                cache.truncate(31);
                cache.push_front(saved.clone());
                Some(saved)
            } else {
                None
            };
            (choice, serial.allocated_bytes, false, saved)
        };
        if let Some(start) = started {
            let ns = start.elapsed().as_nanos() as u64;
            event(|| {
                serde_json::json!({"type":"queue_search","cached":cached,"elapsed_ns":ns,
                "candidates":g.kernels().map(|k|k.pass).collect::<Vec<_>>(),"serial_bytes":bytes,
                "chosen":choice.async_kernels.iter().map(|k|k.pass).collect::<Vec<_>>(),"selected_bytes":choice.plan.allocated_bytes,
                "transient_limit":opt.budget.transient,"compute_limit":opt.budget.compute,"total_limit":opt.budget.total,"independent":opt.independent})
            });
        }
        let study = saved.and_then(|s| {
            if !tune
                || !opt.optimize
                || !opt.independent
                || choice.async_kernels.is_empty()
                || !adaptive()
                || g.kernels()
                    .filter(|k| choice.plan.passes.iter().any(|p| p.index == k.pass))
                    .take(2)
                    .count()
                    < 2
                || choice
                    .plan
                    .passes
                    .iter()
                    .any(|p| g.tasks[p.index].program.is_none())
            {
                return None;
            }
            let (key, _) =
                automatic::identity(g, &choice.plan, &choice.async_kernels, &choice.primary);
            let mut entry = s.study.lock().ok()?;
            if let Some((prior, study)) = entry.as_ref()
                && *prior == key
            {
                return Some(study.clone());
            }
            let study = tuning::Study::new(key, opt, s.template.clone());
            *entry = Some((key, study.clone()));
            Some(study)
        });
        Ok((choice, study))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options() -> Options {
        Options {
            independent: false,
            optimize: true,
            budget: GraphBudget::with_compute(0),
        }
    }
    fn repeated(n: usize, revision: usize) -> Result<FrameGraph, String> {
        let mut g = FrameGraph::default();
        for i in 0..n {
            let scratch = g.resource(
                format!("scratch {i} generation {revision}"),
                Kind::Buffer { bytes: 256 },
                false,
            );
            g.upload_buffer(format!("upload {i}"), scratch, 0, vec![revision as u8; 256])?;
            g.read_buffer(format!("result {i} gen {revision}"), scratch, 0..64)?;
        }
        Ok(g)
    }

    #[test]
    fn rdg_repeated_routes_rebind_all_generations_and_reject_new_shapes() -> Result<(), String> {
        let cache = Routes::default();
        let a = repeated(6, 1)?;
        let first = cache.select(&a, options())?;
        let id = a.resources[0].id;
        let b = repeated(6, 2)?;
        let (next, trace) = capture(|| cache.select(&b, options()));
        assert!(
            trace
                .events
                .iter()
                .any(|e| e["type"] == "queue_search" && e["cached"] == true)
        );
        let next = next?;
        assert!(next.plan.lifetime(id).is_none());
        assert!(next.plan.lifetime(b.resources[0].id).is_some());
        let fresh = b.compile_packed(false, None)?;
        assert_eq!(next.plan.passes, fresh.passes);
        assert_eq!(next.plan.allocated_bytes, first.plan.allocated_bytes);
        assert!(
            next.plan
                .resources
                .iter()
                .flatten()
                .all(|l| l.name.ends_with("generation 2"))
        );
        assert!(
            next.plan
                .passes
                .iter()
                .flat_map(|p| &p.barriers)
                .any(|t| t.alias.is_some())
        );
        let mut foreign = b.clone();
        foreign.tasks[0].uses[0].resource = id;
        assert!(cache.select(&foreign, options()).is_err());
        let mut bad = b.clone();
        bad.tasks[0].name.clear();
        assert!(cache.select(&bad, options()).is_err());
        let mut changed = b.clone();
        changed.tasks[7].uses[0].range = 4..68;
        let (next, trace) = capture(|| cache.select(&changed, options()));
        assert!(
            trace
                .events
                .iter()
                .any(|e| e["type"] == "queue_search" && e["cached"] == false)
        );
        assert_eq!(
            next?.plan.passes,
            changed.compile_packed(false, None)?.passes
        );
        let mut dedicated = b.clone();
        dedicated.resources[1].dedicated = true;
        let other = cache.select(&dedicated, options())?;
        assert_eq!(
            other.plan.passes,
            dedicated.compile_packed(false, None)?.passes
        );
        assert_eq!(cache.0.lock().unwrap().len(), 3);
        Ok(())
    }

    #[test]
    fn rdg_cache_reuses_order_without_reusing_shader_source_or_grid() -> Result<(), String> {
        let cache = Routes::default();
        for i in 1..=2u32 {
            let mut g = FrameGraph::default();
            let dst = g.resource("out", Kind::Buffer { bytes: 16 }, false);
            let shader = format!(
                "@group(0) @binding(0) var<storage,read_write> out:array<u32>; @compute @workgroup_size(1) fn main(){{out[0]={i}u;}}"
            );
            g.storage_kernel("write", &shader, &[dst], [i, 1, 1])?;
            g.read_buffer("result", dst, 0..4)?;
            let selected = cache.select(&g, options())?;
            assert_eq!(selected.primary[0].wgsl, shader);
            assert_eq!(selected.primary[0].grid, Grid::Direct([i, 1, 1]));
        }
        assert_eq!(cache.0.lock().unwrap().len(), 1);
        Ok(())
    }
    #[test]
    #[cfg(not(target_family = "wasm"))]
    #[ignore = "requires a GPU"]
    fn rdg_fresh_generation_replays_uploads_and_replaces_shader_data() -> Result<(), String> {
        let r = crate::rdg::tests::renderer()?;
        for i in 1..=4u32 {
            let mut g = FrameGraph::default();
            let src = g.resource(format!("a{i}"), Kind::Buffer { bytes: 256 }, false);
            let dst = g.resource(format!("b{i}"), Kind::Buffer { bytes: 256 }, false);
            g.upload_buffer("update", src, 0, i.to_le_bytes().repeat(64))?;
            let shader=format!("@group(0) @binding(0) var<storage,read_write> out:array<u32>;
                @group(0) @binding(1) var<storage,read> input:array<u32>;
                @compute @workgroup_size(16) fn main(@builtin(global_invocation_id)v:vec3u){{out[v.x]=input[v.x]+{}u;}}",i*7);
            g.storage_kernel(format!("program {i}"), &shader, &[dst, src], [i, 1, 1])?;
            let done = g.read_buffer("result", dst, 0..256)?;
            let (frame, trace) =
                capture(|| r.submit_graph(&g, &[], GraphBudget::default(), QueuePolicy::Serial));
            let data = frame?.readback.ok_or("missing cached result")?.wait()?;
            for (j, word) in data[&done].chunks_exact(4).enumerate() {
                let expected = if j < (i * 16) as usize { 8 * i } else { 0 };
                assert_eq!(word, expected.to_le_bytes());
            }
            assert!(
                trace
                    .events
                    .iter()
                    .any(|e| e["type"] == "queue_search" && e["cached"] == (i > 1))
            );
        }
        Ok(())
    }

    #[test]
    #[ignore = "release mode CPU schedule timings"]
    fn rdg_benchmark_repeated_schedule() -> Result<(), String> {
        use std::{hint::black_box, time::Instant};
        for n in [8, 32, 128] {
            let graphs = (0..4)
                .map(|i| repeated(n, i))
                .collect::<Result<Vec<_>, _>>()?;
            let cache = Routes::default();
            let mut warm = Vec::new();
            let mut fresh = Vec::new();
            for round in 0..36 {
                let order = if round % 2 == 0 {
                    [false, true]
                } else {
                    [true, false]
                };
                let graph = &graphs[round % 4];
                for reused in order {
                    let start = Instant::now();
                    for _ in 0..8 {
                        if reused {
                            black_box(cache.select(black_box(graph), options())?.plan);
                        } else {
                            // Direct scheduling excludes any cost of filling the cache.
                            black_box(black_box(graph).compile_packed(false, None)?);
                        }
                    }
                    let elapsed = start.elapsed().as_nanos() as u64 / 8;
                    if round >= 6 {
                        if reused {
                            warm.push(elapsed)
                        } else {
                            fresh.push(elapsed)
                        }
                    }
                }
            }
            warm.sort_unstable();
            fresh.sort_unstable();
            println!(
                "schedule_cpu,passes={},samples={},fresh_p50_ns={},cached_p50_ns={},fresh_p95_ns={},cached_p95_ns={}",
                2 * n,
                warm.len(),
                fresh[14],
                warm[14],
                fresh[28],
                warm[28]
            );
        }
        Ok(())
    }
}
