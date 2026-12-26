//! A small authored graph for floor transitions, doors and scheduled lifts.
//! Waypoints are world-space millimetres. Traversal is kinematic and uses
//! the simulation clock. Closing a link prevents new entries, while an
//! actor already on a bridge or lift finishes the admitted crossing.
use crate::{
    combat::Vitals,
    map::Placement,
    transform::{GlobalTransform, LocalTransform},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    io,
};
use xrack_ecs::{Component, Entity, EntityRef, Reflect, World};

const LIMIT: usize = 64;
#[derive(Clone, Default, Debug, Reflect)]
pub struct Landing {
    pub millimetres: [i32; 3],
    pub floor: i32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
pub enum Passage {
    #[default]
    Walk,
    Door,
    Bridge,
    Lift,
}
#[derive(Clone, Debug, Reflect)]
pub struct Link {
    pub from: u32,
    pub to: u32,
    pub kind: Passage,
    pub enabled: bool,
    pub one_way: bool,
    pub travel_ticks: u32,
    pub wait_ticks: u32,
}
impl Default for Link {
    fn default() -> Self {
        Self {
            from: 0,
            to: 1,
            kind: Passage::Walk,
            enabled: true,
            one_way: false,
            travel_ticks: 1,
            wait_ticks: 0,
        }
    }
}
#[derive(Component, Clone, Default, Reflect)]
pub struct TraversalMap {
    pub points: Vec<Landing>,
    pub links: Vec<Link>,
}
#[derive(Component, Clone, Default, Reflect)]
pub struct TraversalAgent {
    pub network: EntityRef,
    pub follow: EntityRef,
    pub landing: u32,
    pub goal: u32,
    /// One-based. Zero means the agent stands at a landing.
    pub crossing: u32,
    pub elapsed: u32,
    pub blocked: bool,
    pub replans: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Arrived {
    pub actor: Entity,
    pub landing: u32,
    pub floor: i32,
    pub kind: Passage,
}
impl TraversalMap {
    pub fn validate(&self) -> io::Result<()> {
        if self.points.is_empty()
            || self.points.len() > LIMIT
            || self.links.len() > LIMIT
            || self.links.iter().any(|l| {
                l.from == l.to
                    || l.from as usize >= self.points.len()
                    || l.to as usize >= self.points.len()
                    || !(1..=60000).contains(&l.travel_ticks)
                    || l.wait_ticks > 60000
            })
        {
            return Err(io::Error::other(
                "Invalid traversal map, landing or travel duration",
            ));
        }
        Ok(())
    }
    pub fn set_open(&mut self, index: u32, open: bool) -> io::Result<()> {
        let l = self
            .links
            .get_mut(index as usize)
            .ok_or_else(|| io::Error::other("Unknown traversal link"))?;
        l.enabled = open;
        Ok(())
    }
    fn nearest(&self, x: f64, y: f64, z: f64) -> Option<u32> {
        let distance = |p: &Landing| {
            let [a, b, c] = p.millimetres.map(|v| f64::from(v) * 0.001);
            (a - x).powi(2) + (b - y).powi(2) + (c - z).powi(2)
        };
        self.points
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
            .map(|(i, _)| i as u32)
    }
    /// Minimum elapsed time, with stable tie breaks independent of ECS handles.
    pub fn route(&self, from: u32, to: u32) -> Option<Vec<u32>> {
        self.validate().ok()?;
        let mut cost = [u64::MAX; LIMIT];
        let mut parent = [None; LIMIT];
        self.points.get(from as usize)?;
        self.points.get(to as usize)?;
        let mut queue = BinaryHeap::from([Reverse((0u64, from))]);
        cost[from as usize] = 0;
        while let Some(Reverse((value, at))) = queue.pop() {
            if value != cost[at as usize] {
                continue;
            }
            if at == to {
                let mut path = vec![];
                let mut key = at;
                while let Some((prev, index)) = parent[key as usize] {
                    path.push(index);
                    key = prev;
                }
                path.reverse();
                return Some(path);
            }
            for (i, l) in self.links.iter().enumerate().filter(|(_, l)| l.enabled) {
                let Some(next) = l.next(at) else { continue };
                let candidate = value + u64::from(l.wait_ticks + l.travel_ticks);
                if candidate < cost[next as usize] {
                    cost[next as usize] = candidate;
                    parent[next as usize] = Some((at, i as u32));
                    queue.push(Reverse((candidate, next)));
                }
            }
        }
        None
    }
}
impl Link {
    fn next(&self, from: u32) -> Option<u32> {
        if self.from == from {
            Some(self.to)
        } else if !self.one_way && self.to == from {
            Some(self.from)
        } else {
            None
        }
    }
}

impl TraversalAgent {
    pub fn validate(&self, map: &TraversalMap) -> io::Result<()> {
        map.validate()?;
        if self.landing as usize >= map.points.len()
            || self.goal as usize >= map.points.len()
            || if self.crossing == 0 {
                self.elapsed != 0
            } else {
                map.links.get((self.crossing - 1) as usize).is_none_or(|l| {
                    l.next(self.landing).is_none() || self.elapsed >= l.wait_ticks + l.travel_ticks
                })
            }
        {
            return Err(io::Error::other("Invalid traversal cursor or landing"));
        }
        Ok(())
    }
    fn advance(
        &mut self,
        map: &TraversalMap,
        actor: Entity,
        paths: &mut BTreeMap<(u32, u32, u32), Option<u32>>,
    ) -> Option<([f64; 3], Option<Arrived>)> {
        let start = map
            .points
            .get(self.landing as usize)?
            .millimetres
            .map(|v| f64::from(v) * 0.001);
        if self.crossing != 0 {
            let link = map.links.get((self.crossing - 1) as usize)?;
            if !link.enabled && self.elapsed <= link.wait_ticks {
                self.crossing = 0;
                self.elapsed = 0;
            }
        }
        if self.crossing == 0 {
            self.blocked = false;
            if self.landing == self.goal {
                return Some((start, None));
            }
            self.replans = self.replans.saturating_add(1);
            let hop = paths
                .entry((self.network.id()?, self.landing, self.goal))
                .or_insert_with(|| {
                    map.route(self.landing, self.goal)
                        .and_then(|path| path.first().copied())
                });
            let Some(first) = *hop else {
                self.blocked = true;
                return Some((start, None));
            };
            self.crossing = first + 1;
        }
        let link = map.links.get((self.crossing - 1) as usize)?;
        let dest = link.next(self.landing)?;
        let end = map.points.get(dest as usize)?;
        self.elapsed += 1;
        let ticks = self.elapsed.saturating_sub(link.wait_ticks);
        let fraction = f64::from(ticks) / f64::from(link.travel_ticks);
        let target = end.millimetres.map(|v| f64::from(v) * 0.001);
        let pos = std::array::from_fn(|i| start[i] + (target[i] - start[i]) * fraction);
        let event = if ticks == link.travel_ticks {
            self.landing = dest;
            self.elapsed = 0;
            self.crossing = 0;
            Some(Arrived {
                actor,
                landing: dest,
                floor: end.floor,
                kind: link.kind,
            })
        } else {
            None
        };
        Some((pos, event))
    }
}

fn prepare<'a>(
    world: &'a World,
    ids: &BTreeMap<u32, Entity>,
    actor: Entity,
    agent: &TraversalAgent,
) -> io::Result<(&'a TraversalMap, TraversalAgent)> {
    let map = agent
        .network
        .id()
        .and_then(|id| ids.get(&id))
        .and_then(|&e| world.get::<TraversalMap>(e))
        .ok_or_else(|| io::Error::other("Missing traversal map"))?;
    agent.validate(map)?;
    if world.parent(actor).is_some()
        || world.has::<crate::physics::Body>(actor)
        || world.has::<crate::physics::CharacterMotor>(actor)
        || world.has::<crate::navigation::TopDownController>(actor)
        || world.has::<crate::platform::PlatformController2D>(actor)
        || world.has::<crate::play::Patrol>(actor)
        || world.has::<crate::brain::Brain>(actor)
        || world.has::<crate::play::Destination>(actor)
        || world.has::<crate::squad::SquadGoal>(actor)
        || world.has::<crate::motion::RootMotion>(actor)
        || world
            .get::<crate::pursuit::Pursuit>(actor)
            .is_some_and(|p| p.enabled)
        || world
            .get::<crate::play::Motion>(actor)
            .is_some_and(|m| m.speed != 0)
    {
        return Err(io::Error::other(
            "Traversal requires one kinematic root motion owner",
        ));
    }
    let mut cursor = agent.clone();
    if let Some(key) = agent.follow.id() {
        let target = ids
            .get(&key)
            .and_then(|&e| world.get::<GlobalTransform>(e))
            .ok_or_else(|| io::Error::other("Missing traversal target"))?
            .current
            .origin();
        cursor.goal = map
            .nearest(target.x, target.y, target.z)
            .ok_or_else(|| io::Error::other("Missing pursuit landing"))?;
    }

    Ok((map, cursor))
}
pub(crate) fn validate(world: &World) -> io::Result<()> {
    if world.query::<TraversalAgent>().next().is_none() {
        return Ok(());
    }
    let ids = world.query::<Placement>().map(|(e, p)| (p.id, e)).collect();
    for (actor, agent) in world.query::<TraversalAgent>() {
        prepare(world, &ids, actor, agent)?;
    }
    Ok(())
}

pub(crate) fn step(world: &mut World) -> io::Result<Vec<Arrived>> {
    let mut arrivals = Vec::new();
    if world.query::<TraversalAgent>().next().is_none() {
        return Ok(arrivals);
    }
    let ids = world
        .query::<Placement>()
        .map(|(e, p)| (p.id, e))
        .collect::<BTreeMap<_, _>>();
    // All agents see the same passage state in this step. Never retain a
    // negative route after the next command can reopen a door.
    let mut paths = BTreeMap::new();
    let mut staged = vec![];
    for &actor in ids.values() {
        let Some(agent) = world.get::<TraversalAgent>(actor) else {
            continue;
        };
        if !crate::play::LocalStep::active(world, actor)
            || world.get::<Vitals>(actor).is_some_and(|v| !v.alive())
        {
            continue;
        }
        let (map, mut cursor) = prepare(world, &ids, actor, agent)?;
        let (position, event) = cursor
            .advance(map, actor, &mut paths)
            .ok_or_else(|| io::Error::other("Invalid traversal transition"))?;
        staged.push((actor, cursor, position, event));
    }
    for (actor, cursor, [x, y, z], event) in staged {
        world
            .insert(actor, cursor)
            .map_err(|_| io::Error::other("Detached agent"))?;
        if let Some(p) = world.get_mut::<LocalTransform>(actor) {
            p.set_position(x, y, z);
        }
        if let Some(event) = event {
            arrivals.push(event);
        }
    }
    Ok(arrivals)
}
