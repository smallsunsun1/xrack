//! Rank legal compute forks by the work they could hide, then validate
//! the winner against the original dataflow and physical allocation limit.
//! GPU trials still compare complete submissions including copies and waits.
use super::*;
use std::cmp::Reverse;

impl FrameGraph {
    /// Enumerate kernels understood by the queue planner, in pass order.
    /// Reflected dispatches without a native translation run on the primary
    /// queue and are absent here. Device capabilities further limit overlap.
    pub fn kernels(&self) -> impl Iterator<Item = ProducerSpec<'_>> {
        self.tasks.iter().enumerate().filter_map(|(pass, task)| {
            let (wgsl, grid) = task.kernel()?;
            Some(ProducerSpec { pass, wgsl, grid })
        })
    }
    /// Register a managed kernel. Group zero contains one private writable
    /// storage array at binding zero and optional immutable storage inputs.
    /// Bindings are given in numeric order. Input/output access comes from WGSL.
    pub fn storage_kernel(
        &mut self,
        name: impl Into<String>,
        wgsl: &str,
        bindings: &[Resource],
        groups: [u32; 3],
    ) -> Result<usize, String> {
        self.register_kernel(name, wgsl, bindings, groups, None)
    }

    pub(in crate::rdg) fn register_kernel(
        &mut self,
        name: impl Into<String>,
        wgsl: &str,
        bindings: &[Resource],
        groups: [u32; 3],
        _filter: Option<&str>,
    ) -> Result<usize, String> {
        let module =
            wgpu::naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
        let shader = ShaderInterface::reflect(&module)?;
        let entry = shader.entry("main")?;
        if groups.contains(&0)
            || bindings.is_empty()
            || entry.stage != wgpu::naga::ShaderStage::Compute
            || bindings.len() != entry.bindings.len()
            || entry.bindings.iter().enumerate().any(|(i, b)| {
                b.group != 0
                    || b.binding as usize != i
                    || b.kind != BindingKind::Buffer
                    || if i == 0 {
                        !matches!(
                            b.access,
                            Some(Access::StorageWrite | Access::StorageReadWrite)
                        )
                    } else {
                        b.access != Some(Access::StorageRead)
                    }
            })
        {
            return Err("expected one private storage output followed by storage reads".into());
        }
        for (i, &id) in bindings.iter().enumerate() {
            let desc = self
                .resources
                .get(id.0)
                .filter(|d| d.id == id)
                .ok_or("foreign kernel binding")?;
            if desc.sized_binding || (i == 0 && desc.imported) || (i != 0 && id == bindings[0]) {
                return Err("expected distinct full storage bindings and a private output".into());
            }
        }
        let pass = self.reflected(
            name,
            entry,
            |b| bindings.get(b.binding as usize).copied(),
            &[],
            false,
        )?;
        self.tasks[pass].program = Some(Program::Compute {
            wgsl: wgsl.into(),
            groups,
            #[cfg(xrg_live)]
            filter: _filter
                .and_then(|source| crate::rdg::filter_fusion::Source::inspect(&module, source)),
        });
        Ok(pass)
    }
}

