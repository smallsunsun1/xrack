//! Directed lanes for background vehicles and walking agents. Link lengths
//! use world meters. Calendar time and currently occupied lanes survive saves.
use crate::{FixedTime, Plugin, map::Placement, partition::SimStep, transform::LocalTransform};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
    io,
};
use xrack_ecs::{Component, EntityRef, Reflect, Resource, Schedule, World};

#[derive(Clone, Default, Copy, Reflect, PartialEq, Eq, Debug)]
pub enum Mode {
    #[default]
    Road,
    Foot,
}
#[derive(Clone, Reflect, Debug)]
pub struct Lane {
    #[inspect(label = "To junction")]
    pub to: EntityRef,
    pub mode: Mode,
    #[inspect(label = "Speed limit m/s", min = 1, max = 100)]
    pub speed: u32,
    pub closed: bool,
    /// Nonzero conflict groups admit a single traversal at a time.
    pub conflict: u32,
    /// Zero means unsignalled. Otherwise each phase lasts this many ticks.
    pub half_cycle: u32,
    pub second_phase: bool,
}
impl Default for Lane {
    fn default() -> Self {
        Self {
            to: EntityRef::new(0),
            mode: Mode::Road,
            speed: 12,
            closed: false,
            conflict: 0,
            half_cycle: 0,
            second_phase: false,
        }
    }
}
#[derive(Clone, Component, Default, Reflect)]
pub struct Junction {
    #[inspect(label = "Lanes and paths")]
    pub lanes: Vec<Lane>,
    #[inspect(label = "Parking spot")]
    pub spaces: u32,
}
#[derive(Clone, Default, Reflect)]
pub struct Visit {
    pub at: u32,
    pub goal: EntityRef,
}
#[derive(Component, Clone, Reflect)]
pub struct Traveler {
    #[inspect(label = "Start")]
    pub from: EntityRef,
    #[inspect(label = "Destination")]
    pub goal: EntityRef,
    pub mode: Mode,
    pub schedule: Vec<Visit>,
    pub park: bool,
    pub next: EntityRef,
    pub progress: f64,
    pub speed: f64,
    pub waiting: u64,
}
impl Default for Traveler {
    fn default() -> Self {
        Self {
            from: EntityRef::new(0),
            goal: EntityRef::new(0),
            mode: Mode::Road,
            schedule: vec![],
            park: false,
            next: EntityRef::new(0),
            progress: 0.,
            speed: 0.,
            waiting: 0,
        }
    }
}
#[derive(Resource, Default, Clone)]
pub struct LaneGraph {
    nodes: BTreeMap<u32, ([f64; 3], Junction)>,
    pub day_ticks: u64,
}
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
fn length(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}
impl LaneGraph {
    pub fn bake(w: &World, day_ticks: u64) -> io::Result<Self> {
        let mut graph = Self {
            day_ticks,
            ..Default::default()
        };
        for (e, p, node) in w.join::<Placement, Junction>() {
            let pos = w
                .get::<LocalTransform>(e)
                .ok_or_else(|| invalid("junction needs pose"))?
                .0
                .origin();
            if w.parent(e).is_some()
                || p.id == 0
                || ![pos.x, pos.y, pos.z].iter().all(|n| n.is_finite())
                || graph
                    .nodes
                    .insert(p.id, ([pos.x, pos.y, pos.z], node.clone()))
                    .is_some()
            {
                return Err(invalid("junction must be a unique static root"));
            }
        }
        for (&key, (p, node)) in &graph.nodes {
            let mut destinations = BTreeSet::new();
            for l in &node.lanes {
                let to =
                    l.to.id()
                        .ok_or_else(|| invalid("missing lane destination"))?;
                let (end, _) = graph
                    .nodes
                    .get(&to)
                    .ok_or_else(|| invalid("lane needs another junction"))?;
                let dist = length(*p, *end);
                if !(0.001..1e9).contains(&dist)
                    || l.speed == 0
                    || l.speed > 100
                    || !destinations.insert((to, l.mode as u8))
                {
                    return Err(io::Error::other(format!("invalid link {key} -> {to}")));
                }
            }
        }
        for (e, t) in w.query::<Traveler>() {
            let known = |k: EntityRef| k.id().is_some_and(|v| graph.nodes.contains_key(&v));
            if w.parent(e).is_some()
                || !known(t.from)
                || !known(t.goal)
                || !t.progress.is_finite()
                || t.progress < 0.
                || !t.speed.is_finite()
                || t.speed < 0.
                || t.schedule
                    .iter()
                    .any(|v| !known(v.goal) || u64::from(v.at) >= day_ticks)
                || t.schedule.windows(2).any(|v| v[0].at >= v[1].at)
            {
                return Err(invalid("invalid traveler endpoints or timetable"));
            }
            if let Some(to) = t.next.id()
                && graph
                    .edge(t.from.id().unwrap_or_default(), to, t.mode)
                    .is_none()
            {
                return Err(invalid("missing active lane"));
            }
        }
        Ok(graph)
    }
    fn edge(&self, a: u32, b: u32, mode: Mode) -> Option<&Lane> {
        self.nodes
            .get(&a)?
            .1
            .lanes
            .iter()
            .find(|l| l.to.id() == Some(b) && l.mode == mode)
    }
    pub fn close(&mut self, a: u32, b: u32, mode: Mode, closed: bool) -> bool {
        let Some((_, n)) = self.nodes.get_mut(&a) else {
            return false;
        };
        let Some(l) = n
            .lanes
            .iter_mut()
            .find(|l| l.to.id() == Some(b) && l.mode == mode)
        else {
            return false;
        };
        l.closed = closed;
        true
    }
    /// Minimum free-travel-time route. Existing traversals may finish after closure.
    pub fn route(&self, from: u32, to: u32, mode: Mode) -> Option<Vec<u32>> {
        let mut q = BinaryHeap::from([Reverse((0u64, from))]);
        let mut reached = BTreeMap::from([(from, (0u64, from))]);
        while let Some(Reverse((cost, k))) = q.pop() {
            if cost != reached[&k].0 {
                continue;
            }
            let &(at, ref j) = self.nodes.get(&k)?;
            if k == to {
                let mut path = vec![k];
                let mut v = k;
                while v != from {
                    v = reached[&v].1;
                    path.push(v);
                }
                path.reverse();
                return Some(path);
            }
            for edge in j.lanes.iter().filter(|l| !l.closed && l.mode == mode) {
                let key = edge.to.id()?;
                let next = cost.saturating_add(
                    (1000. * length(at, self.nodes.get(&key)?.0) / f64::from(edge.speed)).ceil()
                        as u64,
                );
                if reached.get(&key).is_none_or(|p| next < p.0) {
                    q.push(Reverse((next, key)));
                    reached.insert(key, (next, k));
                }
            }
        }
        None
    }
}
pub struct TransitPlugin;
impl Plugin for TransitPlugin {
    fn build(self, _: &mut World, s: &mut Schedule) {
        s.add("transit.move", &[], |w, _| {
            if let Some(graph) = w.remove_resource::<LaneGraph>() {
                graph.advance(w);
                w.insert_resource(graph);
            }
        });
    }
}
impl LaneGraph {
    fn advance(&self, w: &mut World) {
        let Some(time) = w.resource::<FixedTime>().copied() else {
            return;
        };
        let mut claims = BTreeSet::new();
        let mut nearest = BTreeMap::<(u32, u32, u8), Vec<f64>>::new();
        let mut parked = BTreeMap::<u32, u32>::new();
        let mut queue = Vec::new();
        for (e, t) in w.ordered::<Traveler>() {
            let Some(a) = t.from.id() else { continue };
            if let Some(b) = t.next.id()
                && let Some(edge) = self.edge(a, b, t.mode)
            {
                claims.insert(edge.conflict);
                nearest
                    .entry((a, b, t.mode as u8))
                    .or_default()
                    .push(t.progress);
            }
            if t.park
                && let Some(dest) = t.goal.id()
                && (t.next.id() == Some(dest) || a == dest)
            {
                *parked.entry(dest).or_default() += 1;
            }
            let step = if w.has::<crate::partition::PersistentId>(e) {
                let Some(step) = w.get::<SimStep>(e).filter(|step| step.tick == time.tick) else {
                    continue;
                };
                step.elapsed
            } else {
                1
            };
            queue.push((Reverse(t.waiting), e, step));
        }
        queue.sort_unstable();
        for positions in nearest.values_mut() {
            positions.sort_by(f64::total_cmp);
        }
        for (_, e, step) in queue {
            let Some(t) = w.get_mut::<Traveler>(e) else {
                continue;
            };
            let Some(a) = t.from.id() else { continue };
            let Some(&(p, _)) = self.nodes.get(&a) else {
                continue;
            };
            let gap = if t.mode == Mode::Foot { 0.65 } else { 5. };
            if t.next.id().is_none() {
                if self.day_ticks > 0 {
                    let clock = time.tick % self.day_ticks;
                    if let Some(visit) = t
                        .schedule
                        .iter()
                        .rev()
                        .find(|v| u64::from(v.at) <= clock)
                        .or_else(|| t.schedule.last())
                    {
                        t.goal = visit.goal;
                    }
                }
                let Some(dest) = t.goal.id() else { continue };
                if a == dest {
                    t.waiting = 0;
                    t.speed = 0.;
                    continue;
                }
                t.waiting = t.waiting.saturating_add(step);
                let Some(b) = self
                    .route(a, dest, t.mode)
                    .and_then(|path| path.get(1).copied())
                else {
                    continue;
                };
                let Some(edge) = self.edge(a, b, t.mode) else {
                    continue;
                };
                let green = edge.half_cycle == 0
                    || ((time.tick / u64::from(edge.half_cycle)) % 2 == 1) == edge.second_phase;
                let lane = (a, b, t.mode as u8);
                if !green
                    || edge.conflict != 0 && claims.contains(&edge.conflict)
                    || nearest
                        .get(&lane)
                        .and_then(|ps| ps.first())
                        .is_some_and(|&d| d < gap)
                {
                    continue;
                }
                if t.park && b == dest {
                    let used = parked.entry(b).or_default();
                    if *used >= self.nodes[&b].1.spaces {
                        continue;
                    }
                    *used += 1;
                }
                claims.insert(edge.conflict);
                nearest.entry(lane).or_default().insert(0, 0.);
                t.next = EntityRef::new(b);
                t.waiting = 0;
            }
            let Some(b) = t.next.id() else { continue };
            let Some(edge) = self.edge(a, b, t.mode) else {
                continue;
            };
            let end = self.nodes[&b].0;
            let dist = length(p, end);
            let limit = nearest
                .get(&(a, b, t.mode as u8))
                .and_then(|ps| ps.get(ps.partition_point(|&v| v <= t.progress)))
                .map_or(dist, |v| dist.min(v - gap));
            let dt = time.delta.as_secs_f64() * step as f64;
            t.speed = (t.speed + dt * 4.)
                .min(f64::from(edge.speed))
                .min(if t.mode == Mode::Foot { 1.6 } else { 100. });
            let target = t.progress + t.speed * dt;
            t.progress = target.min(limit).max(t.progress);
            if target > limit {
                t.speed = 0.;
            }
            let k = (t.progress / dist).min(1.);
            let [x, y, z] = std::array::from_fn(|i| p[i] + (end[i] - p[i]) * k);
            if t.progress >= dist {
                t.from = t.next;
                t.next = EntityRef::new(0);
                t.progress = 0.;
            }
            let q = xrack_runtime::Quaternion3D::from_axis_angle(
                xrack_runtime::Vector3D::new(0., 1., 0.),
                (end[0] - p[0]).atan2(end[2] - p[2]).to_degrees(),
            );
            let _ = w.insert(
                e,
                LocalTransform(xrack_runtime::Transform3D::from_trs(
                    xrack_runtime::Point3D::new(x, y, z),
                    q,
                    xrack_runtime::Vector3D::new(1., 1., 1.),
                )),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routing_signal_queue_and_parking() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = crate::GameApp::new(std::time::Duration::from_millis(100))?;
        for (id, x, z, end) in [
            (1, 0., 0., vec![2, 3]),
            (2, 4., 0., vec![4]),
            (3, 4., 5., vec![4]),
            (4, 8., 0., vec![]),
        ] {
            let lanes = end
                .into_iter()
                .map(|k| Lane {
                    to: EntityRef::new(k),
                    conflict: 1,
                    half_cycle: if id == 1 { 5 } else { 0 },
                    second_phase: true,
                    ..Default::default()
                })
                .collect();
            app.world.spawn((
                Placement {
                    id,
                    kind: "node".into(),
                    at: [0; 2],
                },
                LocalTransform::at(x, 0., z),
                Junction { lanes, spaces: 1 },
            ));
        }
        let t = Traveler {
            from: EntityRef::new(1),
            goal: EntityRef::new(4),
            park: true,
            ..Default::default()
        };
        let a = app.world.spawn((t.clone(), LocalTransform::default()));
        let b = app.world.spawn((t, LocalTransform::default()));
        let mut graph = LaneGraph::bake(&app.world, 500)?;
        assert_eq!(graph.route(1, 4, Mode::Road), Some(vec![1, 2, 4]));
        assert!(graph.close(1, 2, Mode::Road, true));
        assert_eq!(graph.route(1, 4, Mode::Road), Some(vec![1, 3, 4]));
        assert_eq!(graph.route(1, 4, Mode::Foot), None);
        app.world.insert_resource(graph);
        app.add_plugin(TransitPlugin)?;
        for _ in 0..4 {
            app.step()?;
        }
        assert_eq!(app.world.get::<Traveler>(a).unwrap().next.id(), None);
        app.step()?;
        assert_eq!(app.world.get::<Traveler>(a).unwrap().next.id(), Some(3));
        assert_eq!(app.world.get::<Traveler>(b).unwrap().next.id(), None);
        for _ in 0..220 {
            app.step()?;
        }
        let mut arrivals = [a, b].map(|id| app.world.get::<Traveler>(id).unwrap().from.id());
        arrivals.sort_unstable();
        assert_eq!(arrivals, [Some(3), Some(4)]);
        Ok(())
    }
}
