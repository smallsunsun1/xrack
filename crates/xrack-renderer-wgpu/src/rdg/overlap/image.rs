//! Texture state is private to one native submission. Cross-queue
//! semaphores always hand off COPY_DST. Keep intermediate images in their
//! shader layouts and schedule split barriers inside one join group.
use super::*;
use std::sync::Arc;

#[derive(Clone)]
pub(in crate::rdg) struct Change {
    pub peer: Access,
    pub split: bool,
    pub signal: Option<Arc<vulkan::Signal>>,
}
impl Change {
    fn immediate(peer: Access) -> Self {
        Self {
            peer,
            split: false,
            signal: None,
        }
    }
}
#[derive(Clone)]
pub(in crate::rdg) struct States {
    pub enter: Option<Change>,
    pub exit: Option<Change>,
}
impl Default for States {
    fn default() -> Self {
        Self {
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
            let mut prev = BTreeMap::<schedule::ViewKey, (usize, usize, Access)>::new();
            for (position, &i) in group.iter().enumerate() {
                for u in &stages[i].uses {
                    let id = schedule::ViewKey::of(u);
                    if matches!(region.kinds[region.slots[&id]], Kind::Buffer { .. }) {
                        continue;
                    }
                    let mut state = States::default();
                    if let Some((j, last, from)) = prev.insert(id, (i, position, u.access)) {
                        let (hazard, opportunity) = policy::queue_image_barrier(
                            from.writes(),
                            u.access.writes(),
                            (position - last - 1) as u64,
                        );
                        let mut signal = None;
                        let split = if opportunity && let Some(vk) = &lane.native {
                            signal = vulkan::Signal::new(vk, &lane.device).ok();
                            signal.is_some()
                        } else {
                            opportunity
                        };
                        if let Some(prior) = result.jobs[j].get_mut(&id) {
                            prior.exit = split.then(|| Change {
                                peer: u.access,
                                split,
                                signal: signal.clone(),
                            });
                            state.enter = hazard.then_some(Change {
                                peer: from,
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
