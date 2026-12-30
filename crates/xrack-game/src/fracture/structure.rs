//! A fracture hierarchy is a graph of shared areas. Both authored 2D
//! structures and baked 3D pieces use this deterministic load solver.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Member {
    pub center: V3,
    pub mass: f32,
    pub anchored: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct JointMaterial {
    /// Breaking force per unit of shared area.
    pub strength: f32,
    /// Cumulative impact energy per unit of area.
    pub toughness: f32,
    /// Fraction of damage passed across joints after a break.
    pub transfer: f32,
}
impl Default for JointMaterial {
    fn default() -> Self {
        Self {
            strength: 2e5,
            toughness: 80.,
            transfer: 0.12,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Bond {
    pub ends: [usize; 2],
    pub area: f32,
    pub center: V3,
    pub material: JointMaterial,
    /// Lower tiers hold large clusters together.
    pub tier: u8,
}
impl Bond {
    pub fn between(ends: [usize; 2], area: f32, center: V3, material: JointMaterial) -> Self {
        Self {
            ends,
            area,
            center,
            material,
            tier: 0,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collapse {
    pub broken: Vec<usize>,
    /// Impact work left after the struck bonds absorbed their remaining
    /// toughness. Shared by every newly detached cluster from this hit.
    pub remaining_energy: f32,
    pub fallen: Vec<Vec<usize>>,
    pub rounds: usize,
}
#[derive(Clone, Debug)]
pub struct Structure {
    members: Vec<Member>,
    bonds: Vec<Bond>,
    incident: Vec<Vec<(usize, usize)>>,
    damage: Vec<f32>,
    detached: Vec<bool>,
    loads: Vec<f32>,
}
impl Structure {
    pub fn new(members: Vec<Member>, bonds: Vec<Bond>) -> Result<Self, String> {
        check(
            (1..=4096).contains(&members.len()) && bonds.len() <= 16384,
            "Invalid destruction graph size",
        )?;
        for n in &members {
            check(
                n.center.into_iter().all(finite) && (0.000001..=1e8).contains(&n.mass),
                "Invalid destruction mass or center",
            )?;
        }
        let mut seen = BTreeSet::new();
        let mut incident = vec![vec![]; members.len()];
        for (i, bond) in bonds.iter().enumerate() {
            let [a, b] = bond.ends;
            let material = bond.material;
            check(
                a != b
                    && a < members.len()
                    && b < members.len()
                    && seen.insert((a.min(b), a.max(b)))
                    && bond.center.into_iter().all(finite)
                    && (1e-8..=1e8).contains(&bond.area)
                    && (1e-6..=1e12).contains(&material.strength)
                    && (1e-6..=1e12).contains(&material.toughness)
                    && (0.0..=1.).contains(&material.transfer),
                "Invalid structural joint",
            )?;
            incident[a].push((b, i));
            incident[b].push((a, i));
        }
        Ok(Self {
            incident,
            damage: vec![0.; bonds.len()],
            detached: vec![false; members.len()],
            loads: vec![0.; bonds.len()],
            members,
            bonds,
        })
    }
    pub fn members(&self) -> &[Member] {
        &self.members
    }
    pub fn bonds(&self) -> &[Bond] {
        &self.bonds
    }
    pub fn fatigue(&self) -> &[f32] {
        &self.damage
    }
    pub fn loads(&self) -> &[f32] {
        &self.loads
    }
    pub fn attached(&self, id: usize) -> bool {
        self.detached.get(id) == Some(&false)
    }
    pub fn anchor(&mut self, id: usize, enabled: bool) -> Result<(), String> {
        check(
            self.attached(id),
            "A lost support cannot be reattached in air",
        )?;
        self.members[id].anchored = enabled;
        Ok(())
    }
    pub fn clusters(&self, minimum_tier: u8) -> Vec<Vec<usize>> {
        let mut out = vec![];
        let mut seen = vec![false; self.members.len()];
        for start in 0..self.members.len() {
            if seen[start] {
                continue;
            }
            let mut ids = vec![];
            let mut stack = vec![start];
            seen[start] = true;
            while let Some(next) = stack.pop() {
                ids.push(next);
                for &(neighbor, edge) in &self.incident[next] {
                    if !seen[neighbor]
                        && self.damage[edge] < 1.
                        && self.bonds[edge].tier >= minimum_tier
                    {
                        seen[neighbor] = true;
                        stack.push(neighbor);
                    }
                }
            }
            ids.sort_unstable();
            out.push(ids);
        }
        out
    }
    fn fail(&mut self, id: usize, event: &mut Collapse) {
        if self.damage[id] >= 1. {
            return;
        }
        self.damage[id] = 1.;
        event.broken.push(id);
    }
    fn propagate(&mut self, out: &mut Collapse, mut start: usize) {
        while let Some(&edge) = out.broken.get(start) {
            start += 1;
            let b = self.bonds[edge];
            if b.material.transfer == 0. {
                continue;
            }
            for end in b.ends {
                let n = self.incident[end]
                    .iter()
                    .filter(|(_, i)| self.damage[*i] < 1.)
                    .count();
                if n == 0 {
                    continue;
                }
                let energy = b.area * b.material.toughness * b.material.transfer / (2. * n as f32);
                for i in 0..self.incident[end].len() {
                    let next = self.incident[end][i].1;
                    if self.damage[next] >= 1. {
                        continue;
                    }
                    let peer = self.bonds[next];
                    let d = self.damage[next] + energy / (peer.area * peer.material.toughness);
                    if d >= 1. {
                        self.fail(next, out)
                    } else {
                        self.damage[next] = d;
                    }
                }
            }
        }
    }
    fn settle(&mut self, g: f32, mut event: Collapse) -> Collapse {
        self.propagate(&mut event, 0);
        loop {
            self.loads.fill(0.);
            let mut depth = vec![usize::MAX; self.members.len()];
            let mut q = VecDeque::new();
            for (i, m) in self.members.iter().enumerate() {
                if m.anchored {
                    depth[i] = 0;
                    q.push_back(i);
                }
            }
            let mut order = vec![];
            while let Some(i) = q.pop_front() {
                order.push(i);
                for &(j, b) in &self.incident[i] {
                    if self.damage[b] < 1. && depth[j] == usize::MAX {
                        depth[j] = depth[i] + 1;
                        q.push_back(j);
                    }
                }
            }
            let mut demand = self.members.iter().map(|v| v.mass * g).collect::<Vec<_>>();
            for i in order.into_iter().rev() {
                if depth[i] == 0 {
                    continue;
                }
                let bearing = |j: usize, e: usize| depth[j] < depth[i] && self.damage[e] < 1.;
                let area = self.incident[i]
                    .iter()
                    .filter(|(j, e)| bearing(*j, *e))
                    .map(|(_, e)| self.bonds[*e].area)
                    .sum::<f32>();
                for &(j, e) in &self.incident[i] {
                    if bearing(j, e) {
                        let force = demand[i] * self.bonds[e].area / area;
                        self.loads[e] += force;
                        demand[j] += force;
                    }
                }
            }
            let prior = event.broken.len();
            for edge in 0..self.bonds.len() {
                let b = self.bonds[edge];
                if self.loads[edge] > b.area * b.material.strength * (1. - self.damage[edge]) {
                    self.fail(edge, &mut event);
                }
            }
            if prior == event.broken.len() {
                for group in self.clusters(0) {
                    if depth[group[0]] == usize::MAX && !self.detached[group[0]] {
                        for &k in &group {
                            self.detached[k] = true;
                        }
                        event.fallen.push(group);
                    }
                }
                return event;
            }
            event.rounds += 1;
            self.propagate(&mut event, prior);
        }
    }
    pub fn load(&mut self, g: f32) -> Result<Collapse, String> {
        self.break_bonds(&[], g)
    }
    pub fn break_bonds(&mut self, ids: &[usize], g: f32) -> Result<Collapse, String> {
        check(
            g >= 0. && finite(g) && ids.iter().all(|&i| i < self.bonds.len()),
            "Invalid structural load",
        )?;
        let mut out = Collapse::default();
        for &id in ids {
            self.fail(id, &mut out);
        }
        Ok(self.settle(g, out))
    }
    /// Damage the outermost surviving tier in range. Split an impact's
    /// finite energy among affected joints, weighted by distance.
    pub fn strike(&mut self, at: V3, radius: f32, energy: f32, g: f32) -> Result<Collapse, String> {
        check(
            at.into_iter().all(finite)
                && radius > 0.
                && finite(radius)
                && energy >= 0.
                && energy.is_finite()
                && g >= 0.
                && finite(g),
            "Invalid impact",
        )?;
        let mut hits = Vec::new();
        let mut tier = u8::MAX;
        for (i, b) in self.bonds.iter().enumerate() {
            if self.damage[i] >= 1. || b.tier > tier {
                continue;
            }
            let v = sub(b.center, at);
            let w = 1. - dot(v, v).sqrt() / radius;
            if w <= 0. {
                continue;
            }
            if b.tier < tier {
                hits.clear();
                tier = b.tier;
            }
            hits.push((i, w * w));
        }
        let total = hits.iter().map(|v| v.1).sum::<f32>();
        let mut event = Collapse::default();
        for (i, w) in hits {
            let b = self.bonds[i];
            let work = energy * (w / total);
            let capacity = b.material.toughness * b.area;
            let remaining = (1. - self.damage[i]) * capacity;
            if work >= remaining {
                event.remaining_energy = (event.remaining_energy + (work - remaining)).min(energy);
                self.fail(i, &mut event);
            } else {
                self.damage[i] = (self.damage[i] + work / capacity).min(1.);
                if self.damage[i] >= 1. {
                    // Preserve the edge notification even at a rounding boundary.
                    event.broken.push(i);
                }
            }
        }
        Ok(self.settle(g, event))
    }
}
