//! Texture state is private to one native submission. Cross-queue
//! semaphores always hand off COPY_DST. Keep intermediate images in their
//! shader layouts and schedule split barriers inside one join group.
use super::*;
use std::sync::Arc;

#[derive(Clone)]
pub(in crate::rdg) struct Change {
    pub peer: Access,
    pub source_clear: bool,
    pub split: bool,
    pub signal: Option<Arc<vulkan::Signal>>,
}
impl Change {
    fn immediate(peer: Access) -> Self {
        Self {
            peer,
            source_clear: false,
            split: false,
            signal: None,
        }
    }
}
#[derive(Clone)]
pub(in crate::rdg) struct States {
    pub initialize: bool,
    pub enter: Option<Change>,
    pub exit: Option<Change>,
}
impl Default for States {
    fn default() -> Self {
        Self {
            initialize: false,
            enter: Some(Change::immediate(Access::CopyDst)),
            exit: Some(Change::immediate(Access::CopyDst)),
        }
    }
}
#[derive(Default)]
pub(super) struct Images {
    pub jobs: Vec<BTreeMap<schedule::ViewKey, States>>,
    // (resource, producer, consumer, layout transition needed, split)
    pub edges: Vec<(usize, usize, usize, bool, bool)>,
}
impl Images {
    pub fn plan(lane: &ComputeLane, region: &schedule::Fork, plan: &Plan) -> Self {
        if !region
            .kinds
            .iter()
            .any(|k| !matches!(k, Kind::Buffer { .. }))
        {
            return Self::default();
        }
        let stages = &plan.passes[region.start..region.end];
        let mut result = Self {
            jobs: vec![BTreeMap::new(); stages.len()],
            ..Default::default()
        };
        for (_, group) in &region.joins {
            // The queue can reorder disconnected components. Never rely on
            // the order between command lists in distinct component groups.
            // A slot can change logical owner inside this submission.
            // Track the actual image, including the outgoing view's state.
            let mut prev = BTreeMap::new();
            for (position, &i) in group.iter().enumerate() {
                for (u, &id) in stages[i].uses.iter().zip(&region.operands[i]) {
                    if matches!(region.kinds[region.slots[&id]], Kind::Buffer { .. })
                        || result.jobs[i].contains_key(&id)
                    {
                        continue;
                    }
                    let mut state = States::default();
                    let slot = region.slots[&id];
                    if let Some((j, last, from, old)) =
                        prev.insert(slot, (i, position, u.access, id))
                    {
                        // The initial handoff already initialized this slot.
                        // Elide only the second clear when every destination
                        // invocation stores a texel with no dependence on it.
                        state.initialize = old != id && !region.full_store.contains(&id);
                        debug_assert!(
                            !state.initialize
                                || (region.reused_images.contains(&id)
                                    && u.access == Access::StorageWrite)
                        );
                        let (hazard, opportunity) = policy::queue_image_barrier(
                            from.writes(),
                            u.access.writes(),
                            from != Access::Sample,
                            u.access != Access::Sample,
                            (position - last - 1) as u64,
                        );
                        let mut signal = None;
                        let split = if opportunity && let Some(vk) = &lane.native {
                            signal = vulkan::Signal::new(vk, &lane.device).ok();
                            signal.is_some()
                        } else {
                            opportunity
                        };
                        if let Some(prior) = result.jobs[j].get_mut(&old) {
                            prior.exit = split.then(|| Change {
                                peer: u.access,
                                source_clear: prior.initialize,
                                split,
                                signal: signal.clone(),
                            });
                            state.enter = hazard.then_some(Change {
                                peer: from,
                                source_clear: prior.initialize,
                                split,
                                signal,
                            });
                            result.edges.push((
                                id.resource.0,
                                stages[j].index,
                                stages[i].index,
                                hazard,
                                split,
                            ));
                        }
                    }
                    result.jobs[i].insert(id, state);
                }
            }
        }
        result
    }
}
