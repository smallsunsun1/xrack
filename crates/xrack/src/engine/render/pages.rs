//! Static scenery owns only authored identity, mesh and appearance. A page
//! exchange keeps the device rows, never the identities of retired objects.
use super::*;
mod resize;
use crate::game::partition::PersistentId;

#[derive(Clone, Copy)]
pub struct StaticPlacement {
    pub source: Authored,
    pub model: Model,
    pub style: RenderStyle,
}
#[derive(Clone)]
pub struct PreparedPage {
    schema: RenderSchema,
    rows: Vec<(StaticPlacement, Actor)>,
}
/// A capability for replacing only entities originally created by this page.
/// The page holds no renderer handles and never despawns on drop.
#[derive(Default)]
pub struct StaticPage {
    members: Vec<(Entity, Authored)>,
}
impl StaticPage {
    pub fn members(&self) -> &[(Entity, Authored)] {
        &self.members
    }
    /// Initial population, before normal full extraction. The caller still
    /// owns the world and should discard it on an admission error.
    pub fn spawn(world: &mut World, page: PreparedPage) -> Self {
        Self {
            members: page
                .rows
                .into_iter()
                .map(|(p, _)| (world.spawn((p.source, p.model, p.style)), p.source))
                .collect(),
        }
    }
}
impl RenderSchema {
    /// Prepare an immutable, visible scenery page off-thread. A page can
    /// cover part of a cell or multiple cells. Layout is by prefab then ID.
    pub fn prepare_page(&self, mut items: Vec<StaticPlacement>) -> Result<PreparedPage, String> {
        items.sort_unstable_by_key(|p| (p.model.prefab, p.source.key));
        let mut seen = BTreeSet::<PersistentId>::new();
        let mut rows = Vec::with_capacity(items.len());
        for p in items {
            if !seen.insert(p.source.key)
                || !p.style.visible
                || p.style.layers & self.mask.unwrap_or(u64::MAX) == 0
                || p.style.clip.fps != 0.
            {
                return Err("expected distinct visible static placements".into());
            }
            let asset = self
                .rules
                .get(&p.model.prefab)
                .ok_or("unregistered scenery asset")?;
            let actor = actor_from_pose(
                p.model.transform,
                p.style,
                p.style.clip,
                asset,
                p.source.key,
            )?;
            rows.push((p, actor));
        }
        Ok(PreparedPage {
            schema: self.clone(),
            rows,
        })
    }
}
impl RenderWorld {
    /// Call between extractions. Equal per-asset counts let us patch the
    /// existing shards without reprojecting unrelated meshes. For a topology
    /// change use normal ECS edits and extract instead. Validate the entire
    /// transaction before evicting even one entity.
    pub fn exchange_page(
        &mut self,
        w: &mut World,
        live: &mut StaticPage,
        next: PreparedPage,
    ) -> Result<Extraction, String> {
        if self.cursor != Some(w.revision())
            || self.schema() != next.schema
            || live.members.len() != next.rows.len()
        {
            return Err("stale projection or incompatible scenery page".into());
        }
        let mut slots = Vec::with_capacity(live.members.len());
        for (&(id, owner), (item, actor)) in live.members.iter().zip(&next.rows) {
            let slot = self.slot(id).ok_or("missing scenery slot")?;
            if slot.asset != item.model.prefab
                || w.get::<Authored>(id) != Some(&owner)
                || !w.has::<RenderStyle>(id)
                || !w.has::<Model>(id)
                || w.inspect(id).len() != 3
                || w.parent(id).is_some()
                || !w.children(id).is_empty()
            {
                return Err("scenery entity changed ownership, layout or behaviour".into());
            }
            let batch = &self.assets[&slot.asset].batches[slot.batch];
            batch
                .gpu
                .validate_instance(actor, &item.style.binding, 0.)?;
            slots.push(slot);
        }
        let count = slots.len();
        for ((member, slot), (item, actor)) in live.members.iter_mut().zip(slots).zip(next.rows) {
            let batch = &mut self
                .assets
                .get_mut(&slot.asset)
                .ok_or("missing scenery batch")?
                .batches[slot.batch];
            batch
                .gpu
                .update_actor(slot.row, actor, item.style.binding)?;
            let old = member.0;
            self.locations.remove(&old);
            w.despawn(old);
            let id = w.spawn((item.source, item.model, item.style));
            *member = (id, item.source);
            batch.rows[slot.row] = Row {
                id,
                actor,
                binding: item.style.binding,
                pickable: item.style.pickable,
                layers: item.style.layers,
            };
            self.locations.insert(id, slot);
        }
        self.cursor = Some(w.revision());
        self.generation = self.generation.wrapping_add(1);
        Ok(Extraction {
            inspected: count,
            inserted: count,
            removed: count,
            visible: self.locations.len(),
            batches: self.batches().count(),
            ..Default::default()
        })
    }
}

impl RenderWorld {
    /// Shift the shared simulation/render origin between frames. Absolute
    /// WorldPosition and Authored records are intentionally left untouched.
    /// Hosts must apply the returned delta to any out-of-ECS local state.
    pub fn shift_cells(
        &mut self,
        w: &mut World,
        old: crate::game::partition::Cell,
        new: crate::game::partition::Cell,
    ) -> Result<[f64; 3], String> {
        use crate::game::{partition::WorldPosition, transform::LocalTransform};
        if old == new {
            return Ok([0.; 3]);
        }
        if self.cursor != Some(w.revision()) {
            return Err("extract pending edits before rebasing".into());
        }
        let delta = WorldPosition {
            cell: old,
            local: [0.; 3],
        }
        .relative_to(new);
        if delta.iter().any(|v| v.abs() > 1_048_576.)
            || self
                .batches()
                .any(|(_, _, gpu)| !gpu.supports_origin_shift())
        {
            return Err("unsupported rebase distance or particle simulation".into());
        }
        let [x, y, z] = delta;
        let offset = LocalTransform::at(x, y, z).0;
        let roots = w
            .query::<LocalTransform>()
            .filter_map(|(id, _)| {
                (!std::iter::successors(w.parent(id), |&p| w.parent(p))
                    .any(|p| w.has::<LocalTransform>(p)))
                .then_some(id)
            })
            .collect::<Vec<_>>();
        for id in roots {
            if let Some(t) = w.get_mut::<LocalTransform>(id) {
                t.0 = t.0.then(offset);
            }
        }
        for (_, pose) in w.query_mut::<GlobalTransform>() {
            pose.translate(delta);
        }
        // A model attached to a transform carries a mesh-space offset.
        let standalone = w
            .without::<Model, GlobalTransform>()
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        for id in standalone {
            if let Some(m) = w.get_mut::<Model>(id) {
                m.transform = m.transform.then(offset);
            }
        }
        let shift = delta.map(|x| x as f32);
        for asset in self.assets.values_mut() {
            asset.lighting.translate(shift);
            for batch in &mut asset.batches {
                batch.gpu.shift_origin(shift)?;
                for r in &mut batch.rows {
                    for (v, d) in r.actor.position.iter_mut().zip(shift) {
                        *v += d;
                    }
                }
            }
        }
        self.generation = self.generation.wrapping_add(1);
        self.cursor = Some(w.revision());
        Ok(delta)
    }
}