/// Ignore allocation identities, which change on every graph construction.
/// Include only live tasks, their resource descriptions and actual placement.
pub(in crate::rdg) fn identity(
    graph: &FrameGraph,
    plan: &Plan,
    programs: &[ProducerSpec<'_>],
    primary: &[ProducerSpec<'_>],
) -> (u64, bool) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let manual = programs
        .iter()
        .chain(primary)
        .map(|spec| (spec.pass, spec))
        .collect::<BTreeMap<_, _>>();
    let mut key = DefaultHasher::new();
    let mut complete = true;
    for p in &plan.passes {
        let t = &graph.tasks[p.index];
        (
            p.index,
            p.name.as_str(),
            p.pipe as u8,
            p.on_compute,
            t.async_eligible,
            t.keep,
            &p.dependencies,
            &p.waits,
        )
            .hash(&mut key);
        if let Some(kernel) = manual.get(&p.index) {
            kernel.wgsl.hash(&mut key);
            match kernel.grid {
                Grid::Direct(groups) => (0u8, groups).hash(&mut key),
                Grid::Indirect { buffer, offset } => (1u8, buffer.0, offset).hash(&mut key),
            }
            if matches!(t.program, Some(Program::Shader(_))) {
                t.program.hash(&mut key);
            }
        } else {
            complete &= t.program.is_some();
            t.program.hash(&mut key);
        }
        for binding in &p.uses {
            let r = &graph.resources[binding.resource.0];
            (
                r.id.0,
                r.kind,
                r.imported,
                r.exported,
                r.dedicated,
                r.sized_binding,
                &binding.range,
                binding.access as u8,
            )
                .hash(&mut key);
        }
        p.discard
            .iter()
            .map(|r| r.0)
            .collect::<Vec<_>>()
            .hash(&mut key);
        p.resolves
            .iter()
            .map(|(a, b)| (a.0, b.0))
            .collect::<Vec<_>>()
            .hash(&mut key);
    }
    for life in plan.resources.iter().flatten() {
        (life.id.0, life.slot, life.first, life.last).hash(&mut key);
    }
    (key.finish(), complete)
}

/// A legal frontier can overlap graphics from its fork until the earliest
/// consumer of each output. Estimates are based on measured pass medians
/// when present. Equal unit weights keep the cold policy deterministic.
fn benefit(
    passes: &[Scheduled],
    scheduled: &BTreeSet<usize>,
    times: Option<&[u64]>,
    boundary_join: bool,
) -> Option<u64> {
    let mut clocks = BTreeMap::new();
    let mut total = 0u64;
    let mut graphics = 0u64;
    let mut compute = 0u64;
    let mut count = 0;
    let mut window = false;
    let mut joined = false;
    let mut work = false;
    for p in passes {
        let t = times.and_then(|v| v.get(p.index)).copied().unwrap_or(1);
        total = total.checked_add(t)?;
        if scheduled.contains(&p.index) {
            if count == 0 {
                compute = graphics;
            }
            if joined || window {
                return None;
            }
            compute = compute.checked_add(t)?;
            clocks.insert(p.index, compute);
            count += 1;
        } else {
            let mut barrier = 0;
            for &from in &p.dependencies {
                if let Some(&time) = clocks.get(&from) {
                    barrier = barrier.max(time);
                }
            }
            if barrier > 0 {
                if !work {
                    return None;
                }
                joined = true;
                graphics = graphics.max(barrier);
            }
            if count > 0 {
                window = true;
                work |= p.pipe == Pipe::Graphics;
            }
            graphics = graphics.checked_add(t)?;
        }
    }
    if count != scheduled.len() || (!joined && !boundary_join) || !work {
        return None;
    }
    total.checked_sub(graphics.max(compute)).filter(|&v| v != 0)
}

#[derive(Clone, Copy, Default)]
struct Cost {
    hidden: u64,
    transfer: u64,
    private: u64,
    regions: u64,
    payload: u64,
}
impl Cost {
    fn measure(
        graph: &FrameGraph,
        plan: &Plan,
        programs: &[ProducerSpec<'_>],
        times: Option<&[u64]>,
    ) -> Option<Self> {
        let regions = schedule::Fork::windows(graph, plan, programs).ok()?;
        let private = schedule::Scratch::new(graph, &regions).ok()?.bytes;
        let mut hidden = 0u64;
        let mut transfer = 0u64;
        for (i, region) in regions.iter().enumerate() {
            let end = regions
                .get(i + 1)
                .map_or(plan.passes.len(), schedule::Fork::upload_at);
            let live = plan.passes[region.start..region.end]
                .iter()
                .map(|p| p.index)
                .collect();
            hidden = hidden.checked_add(benefit(
                &plan.passes[region.start..end],
                &live,
                times,
                region.boundary_joins != 0
                    || region
                        .joins
                        .last()
                        .is_some_and(|(at, _)| *at == plan.passes.len()),
            )?)?;
            transfer = transfer
                .checked_add(region.upload_bytes)?
                .checked_add(region.return_bytes.checked_sub(region.direct_bytes)?)?;
        }
        Some(Self {
            hidden,
            transfer,
            private,
            regions: regions.len() as u64,
            payload: plan.allocated_bytes,
        })
    }
    fn preferred(self, old: Self, limit: u64) -> bool {
        policy::prefer_queue_plan(
            old.hidden,
            old.transfer,
            old.private,
            old.regions,
            old.payload,
            self.hidden,
            self.transfer,
            self.private,
            self.regions,
            self.payload,
            limit,
        )
    }
}

// A later producer may need an intermediate value written by a primary
// consumer of an earlier one. Test disjoint intervals in both available
// legal orders. Never move an explicit task or borrow a still-live version.
fn series<'a>(
    graph: &FrameGraph,
    versions: &Versions,
    base: &Plan,
    registry: &BTreeMap<usize, ProducerSpec<'a>>,
    limit: u64,
    staging: u64,
    mut offer: impl FnMut(Vec<ProducerSpec<'a>>, Plan),
) {
    if registry.len() < 2 {
        return;
    }
    let all = registry.keys().copied().collect();
    let order = schedule::delayed_stores(graph, base, &all)
        .iter()
        .map(|p| p.index)
        .collect::<Vec<_>>();
    let Ok(plan) = schedule::place_order(graph, versions, base, &[], &order, false, limit) else {
        return;
    };
    let groups = schedule::groups(&plan, registry);
    if groups.len() < 2 {
        return;
    }
    let mut choices = Vec::new();
    for group in groups.into_iter().take(128) {
        if let Ok(f) = schedule::Fork::inspect(graph, &plan, &group)
            && f.bytes <= staging
        {
            choices.push((f, group));
        }
    }
    if choices.len() < 2 {
        return;
    }
    // Also try adjoining windows whose consumers cross a later fork.
    // Window construction inserts the early return before that fork.
    if choices.windows(2).any(|pair| {
        pair[0]
            .0
            .joins
            .last()
            .is_some_and(|(at, _)| *at >= pair[1].0.upload_at())
    }) {
        let items = choices
            .iter()
            .flat_map(|(_, group)| group.iter().copied())
            .collect::<Vec<_>>();
        if let Ok(proposal) =
            schedule::place_order(graph, versions, base, &items, &order, true, limit)
        {
            offer(items, proposal);
        }
    }
    // Enumerate maximal legal chains from both ends. Rebuild the queue
    // clocks and slot assignment for the entire graph before ranking one.
    for rev in [false, true] {
        let mut regions = Vec::new();
        let mut items = Vec::new();
        let mut earliest = 0;
        let mut latest = plan.passes.len();
        for pos in 0..choices.len() {
            let (r, group) = &choices[if rev { choices.len() - 1 - pos } else { pos }];
            let Some(&(join, _)) = r.joins.last() else {
                continue;
            };
            if (join >= latest && latest < plan.passes.len()) || r.upload_at() < earliest {
                continue;
            }
            regions.push(r.clone());
            if !schedule::Scratch::new(graph, &regions).is_ok_and(|v| v.bytes <= staging) {
                regions.pop();
                continue;
            }
            items.extend_from_slice(group);
            if rev {
                latest = r.upload_at()
            } else {
                earliest = join + 1
            }
        }
        if regions.len() >= 2
            && let Ok(next) =
                schedule::place_order(graph, versions, base, &items, &order, true, limit)
        {
            offer(items, next);
        }
    }
}

/// Keep one winner per contiguous slice. XRG orders valid costs
/// lexicographically, so reducing in source order also preserves its
/// first-candidate tie break. At most one retained plan per worker.
struct Winner {
    cost: Cost,
    index: usize,
    plan: Plan,
}
struct Search<'a> {
    graph: &'a FrameGraph,
    base: &'a Plan,
    limit: u64,
    staging: u64,
    times: Option<&'a [u64]>,
}
impl Search<'_> {
    fn width(&self, count: usize) -> usize {
        #[cfg(target_family = "wasm")]
        {
            let _ = count;
            1
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let wanted =
                policy::queue_setup_width(self.base.passes.len() as u64, count as u64) as usize;
            if wanted <= 1 || std::env::var("XRACK_RDG_PARALLEL").as_deref() == Ok("0") {
                return 1;
            }
            workers::pool().map_or(1, |p| wanted.min(1 + p.current_num_threads()))
        }
    }
    fn best(
        &self,
        versions: &Versions,
        candidates: &[Vec<ProducerSpec<'_>>],
        width: usize,
    ) -> Result<Option<Winner>, String> {
        let n = candidates.len();
        if n == 0 {
            return Ok(None);
        }
        let count = width.clamp(1, n);
        let block = |i: usize| n * i / count..n * (i + 1) / count;
        #[cfg(not(target_family = "wasm"))]
        let trace = capturing()
            .then(|| workers::Timeline::new(std::time::Instant::now(), count))
            .flatten();
        let evaluate = |i: usize| -> Result<Option<Winner>, String> {
            #[cfg(not(target_family = "wasm"))]
            let _span = trace.as_ref().map(|t| t.begin(i));
            let mut best: Option<Winner> = None;
            for index in block(i) {
                let items = &candidates[index];
                let Ok(plan) =
                    schedule::lift(self.graph, versions, self.base, items, true, self.limit)
                else {
                    continue;
                };
                let Some(cost) = Cost::measure(self.graph, &plan, items, self.times) else {
                    continue;
                };
                if cost.preferred(
                    best.as_ref().map_or_else(Cost::default, |p| p.cost),
                    self.staging,
                ) {
                    best = Some(Winner { index, plan, cost });
                }
            }
            Ok(best)
        };
        let choice = if count == 1 {
            evaluate(0)?
        } else {
            #[cfg(not(target_family = "wasm"))]
            let winners = workers::prepare_parallel(count, evaluate)?;
            #[cfg(target_family = "wasm")]
            let winners = (0..count)
                .map(evaluate)
                .collect::<Result<Vec<_>, String>>()?;
            winners.into_iter().flatten().reduce(|a, b| {
                if b.cost.preferred(a.cost, self.staging) {
                    b
                } else {
                    a
                }
            })
        };
        #[cfg(not(target_family = "wasm"))]
        if let Some(t) = trace {
            t.report(
                "preparation",
                "queue candidates",
                |i| [block(i).start, block(i).end],
                &[],
            );
        }
        Ok(choice)
    }
}

pub(in crate::rdg) struct Selection<'a> {
    pub async_kernels: Vec<ProducerSpec<'a>>,
    pub primary: Vec<ProducerSpec<'a>>,
    pub plan: Plan,
}
pub(in crate::rdg) fn choose<'a>(
    graph: &FrameGraph,
    serial: &Plan,
    parallel: Option<&Plan>,
    programs: &[ProducerSpec<'a>],
    times: Option<&[u64]>,
    limit: u64,
    staging: u64,
) -> Result<Selection<'a>, String> {
    ranked(
        graph,
        serial,
        parallel,
        programs,
        times,
        limit,
        staging,
        &[],
    )
}

