//! Native Studio authoring format. A node owns either a point or a
//! parent-local transform. Spatial pins are reconstructed on load.
pub(super) mod pages;
use super::{MAX_OBJECTS, MAX_SCENE_BYTES, Placement, WorldMap, invalid};
use crate::{
    authoring::Scene,
    scene::{SceneTransform, TRANSFORM},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};
use xrack_ecs::ComponentData;

const FORMAT: &str = "xrack.scene";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    version: u32,
    next_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grid: Option<Grid>,
    objects: Vec<Node>,
    #[serde(default, skip_serializing_if = "empty_scene")]
    settings: Scene,
}
fn empty_scene(settings: &Scene) -> bool {
    settings == &Scene::default()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grid {
    tiles: [u32; 2],
    tile_size: [u32; 2],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    id: u32,
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<u32>,
    space: Space,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    components: ComponentData,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Space {
    Local(SceneTransform),
    Point([u32; 2]),
}

impl WorldMap {
    fn document(&self) -> io::Result<Document> {
        self.validate()?;
        let mut settings = self.scene.clone();
        let mut objects = Vec::with_capacity(self.objects.len());
        let mut needs_grid = self.scene.terrain.is_some() || !self.scene.instances().is_empty();
        for p in &self.objects {
            let mut components = settings.components.remove(&p.id).unwrap_or_default();
            let space = if let Some(fields) = components.remove(TRANSFORM) {
                Space::Local(SceneTransform::read(&fields)?)
            } else {
                needs_grid = true;
                Space::Point(p.at)
            };
            objects.push(Node {
                id: p.id,
                kind: p.kind.clone(),
                label: self.labels.get(&p.id).cloned(),
                parent: settings.parents.remove(&p.id),
                space,
                components,
            });
        }
        let grid =
            (needs_grid || self.tiles != [32, 20] || self.tile_size != [32, 32]).then_some(Grid {
                tiles: self.tiles,
                tile_size: self.tile_size,
            });
        Ok(Document {
            format: FORMAT.into(),
            version: VERSION,
            next_id: self.next_id,
            grid,
            objects,
            settings,
        })
    }
    /// Portable sidecar for independent visual roots. Never stream a child,
    /// generated placement, reflected target, prefab or gameplay component.
    /// Both serializations reserve the original ID range for future spawns.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn separate_static_cells(
        &self,
        registry: &xrack_ecs::Registry,
        eligible: impl Fn(&super::Placement) -> bool,
    ) -> io::Result<Option<(Self, Vec<u8>)>> {
        use crate::partition::{WorldPosition, scenery};
        use std::collections::BTreeSet;
        let pinned = scenery::pinned(self, registry)?;
        let mut visual = Self::new(self.tiles, self.tile_size)?;
        visual.next_id = self.next_id;
        let mut cells = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for item in &self.objects {
            let id = item.id;
            if pinned.contains(&id) || self.generated_key(id).is_some() || !eligible(item) {
                continue;
            }
            let Some(pose) = self.transform3d(id)? else {
                continue;
            };
            let Some(components) = self.scene.components(id) else {
                continue;
            };
            if !components
                .keys()
                .all(|key| matches!(key.as_str(), "Transform3D" | "Visual" | "Appearance"))
            {
                continue;
            }
            cells.insert(WorldPosition::new([0, 0], [pose.x, pose.y, pose.z])?.cell);
            visual.objects.push(item.clone());
            if let Some(label) = self.labels.get(&id) {
                visual.labels.insert(id, label.clone());
            }
            visual.scene.assign(id, components.clone());
            ids.insert(id);
        }
        // A small scene entirely inside the startup neighborhood needs no I/O.
        if cells
            .iter()
            .all(|p| p[0].unsigned_abs().max(p[1].unsigned_abs()) <= 1)
        {
            return Ok(None);
        }
        visual.validate_components(registry)?;
        let bytes = pages::encode(&visual, visual.document()?)?;
        let mut core = self.clone();
        core.strip_scenery(&ids);
        core.validate_components(registry)?;
        core.validate_references(registry)?;
        Ok(Some((core, bytes)))
    }
    /// Standalone documents use an indexed layout for dense or large scenes.
    pub fn to_scene(&self) -> io::Result<Vec<u8>> {
        let doc = self.document()?;
        if doc.objects.len() > pages::INLINE_OBJECTS {
            return pages::encode(self, doc);
        }
        let bytes = serde_json::to_vec_pretty(&doc)?;
        if bytes.len() > pages::INLINE_BYTES && !doc.objects.is_empty() {
            return pages::encode(self, doc);
        }
        if bytes.len() > MAX_SCENE_BYTES {
            return Err(invalid("Scene exceeds size limit"));
        }
        Ok(bytes)
    }
    /// A checkpoint embeds a JSON value. File offsets belong to the scene
    /// container and must not be reserialized inside that value.
    pub(crate) fn scene_value(&self) -> io::Result<serde_json::Value> {
        Ok(serde_json::to_value(self.document()?)?)
    }
    pub fn from_scene(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_SCENE_BYTES {
            return Err(invalid("Scene exceeds size limit"));
        }
        if bytes.starts_with(pages::MAGIC) {
            return pages::SceneArchive::read(std::io::Cursor::new(bytes))?.load();
        }
        Self::from_document(serde_json::from_slice(bytes)?)
    }
    fn from_document(doc: Document) -> io::Result<Self> {
        if doc.format != FORMAT || doc.version != VERSION {
            return Err(invalid("Unsupported XRack scene format or version"));
        }
        if doc.objects.len() > MAX_OBJECTS
            || !doc.settings.parents.is_empty()
            || !doc.settings.components.is_empty()
        {
            return Err(invalid("Invalid scene nodes or duplicated object data"));
        }
        let mut map = match doc.grid {
            Some(grid) => Self::new(grid.tiles, grid.tile_size)?,
            None => Self::new_scene()?,
        };
        map.next_id = doc.next_id;
        map.scene = doc.settings;
        for Node {
            id,
            kind,
            label,
            parent,
            space,
            mut components,
        } in doc.objects
        {
            if components.contains_key(TRANSFORM) {
                return Err(invalid(format!("Duplicate transform for object #{id}")));
            }
            let at = match space {
                Space::Local(pose) => {
                    let fields = pose
                        .fields()
                        .map_err(|e| invalid(format!("Object #{id}: {e}")))?;
                    components.insert(TRANSFORM.into(), fields);
                    [0, 0]
                }
                Space::Point(at) => at,
            };
            if let Some(key) = parent {
                map.scene.parents.insert(id, key);
            }
            if let Some(label) = label {
                if label.trim() != label
                    || label.is_empty()
                    || label.chars().count() > 96
                    || label.chars().any(char::is_control)
                {
                    return Err(invalid("Invalid scene label"));
                }
                map.labels.insert(id, label);
            }
            map.objects.push(Placement { id, kind, at });
            map.scene.assign(id, components);
        }
        // Check IDs and cycles before traversing untrusted parent links.
        map.validate()?;
        map.sync_anchors()?;
        Ok(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn native_scene_has_one_source_of_truth_for_unbounded_poses() -> io::Result<()> {
        let mut map = WorldMap::new_scene()?;
        let root = map.place_3d(
            "root",
            None,
            SceneTransform {
                x: -2356.375,
                y: 85.125,
                z: 7894.125,
                yaw: 90.,
                ..Default::default()
            },
        )?;
        let child = map.place_3d("arm", Some(root), SceneTransform::at([0.125, -0.75, 2.5]))?;
        map.set_label(child, "Tool")?;
        let bytes = map.to_scene()?;
        let mut doc: serde_json::Value = serde_json::from_slice(&bytes)?;
        assert_eq!(doc["objects"][1]["parent"], root);
        assert_eq!(doc["objects"][1]["space"]["local"]["x"], 0.125);
        assert!(
            doc.get("grid").is_none()
                && doc.get("layers").is_none()
                && doc.get("settings").is_none()
        );
        assert_eq!(WorldMap::from_scene(&bytes)?, map);
        assert!(WorldMap::from_tiled(&bytes).is_err());
        assert!(WorldMap::from_scene(&map.to_tiled()?).is_err());
        let world = map.world_pose(child)?;
        doc["grid"] = json!({"tiles":[2,1],"tile_size":[13,9]});
        let reloaded = WorldMap::from_scene(&serde_json::to_vec(&doc)?)?;
        assert_eq!(reloaded.world_pose(child)?, world);
        assert_eq!(reloaded.objects[0].at, [0, 8]);
        let old = map.clone();
        assert!(
            map.place_3d("missing", Some(800), Default::default())
                .is_err()
        );
        assert_eq!(map, old);
        Ok(())
    }
    #[test]
    fn spatial_prefab_and_arrangement_are_independent_of_projected_pins() -> io::Result<()> {
        use crate::authoring::PlacementEdit;
        let mut map = WorldMap::new_scene()?;
        let root = map.place_3d(
            "factory",
            None,
            SceneTransform {
                yaw: 90.,
                ..SceneTransform::at([1., 0., 2.])
            },
        )?;
        let child = map.place_3d("arm", Some(root), SceneTransform::at([1.25, 0., 0.]))?;
        let template = map.capture_prefab("Mechanism".into(), &[root, child])?;
        let copy = map.instantiate_3d(template, [4001.25, 120., -2856.5])?;
        let pose = map.world_pose(copy[0])?.origin();
        assert_eq!([pose.x, pose.y, pose.z], [4001.25, 120., -2856.5]);
        map.translate_3d(&copy, [0.125, 2., -0.375])?;
        let pose = map.world_pose(copy[1])?.origin();
        assert_eq!([pose.x, pose.y, pose.z], [4001.375, 122., -2858.125]);
        assert!(map.prefab_overrides(copy[0])?.is_empty());
        assert!(!map.scene.overridden(&map.objects[2]));
        let third = map.place_3d("fence", None, SceneTransform::at([9000., 0., -2856.5]))?;
        assert_eq!(map.objects[2].at, map.objects[4].at);
        map.arrange(&[copy[0], third], third, PlacementEdit::AlignX)?;
        assert_eq!(map.world_pose(copy[0])?.origin().x, 9000.);
        assert!(map.prefab_overrides(copy[0])?.is_empty());
        let before = map.clone();
        assert!(map.translate_3d(&copy, [0., f64::NAN, 0.]).is_err());
        assert_eq!(map, before);
        let mut doc: serde_json::Value = serde_json::from_slice(&map.to_scene()?)?;
        doc["grid"] = json!({"tiles":[256,128],"tile_size":[64,64]});
        let loaded = WorldMap::from_scene(&serde_json::to_vec(&doc)?)?;
        assert_eq!(loaded.world_pose(copy[1])?, map.world_pose(copy[1])?);
        Ok(())
    }
    #[test]
    fn scene_rejects_ambiguous_and_malformed_objects() -> io::Result<()> {
        let mut map = WorldMap::new_scene()?;
        let id = map.place_3d("spawn", None, SceneTransform::default())?;
        let base: serde_json::Value = serde_json::from_slice(&map.to_scene()?)?;
        for (path, value) in [
            ("/version", json!(2)),
            ("/objects/0/id", json!(0)),
            ("/objects/0/space/local/scale_z", json!(-1.)),
        ] {
            let mut doc = base.clone();
            *doc.pointer_mut(path).unwrap() = value;
            assert!(WorldMap::from_scene(&serde_json::to_vec(&doc)?).is_err());
        }
        for (field, value) in [
            ("parent", json!(id)),
            ("parent", json!(42)),
            ("at", json!([2, 3])),
            ("components", json!({"Transform3D":{}})),
        ] {
            let mut doc = base.clone();
            doc["objects"][0][field] = value;
            assert!(WorldMap::from_scene(&serde_json::to_vec(&doc)?).is_err());
        }
        Ok(())
    }
}
