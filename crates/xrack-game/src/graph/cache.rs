//! Schedule-local execution plans. Authored components remain the source of
//! truth, including after live edits, checkpoint restore and world replacement.
use std::collections::HashMap;
use xrack_ecs::{Component, Entity, Revision, World};

pub(crate) struct CompiledGraphs<G, P> {
    revision: Revision,
    actors: HashMap<Entity, P>,
    compile: fn(&G) -> Option<P>,
}

impl<G: Component, P> CompiledGraphs<G, P> {
    pub(crate) fn new(compile: fn(&G) -> Option<P>) -> Self {
        Self {
            revision: Revision::default(),
            actors: HashMap::new(),
            compile,
        }
    }

    pub(crate) fn refresh(&mut self, world: &World) {
        if !world.component_changed::<G>(self.revision) {
            return;
        }
        if !world.revision().same_world(self.revision) {
            self.actors.clear();
        } else if world.membership_changed::<G>(self.revision) {
            self.actors.retain(|&id, _| world.has::<G>(id));
        }
        for (id, source) in world.changed::<G>(self.revision) {
            if let Some(plan) = (self.compile)(source) {
                self.actors.insert(id, plan);
            } else {
                // A temporarily invalid edit must not replay the old edges.
                self.actors.remove(&id);
            }
        }
        self.revision = world.revision();
    }

    pub(crate) fn get_mut(&mut self, actor: Entity) -> Option<&mut P> {
        self.actors.get_mut(&actor)
    }

    pub(crate) fn get(&self, actor: Entity) -> Option<&P> {
        self.actors.get(&actor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::DecisionGraph;

    #[test]
    fn rebuilds_only_edited_graphs_and_reconciles_world_changes() {
        let mut cache = CompiledGraphs::new(|graph: &DecisionGraph| {
            (graph.graph.entry != 0).then(|| Box::new(graph.graph.entry))
        });
        let mut world = World::new();
        let a = world.spawn((DecisionGraph::default(),));
        let b = world.spawn((DecisionGraph::default(),));
        cache.refresh(&world);
        let original = std::ptr::from_ref(cache.get(b).unwrap().as_ref());
        let revision = cache.revision;
        world.spawn(());
        cache.refresh(&world);
        assert_eq!(cache.revision, revision);
        world.get_mut::<DecisionGraph>(a).unwrap().graph.entry = 7;
        cache.refresh(&world);
        assert_eq!(cache.get(a).map(Box::as_ref), Some(&7));
        assert_eq!(std::ptr::from_ref(cache.get(b).unwrap().as_ref()), original);
        world.get_mut::<DecisionGraph>(a).unwrap().graph.entry = 0;
        cache.refresh(&world);
        assert!(cache.get(a).is_none());
        world.despawn(b);
        cache.refresh(&world);
        assert!(cache.actors.is_empty());
        world.insert(a, DecisionGraph::default()).unwrap();
        cache.refresh(&world);
        assert!(cache.get(a).is_some());
        cache.refresh(&World::new());
        assert!(cache.actors.is_empty());
    }
}
