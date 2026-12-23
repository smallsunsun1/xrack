//! Script-directed state machine playback. The component records an intent,
//! never a list of borrowed edges. Restore and graph edits rebuild the route.
use super::{Player, transitions::Step};
use crate::graph::{AdvanceMode, Domain, Graph, Guard, MotionGraph, NodeKind};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};
use xrack_ecs::{Component, Entity, Reflect};

#[derive(Clone, Copy, Debug, Default, Reflect, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackMode {
    /// Movement, combat and authored guards select the next state.
    #[default]
    Automatic,
    /// Follow authored edges, then hold the destination until released.
    Travel,
    /// Enter the requested state directly on the next fixed step.
    Start,
    /// Continue playing the selected clip without taking automatic edges.
    Hold,
}

#[derive(Component, Clone, Copy, Debug, Reflect, PartialEq, Eq)]
pub struct MotionPlayback {
    pub mode: PlaybackMode,
    #[inspect(label = "Destination state")]
    pub target: u32,
    #[inspect(label = "Restart on direct entry")]
    pub reset: bool,
}

impl Default for MotionPlayback {
    fn default() -> Self {
        Self {
            mode: PlaybackMode::Automatic,
            target: 0,
            reset: true,
        }
    }
}

impl MotionPlayback {
    /// Request a minimum-priority-sum route. A disconnected target is entered
    /// directly. A missing target causes a rejection on the next fixed step.
    pub fn travel(&mut self, target: u32, reset_on_teleport: bool) {
        *self = Self {
            mode: PlaybackMode::Travel,
            target,
            reset: reset_on_teleport,
        };
    }
    pub fn start(&mut self, target: u32, reset: bool) {
        *self = Self {
            mode: PlaybackMode::Start,
            target,
            reset,
        };
    }
    pub fn release(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionCause {
    Automatic,
    Travel,
    Start,
    Teleport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionResult {
    Arrived {
        entity: Entity,
        target: u32,
        teleported: bool,
    },
    Rejected {
        entity: Entity,
        target: u32,
    },
}

impl MotionGraph {
    /// IDs after the starting state, including the destination. Returns an
    /// empty path when already there and None when a teleport is required.
    /// Minimize total priority, breaking ties in authored outgoing order.
    pub fn travel_path(&self, from: u32, to: u32) -> Result<Option<Vec<u32>>, &'static str> {
        let graph = &self.graph;
        graph.validate(Domain::Motion)?;
        let mut routes = Routes::new(graph);
        if !routes.slots.contains_key(&from) || !routes.slots.contains_key(&to) {
            return Err("Unknown motion state");
        }
        routes.select(graph, to);
        let mut path = Vec::new();
        let mut id = from;
        while id != to {
            let Some(index) = routes.next[routes.slots[&id]] else {
                return Ok(None);
            };
            id = graph.wires[index].to;
            path.push(id);
        }
        Ok(Some(path))
    }
}

/// Dense slots are private to one graph revision. One reverse Dijkstra pass
/// computes all next hops for the current goal. Reuse them across ticks.
pub(super) struct Routes {
    slots: BTreeMap<u32, usize>,
    pub outgoing: Vec<Vec<usize>>,
    incoming: Vec<Vec<(usize, u16)>>,
    next: Vec<Option<usize>>,
    goal: Option<u32>,
}

impl Routes {
    /// Called only for validated graphs.
    pub fn new(graph: &Graph) -> Self {
        let slots: BTreeMap<_, _> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let mut outgoing = vec![Vec::new(); slots.len()];
        let mut incoming = vec![Vec::new(); slots.len()];
        for (i, wire) in graph.wires.iter().enumerate() {
            if wire.advance != AdvanceMode::Disabled {
                let source = slots[&wire.from];
                outgoing[source].push(i);
                incoming[slots[&wire.to]].push((source, wire.priority));
            }
        }
        Self {
            next: vec![None; slots.len()],
            slots,
            outgoing,
            incoming,
            goal: None,
        }
    }
    pub fn slot(&self, node: u32) -> Option<usize> {
        self.slots.get(&node).copied()
    }
    fn select(&mut self, graph: &Graph, goal: u32) {
        if self.goal == Some(goal) {
            return;
        }
        self.goal = Some(goal);
        let end = self.slots[&goal];
        let mut distance = vec![u32::MAX; self.slots.len()];
        distance[end] = 0;
        let mut queue = BinaryHeap::from([Reverse((0, end))]);
        while let Some(Reverse((cost, at))) = queue.pop() {
            if cost != distance[at] {
                continue;
            }
            for &(source, priority) in &self.incoming[at] {
                // Each simple path has at most 255 edges of cost <= 999.
                let candidate = cost + u32::from(priority);
                if candidate < distance[source] {
                    distance[source] = candidate;
                    queue.push(Reverse((candidate, source)));
                }
            }
        }
        // Resolve equal costs in authored order, independent of heap order.
        // Positive costs ensure the distance strictly decreases at each hop.
        for (i, edges) in self.outgoing.iter().enumerate() {
            self.next[i] = edges.iter().copied().find(|&e| {
                let wire = &graph.wires[e];
                let tail = distance[self.slots[&wire.to]];
                tail.checked_add(u32::from(wire.priority)) == Some(distance[i])
            });
        }
    }

    pub fn drive<'a>(
        &mut self,
        graph: &'a Graph,
        entity: Entity,
        player: &Player,
        request: &mut MotionPlayback,
    ) -> Option<(Step<'a>, Option<MotionResult>)> {
        let target = request.target;
        self.slot(target)?;
        let current = self.slot(player.node).map_or(graph.entry, |_| player.node);
        let mut node = target;
        let mut edge = None;
        let mut reset = request.reset;
        let cause = match request.mode {
            PlaybackMode::Automatic => return None,
            PlaybackMode::Hold | PlaybackMode::Start => MotionCause::Start,
            PlaybackMode::Travel if current == target => {
                reset = false;
                MotionCause::Travel
            }
            PlaybackMode::Travel => {
                self.select(graph, target);
                if let Some(i) = self.next[self.slots[&current]] {
                    let wire = &graph.wires[i];
                    let hold = match wire.guard {
                        Guard::After(ticks) => ticks,
                        _ => 0,
                    };
                    if player.ticks < hold
                        || (player.previous.is_some() && player.ticks < player.fade)
                    {
                        node = current;
                    } else {
                        node = wire.to;
                        edge = Some(wire);
                    }
                    reset = true;
                    MotionCause::Travel
                } else {
                    MotionCause::Teleport
                }
            }
        };
        let NodeKind::State { pose, .. } = graph.nodes[self.slots[&node]].kind else {
            return None;
        };
        let completed = node == target && request.mode != PlaybackMode::Hold;
        let restart = reset && request.mode == PlaybackMode::Start;
        let result = completed.then_some(MotionResult::Arrived {
            entity,
            target,
            teleported: cause == MotionCause::Teleport,
        });
        if completed {
            request.mode = PlaybackMode::Hold;
        }
        Some((
            Step {
                current,
                node,
                pose,
                edge,
                cause,
                restart,
                reset,
            },
            result,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GameApp,
        animation::{Animator, AnimatorPlugin, MotionTransition, Pose},
        graph::Wire,
        transform::LocalTransform,
    };
    use std::time::Duration;
    use xrack_ecs::Registry;

    fn machine() -> MotionGraph {
        let mut motion = MotionGraph::default();
        motion.graph.wires = [
            (1, 3, Guard::After(1), 2),
            (1, 2, Guard::Match, 1),
            (2, 4, Guard::Match, 1),
            (3, 1, Guard::After(0), 0),
            (3, 4, Guard::Match, 2),
            (4, 1, Guard::After(0), 0),
        ]
        .map(|(from, to, guard, blend)| Wire {
            from,
            to,
            guard,
            blend,
            ..Default::default()
        })
        .into();
        motion
    }
    #[test]
    fn weighted_travel_ignores_disabled_edges_and_preserves_tie_order()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::graph::motion::MotionSet;
        let mut motion = machine();
        motion.graph.wires.insert(
            0,
            Wire {
                from: 1,
                to: 4,
                priority: 4,
                ..Default::default()
            },
        );
        let path = |m: &MotionGraph| m.travel_path(1, 4);
        // The direct edge is more expensive. A tie between indirect paths
        // respects source order even though #2 has a smaller ID than #3.
        assert_eq!(path(&motion)?, Some(vec![3, 4]));
        motion.graph.wires[1].advance = AdvanceMode::Disabled;
        motion.graph.wires[2].advance = AdvanceMode::Travel;
        assert_eq!(path(&motion)?, Some(vec![2, 4]));
        assert_eq!(motion.graph.transition(1, Pose::Travel, 500), None);
        motion.graph.wires[0].priority = 2;
        assert_eq!(path(&motion)?, Some(vec![4]));
        motion.graph.wires[0].priority = 999;
        let asset = MotionSet::from_graph("Tests".into(), &motion.graph)?.encode()?;
        let decoded = MotionSet::decode(&asset)?.compile()?;
        assert_eq!(decoded, motion);
        assert_eq!(path(&decoded)?, Some(vec![2, 4]));
        motion.graph.wires[2].advance = AdvanceMode::Disabled;
        assert_eq!(path(&motion)?, Some(vec![4]));
        motion.graph.wires[0].advance = AdvanceMode::Disabled;
        assert_eq!(path(&motion)?, None);
        assert_eq!(motion.travel_path(1, 1)?, Some(Vec::new()));
        for invalid in [0, 1000] {
            motion.graph.wires[0].priority = invalid;
            assert!(path(&motion).is_err());
            assert_eq!(
                motion
                    .graph
                    .validate_detailed(Domain::Motion)
                    .unwrap_err()
                    .path,
                "wires[0].priority"
            );
        }
        motion.graph.wires[0].priority = 1;
        motion.graph.wires[2].to = 500;
        let issue = motion.graph.validate_detailed(Domain::Motion).unwrap_err();
        assert_eq!(issue.path, "wires[2].to");
        assert_eq!(motion.graph.validate(Domain::Motion), Err(issue.reason));
        Ok(())
    }
    #[test]
    fn shortest_route_has_stable_priority_and_recomputes_on_live_edits()
    -> Result<(), Box<dyn std::error::Error>> {
        let motion = machine();
        assert_eq!(motion.travel_path(1, 4)?, Some(vec![3, 4]));
        assert_eq!(motion.travel_path(1, 1)?, Some(vec![]));
        assert_eq!(motion.travel_path(1, 5)?, None);
        assert!(motion.travel_path(1, 6).is_err());
        let mut app = GameApp::new(Duration::from_millis(20))?;
        app.add_plugin(AnimatorPlugin)?;
        let mut control = MotionPlayback::default();
        control.travel(4, true);
        let e = app.world.spawn((
            LocalTransform::default(),
            Animator::default(),
            motion,
            control,
        ));
        let mut reg = Registry::default();
        reg.register::<MotionPlayback>("control")?;
        reg.register::<MotionGraph>("motion")?;
        reg.register::<Player>("position")?;
        for (i, expected) in [1, 1, 3, 3, 3, 4, 4].into_iter().enumerate() {
            app.step()?;
            let world = &mut app.world;
            assert_eq!(world.get::<Player>(e).unwrap().node, expected);
            let events = world.current_events::<MotionResult>();
            if i == 5 {
                assert_eq!(
                    events,
                    &[MotionResult::Arrived {
                        entity: e,
                        target: 4,
                        teleported: false
                    }]
                );
            } else {
                assert!(events.is_empty());
            }
            if i == 2 {
                assert_eq!(
                    world.current_events::<MotionTransition>()[0].cause,
                    MotionCause::Travel
                );
                let fields = reg.capture_checked(world, e)?;
                let copy = world.spawn((LocalTransform::default(), Animator::default()));
                reg.apply(world, copy, &fields)?;
                assert_eq!(
                    world.get::<MotionPlayback>(e),
                    world.get::<MotionPlayback>(copy)
                );
                world
                    .get_mut::<MotionGraph>(copy)
                    .unwrap()
                    .graph
                    .wires
                    .retain(|w| w.from != 3 || w.to != 4);
                // An edit changes the route via #1. The copy must not use the old edge.
                for _ in 0..3 {
                    app.step()?;
                }
                assert_eq!(app.world.get::<Player>(copy).unwrap().node, 1);
                assert_eq!(app.world.get::<Player>(e).unwrap().node, 4);
                app.world.despawn(copy);
                reg.apply(&mut app.world, e, &fields)?;
            }
        }
        app.world.get_mut::<MotionPlayback>(e).unwrap().release();
        app.step()?;
        assert_eq!(app.world.get::<Player>(e).unwrap().node, 1);
        Ok(())
    }
    #[test]
    fn direct_entry_preserves_phase_or_restarts_and_rejects_removed_goals()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        app.add_plugin(AnimatorPlugin)?;
        let mut control = MotionPlayback::default();
        control.start(1, true);
        let e = app.world.spawn((
            LocalTransform::default(),
            Animator::default(),
            machine(),
            control,
        ));
        for _ in 0..5 {
            app.step()?;
        }
        let ticks = app.world.get::<Player>(e).unwrap().ticks;
        assert_eq!(ticks, 4);
        app.world
            .get_mut::<MotionPlayback>(e)
            .unwrap()
            .travel(5, false);
        app.step()?;
        assert_eq!(app.world.get::<Player>(e).unwrap().ticks, ticks);
        assert_eq!(
            app.world.current_events::<MotionResult>(),
            &[MotionResult::Arrived {
                entity: e,
                target: 5,
                teleported: true
            }]
        );
        assert_eq!(
            app.world.current_events::<MotionTransition>()[0].cause,
            MotionCause::Teleport
        );
        app.world
            .get_mut::<MotionPlayback>(e)
            .unwrap()
            .start(5, true);
        app.step()?;
        assert_eq!(app.world.get::<Player>(e).unwrap().ticks, 0);
        assert_eq!(
            app.world.current_events::<MotionTransition>()[0].cause,
            MotionCause::Start
        );
        app.world
            .get_mut::<MotionGraph>(e)
            .unwrap()
            .graph
            .remove(5)?;
        app.step()?;
        assert_eq!(
            app.world.current_events::<MotionResult>(),
            &[MotionResult::Rejected {
                entity: e,
                target: 5
            }]
        );
        assert_eq!(
            app.world.get::<MotionPlayback>(e).unwrap().mode,
            PlaybackMode::Automatic
        );
        app.step()?;
        assert!(app.world.current_events::<MotionResult>().is_empty());
        Ok(())
    }
}
