//! Variable-size replacement keeps all rows outside the edited region
//! except for the minimum tail moves needed to keep dense GPU shards.
use super::*;

enum Source {
    New(usize),
    Retained(Row),
}
struct Plan {
    key: u32,
    fresh: Vec<BatchState>,
    lengths: Vec<usize>,
    writes: Vec<(RenderSlot, Source)>,
}

impl PreparedPage {
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    /// Cell-local projections stay reusable across changes of origin.
    pub fn translated(&self, delta: [f64; 3]) -> Self {
        let mut page = self.clone();
        let [x, y, z] = delta;
        let offset = crate::game::transform::LocalTransform::at(x, y, z).0;
        for (placement, actor) in &mut page.rows {
            placement.model.transform = placement.model.transform.then(offset);
            let p = placement.model.transform.origin();
            actor.position = [p.x as f32, p.y as f32, p.z as f32];
        }
        page
    }
}
impl RenderWorld {
    /// Install, replace or evict a page between two completed extractions.
    /// The previous page and live shards survive validation or budget failure.
    /// Compaction may change other slots: always resolve the current slot by
    /// entity. Passing None evicts, and an empty StaticPage admits a new cell.
    pub fn replace_page(
        &mut self,
        w: &mut World,
        live: &mut StaticPage,
        next: Option<PreparedPage>,
        limits: MemoryLimits,
    ) -> Result<Extraction, String> {
        if self.cursor != Some(w.revision())
            || next.as_ref().is_some_and(|p| p.schema != self.schema())
        {
            return Err("stale page projection".into());
        }
        let incoming = next.map(|p| p.rows).unwrap_or_default();
        let mut edits = BTreeMap::<u32, (Vec<RenderSlot>, Vec<usize>)>::new();
        for &(id, owner) in &live.members {
            let slot = self.slot(id).ok_or("missing scenery slot")?;
            if w.get::<Authored>(id) != Some(&owner)
                || !w.has::<Model>(id)
                || !w.has::<RenderStyle>(id)
                || w.inspect(id).len() != 3
                || w.parent(id).is_some()
                || !w.children(id).is_empty()
            {
                return Err("scenery entity changed ownership or behaviour".into());
            }
            edits.entry(slot.asset).or_default().0.push(slot);
        }
        for (i, (p, _)) in incoming.iter().enumerate() {
            edits.entry(p.model.prefab).or_default().1.push(i);
        }
        let mut plans = Vec::new();
        let mut peak = self.memory;
        for (key, (remove, add)) in edits {
            let asset = &self.assets[&key];
            let mut offsets = vec![0usize];
            let mut old = 0;
            for batch in &asset.batches {
                if batch.gpu.actor_count() != batch.rows.len()
                    || *offsets.last().ok_or("missing offset")? != old
                {
                    return Err("inconsistent resident shard".into());
                }
                old += batch.rows.len();
                offsets.push(old - batch.rows.len() + batch.gpu.capacity() as usize);
            }
            let size = old - remove.len() + add.len();
            let mut fresh = Vec::new();
            let mut cap = offsets.last().copied().unwrap_or(0);
            while cap < size {
                let gpu = self.create_shard(asset, asset.batches.len() + fresh.len())?;
                let cost = gpu.reservation();
                peak.source_bytes = peak.source_bytes.saturating_add(cost.source_bytes);
                peak.buffer_bytes = peak.buffer_bytes.saturating_add(cost.buffer_bytes);
                peak.atlas_bytes = peak.atlas_bytes.saturating_add(cost.atlas_bytes);
                limits.check(peak)?;
                let capacity = gpu.capacity() as usize;
                if capacity == 0 {
                    return Err("zero-capacity scenery shard".into());
                }
                cap += capacity;
                offsets.push(cap);
                gpu.submit_scene(asset.lighting.clone(), vec![])?;
                fresh.push(BatchState { gpu, rows: vec![] });
            }
            let slot = |n: usize| {
                let batch = offsets.partition_point(|&start| start <= n) - 1;
                RenderSlot {
                    asset: key,
                    batch,
                    row: n - offsets[batch],
                }
            };
            let retired = remove
                .iter()
                .map(|s| offsets[s.batch] + s.row)
                .collect::<BTreeSet<_>>();
            let mut tail = (size..old).filter(|n| !retired.contains(n));
            let mut newcomers = add.into_iter();
            let mut writes = Vec::new();
            for n in retired
                .iter()
                .copied()
                .take_while(|&i| i < size)
                .chain(old..size)
            {
                let dest = slot(n);
                let src = if let Some(i) = newcomers.next() {
                    Source::New(i)
                } else {
                    let from = slot(tail.next().ok_or("missing tail row")?);
                    Source::Retained(asset.batches[from.batch].rows[from.row])
                };
                let (a, b) = match &src {
                    Source::New(i) => (&incoming[*i].1, &incoming[*i].0.style.binding),
                    Source::Retained(r) => (&r.actor, &r.binding),
                };
                let batch = asset
                    .batches
                    .get(dest.batch)
                    .unwrap_or_else(|| &fresh[dest.batch - asset.batches.len()]);
                batch.gpu.validate_instance(a, b, 0.)?;
                writes.push((dest, src));
            }
            let lengths = offsets
                .windows(2)
                .take_while(|r| r[0] < size)
                .map(|r| r[1].min(size) - r[0])
                .collect();
            plans.push(Plan {
                key,
                fresh,
                lengths,
                writes,
            });
        }
        let mut stats = Extraction {
            removed: live.members.len(),
            inserted: incoming.len(),
            ..Default::default()
        };
        for (id, _) in live.members.drain(..) {
            self.locations.remove(&id);
            w.despawn(id);
        }
        for (p, _) in &incoming {
            live.members
                .push((w.spawn((p.source, p.model, p.style)), p.source));
        }
        for plan in plans {
            let asset = self.assets.get_mut(&plan.key).ok_or("missing page asset")?;
            stats.allocated += plan.fresh.len();
            asset.batches.extend(plan.fresh);
            stats.released += asset.batches.len() - plan.lengths.len();
            asset.batches.truncate(plan.lengths.len());
            let mut writes = plan.writes.into_iter().peekable();
            for (index, (b, len)) in asset.batches.iter_mut().zip(plan.lengths).enumerate() {
                let old = b.rows.len();
                let mut append = vec![];
                while writes.peek().is_some_and(|(s, _)| s.batch == index) {
                    let (slot, source) = writes.next().ok_or("missing slot edit")?;
                    let row = match source {
                        Source::Retained(row) => {
                            stats.updated += 1;
                            row
                        }
                        Source::New(i) => {
                            let (item, actor) = incoming[i];
                            Row {
                                id: live.members[i].0,
                                actor,
                                binding: item.style.binding,
                                pickable: item.style.pickable,
                                layers: item.style.layers,
                            }
                        }
                    };
                    if slot.row < old {
                        b.gpu.update_actor(slot.row, row.actor, row.binding)?;
                        b.rows[slot.row] = row;
                    } else {
                        b.rows.push(row);
                        append.push((row.actor, row.binding));
                    }
                    self.locations.insert(row.id, slot);
                }
                if len != old {
                    b.gpu.replace_tail(old.min(len), &append)?;
                    b.rows.truncate(len);
                }
            }
        }
        let mut memory = WorldReservation::default();
        for (_, _, gpu) in self.batches() {
            let cost = gpu.reservation();
            memory.source_bytes += cost.source_bytes;
            memory.buffer_bytes += cost.buffer_bytes;
            memory.atlas_bytes += cost.atlas_bytes;
            stats.batches += 1;
        }
        self.memory = memory;
        self.cursor = Some(w.revision());
        self.generation = self.generation.wrapping_add(1);
        stats.visible = self.locations.len();
        stats.inspected = stats.removed + stats.inserted + stats.updated;
        Ok(stats)
    }
}
