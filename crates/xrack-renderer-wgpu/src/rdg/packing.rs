//! Memory scheduling for a live, versioned pass graph. All estimates here
//! only rank candidates. FrameGraph::place validates each chosen ordering and
//! computes the actual slot layout including queue synchronization.
use super::*;

#[derive(Clone)]
pub(super) struct Retirement {
    before: [usize; 2],
    last: [usize; 2],
}
impl Retirement {
    pub(super) fn precedes(&self, next: &Self) -> bool {
        self.last.iter().zip(next.before).all(|(&a, b)| a <= b)
    }
}

#[derive(Clone)]
struct Candidate {
    done: u64,
    path: Vec<usize>,
    free: Vec<usize>,
    bytes: u64,
    resident: u64,
    integral: u128,
}
struct Allocation {
    class: usize,
    size: u64,
    users: u64,
    export: bool,
}
impl FrameGraph {
    // The arena gives each resource used in one pass a separate backing
    // allocation. All exported resources are also live together at exit.
    // These are order-independent lower bounds per descriptor class. Classes
    // cannot alias, so the sum of their separate maxima is also a bound.
    pub(super) fn storage_floor(&self, plan: &Plan) -> u64 {
        let mut maximum = std::collections::HashMap::<Kind, u64>::new();
        let mut simultaneous = std::collections::HashMap::<Kind, u64>::new();
        let mut seen = vec![false; self.resources.len()];
        let mut binding_floor = 0u64;
        for p in &plan.passes {
            simultaneous.clear();
            let mut bound = 0u64;
            for u in &self.tasks[p.index].uses {
                let id = u.resource.0;
                let r = &self.resources[id];
                if !r.imported && r.kind != Kind::Token && !std::mem::replace(&mut seen[id], true) {
                    if r.sized_binding {
                        bound = bound.saturating_add(r.kind.bytes());
                        continue;
                    }
                    let n = simultaneous.entry(r.kind).or_default();
                    *n += 1;
                    let m = maximum.entry(r.kind).or_default();
                    *m = (*m).max(*n);
                }
            }
            binding_floor = binding_floor.max(bound);
            for u in &self.tasks[p.index].uses {
                seen[u.resource.0] = false;
            }
        }
        simultaneous.clear();
        for r in &self.resources {
            if r.exported && !r.imported && r.kind != Kind::Token {
                *simultaneous.entry(r.kind).or_default() += 1;
            }
        }
        maximum
            .into_iter()
            .map(|(kind, m)| kind.bytes() * m.max(simultaneous.get(&kind).copied().unwrap_or(0)))
            .fold(binding_floor, u64::saturating_add)
    }

    /// One vector component per actual queue. A wait imports everything the
    /// signaling queue had already observed. Independent reads on either
    /// queue all contribute to retirement, including disjoint subresources.
    pub(super) fn retirement_clocks(&self, passes: &[Scheduled]) -> Vec<Retirement> {
        let mut clock = vec![[0; 2]; self.tasks.len()];
        let mut queues = [[0; 2]; 2];
        let mut spans = vec![
            Retirement {
                before: [usize::MAX; 2],
                last: [0; 2]
            };
            self.resources.len()
        ];
        for pass in passes {
            let lane = usize::from(pass.pipe == Pipe::Compute);
            let mut before = queues[lane];
            for &i in &pass.dependencies {
                for k in 0..2 {
                    before[k] = before[k].max(clock[i][k]);
                }
            }
            let mut after = before;
            after[lane] += 1;
            queues[lane] = after;
            clock[pass.index] = after;
            for u in &self.tasks[pass.index].uses {
                let r = &mut spans[u.resource.0];
                for k in 0..2 {
                    r.before[k] = r.before[k].min(before[k]);
                    r.last[k] = r.last[k].max(after[k]);
                }
            }
        }
        spans
    }

    /// Bounded beam search at registration, never inside a draw. Keep tasks
    /// with observable side effects at their original boundary. A pass owns
    /// all its outputs before it can release any input.
    pub(super) fn orders(&self, live: &[usize], edges: &[BTreeSet<usize>]) -> Vec<Vec<usize>> {
        const WIDTH: usize = 12;
        if !(3..=64).contains(&live.len()) || self.resources.len() > 256 {
            return Vec::new();
        }
        let mut bits = vec![0u64; self.tasks.len()];
        let mut deps = Vec::with_capacity(live.len());
        let mut touched = Vec::with_capacity(live.len());
        let mut classes = Vec::new();
        let mut alloc = vec![];
        for r in &self.resources {
            let class = classes
                .iter()
                .position(|k| *k == r.kind)
                .unwrap_or_else(|| {
                    classes.push(r.kind);
                    classes.len() - 1
                });
            alloc.push(Allocation {
                class,
                size: r.kind.bytes(),
                users: 0,
                export: r.exported,
            });
        }
        let mut fence = 0;
        for (pos, &i) in live.iter().enumerate() {
            let bit = 1u64 << pos;
            bits[i] = bit;
            let task = &self.tasks[i];
            let mut needed = edges[i].iter().fold(fence, |mask, &j| mask | bits[j]);
            if task.keep
                || task
                    .uses
                    .iter()
                    .any(|u| u.access.writes() && self.resources[u.resource.0].imported)
            {
                needed |= bit - 1;
                fence = bit;
            }
            deps.push(needed);
            let mut resources = vec![];
            for u in &task.uses {
                let r = u.resource.0;
                if alloc[r].size != 0 && !self.resources[r].imported && alloc[r].users & bit == 0 {
                    alloc[r].users |= bit;
                    resources.push(r);
                }
            }
            touched.push(resources);
        }
        if !alloc.iter().any(|a| a.users != 0 && !a.export) {
            return vec![];
        }
        let mut beam = vec![Candidate {
            done: 0,
            path: Vec::with_capacity(live.len()),
            free: vec![0; classes.len()],
            bytes: 0,
            resident: 0,
            integral: 0,
        }];
        for _ in 0..live.len() {
            let mut next = Vec::new();
            for prefix in &beam {
                for (j, &needed) in deps.iter().enumerate() {
                    let bit = 1u64 << j;
                    if prefix.done & bit != 0 || needed & !prefix.done != 0 {
                        continue;
                    }
                    let mut path = prefix.clone();
                    path.path.push(live[j]);
                    path.done |= bit;
                    for &r in &touched[j] {
                        let a = &alloc[r];
                        if a.users & prefix.done == 0 {
                            path.resident = path.resident.saturating_add(a.size);
                            if path.free[a.class] > 0 {
                                path.free[a.class] -= 1
                            } else {
                                path.bytes = path.bytes.saturating_add(a.size);
                            }
                        }
                    }
                    path.integral += u128::from(path.resident);
                    for &r in &touched[j] {
                        let a = &alloc[r];
                        if !a.export && a.users & !path.done == 0 {
                            path.free[a.class] += 1;
                            path.resident = path.resident.saturating_sub(a.size);
                        }
                    }
                    next.push(path);
                }
            }
            // A partially processed frontier can be reached by many orders.
            // Keep the lowest pressure representative of each allocation mix.
            next.sort_by_key(|s| (s.bytes, s.resident, s.integral));
            let mut distinct = BTreeSet::new();
            beam = next
                .into_iter()
                .filter(|s| distinct.insert((s.done, s.free.clone())))
                .take(WIDTH)
                .collect();
        }
        beam.into_iter()
            .map(|s| s.path)
            .filter(|p| p.as_slice() != live)
            .collect()
    }
}
