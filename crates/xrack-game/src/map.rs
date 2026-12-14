//! Flat 2D and XZ world authoring. Coordinates are Tiled pixels, measured
//! from the top left. Gameplay code owns scale, origin and object classes.
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const MAX_MAP_BYTES: usize = 2 * 1024 * 1024;
const MAX_OBJECTS: usize = 8192;

#[derive(xrack_ecs::Component, Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub id: u32,
    pub kind: String,
    pub at: [u32; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldMap {
    pub tiles: [u32; 2],
    pub tile_size: [u32; 2],
    pub objects: Vec<Placement>,
    pub scene: crate::authoring::Scene,
    next_id: u32,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
fn integer(v: &Value) -> io::Result<u32> {
    v.as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| invalid("expected unsigned integer"))
}
fn coordinate(v: &Value) -> io::Result<u32> {
    v.as_f64()
        .filter(|x| *x >= 0. && *x <= u32::MAX as f64)
        .map(|x| x.round() as u32)
        .ok_or_else(|| invalid("invalid point coordinate"))
}

impl WorldMap {
    pub fn new(tiles: [u32; 2], tile_size: [u32; 2]) -> io::Result<Self> {
        let map = Self {
            tiles,
            tile_size,
            objects: vec![],
            scene: Default::default(),
            next_id: 1,
        };
        map.validate()?;
        Ok(map)
    }
    pub fn extent(&self) -> Option<[u32; 2]> {
        let w = self.tiles[0].checked_mul(self.tile_size[0])?;
        let h = self.tiles[1].checked_mul(self.tile_size[1])?;
        (w > 0 && h > 0).then_some([w, h])
    }
    pub fn validate(&self) -> io::Result<()> {
        let [width, height] = self.extent().ok_or_else(|| invalid("invalid map size"))?;
        if self.objects.len() > MAX_OBJECTS {
            return Err(invalid("too many map objects"));
        }
        let mut ids = BTreeSet::new();
        for obj in &self.objects {
            if obj.id == 0 || obj.id >= self.next_id || !ids.insert(obj.id) {
                return Err(invalid(format!(
                    "invalid or duplicate object ID {}",
                    obj.id
                )));
            }
            if obj.at[0] >= width
                || obj.at[1] >= height
                || obj.kind.trim().is_empty()
                || obj.kind.len() > 96
            {
                return Err(invalid(format!(
                    "invalid class or position for object {}",
                    obj.id
                )));
            }
        }
        self.scene.validate(self)
    }
    pub fn place(&mut self, kind: &str, at: [u32; 2]) -> io::Result<u32> {
        let [w, h] = self.extent().ok_or_else(|| invalid("invalid map size"))?;
        if at[0] >= w
            || at[1] >= h
            || kind.trim().is_empty()
            || kind.len() > 96
            || self.objects.len() >= MAX_OBJECTS
        {
            return Err(invalid("invalid placement"));
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| invalid("object IDs exhausted"))?;
        self.objects.push(Placement {
            id,
            kind: kind.into(),
            at,
        });
        Ok(id)
    }
    pub fn get_mut(&mut self, id: u32) -> Option<&mut Placement> {
        self.objects.iter_mut().find(|o| o.id == id)
    }
    pub fn remove(&mut self, id: u32) -> bool {
        self.scene.detach(id);
        self.scene.unlink(id);
        let before = self.objects.len();
        self.objects.retain(|o| o.id != id);
        self.objects.len() != before
    }
    /// Finite orthogonal Tiled maps with one unshifted point layer. A file
    /// using other geometry is rejected so a save cannot flatten its data.
    pub fn from_tiled(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_MAP_BYTES {
            return Err(invalid("map exceeds size limit"));
        }
        let doc: Value = serde_json::from_slice(bytes)?;
        if doc["type"] != "map" || doc["orientation"] != "orthogonal" || doc["infinite"] == true {
            return Err(invalid("expected a finite orthogonal Tiled map"));
        }
        let mut map = Self::new(
            [integer(&doc["width"])?, integer(&doc["height"])?],
            [integer(&doc["tilewidth"])?, integer(&doc["tileheight"])?],
        )?;
        let Some([layer]) = doc["layers"].as_array().map(Vec::as_slice) else {
            return Err(invalid("expected one Tiled object layer"));
        };
        if layer["type"] != "objectgroup"
            || ["x", "y", "offsetx", "offsety"]
                .iter()
                .any(|key| layer.get(*key).is_some_and(|v| v.as_f64() != Some(0.)))
        {
            return Err(invalid("expected an object layer without offsets"));
        }
        let objects = layer["objects"]
            .as_array()
            .ok_or_else(|| invalid("missing Tiled objects"))?;
        if objects.len() > MAX_OBJECTS {
            return Err(invalid("too many map objects"));
        }
        for obj in objects {
            if obj["point"] != true || obj.get("template").is_some() || obj.get("gid").is_some() {
                return Err(invalid("only explicit point objects are supported"));
            }
            let id = integer(&obj["id"])?;
            let kind = obj["class"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| obj["type"].as_str())
                .ok_or_else(|| invalid("missing point class"))?;
            map.next_id = map.next_id.max(
                id.checked_add(1)
                    .ok_or_else(|| invalid("invalid object ID"))?,
            );
            map.objects.push(Placement {
                id,
                kind: kind.into(),
                at: [coordinate(&obj["x"])?, coordinate(&obj["y"])?],
            });
        }
        if let Some(next) = doc.get("nextobjectid") {
            map.next_id = map.next_id.max(integer(next)?);
        }
        map.scene = crate::authoring::Scene::read(&doc)?;
        map.objects.sort_by_key(|o| o.id);
        map.validate()?;
        Ok(map)
    }
    pub fn to_tiled(&self) -> io::Result<Vec<u8>> {
        self.encode(None)
    }
    fn encode(&self, base: Option<&[u8]>) -> io::Result<Vec<u8>> {
        self.validate()?;
        let mut doc: Value = match base {
            Some(bytes) => serde_json::from_slice(bytes)?,
            None => {
                json!({"type":"map","version":"1.10","orientation":"orthogonal","renderorder":"right-down","infinite":false,"nextlayerid":2,"tilesets":[],
                "layers":[{"id":1,"name":"Objects","type":"objectgroup","visible":true,"opacity":1,"x":0,"y":0,"objects":[]}]})
            }
        };
        self.scene.write(&mut doc)?;
        doc["width"] = self.tiles[0].into();
        doc["height"] = self.tiles[1].into();
        doc["tilewidth"] = self.tile_size[0].into();
        doc["tileheight"] = self.tile_size[1].into();
        doc["nextobjectid"] = self.next_id.into();
        let layer = &mut doc["layers"][0];
        let mut previous: BTreeMap<u32, Value> = layer["objects"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .filter_map(|v| Some((integer(&v["id"]).ok()?, v.take())))
            .collect();
        let mut values = Vec::new();
        for obj in &self.objects {
            let mut value = previous.remove(&obj.id).unwrap_or_else(|| {
                json!({
                    "id":obj.id, "name":"", "point":true, "rotation":0,
                    "width":0, "height":0, "visible":true
                })
            });
            if value.get("class").is_some() {
                value["class"] = obj.kind.clone().into();
            }
            value["type"] = obj.kind.clone().into();
            value["x"] = obj.at[0].into();
            value["y"] = obj.at[1].into();
            values.push(value);
        }
        layer["objects"] = values.into();
        let bytes = serde_json::to_vec_pretty(&doc)?;
        if bytes.len() > MAX_MAP_BYTES {
            return Err(invalid("encoded map exceeds size limit"));
        }
        Ok(bytes)
    }
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_MAP_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_MAP_BYTES {
        return Err(invalid("map exceeds size limit"));
    }
    Ok(bytes)
}

/// A file session remembers the exact bytes last read. Never overwrite an
/// unopened map or silently discard edits made in another editor.
pub struct MapFile {
    path: PathBuf,
    original: Option<Vec<u8>>,
}
impl MapFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            original: None,
        }
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn load(
        &mut self,
        check: impl FnOnce(&WorldMap) -> io::Result<()>,
    ) -> io::Result<WorldMap> {
        let bytes = read(&self.path)?;
        let map = WorldMap::from_tiled(&bytes)?;
        check(&map)?;
        self.original = Some(bytes);
        Ok(map)
    }
    pub fn save(&mut self, map: &WorldMap) -> io::Result<()> {
        let bytes = map.encode(self.original.as_deref())?;
        let name = self
            .path
            .file_name()
            .ok_or_else(|| invalid("invalid map path"))?
            .to_string_lossy();
        let temp = self
            .path
            .with_file_name(format!(".{name}.{}.tmp", std::process::id()));
        let mut file = File::create_new(&temp)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            if let Some(original) = &self.original {
                if &read(&self.path)? != original {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "map was edited externally",
                    ));
                }
                fs::rename(&temp, &self.path)?;
            } else {
                fs::hard_link(&temp, &self.path)?;
            }
            Ok(())
        })();
        let _ = fs::remove_file(&temp);
        result?;
        self.original = Some(bytes);
        Ok(())
    }
}

