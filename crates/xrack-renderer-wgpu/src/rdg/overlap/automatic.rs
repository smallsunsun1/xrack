//! Rank legal compute forks by the work they could hide, then validate
//! the winner against the original dataflow and physical allocation limit.
//! GPU trials still compare complete submissions including copies and waits.
use super::*;
use std::cmp::Reverse;

impl FrameGraph {
    /// Enumerate the kernels in declaration order with this graph's pass IDs.
    pub fn kernels(&self) -> impl Iterator<Item = ProducerSpec<'_>> {
        self.tasks.iter().enumerate().filter_map(|(pass, task)| {
            let (wgsl, groups) = task.kernel()?;
            Some(ProducerSpec { pass, wgsl, groups })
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
            (kernel.wgsl, kernel.groups).hash(&mut key);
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
fn benefit(plan: &Plan, scheduled: &BTreeSet<usize>, times: Option<&[u64]>) -> Option<u64> {
    let mut clocks = BTreeMap::new();
    let mut total = 0u64;
    let mut graphics = 0u64;
    let mut compute = 0u64;
    let mut count = 0;
    let mut window = false;
    let mut joined = false;
    let mut work = false;
    for p in &plan.passes {
        let t = times
            .and_then(|v| v.get(p.index))
            .copied()
            .unwrap_or(1)
            .max(1);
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
    if count != scheduled.len() || !joined || !work {
        return None;
    }
    total.checked_sub(graphics.max(compute)).filter(|&v| v != 0)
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
    let mut best = None;
    let mut selected = BTreeSet::new();
    let mut chosen = Vec::new();
    let mut best_plan = serial.clone();
    if let Some(plan) = parallel {
        let stages = plan
            .passes
            .iter()
            .map(|p| (p.index, p))
            .collect::<BTreeMap<_, _>>();
        let registry = live
            .iter()
            .map(|&p| (p.pass, p))
            .collect::<BTreeMap<_, _>>();
        let mut evaluate = |ids: BTreeSet<usize>| {
            let items = ids
                .iter()
                .filter_map(|i| registry.get(i).copied())
                .collect::<Vec<_>>();
            let Ok(proposed) = super::schedule::lift(graph, plan, &items, true, limit) else {
                return;
            };
            let Ok(region) = super::schedule::Fork::inspect(graph, &proposed, &items) else {
                return;
            };
            if region.bytes > staging {
                return;
            }
            let Some(saving) = benefit(&proposed, &ids, times) else {
                return;
            };
            let transfers = region
                .upload_bytes
                .saturating_add(region.return_bytes - region.direct_bytes);
            let score = (
                saving,
                Reverse(transfers),
                Reverse(region.bytes),
                Reverse(proposed.allocated_bytes),
            );
            if best.is_none_or(|old| score > old) {
                best = Some(score);
                selected = ids;
                chosen = items;
                best_plan = proposed;
            }
        };
        // Stop building ancestor closures once the trial budget is exhausted.
        // The first trial still considers the entire linked region, regardless of size.
        let mut candidates = BTreeSet::new();
        let mut consider = |ids: BTreeSet<usize>| {
            if !ids.is_empty() && candidates.insert(ids.clone()) {
                evaluate(ids);
            }
            candidates.len() >= 128
        };
        consider(registry.keys().copied().collect());
        let mut options = Vec::new();
        for &program in &live {
            let task = &graph.tasks[program.pass];
            let bytes = task
                .uses
                .iter()
                .map(|u| u.resource)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .try_fold(0u64, |n, id| {
                    n.checked_add(graph.resources[id.0].kind.bytes())
                })
                .ok_or("compute staging size overflow")?;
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
    }
    live.retain(|k| !selected.contains(&k.pass));
    Ok(Selection {
        async_kernels: chosen,
        primary: live,
        plan: best_plan,
    })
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
