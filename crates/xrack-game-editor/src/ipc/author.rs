//! Shared WorldMap adapter. The game validates the candidate before publication.
use crate::ipc::reflect::Server;
use crate::ipc::{
    invalid,
    scene::{Action, MAX_SELECTION, Node, Tree},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_game::{authoring::PlacementEdit, map::WorldMap};

pub fn tree(map: &WorldMap, server: &Server, palette: &[&str]) -> io::Result<Tree> {
    let docs: BTreeMap<_, _> = server.documents().collect();
    let points: BTreeMap<_, _> = map.objects.iter().map(|p| (p.id, p)).collect();
    let mut nodes = Vec::new();
    for (id, _) in map.hierarchy() {
        let p = points
            .get(&id)
            .ok_or_else(|| invalid("Missing authored point"))?;
        nodes.push(Node {
            id,
            parent: map.scene.parent_id(id),
            at: p.at,
            label: map.label(id).unwrap_or_default().into(),
            kind: p.kind.clone(),
            object: docs.get(&id).copied().cloned(),
            prefab: map.scene.parent(id).is_some(),
            overridden: map.scene.overridden(p),
        });
    }
    Ok(Tree {
        world: server.world(),
        catalog: server.catalog_revision(),
        palette: palette.iter().map(|s| s.to_string()).collect(),
        nodes,
        live: Vec::new(),
        focus: None,
        viewport: None,
        extent: map.extent().ok_or_else(|| invalid("Invalid map extent"))?,
    })
}

fn subtree(map: &WorldMap, ids: &[u32]) -> Vec<u32> {
    let mut selected: BTreeSet<_> = ids.iter().copied().collect();
    let mut order = Vec::new();
    for (id, _) in map.hierarchy() {
        if selected.contains(&id)
            || map
                .scene
                .parent_id(id)
                .is_some_and(|parent| selected.contains(&parent))
        {
            selected.insert(id);
            order.push(id);
        }
    }
    order
}
fn shifted(at: [u32; 2], delta: [i32; 2]) -> io::Result<[u32; 2]> {
    let axis = |i: usize| {
        at[i]
            .checked_add_signed(delta[i])
            .ok_or_else(|| invalid("Position out of range"))
    };
    Ok([axis(0)?, axis(1)?])
}
/// IDs are sorted by selection time. The most recently selected is the pivot.
pub fn edit(
    map: &WorldMap,
    ids: &[u32],
    op: &Action,
    palette: &[&str],
) -> io::Result<(WorldMap, Vec<u32>)> {
    let mut seen = BTreeSet::new();
    if ids.len() > MAX_SELECTION
        || ids
            .iter()
            .any(|&id| !seen.insert(id) || !map.objects.iter().any(|o| o.id == id))
    {
        return Err(invalid("Invalid, duplicate or missing selection"));
    }
    let mut next = map.clone();
    let mut selection = ids.to_vec();
    if let Action::Create { kind, at, parent } = op {
        if !palette.contains(&kind.as_str()) {
            return Err(invalid("Unknown palette entry"));
        }
        let id = next.place(kind, *at)?;
        if let Some(parent) = parent {
            next.reparent(id, Some(*parent))?;
        }
        next.validate()?;
        return Ok((next, vec![id]));
    }
    let active = *ids
        .last()
        .ok_or_else(|| invalid("Select an object first"))?;
    use Action::*;
    match op {
        Rename { label } if ids.len() == 1 => next.set_label(active, label)?,
        Parent { parent } => {
            if parent.is_some_and(|p| seen.contains(&p)) {
                return Err(invalid("Parent cannot also be a child"));
            }
            for &id in ids {
                next.reparent(id, *parent)?;
            }
        }
        Delete | Duplicate { .. } => {
            let all = subtree(map, ids);
            if all.iter().any(|id| map.scene.parent(*id).is_some()) {
                return Err(invalid(
                    "Detach prefab instances before changing their membership",
                ));
            }
            if let Duplicate { delta } = op {
                let mut copies = BTreeMap::new();
                for id in all {
                    let point = map
                        .objects
                        .iter()
                        .find(|p| p.id == id)
                        .ok_or_else(|| invalid("Removed placement"))?;
                    let copy = next.place(&point.kind, shifted(point.at, *delta)?)?;
                    copies.insert(id, copy);
                    if let Some(name) = map.label(id) {
                        next.set_label(copy, name)?;
                    }
                    if let Some(parent) = map.scene.parent_id(id) {
                        next.reparent(copy, Some(*copies.get(&parent).unwrap_or(&parent)))?;
                    }
                    if let Some(data) = map.scene.components(id) {
                        next.set_components(copy, data.clone())?;
                    }
                    if let Some(calls) = map.scene.material_calls.get(&id) {
                        next.scene.material_calls.insert(copy, calls.clone());
                    }
                    for layer in next.scene.layers.values_mut() {
                        if layer.members.contains(&id) && layer.source.is_empty() {
                            layer.members.insert(copy);
                        }
                    }
                }
                selection = ids
                    .iter()
                    .map(|id| {
                        copies
                            .get(id)
                            .copied()
                            .ok_or_else(|| invalid("Missing copy"))
                    })
                    .collect::<io::Result<_>>()?;
            } else {
                selection.clear();
                for id in all.into_iter().rev() {
                    next.remove(id);
                }
            }
        }
        Translate { delta } => next.move_subtrees(ids, delta.map(i64::from))?,
        Position { axis, value } if *axis < 2 => {
            let mut delta = [0, 0];
            let at = next
                .get_mut(active)
                .ok_or_else(|| invalid("Missing pivot"))?
                .at;
            delta[*axis] = i64::from(*value) - i64::from(at[*axis]);
            next.move_subtrees(ids, delta)?;
        }
        ResetPrefab if ids.len() == 1 => next.reset_instance(active)?,
        ApplyPrefab if ids.len() == 1 => next.apply_prefab(active)?,
        DetachPrefab if ids.len() == 1 => {
            if !next.scene.detach(active) {
                return Err(invalid("Missing prefab instance"));
            }
        }
        _ => {
            let change = match *op {
                Align { axis: 0 } => PlacementEdit::AlignX,
                Align { axis: 1 } => PlacementEdit::AlignZ,
                Distribute { axis: 0 } => PlacementEdit::DistributeX,
                Distribute { axis: 1 } => PlacementEdit::DistributeZ,
                Rotate { clockwise } => PlacementEdit::QuarterTurn { clockwise },
                Snap { step } => PlacementEdit::Snap(step),
                Scale { percent } => PlacementEdit::ScaleSpacing(percent),
                _ => return Err(invalid("Invalid scene operation or selection")),
            };
            next.arrange(ids, active, change)?;
        }
    }
    next.validate()?;
    Ok((next, selection))
}

/// Strip host-owned records from the portable editing projection. These
/// records are never decoded by the standard Studio component registry.
pub fn checkout(map: &WorldMap, private: &[&str]) -> io::Result<WorldMap> {
    let mut out = map.clone();
    for point in &map.objects {
        if let Some(data) = map.scene.components(point.id) {
            let mut visible = data.clone();
            visible.retain(|k, _| !private.contains(&k.as_str()));
            if &visible != data {
                out.set_components(point.id, visible)?;
            }
        }
    }
    out.validate()?;
    Ok(out)
}
/// Merge only records from the trusted current world. Never bind them to a
/// new actor merely because it has the same label or occupies the same cell.
pub fn restore_private(base: &WorldMap, next: &mut WorldMap, private: &[&str]) -> io::Result<()> {
    let mut merged = next.clone();
    for p in &next.objects {
        if next
            .scene
            .components(p.id)
            .is_some_and(|set| set.keys().any(|k| private.contains(&k.as_str())))
        {
            return Err(invalid("Workspace supplied a host-owned component"));
        }
    }
    for p in &base.objects {
        let Some(original) = base.scene.components(p.id) else {
            continue;
        };
        let mut data = next.scene.components(p.id).cloned().unwrap_or_default();
        for (name, fields) in original
            .iter()
            .filter(|(n, _)| private.contains(&n.as_str()))
        {
            if !next
                .objects
                .iter()
                .any(|o| o.id == p.id && o.kind == p.kind)
            {
                return Err(invalid("Host-owned component lost its authoring identity"));
            }
            data.insert(name.clone(), fields.clone());
        }
        if !data.is_empty() {
            merged.set_components(p.id, data)?;
        }
    }
    merged.validate()?;
    *next = merged;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkout_retains_private_ownership_and_rejects_replacement() -> io::Result<()> {
        let mut map = WorldMap::new([8, 8], [32, 32])?;
        let id = map.place("base", [16, 48])?;
        let fields = BTreeMap::from([("gold".to_owned(), "720".to_owned())]);
        map.set_components(
            id,
            BTreeMap::from([
                ("Private".into(), fields.clone()),
                ("Motion".into(), BTreeMap::new()),
            ]),
        )?;
        let mut draft = checkout(&map, &["Private"])?;
        let mut injected = draft.clone();
        assert!(!draft.scene.components(id).unwrap().contains_key("Private"));
        assert!(draft.scene.components(id).unwrap().contains_key("Motion"));
        injected.set_components(id, BTreeMap::from([("Private".into(), BTreeMap::new())]))?;
        let original = injected.clone();
        assert!(restore_private(&map, &mut injected, &["Private"]).is_err());
        assert_eq!(injected, original);
        let mut wrong = draft.clone();
        wrong.get_mut(id).unwrap().kind = "enemy".into();
        assert!(restore_private(&map, &mut wrong, &["Private"]).is_err());
        draft.set_label(id, "Renamed base")?;
        restore_private(&map, &mut draft, &["Private"])?;
        assert_eq!(draft.scene.components(id).unwrap()["Private"], fields);
        assert_eq!(draft.label(id), Some("Renamed base"));
        Ok(())
    }
    #[test]
    fn full_size_layout_transaction_moves_every_point_once() -> io::Result<()> {
        let mut map = WorldMap::new([60, 36], [100, 100])?;
        let ids = (0..256)
            .map(|x| map.place("tree", [x, 42]))
            .collect::<io::Result<Vec<_>>>()?;
        let (next, selection) = edit(&map, &ids, &Action::Translate { delta: [3, 1] }, &[])?;
        assert_eq!(ids, selection);
        assert!(
            next.objects
                .iter()
                .enumerate()
                .all(|(index, p)| p.at == [index as u32 + 3, 43])
        );
        Ok(())
    }
    #[test]
    fn hierarchy_and_joint_changes_are_atomic() -> io::Result<()> {
        let mut m = WorldMap::new([40, 40], [10, 10])?;
        let a = m.place("a", [30, 10])?;
        let b = m.place("b", [38, 10])?;
        let c = m.place("c", [80, 40])?;
        let (mut m, _) = edit(&m, &[b], &Action::Parent { parent: Some(a) }, &[])?;
        m.set_label(b, "Socket")?;
        assert!(edit(&m, &[a], &Action::Parent { parent: Some(b) }, &[]).is_err());
        assert!(edit(&m, &[a, 999], &Action::Translate { delta: [10, 0] }, &[]).is_err());
        assert!(edit(&m, &[a, c], &Action::Translate { delta: [340, 0] }, &[]).is_err());
        let (m, _) = edit(&m, &[a, b], &Action::Translate { delta: [10, 0] }, &[])?;
        assert_eq!(m.objects[1].at, [48, 10]);
        let (m, ids) = edit(&m, &[a], &Action::Duplicate { delta: [0, 50] }, &[])?;
        assert_eq!(m.scene.parent_id(m.objects[4].id), Some(ids[0]));
        assert_eq!(m.label(m.objects[4].id), Some("Socket"));
        let (m, _) = edit(&m, &ids, &Action::Delete, &[])?;
        assert_eq!(m.objects.len(), 3);
        let (m, _) = edit(&m, &[a, c], &Action::Align { axis: 1 }, &[])?;
        assert_eq!(m.objects[1].at, [48, 40]);
        assert_eq!(m, WorldMap::from_tiled(&m.to_tiled()?)?);
        Ok(())
    }
}
