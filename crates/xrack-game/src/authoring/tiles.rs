//! A painted scene remains a normal linked prefab. Its root follows moves,
//! rather than leaving a second, stale occupancy grid in the document.
use super::{Instance, WorldMap, invalid};
use crate::terrain::TileBrush;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::Registry;

impl Instance {
    pub fn tile_root(&self) -> Option<u32> {
        self.tile_root
    }
}
impl WorldMap {
    /// Use the same stroke, rectangle and flood semantics as the ground tools.
    /// None removes only instances explicitly created by this brush.
    pub fn paint_scene_tiles(
        &mut self,
        prefab: Option<usize>,
        path: &[[usize; 2]],
        brush: TileBrush,
        registry: &Registry,
    ) -> io::Result<Vec<u32>> {
        let terrain = self
            .scene
            .terrain
            .as_ref()
            .ok_or_else(|| invalid("Scene tiles require a terrain grid"))?;
        let size = terrain.size();
        let extent = self.extent().ok_or_else(|| invalid("Invalid map extent"))?;
        let cells = brush.indices(size, path, |a, b| {
            terrain.surfaces()[a] == terrain.surfaces()[b]
        })?;
        if cells.len() > 128 {
            return Err(invalid("Paint at most 128 scene tiles per stroke"));
        }
        if let Some(index) = prefab {
            let p = self
                .scene
                .prefabs
                .get(index)
                .ok_or_else(|| invalid("Unknown scene tile"))?;
            if !p.is_scene_tile() {
                return Err(invalid(
                    "Select a single-root 2D prefab for the scene brush",
                ));
            }
        }
        let mut placed = BTreeMap::new();
        let mut members = BTreeMap::<u32, BTreeSet<u32>>::new();
        let points: BTreeMap<_, _> = self.objects.iter().map(|p| (p.id, p.at)).collect();
        for group in &self.scene.instances {
            let Some(key) = group.tile_root else {
                continue;
            };
            members
                .entry(key)
                .or_default()
                .extend(group.members.iter().copied());
            if group.members.first() != Some(&key) {
                continue;
            }
            let [x, y] = points
                .get(&key)
                .copied()
                .ok_or_else(|| invalid("Missing scene tile root"))?;
            let at = ((u64::from(x) * size[0] as u64 / u64::from(extent[0])) as usize)
                + size[0] * ((u64::from(y) * size[1] as u64 / u64::from(extent[1])) as usize);
            if placed.insert(at, (key, group.prefab)).is_some() {
                return Err(invalid(
                    "Move overlapping scene tiles apart before painting",
                ));
            }
        }
        let mut draft = self.clone();
        let mut changed = vec![];
        for cell in cells {
            if let Some(&(key, previous)) = placed.get(&cell) {
                if prefab == Some(previous) {
                    continue;
                }
                let subtree = draft.subtree_ids(key)?;
                if subtree.iter().copied().collect::<BTreeSet<_>>() != members[&key]
                    || draft.scene.parent_id(key).is_some()
                {
                    return Err(invalid(
                        "Detach the edited hierarchy before replacing this tile",
                    ));
                }
                for &id in subtree.iter().rev() {
                    if !draft.remove(id) {
                        return Err(invalid("Cannot remove the entire scene tile"));
                    }
                }
                if prefab.is_none() {
                    changed.push(key);
                }
            }
            if let Some(index) = prefab {
                let xy = [cell % size[0], cell / size[0]];
                let center = std::array::from_fn(|i| {
                    (((2 * xy[i] + 1) as u64 * u64::from(extent[i])) / (2 * size[i]) as u64) as u32
                });
                let before = draft.scene.instances.len();
                let ids = draft.instantiate(index, center)?;
                let root = *ids.first().ok_or_else(|| invalid("Missing tile root"))?;
                for g in &mut draft.scene.instances[before..] {
                    g.tile_root = Some(root);
                }
                changed.push(root);
            }
        }
        draft.validate_references(registry)?;
        *self = draft;
        Ok(changed)
    }
}

#[test]
fn scene_tiles_keep_ids_across_paint_move_save_and_erase() -> io::Result<()> {
    use crate::terrain::{Surface, Terrain};
    let reg = Registry::default();
    let mut map = WorldMap::new([12, 10], [100, 100])?;
    map.scene.terrain = Some(Terrain::sample([12, 10], 100, |_| 0, |_| Surface::Grass)?);
    let first = map.place("door", [50, 50])?;
    let second = map.place("sensor", [60, 50])?;
    map.reparent(second, Some(first))?;
    let prefab = map.capture_registered("Gate".into(), &[first, second], &reg)?;
    let ids = map.paint_scene_tiles(Some(prefab), &[[2, 2], [4, 2]], TileBrush::Stroke, &reg)?;
    assert_eq!(ids.len(), 3);
    assert!(
        map.paint_scene_tiles(Some(prefab), &[[3, 2]], TileBrush::Stroke, &reg)?
            .is_empty()
    );
    map.move_subtree(ids[0], [0, 100])?;
    let mut copy = WorldMap::from_scene(&map.to_scene()?)?;
    assert_eq!(copy.subtree_ids(ids[0])?.len(), 2);
    assert!(
        copy.paint_scene_tiles(None, &[[2, 2]], TileBrush::Stroke, &reg)?
            .is_empty()
    );
    assert_eq!(
        copy.paint_scene_tiles(None, &[[2, 3]], TileBrush::Stroke, &reg)?,
        [ids[0]]
    );
    assert_eq!(copy.objects.len(), 6);
    let before = copy.clone();
    assert!(
        copy.paint_scene_tiles(None, &[[3, 2], [12, 0]], TileBrush::Stroke, &reg)
            .is_err()
    );
    assert_eq!(copy, before);
    Ok(())
}
