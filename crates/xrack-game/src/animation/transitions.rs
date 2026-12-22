//! Runtime-only dispatch for motion graphs. Keep the authored graph intact
//! for inspector queries, hot edits and restoring an existing player's state.
use super::Pose;
use crate::graph::{CompiledGraphs, Domain, Graph, Guard, MotionGraph, NodeKind, Wire};
use std::collections::BTreeMap;
use xrack_ecs::{Entity, World};

pub(super) struct MotionPlans(CompiledGraphs<MotionGraph, Plan>);

impl Default for MotionPlans {
    fn default() -> Self {
        Self(CompiledGraphs::new(|source: &MotionGraph| {
            Plan::compile(&source.graph)
        }))
    }
}

impl MotionPlans {
    pub fn refresh(&mut self, world: &World) {
        self.0.refresh(world);
    }

    pub fn view<'a>(&'a self, world: &'a World, id: Entity) -> Option<View<'a>> {
        Some(View {
            graph: &world.get::<MotionGraph>(id)?.graph,
            plan: self.0.get(id),
        })
    }
}

struct State {
    pose: Pose,
    edges: Vec<Edge>,
}

struct Edge {
    wire: usize,
    target: Pose,
    guard: Guard,
}

struct Plan {
    states: BTreeMap<u32, State>,
}

fn pose(graph: &Graph, id: u32) -> Option<Pose> {
    match graph.node(id)?.kind {
        NodeKind::State { pose, .. } => Some(pose),
        _ => None,
    }
}

impl Plan {
    fn compile(graph: &Graph) -> Option<Self> {
        // Validate every authored edge, including disconnected islands.
        graph.validate(Domain::Motion).ok()?;
        let mut states = BTreeMap::new();
        let mut pending = vec![graph.entry];
        while let Some(id) = pending.pop() {
            if states.contains_key(&id) {
                continue;
            }
            let mut edges = Vec::<Edge>::new();
            for (wire, edge) in graph.wires.iter().enumerate().filter(|(_, e)| e.from == id) {
                let target = pose(graph, edge.to)?;
                // Match compares the requested pose with the destination.
                // Normalize only the test, retaining the original wire for events.
                let guard = match edge.guard {
                    Guard::Match => Guard::On(target),
                    guard => guard,
                };
                if edges.iter().any(|prior| match (prior.guard, guard) {
                    (Guard::After(a), Guard::After(b)) => a <= b,
                    (a, b) => a == b,
                }) {
                    continue;
                }
                edges.push(Edge {
                    wire,
                    target,
                    guard,
                });
                pending.push(edge.to);
                if guard == Guard::After(0) {
                    break;
                }
            }
            states.insert(
                id,
                State {
                    pose: pose(graph, id)?,
                    edges,
                },
            );
        }
        Some(Self { states })
    }
}

#[derive(Clone, Copy)]
pub(super) struct View<'a> {
    pub graph: &'a Graph,
    plan: Option<&'a Plan>,
}

pub(super) struct Step<'a> {
    pub current: u32,
    pub pose: Pose,
    pub edge: Option<&'a Wire>,
}

impl<'a> View<'a> {
    pub fn resolve(self, node: u32, input: Pose, elapsed: u32) -> Option<Step<'a>> {
        let from = if node == 0 { self.graph.entry } else { node };
        if let Some(state) = self.plan.and_then(|plan| plan.states.get(&from)) {
            let selected = state.edges.iter().find(|edge| match edge.guard {
                Guard::After(ticks) => elapsed >= ticks,
                Guard::On(pose) => input == pose,
                Guard::Match => input == edge.target,
            });
            return Some(Step {
                current: from,
                pose: selected.map_or(state.pose, |edge| edge.target),
                edge: selected.map(|edge| &self.graph.wires[edge.wire]),
            });
        }
        // A snapshot or live edit can put the player outside the reachable
        // set. Preserve that state until it transitions back or disappears.
        let current = if self.graph.node(node).is_some() {
            node
        } else {
            self.graph.entry
        };
        let edge = self.graph.transition(current, input, elapsed);
        Some(Step {
            current,
            pose: pose(self.graph, edge.map_or(current, |e| e.to))?,
            edge,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Animator;

    fn wire(from: u32, to: u32, guard: Guard) -> Wire {
        Wire {
            from,
            to,
            guard,
            blend: to * 2,
        }
    }

    #[test]
    fn indexed_edges_match_authored_priority_including_restored_islands() {
        let mut graph = Graph::from_animator(&Animator::default());
        graph.wires = vec![
            wire(1, 2, Guard::Match),
            wire(1, 3, Guard::On(Pose::Travel)), // shadowed by the first edge
            wire(1, 4, Guard::After(5)),
            wire(1, 5, Guard::After(7)), // shadowed by the earlier threshold
            wire(2, 1, Guard::After(0)),
            wire(2, 5, Guard::Match),
            wire(3, 5, Guard::Match), // island reachable only by restoring a player
            wire(4, 1, Guard::After(2)),
        ];
        let plan = Plan::compile(&graph).unwrap();
        assert_eq!(plan.states.keys().copied().collect::<Vec<_>>(), [1, 2, 4]);
        assert_eq!(plan.states[&1].edges.len(), 2);
        assert_eq!(plan.states[&2].edges.len(), 1);
        let view = View {
            graph: &graph,
            plan: Some(&plan),
        };
        for node in [0, 1, 2, 3, 4, 5, 99] {
            let current = if graph.node(node).is_some() {
                node
            } else {
                graph.entry
            };
            for input in [
                Pose::Idle,
                Pose::Travel,
                Pose::Cast,
                Pose::Hurt,
                Pose::Fallen,
            ] {
                for elapsed in [0, 1, 2, 4, 5, 7, u32::MAX] {
                    let edge = graph.transition(current, input, elapsed);
                    let step = view.resolve(node, input, elapsed).unwrap();
                    assert_eq!(step.current, current);
                    assert_eq!(step.edge, edge);
                    assert_eq!(
                        Some(step.pose),
                        pose(&graph, edge.map_or(current, |e| e.to))
                    );
                }
            }
        }
    }

    #[test]
    fn changes_rebuild_only_modified_graphs_and_drop_stale_plans() {
        let mut world = World::new();
        let actor = world.spawn((MotionGraph::default(),));
        let mut plans = MotionPlans::default();
        plans.refresh(&world);
        let selected = |plans: &MotionPlans, world: &World| {
            plans
                .view(world, actor)
                .unwrap()
                .resolve(1, Pose::Travel, 0)
                .unwrap()
                .edge
                .map(|e| e.to)
        };
        assert_eq!(selected(&plans, &world), Some(2));
        world.get_mut::<MotionGraph>(actor).unwrap().graph.wires =
            vec![wire(1, 4, Guard::After(0))];
        plans.refresh(&world);
        assert_eq!(selected(&plans, &world), Some(4));
        world.get_mut::<MotionGraph>(actor).unwrap().graph.wires =
            vec![wire(1, 88, Guard::After(0))];
        plans.refresh(&world);
        assert!(plans.0.get(actor).is_none());
        assert_eq!(selected(&plans, &world), None);
        world.insert(actor, MotionGraph::default()).unwrap();
        plans.refresh(&world);
        assert_eq!(selected(&plans, &world), Some(2));
        world.remove::<MotionGraph>(actor);
        plans.refresh(&world);
        assert!(plans.0.get(actor).is_none());
        assert!(plans.view(&world, actor).is_none());
    }
}
