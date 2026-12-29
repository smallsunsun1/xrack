//! Rank legal compute forks by the work they could hide, then validate
//! the winner against the original dataflow and physical allocation limit.
//! GPU trials still compare complete submissions including copies and waits.
use super::*;
use std::cmp::Reverse;

impl FrameGraph {
    /// Register a managed kernel. Group zero contains one private writable
    /// storage array at binding zero and optional immutable storage inputs.
    /// Bindings are given in numeric order. Input/output access comes from WGSL.
    pub fn storage_kernel<'a>(
        &mut self,
        name: impl Into<String>,
        wgsl: &'a str,
        bindings: &[Resource],
        groups: [u32; 3],
    ) -> Result<ProducerSpec<'a>, String> {
        let shader = ShaderInterface::wgsl(wgsl)?;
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
        Ok(ProducerSpec { pass, wgsl, groups })
    }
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
    let mut seen = BTreeSet::new();
    let mut live = Vec::new();
    let mut options = Vec::new();
    for &program in programs {
        let p = graph
            .tasks
            .get(program.pass)
            .ok_or("unknown managed pass")?;
        if p.pipe != Pipe::Compute || !seen.insert(program.pass) {
            return Err("invalid managed pass catalogue".into());
        }
        if !serial.passes.iter().any(|t| t.index == program.pass) {
            continue;
        }
        live.push(program);
        let Some(plan) = parallel else { continue };
        if !plan.passes.iter().any(|t| t.waits.contains(&program.pass)) {
            continue;
        }
        let bytes = p
            .uses
            .iter()
            .try_fold(0u64, |sum, u| {
                sum.checked_add(graph.resources[u.resource.0].kind.bytes())
            })
            .ok_or("compute staging size overflow")?;
        if bytes > staging {
            continue;
        }
        let cost = times
            .and_then(|t| t.get(program.pass))
            .copied()
            .unwrap_or(1);
        options.push((Reverse(cost), bytes, program));
    }
    options.sort_by_key(|&(cost, bytes, p)| (cost, bytes, p.pass));
    let mut best = None;
    let mut selected = BTreeSet::new();
    let mut chosen = Vec::new();
    let mut best_plan = serial.clone();
    if let Some(plan) = parallel {
        let mut roots = Vec::new();
        let mut capacity = staging;
        let mut consider = |items: &[ProducerSpec<'a>], bytes: u64| {
            let Ok(proposed) = super::schedule::lift(graph, plan, items, true, limit) else {
                return;
            };
            let ids = items.iter().map(|p| p.pass).collect::<BTreeSet<_>>();
            if !ids
                .iter()
                .all(|id| proposed.passes.iter().any(|p| p.waits.contains(id)))
            {
                return;
            }
            let Some(saving) = benefit(&proposed, &ids, times) else {
                return;
            };
            let score = (saving, Reverse(bytes), Reverse(proposed.allocated_bytes));
            if best.is_none_or(|old| score > old) {
                best = Some(score);
                selected = ids;
                chosen = items.to_vec();
                best_plan = proposed;
            }
        };
        for (_, bytes, spec) in options {
            consider(&[spec], bytes);
            let task = &graph.tasks[spec.pass];
            if matches!(task.uses.as_slice(),[u] if u.access==Access::StorageWrite)
                && task.dependencies.is_empty()
                && bytes <= capacity
            {
                roots.push(spec);
                capacity -= bytes;
                if roots.len() > 1 {
                    consider(&roots, staging - capacity);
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
    let x = g.storage_kernel("a", shader, &[a], [1; 3])?;
    let y = g.storage_kernel("b", shader, &[b], [1; 3])?;
    g.pass("independent", Pipe::Graphics, [], true);
    g.pass(
        "join",
        Pipe::Graphics,
        [a.all(Access::StorageRead), b.all(Access::StorageRead)],
        true,
    );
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
    let source = no_window.storage_kernel("one", shader, &[out], [1; 3])?;
    no_window.pass(
        "immediate",
        Pipe::Graphics,
        [out.all(Access::StorageRead)],
        true,
    );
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