fn ranked<'a>(
    graph: &FrameGraph,
    serial: &Plan,
    parallel: Option<&Plan>,
    programs: &[ProducerSpec<'a>],
    times: Option<&[u64]>,
    limit: u64,
    staging: u64,
    excluded: &[BTreeSet<usize>],
) -> Result<Selection<'a>, String> {
    let mut live = Vec::new();
    let mut seen = BTreeSet::new();
    let positions = serial
        .passes
        .iter()
        .map(|p| p.index)
        .collect::<BTreeSet<_>>();
    for &program in programs {
        let p = graph
            .tasks
            .get(program.pass)
            .ok_or("unknown managed pass")?;
        if p.pipe != Pipe::Compute || !seen.insert(program.pass) {
            return Err("invalid managed pass catalogue".into());
        }
        if positions.contains(&program.pass) {
            live.push(program);
        }
    }
    let mut best = Cost::default();
    let mut selected = BTreeSet::new();
    let mut chosen = Vec::new();
    let mut best_plan = serial.clone();
    if let Some(plan) = parallel
        && !live.is_empty()
    {
        let versions = graph.versions()?;
        let stages = plan
            .passes
            .iter()
            .map(|p| (p.index, p))
            .collect::<BTreeMap<_, _>>();
        let registry = live
            .iter()
            .map(|&p| (p.pass, p))
            .collect::<BTreeMap<_, _>>();
        let mut offer = |items: Vec<ProducerSpec<'a>>, proposed: Plan| {
            if !excluded
                .iter()
                .any(|set| set.len() == items.len() && items.iter().all(|k| set.contains(&k.pass)))
                && let Some(score) = Cost::measure(graph, &proposed, &items, times)
                && score.preferred(best, staging)
            {
                best = score;
                selected = items.iter().map(|k| k.pass).collect();
                chosen = items;
                best_plan = proposed;
            }
        };
        series(
            graph, &versions, serial, &registry, limit, staging, &mut offer,
        );
        if !serial
            .passes
            .iter()
            .map(|p| p.index)
            .eq(plan.passes.iter().map(|p| p.index))
        {
            series(
                graph, &versions, plan, &registry, limit, staging, &mut offer,
            );
        }
        let mut trials = Vec::new();
        // Stop building ancestor closures once the trial budget is exhausted.
        // The first trial still considers the entire linked region, regardless of size.
        let mut candidates = BTreeSet::new();
        let mut consider = |ids: BTreeSet<usize>| {
            if !ids.is_empty() && !excluded.contains(&ids) && candidates.insert(ids.clone()) {
                trials.push(
                    ids.iter()
                        .filter_map(|i| registry.get(i).copied())
                        .collect::<Vec<_>>(),
                );
            }
            candidates.len() >= 128
        };
        consider(registry.keys().copied().collect());
        let mut options = Vec::new();
        for &program in &live {
            let task = &graph.tasks[program.pass];
            let mut counted = BTreeSet::new();
            let Some(bytes) = task
                .uses
                .iter()
                .filter(|u| counted.insert((schedule::ViewKey::of(u), u.range.end)))
                .try_fold(0u64, |n, u| {
                    let slice = schedule::Slice::new(graph.resources[u.resource.0].kind, u)?;
                    n.checked_add(slice.kind.bytes())
                })
            else {
                continue;
            };
            if bytes > staging || !stages.contains_key(&program.pass) {
                continue;
            }
            let cost = times
                .and_then(|t| t.get(program.pass))
                .copied()
                .unwrap_or(1);
            options.push((Reverse(cost), bytes, program.pass));
        }
        options.sort_unstable();
        let mut roots = BTreeSet::new();
        let mut capacity = staging;
        for (_, bytes, id) in options {
            if consider(BTreeSet::from([id])) {
                break;
            }
            let task = &graph.tasks[id];
            if matches!(task.uses.as_slice(),[u] if u.access==Access::StorageWrite)
                && task.dependencies.is_empty()
                && bytes <= capacity
            {
                capacity -= bytes;
                roots.insert(id);
                if roots.len() > 1 && consider(roots.clone()) {
                    break;
                }
            } else {
                let mut closure = BTreeSet::new();
                let mut queue = vec![id];
                while let Some(next) = queue.pop() {
                    if !registry.contains_key(&next) || !closure.insert(next) {
                        continue;
                    }
                    if let Some(p) = stages.get(&next) {
                        queue.extend(p.dependencies.iter().copied());
                    }
                }
                if closure.len() > 1 && consider(closure) {
                    break;
                }
            }
        }
        let search = Search {
            graph,
            base: plan,
            limit,
            staging,
            times,
        };
        if let Some(winner) = search.best(&versions, &trials, search.width(trials.len()))?
            && winner.cost.preferred(best, staging)
        {
            chosen = std::mem::take(&mut trials[winner.index]);
            selected = chosen.iter().map(|p| p.pass).collect();
            best_plan = winner.plan;
        }
    }
    // General shaders already have a primary executable in Programs.
    live.retain(|k| {
        !selected.contains(&k.pass)
            && !matches!(graph.tasks[k.pass].program, Some(Program::Shader(_)))
    });
    Ok(Selection {
        async_kernels: chosen,
        primary: live,
        plan: best_plan,
    })
}
/// Compile contenders only after every live task has an independent measured
/// duration. A candidate is still subject to the target's full memory, binding
/// and fork constraints. The GPU compares the complete submissions afterwards.
pub(super) fn contenders(
    g: &FrameGraph,
    ns: &[u64],
    options: routes::Options,
    seed: &routes::Template,
) -> Result<Vec<routes::Template>, String> {
    let limit = options.budget.transient.unwrap_or(u64::MAX);
    // A below-resolution transfer contributes no measured overlap.
    // Keep the verified topology when a full latency profile is unavailable.
    let complete = seed
        .plan
        .passes
        .iter()
        .all(|p| ns.get(p.index).is_some_and(|&n| n != 0));
    let compile = |parallel| {
        if complete {
            g.compile_inner(parallel, true, Some((ns, limit)))
        } else {
            g.compile_packed(parallel, Some(limit))
        }
    };
    let serial = compile(false)?;
    let parallel = compile(true).unwrap_or_else(|_| serial.clone());
    let kernels = g.kernels().collect::<Vec<_>>();
    let mut excluded = vec![seed.offload.iter().copied().collect()];
    let mut result = Vec::new();
    for _ in 0..2 {
        let selection = ranked(
            g,
            &serial,
            Some(&parallel),
            &kernels,
            Some(ns),
            limit,
            options.budget.compute,
            &excluded,
        )?;
        if selection.async_kernels.is_empty() {
            break;
        }
        let Some(next) = routes::Template::new(&selection) else {
            break;
        };
        excluded.push(next.offload.iter().copied().collect());
        result.push(next);
    }
    Ok(result)
}

