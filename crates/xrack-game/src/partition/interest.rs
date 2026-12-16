//! Per-peer projections. The caller decides eligibility before we retain
//! any previous payload, so a visibility change is effective immediately.
use super::*;
use crate::replication::{MAX_ENTITIES, NetId, StateFrame};
#[derive(Clone, Copy)]
pub struct InterestBudget {
    pub radius: u8,
    pub retain: u8,
    pub entities: usize,
    pub updates: usize,
}
pub struct InterestSet<T> {
    stream: u64,
    tick: Option<u64>,
    sent: BTreeMap<NetId, (u64, T)>,
}
impl<T: Clone> InterestSet<T> {
    /// Use a new stream identifier and send a full frame after reconnect.
    pub fn new(stream: u64) -> Self {
        Self {
            stream,
            tick: None,
            sent: BTreeMap::new(),
        }
    }
    pub fn project(
        &mut self,
        world: &WorldPartition,
        center: Cell,
        budget: InterestBudget,
        mut eligible: impl FnMut(Entity) -> bool,
        mut project: impl FnMut(Entity) -> T,
    ) -> io::Result<StateFrame<T>> {
        if budget.radius > budget.retain
            || budget.entities > MAX_ENTITIES
            || self.tick.is_some_and(|t| t >= world.tick)
        {
            return Err(invalid("invalid interest window or stale tick"));
        }
        let mut candidates = Vec::new();
        for (&id, &e) in &world.live {
            let d = distance(center, world.rows[&id].position.cell);
            let key = NetId(id.0);
            let known = self.sent.contains_key(&key);
            if d <= u64::from(if known { budget.retain } else { budget.radius }) && eligible(e) {
                candidates.push((d, !known, key, e));
            }
        }
        candidates.sort_unstable();
        candidates.truncate(budget.entities);
        candidates.sort_by_key(|&(d, _, k, _)| (self.sent.get(&k).map(|x| x.0), d, k));
        let mut next = BTreeMap::new();
        for (index, (_, _, key, e)) in candidates.into_iter().enumerate() {
            if index < budget.updates {
                next.insert(key, (world.tick, project(e)));
            } else if let Some(old) = self.sent.get(&key) {
                next.insert(key, old.clone());
            }
        }
        let frame = StateFrame::roots(
            self.stream,
            world.tick,
            next.iter()
                .map(|(&k, (_, data))| (k, data.clone()))
                .collect(),
        )?;
        self.sent = next;
        self.tick = Some(world.tick);
        Ok(frame)
    }
}
