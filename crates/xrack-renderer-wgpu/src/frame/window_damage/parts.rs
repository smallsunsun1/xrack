//! Validate a local change before the window decides how much to redraw.
//! The replay permission belongs to this comparison only. It must not enter
//! the geometry cache or be assumed for an unrelated damage region.
use super::*;
use xrack_runtime::{CustomItemDrawing, PaintPart};

pub(super) fn collect(
    before: &Node,
    after: &Node,
    layout: &LayoutNode,
    geometry: &Geometry,
    damage: &mut DamageRegions,
    stats: &mut crate::PaintNodeStats,
    force_regions: bool,
) -> Option<usize> {
    let scale = geometry.scale;
    let bounds = layout.bounds;
    if !matches!(scale, 1. | 2.)
        || !layout.visible
        || !layout.world_transform().is_identity()
        || bounds.intersect(layout.clip) != bounds
        || !Renderer::plain_native_leaf(after, layout, scale)
        || !geometry.capture_images.is_empty()
        || !geometry.islands.is_empty()
    {
        return None;
    }
    let replay = geometry.replay_index.as_ref()?;
    let (previous, next, reused) =
        after.prepare_paint_parts(before, [bounds.width, bounds.height], layout.enabled, scale)?;
    if !reused {
        stats.prepared_updates += 1;
        stats.updates += 1;
        stats.record_parts(&next);
    }
    let index = geometry.part_owner(after.geometry_target()?)?;
    let entry = replay.entry_for_path(&geometry.items.get(index)?.path)?;
    if replay.children.get(entry)?.as_ref()?.item != index {
        return None;
    }
    if !Renderer::clippable_parts(&previous, bounds) || !Renderer::clippable_parts(&next, bounds) {
        return None;
    }
    let (previous, next) = changed(previous.parts(), next.parts());
    let count = previous
        .iter()
        .chain(next)
        .map(|p| p.commands().len())
        .sum::<usize>();
    if count > 12 {
        return None;
    }
    let mut pending = *damage;
    for part in previous.iter().chain(next) {
        for cmd in part.commands().drawings() {
            let CustomItemDrawing::Fill { bounds: local, .. } = cmd else {
                return None;
            };
            let rect = Rect::new(
                bounds.x + local.x,
                bounds.y + local.y,
                local.width,
                local.height,
            );
            let extent = rect.scaled(scale).intersect(geometry.index.viewport);
            if !pending.insert_local(extent) {
                return None;
            }
        }
    }
    // Replaying the same resident mesh once per crossing stroke can cost
    // more GPU time than drawing it once. Do not widen damage over another
    // painter. Forced mode exercises the exact, disjoint scissors.
    if !force_regions
        && pending.len > damage.len + 2
        && geometry
            .index
            .visit(bounds.scaled(scale), |other, _, _| other == entry)
    {
        return None;
    }
    *damage = pending;
    Some(index)
}

impl Geometry {
    // Ordinary native leaves exit before this lookup. Large repeating
    // scenes build the index only when a control actually retains parts.
    fn part_owner(&self, target: &xrack_runtime::GeometryTarget) -> Option<usize> {
        if self.custom_items.len() <= 8 {
            let mut matches = self.custom_items.iter().filter_map(|(index, lifetime)| {
                (lifetime.alive() && self.items.get(*index)?.node.geometry_target() == Some(target))
                    .then_some(*index)
            });
            let item = matches.next()?;
            return matches.next().is_none().then_some(item);
        }
        let owners = self.part_owners.get_or_init(|| {
            let mut seen = BTreeMap::new();
            for (index, _) in &self.custom_items {
                if let Some(mount) = self
                    .items
                    .get(*index)
                    .and_then(|entry| entry.node.geometry_target())
                {
                    // A duplicate mount cannot certify which occurrence changed.
                    seen.entry(mount.identity())
                        .and_modify(|entry| *entry = None)
                        .or_insert(Some(*index));
                }
            }
            seen
        });
        // The geometry retains the weak mount identities. Window damage
        // verifies all lifetime tokens at the start of the frame.
        owners.get(&target.identity()).copied().flatten()
    }
}

// Only a common prefix and suffix are known to preserve composition order.
// Moving a retained command across another command damages both.
fn changed<'a>(
    mut before: &'a [PaintPart],
    mut after: &'a [PaintPart],
) -> (&'a [PaintPart], &'a [PaintPart]) {
    while let ([a, rest @ ..], [b, next @ ..]) = (before, after)
        && a.same_content(b)
    {
        before = rest;
        after = next;
    }
    while let ([rest @ .., a], [next @ .., b]) = (before, after)
        && a.same_content(b)
    {
        before = rest;
        after = next;
    }
    (before, after)
}
