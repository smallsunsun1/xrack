//! Small ordered membership changes in a resident batch. Unlike a swap
//! removal, a suffix replacement preserves the order of a fresh extraction.
use super::*;

pub(super) const MAX_PATCH: usize = 128;

#[derive(Default)]
pub(super) struct Tail {
    pub(super) removed: Vec<(RenderSlot, Entity)>,
    pub(super) added: Vec<(Row, Option<Movement>)>,
}

impl RenderWorld {
    pub(super) fn check_tails(
        &self,
        changes: &BTreeMap<u32, Tail>,
        seconds: f32,
        limits: MemoryLimits,
    ) -> Result<bool, String> {
        // Dirty entity IDs were sorted before projection. A valid removal
        // sequence must therefore coincide with a suffix of the last shard.
        for (&asset, tail) in changes {
            let Some(batches) = self.assets.get(&asset).map(|asset| &asset.batches) else {
                return Ok(false);
            };
            let Some(batch) = batches.last() else {
                return Ok(false);
            };
            let Some(retain) = batch.rows.len().checked_sub(tail.removed.len()) else {
                return Ok(false);
            };
            if retain == 0
                || batch.gpu.actor_count() != batch.rows.len()
                || retain + tail.added.len() > batch.gpu.capacity() as usize
                || tail.removed.iter().enumerate().any(|(i, (slot, id))| {
                    slot.batch != batches.len() - 1
                        || slot.row != retain + i
                        || batch.rows[retain + i].id != *id
                })
                || tail
                    .added
                    .first()
                    .is_some_and(|(row, _)| row.id <= batch.rows[retain - 1].id)
            {
                return Ok(false);
            }
            for (row, _) in &tail.added {
                batch
                    .gpu
                    .validate_resident_edit(&row.actor, &row.binding, seconds)?;
            }
        }
        limits.check(self.memory)?;
        Ok(true)
    }

    pub(super) fn apply_tails(&mut self, delta: &mut Delta) -> Result<(usize, usize), String> {
        if delta.tails.is_empty() {
            return Ok((0, 0));
        }
        let (mut inserted, mut removed) = (0, 0);
        for (asset, tail) in std::mem::take(&mut delta.tails) {
            let batches = &mut self
                .assets
                .get_mut(&asset)
                .ok_or("missing render asset")?
                .batches;
            let index = batches.len() - 1;
            let batch = &mut batches[index];
            let retain = batch.rows.len() - tail.removed.len();
            let upload: Vec<_> = tail
                .added
                .iter()
                .map(|(r, _)| (r.actor, r.binding))
                .collect();
            batch.gpu.replace_tail(retain, &upload)?;
            for (_, id) in tail.removed {
                self.locations.remove(&id);
                self.interpolating.remove(&id);
                removed += 1;
            }
            batch.rows.truncate(retain);
            for (row, moving) in tail.added {
                let slot = RenderSlot {
                    asset,
                    batch: index,
                    row: batch.rows.len(),
                };
                self.locations.insert(row.id, slot);
                batch.rows.push(row);
                // The ordinary edit loop maintains the interpolation index.
                // Its equality check skips this already-published actor.
                delta.edits.push((slot, row, moving));
                inserted += 1;
            }
        }
        if inserted != 0 {
            delta
                .edits
                .sort_unstable_by_key(|(s, _, _)| (s.asset, s.batch, s.row));
        }
        self.generation = self.generation.wrapping_add(1);
        Ok((inserted, removed))
    }
}
