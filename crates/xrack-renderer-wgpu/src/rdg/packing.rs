//! Enumerate feasible physical orders using the policy lowered from XRG.
//! FrameGraph::place validates each order and computes the actual slot layout
//! including queue synchronization.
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

/// Track candidates by last use. A slot enters a free set only after its
/// preceding owner dies. Cross-queue retirement is checked separately for
/// each claimant, so a slot that is still busy can serve a later pass.
#[derive(Default)]
pub(super) struct SlotIndex {
    active: std::collections::BinaryHeap<std::cmp::Reverse<(usize, usize, bool)>>,
    exact: std::collections::HashMap<Kind, BTreeSet<usize>>,
    slices: BTreeMap<u64, BTreeSet<usize>>,
}
impl SlotIndex {
    pub(super) fn track(&mut self, last: usize, slot: usize, sized: bool) {
        self.active.push(std::cmp::Reverse((last, slot, sized)));
    }
    pub(super) fn take(
        &mut self,
        first: usize,
        slots: &[Kind],
        kind: Kind,
        sized: bool,
        ready: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        while let Some(&std::cmp::Reverse((last, slot, slice))) = self.active.peek() {
            if last >= first {
                break;
            }
            self.active.pop();
            if slice {
                self.slices
                    .entry(slots[slot].bytes())
                    .or_default()
                    .insert(slot);
            } else {
                self.exact.entry(slots[slot]).or_default().insert(slot);
            }
        }
        let pick = |ids: &BTreeSet<usize>| ids.iter().copied().find(|&i| ready(i));
        if !sized {
            let ids = self.exact.get_mut(&kind)?;
            let slot = pick(ids)?;
            ids.remove(&slot);
            return Some(slot);
        }
        // Prefer the smallest sufficient buffer. If all need growth,
        // extend the largest available one. Break all ties by slot ID.
        let bytes = kind.bytes();
        let (size, slot) = self
            .slices
            .range(bytes..)
            .chain(self.slices.range(..bytes).rev())
            .find_map(|(&size, ids)| pick(ids).map(|slot| (size, slot)))?;
        let ids = self.slices.get_mut(&size)?;
        ids.remove(&slot);
        if ids.is_empty() {
            self.slices.remove(&size);
        }
        Some(slot)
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
    pub(super) fn storage_floor(&self, plan: &Plan, async_compute: bool) -> u64 {
        let mut maximum = std::collections::HashMap::<Kind, u64>::new();
        let mut simultaneous = std::collections::HashMap::<Kind, u64>::new();
        let mut seen = vec![false; self.resources.len()];
        let mut lanes = async_compute.then(|| vec![0u8; self.resources.len()]);
        let mut waits = [false; 2];
        let mut binding_floor = 0u64;
        for p in &plan.passes {
            let lane = usize::from(p.on_compute);
            waits[lane] |= !p.waits.is_empty();
            simultaneous.clear();
            let mut bound = 0u64;
            for u in &self.tasks[p.index].uses {
                let id = u.resource.0;
                let r = &self.resources[id];
                if !r.imported && r.kind != Kind::Token && !std::mem::replace(&mut seen[id], true) {
                    if let Some(lanes) = &mut lanes {
                        lanes[id] |= 1 << lane;
                    }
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
        // Without a return edge, one lane never observes the other's
        // completion. No two resources used by both lanes can then share a
        // slot, even in a different topological order. This bound applies
        // only to the current assignment. Placement never invents a wait.
        if let Some(lanes) = lanes
            && waits != [true, true]
        {
            simultaneous.clear();
            let mut bound = 0u64;
            for (r, mask) in self.resources.iter().zip(lanes) {
                if mask != 3 {
                    continue;
                }
                if r.sized_binding {
                    bound = bound.saturating_add(r.kind.bytes());
                    continue;
                }
                let n = simultaneous.entry(r.kind).or_default();
                *n += 1;
                let m = maximum.entry(r.kind).or_default();
                *m = (*m).max(*n);
            }
            binding_floor = binding_floor.max(bound);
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
            let lane = usize::from(pass.on_compute);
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

    pub(super) fn observable(&self, i: usize) -> bool {
        let task = &self.tasks[i];
        task.recorded
            || task.keep
            || task
                .uses
                .iter()
                .any(|u| u.access.writes() && self.resources[u.resource.0].imported)
    }

    /// Each visible side effect gets a region of its own. Every edge points
    /// forward in declaration order, so the lowest unfinished region always
    /// has a ready task. No quadratic mesh of synthetic fence edges is needed.
    pub(super) fn ready_order<K: Ord>(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
        priority: impl Fn(usize) -> K,
    ) -> Option<Vec<usize>> {
        let regions = self.regions(live, |i| self.observable(i));
        self.ranked_order(live, edges, &regions, priority)
    }

    fn regions(&self, live: &[usize], pinned: impl Fn(usize) -> bool) -> Vec<usize> {
        let mut regions = vec![0usize; self.tasks.len()];
        let mut region = 0;
        for &i in live {
            let boundary = usize::from(pinned(i));
            region += boundary;
            regions[i] = region;
            region += boundary;
        }
        regions
    }

    fn ranked_order<K: Ord>(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
        regions: &[usize],
        priority: impl Fn(usize) -> K,
    ) -> Option<Vec<usize>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let mut next = vec![Vec::new(); self.tasks.len()];
        let mut pending = vec![0usize; self.tasks.len()];
        let mut ready = BinaryHeap::new();
        for &i in live {
            pending[i] = edges[i].len();
            if pending[i] == 0 {
                ready.push((Reverse(regions[i]), priority(i), Reverse(i)));
            }
            for &producer in &edges[i] {
                next[producer].push(i);
            }
        }
        let mut order = Vec::with_capacity(live.len());
        while let Some((_, _, Reverse(i))) = ready.pop() {
            order.push(i);
            for &j in &next[i] {
                pending[j] -= 1;
                if pending[j] == 0 {
                    ready.push((Reverse(regions[j]), priority(j), Reverse(j)));
                }
            }
        }
        (order.len() == live.len()).then_some(order)
    }

    fn pressure(&self, live: &[usize]) -> Vec<(u128, u128)> {
        let mut lifetimes = vec![None; self.resources.len()];
        for &i in live {
            for u in &self.tasks[i].uses {
                let id = u.resource.0;
                if !self.resources[id].imported {
                    lifetimes[id].get_or_insert((i, i)).1 = i;
                }
            }
        }
        let mut pressure = vec![(0u128, 0u128); self.tasks.len()];
        for (range, r) in lifetimes.into_iter().zip(&self.resources) {
            let Some((first, last)) = range else { continue };
            let bytes = r.kind.bytes();
            pressure[first].0 += u128::from(bytes);
            if !r.exported {
                pressure[last].1 += u128::from(bytes);
            }
        }
        pressure
    }

    /// Rank wide graphs by how much private storage a pass could retire.
    /// These first and last uses are estimates in the original order. The
    /// candidate goes back through place() for the actual lifetime proof.
    pub(super) fn pressure_order(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
    ) -> Option<Vec<usize>> {
        let pressure = self.pressure(live);
        self.ready_order(live, edges, |i| {
            policy::release_key(pressure[i].0, pressure[i].1)
        })
        .filter(|p| p.as_slice() != live)
    }

    /// Apply PlanFrame's unprofiled priority on hosts without a compiler.
    /// An explicitly movable full write may target an imported attachment.
    /// A recorded command or an unverified task always starts a new region.
    #[cfg(any(not(xrg_live), test))]
    pub(super) fn portable_recording(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
        movable: &[usize],
    ) -> Result<Vec<usize>, String> {
        if movable.len() < 2 || live.len() < 2 {
            return Ok(live.to_vec());
        }
        let regions = self.regions(live, |i| {
            self.tasks[i].recorded || movable.binary_search(&i).is_err()
        });
        let mut depth = vec![0u32; self.tasks.len()];
        for &i in live.iter().rev() {
            for &prior in &edges[i] {
                if regions[prior] == regions[i] {
                    depth[prior] = depth[prior].max(depth[i].saturating_add(1));
                }
            }
        }
        let pressure = self.pressure(live);
        let narrow = |v: u128| v.min(u64::MAX.into()) as u64;
        self.ranked_order(live, edges, &regions, |i| {
            let (claim, release) = pressure[i];
            policy::recording_key(narrow(claim), narrow(release), depth[i])
        })
        .ok_or_else(|| "cycle in portable recording order".into())
    }

    pub(super) fn orders(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
        times: Option<&[u64]>,
    ) -> Vec<Vec<usize>> {
        let (width, _pressure, _critical) = policy::order_search(
            live.len() as u64,
            self.resources.len() as u64,
            times.is_some(),
        );
        let orders = if width != 0 && live.len() <= u64::BITS as usize {
            self.expand(live, edges, width as usize)
        } else {
            Vec::new()
        };
        #[cfg(not(xrg_live))]
        let mut orders = orders;
        #[cfg(not(xrg_live))]
        if _pressure && let Some(order) = self.pressure_order(live, edges) {
            orders.push(order);
        }
        #[cfg(not(xrg_live))]
        if _critical
            && let Some(times) = times
            && let Some(order) = self.critical_order(live, edges, times)
            && order != live
            && !orders.contains(&order)
        {
            orders.push(order);
        }
        orders
    }

    /// Expand the bounded frontier at registration. Keep observable effects
    /// at their original boundary and acquire all outputs before retirement.
    fn expand(&self, live: &[usize], edges: &[BTreeSet<usize>], width: usize) -> Vec<Vec<usize>> {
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
            if self.observable(i) {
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
            next.sort_by_key(|s| policy::beam_key(s.bytes, s.resident, s.integral));
            let mut distinct = BTreeSet::new();
            beam = next
                .into_iter()
                .filter(|s| distinct.insert((s.done, s.free.clone())))
                .take(width)
                .collect();
        }
        beam.into_iter()
            .map(|s| s.path)
            .filter(|p| p.as_slice() != live)
            .collect()
    }
}
#[test]
fn rdg_slot_index_matches_linear_placement_with_delayed_queue_retirement() {
    // Model interleaved lifetimes with growth, identical descriptors and
    // temporary cross-queue exclusions. Replay each decision by a full scan.
    let mut seed = 0x329f_2713u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    for delayed in [false, true] {
        let mut pool = SlotIndex::default();
        let mut owners = Vec::<(usize, bool, bool)>::new();
        let mut slots = Vec::<Kind>::new();
        for i in 0..4096 {
            let first = i / 5;
            let last = first + next() as usize % 29;
            let sized = next() % 3 == 0;
            let pinned = next() % 47 == 0;
            let kind = Kind::Buffer {
                bytes: 4 * (1 + u64::from(next() % 23)),
            };
            let ready = |id: usize| !delayed || !(id + first).is_multiple_of(4);
            let expected = owners
                .iter()
                .enumerate()
                .filter(|(j, (end, slice, fixed))| {
                    *end < first
                        && !*fixed
                        && *slice == sized
                        && (sized || slots[*j] == kind)
                        && ready(*j)
                })
                .min_by_key(|(j, _)| {
                    let bytes = slots[*j].bytes();
                    (kind.bytes().saturating_sub(bytes), bytes)
                })
                .map(|(j, _)| j);
            let choice = pool.take(first, &slots, kind, sized, ready);
            assert_eq!(choice, expected, "step {i}, delayed={delayed}");
            let slot = choice.unwrap_or(slots.len());
            if slot == slots.len() {
                slots.push(kind);
                owners.push((last, sized, pinned));
            } else {
                if slots[slot].bytes() < kind.bytes() {
                    slots[slot] = kind;
                }
                owners[slot] = (last, sized, pinned);
            }
            if !pinned {
                pool.track(last, slot, sized);
            }
        }
    }
}