#[test]
fn rdg_auto_fork_uses_measured_costs_and_fits_staging() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let a = g.resource("a", Kind::Buffer { bytes: 256 }, false);
    let b = g.resource("b", Kind::Buffer { bytes: 512 }, false);
    let shader = "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(1) fn main(){v[0]=2u;}";
    g.storage_kernel("a", shader, &[a], [1; 3])?;
    g.storage_kernel("b", shader, &[b], [1; 3])?;
    g.pass("independent", Pipe::Graphics, [], true);
    g.pass(
        "join",
        Pipe::Graphics,
        [a.all(Access::StorageRead), b.all(Access::StorageRead)],
        true,
    );
    let [x, y] = g.kernels().collect::<Vec<_>>()[..] else {
        return Err("missing test kernels".into());
    };
    let s = g.compile(false)?;
    let p = g.compile(true)?;
    let select = |budget, times: &[u64]| -> Result<Vec<usize>, String> {
        Ok(
            choose(&g, &s, Some(&p), &[y, x], Some(times), u64::MAX, budget)?
                .async_kernels
                .into_iter()
                .map(|k| k.pass)
                .collect(),
        )
    };
    assert!(select(255, &[5, 20, 50, 1])?.is_empty());
    assert_eq!(select(256, &[5, 20, 50, 1])?, [x.pass]);
    assert_eq!(select(512, &[5, 20, 50, 1])?, [y.pass]);
    assert_eq!(select(512, &[50, 5, 50, 1])?, [x.pass]);
    let mut both = select(768, &[5, 20, 50, 1])?;
    both.sort_unstable();
    assert_eq!(both, [x.pass, y.pass]);
    assert!(choose(&g, &s, None, &[y, y], None, u64::MAX, 0).is_err());
    let mut no_window = FrameGraph::default();
    let out = no_window.resource("one", Kind::Buffer { bytes: 256 }, false);
    no_window.storage_kernel("one", shader, &[out], [1; 3])?;
    no_window.pass(
        "immediate",
        Pipe::Graphics,
        [out.all(Access::StorageRead)],
        true,
    );
    let source = no_window.kernels().next().ok_or("missing kernel")?;
    let plan = no_window.compile(true)?;
    let decision = choose(
        &no_window,
        &no_window.compile(false)?,
        Some(&plan),
        &[source],
        None,
        u64::MAX,
        256,
    )?;
    assert!(decision.async_kernels.is_empty());
    assert_eq!(decision.primary[0].pass, source.pass);
    Ok(())
}