/// Each accepted operation is a single undo step, including multi-object
/// brushes. Validate a draft before publishing it to the live preview.
pub struct History<T> {
    current: T,
    saved: Option<T>,
    undo: VecDeque<T>,
    redo: Vec<T>,
    limit: usize,
}
impl<T: Clone + PartialEq> History<T> {
    pub fn new(initial: T, limit: usize) -> Self {
        Self {
            current: initial,
            saved: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit,
        }
    }
    pub fn current(&self) -> &T {
        &self.current
    }
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.current.clone())
    }
    pub fn dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.current)
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn edit<E>(&mut self, change: impl FnOnce(&mut T) -> Result<(), E>) -> Result<bool, E> {
        let mut draft = self.current.clone();
        change(&mut draft)?;
        if draft == self.current {
            return Ok(false);
        }
        self.undo
            .push_back(std::mem::replace(&mut self.current, draft));
        if self.undo.len() > self.limit {
            self.undo.pop_front();
        }
        self.redo.clear();
        Ok(true)
    }
    pub fn undo(&mut self) -> bool {
        let Some(old) = self.undo.pop_back() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.current, old));
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo
            .push_back(std::mem::replace(&mut self.current, next));
        true
    }
}

/// Instance identity is scoped to one map layer. Use one layer per loaded
/// level, and clear it before replacing the level with unrelated object IDs.
#[derive(Default)]
pub struct ObjectLayer {
    ids: BTreeMap<u32, xrack_ecs::Entity>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct MapChanges {
    pub spawned: Vec<xrack_ecs::Entity>,
    pub moved: Vec<xrack_ecs::Entity>,
    pub retired: Vec<xrack_ecs::Entity>,
}
impl ObjectLayer {
    pub fn entity(&self, id: u32) -> Option<xrack_ecs::Entity> {
        self.ids.get(&id).copied()
    }
    pub fn clear(&mut self, world: &mut xrack_ecs::World) {
        for (_, id) in std::mem::take(&mut self.ids) {
            world.despawn(id);
        }
    }
    /// An invalid draft cannot modify the active scene. Moving an existing
    /// ID preserves gameplay components. Changing class replaces the entity.
    pub fn sync(&mut self, world: &mut xrack_ecs::World, map: &WorldMap) -> io::Result<MapChanges> {
        map.validate()?;
        let mut changes = MapChanges::default();
        let mut old = std::mem::take(&mut self.ids);
        for point in &map.objects {
            if let Some(id) = old.remove(&point.id) {
                if let Some(current) = world.get::<Placement>(id)
                    && current.kind == point.kind
                {
                    if current != point {
                        let _ = world.insert(id, point.clone());
                        changes.moved.push(id);
                    }
                    self.ids.insert(point.id, id);
                    continue;
                }
                if world.despawn(id) {
                    changes.retired.push(id);
                }
            }
            let entity = world.spawn((point.clone(),));
            self.ids.insert(point.id, entity);
            changes.spawned.push(entity);
        }
        for id in old.into_values() {
            if world.despawn(id) {
                changes.retired.push(id);
            }
        }
        Ok(changes)
    }
}