#[cfg(test)]
fn many_roots(n: usize) -> Result<FrameGraph, String> {
    let mut g = FrameGraph::default();
    let mut results = Vec::new();
    for i in 0..n {
        let out = g.resource(format!("record {i}"), Kind::Buffer { bytes: 256 }, false);
        g.storage_kernel(format!("producer {i}"),"@group(0) @binding(0) var<storage,read_write> dst:array<u32>; @compute @workgroup_size(1) fn main(){dst[0]=1u;}",&[out],[1;3])?;
        results.push(out.all(Access::StorageRead));
    }
    for i in 0..n {
        g.pass(format!("parallel work {i}"), Pipe::Graphics, [], true);
    }
    g.pass("join all", Pipe::Graphics, results, true);
    Ok(g)
}

#[cfg(test)]
fn sets<'a>(g: &'a FrameGraph) -> Vec<Vec<ProducerSpec<'a>>> {
    let list = g.kernels().collect::<Vec<_>>();
    let mut all = list.iter().map(|k| vec![*k]).collect::<Vec<_>>();
    for i in 2..=list.len() {
        all.push(list[..i].to_vec())
    }
    all
}
#[test]
fn rdg_parallel_candidate_search_preserves_plan_ties_and_hard_limits() -> Result<(), String> {
    let g = many_roots(16)?;
    let plan = g.compile(true)?;
    let sets = sets(&g);
    for budget in [0, 256, 256 * 7, 256 * 16] {
        let search = Search {
            graph: &g,
            base: &plan,
            limit: u64::MAX,
            staging: budget,
            times: None,
        };
        let serial = search.best(&g.versions()?, &sets, 1)?;
        if budget == 256 {
            assert_eq!(serial.as_ref().unwrap().index, 0);
        }
        for width in [2, 4, 8] {
            let other = search.best(&g.versions()?, &sets, width)?;
            assert_eq!(
                serial.as_ref().map(|v| v.index),
                other.as_ref().map(|v| v.index)
            );
            if let (Some(a), Some(b)) = (&serial, other) {
                assert_eq!(a.plan.passes, b.plan.passes);
                assert_eq!(a.plan.slots, b.plan.slots);
                assert_eq!(a.plan.allocated_bytes, b.plan.allocated_bytes);
                assert!(b.cost.private <= budget);
            }
        }
    }
    Ok(())
}
#[test]
#[ignore = "requires release build"]
fn rdg_benchmark_cold_queue_search() -> Result<(), String> {
    use std::time::Instant;
    for n in [8, 16, 32, 64] {
        let g = many_roots(n)?;
        let base = g.compile(true)?;
        let search = Search {
            graph: &g,
            base: &base,
            limit: u64::MAX,
            staging: u64::MAX,
            times: None,
        };
        let choices = sets(&g);
        let width = search.width(choices.len());
        let mut costs = [Vec::new(), Vec::new()];
        for round in 0..22 {
            for arm in [round % 2, 1 - round % 2] {
                let start = Instant::now();
                let selected = search
                    .best(&g.versions()?, &choices, if arm == 0 { 1 } else { width })?
                    .ok_or("no legal candidate")?;
                let ns = start.elapsed().as_nanos();
                assert_eq!(choices[selected.index].len(), n);
                if round >= 4 {
                    costs[arm].push(ns);
                }
            }
        }
        for items in &mut costs {
            items.sort_unstable();
        }
        println!(
            "queue_search,passes={},trials={},width={width},serial_ns={},selected_ns={},serial_tail_ns={},selected_tail_ns={}",
            base.passes.len(),
            choices.len(),
            costs[0][8],
            costs[1][8],
            costs[0][16],
            costs[1][16]
        );
    }
    Ok(())
}
