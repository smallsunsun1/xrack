//! Scene documents, revision tracking and map editing. Map point placements
//! use top-left pixels. Spatial nodes own a parent-local transform and expose
//! a derived pin for map tooling.
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

mod document;
pub use document::pages::{CellEditPlan, CellObject, CellSession, SceneArchive, ScenePage};
mod generated;
pub(crate) use generated::GeneratedRecord;
pub use generated::{GeneratedObject, Generation};

pub const MAX_MAP_BYTES: usize = 2 * 1024 * 1024;
const MAX_TILED_OBJECTS: usize = 8192;
pub const MAX_SCENE_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_SCENE_OBJECTS: usize = 262_144;
const MAX_OBJECTS: usize = MAX_SCENE_OBJECTS;

#[derive(
    xrack_ecs::Component, Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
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
    // Display names are independent of the class and object ID.
    labels: BTreeMap<u32, String>,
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
            labels: Default::default(),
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
        if self.labels.keys().any(|id| !ids.contains(id)) {
            return Err(invalid("label references a missing object"));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(index) = &self.scene.scenery {
            index.check(self, self.next_id, MAX_OBJECTS)?;
        }
        self.validate_generated()?;
        self.scene.validate(self)?;
        self.scene_frame().map(drop)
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
    /// Optional object label. Classes remain stable across renames.
    pub fn label(&self, id: u32) -> Option<&str> {
        self.labels.get(&id).map(String::as_str)
    }
    pub fn set_label(&mut self, id: u32, value: &str) -> io::Result<()> {
        if !self.objects.iter().any(|o| o.id == id) {
            return Err(invalid("cannot rename a missing object"));
        }
        let name = value.trim();
        if name.chars().count() > 96 || name.chars().any(char::is_control) {
            return Err(invalid("expected a single line of at most 96 characters"));
        }
        if name.is_empty() {
            self.labels.remove(&id);
        } else {
            self.labels.insert(id, name.to_owned());
        }
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn strip_scenery(&mut self, keys: &BTreeSet<u32>) {
        self.objects.retain(|p| !keys.contains(&p.id));
        self.labels.retain(|k, _| !keys.contains(k));
        for &key in keys {
            self.scene.forget_layer_member(key);
            self.scene.assign(key, Default::default());
        }
    }
    pub fn get_mut(&mut self, id: u32) -> Option<&mut Placement> {
        self.objects.iter_mut().find(|o| o.id == id)
    }
    pub fn remove(&mut self, id: u32) -> bool {
        if self.scene.has_spatial_objects() {
            let Ok(frame) = self.scene_frame() else {
                return false;
            };
            let mut detached = Vec::new();
            for node in frame
                .objects
                .values()
                .filter(|node| node.parent == Some(id))
            {
                let Ok(fields) =
                    crate::scene::SceneTransform::from_matrix(node.world).and_then(|v| v.fields())
                else {
                    return false;
                };
                let mut data = self.scene.components(node.id).cloned().unwrap_or_default();
                data.insert(crate::scene::TRANSFORM.into(), fields);
                detached.push((node.id, data));
            }
            if self.detach_prefab(id).is_err() {
                return false;
            }
            for (id, data) in detached {
                self.scene.assign(id, data);
            }
        } else {
            self.scene.detach(id);
        }
        if let Some(film) = &mut self.scene.cinematic {
            film.actors.remove(&id);
        }
        self.scene.unlink(id);
        self.labels.remove(&id);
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
        if objects.len() > MAX_TILED_OBJECTS {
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
            if let Some(name) = obj["name"].as_str().filter(|s| !s.is_empty()) {
                map.labels.insert(id, name.to_owned());
            }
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
        if self.objects.len() > MAX_TILED_OBJECTS {
            return Err(invalid("Too many objects for a Tiled map"));
        }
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
            if let Some(label) = self.label(obj.id) {
                value["name"] = label.into();
            } else if value["name"].is_string() {
                value["name"] = "".into();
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
    read_file(&File::open(path)?, path)
}

fn read_file(file: &File, path: &Path) -> io::Result<Vec<u8>> {
    let limit = if path.extension().is_some_and(|v| v == "xrscene") {
        MAX_SCENE_BYTES
    } else {
        MAX_MAP_BYTES
    };
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("Scene or map exceeds size limit"));
    }
    Ok(bytes)
}

/// A file session remembers the exact bytes last read. Never overwrite an
/// unopened map or silently discard edits made in another editor.
pub struct MapFile {
    path: PathBuf,
    original: Option<Vec<u8>>,
    partial: Option<CellSession>,
}
impl MapFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            original: None,
            partial: None,
        }
    }
    pub fn open_cells(
        path: impl Into<PathBuf>,
        cells: &[crate::partition::Cell],
    ) -> io::Result<(Self, WorldMap)> {
        Self::open_cells_bounded(path, cells, usize::MAX)
    }
    pub fn open_cells_bounded(
        path: impl Into<PathBuf>,
        cells: &[crate::partition::Cell],
        max_page_bytes: usize,
    ) -> io::Result<(Self, WorldMap)> {
        let mut file = Self::new(path);
        let (session, map) = CellSession::open_bounded(&file.path, cells, max_page_bytes)?;
        file.original = Some(map.to_scene()?);
        file.partial = Some(session);
        Ok((file, map))
    }
    pub fn cell_session(&self) -> Option<&CellSession> {
        self.partial.as_ref()
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn load(
        &mut self,
        check: impl FnOnce(&WorldMap) -> io::Result<()>,
    ) -> io::Result<WorldMap> {
        self.load_mode(false, check)
    }
    /// Unlike editing and validation, playback opens only the directory.
    /// The host can fetch individual pages through `foliage::PageFile`.
    pub fn load_streaming(
        &mut self,
        check: impl FnOnce(&WorldMap) -> io::Result<()>,
    ) -> io::Result<WorldMap> {
        self.load_mode(true, check)
    }
    fn load_mode(
        &mut self,
        streaming: bool,
        check: impl FnOnce(&WorldMap) -> io::Result<()>,
    ) -> io::Result<WorldMap> {
        if let Some(session) = &self.partial {
            let (next, map) = CellSession::open(&self.path, session.cells())?;
            check(&map)?;
            self.original = Some(map.to_scene()?);
            self.partial = Some(next);
            return Ok(map);
        }
        let bytes = read(&self.path)?;
        let mut map = if self.is_scene() {
            WorldMap::from_scene(&bytes)?
        } else {
            WorldMap::from_tiled(&bytes)?
        };
        if map.scene.foliage.pages().is_some() {
            let file = crate::foliage::PageFile::open(
                &self.path,
                &map.scene.foliage,
                map.extent().ok_or_else(|| invalid("invalid map size"))?,
            )?;
            if !streaming {
                map.scene.foliage = file.unpack()?;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !streaming && let Some(index) = map.scene.scenery.take() {
            let cache = crate::partition::scenery::cache_for(&self.path);
            index.restore(&cache, &mut map)?;
        }
        check(&map)?;
        self.original = Some(bytes);
        Ok(map)
    }
    /// Bytes observed when opening or last saving this file.
    pub fn baseline(&self) -> Option<&[u8]> {
        self.original.as_deref()
    }
    /// Preflight a multi-document save. Each write repeats the comparison.
    pub fn check_revision(&self) -> io::Result<()> {
        if let Some(session) = &self.partial {
            return session.check(&self.path);
        }
        let same = match self.baseline() {
            Some(original) => read(&self.path)? == original,
            None => !self.path.try_exists()?,
        };
        if !same {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} was edited externally", self.path.display()),
            ));
        }
        Ok(())
    }
    /// Follow a published project move only when the new file has the exact
    /// baseline of this document. Preserve undo history outside MapFile.
    pub fn follow_move(&mut self, path: PathBuf) -> io::Result<()> {
        if self.partial.is_some()
            || self.baseline().is_none_or(|_| !path.is_file())
            || self.baseline() != Some(read(&path)?.as_slice())
            || path.canonicalize()? != path
        {
            return Err(invalid("Moved scene differs from the open revision"));
        }
        self.path = path;
        Ok(())
    }
    pub fn is_scene(&self) -> bool {
        self.path.extension().is_some_and(|ext| ext == "xrscene")
    }
    /// Native scenes are self contained. Preserve foreign metadata only
    /// when explicitly saving a Tiled file.
    pub fn snapshot(&self, map: &WorldMap) -> io::Result<Vec<u8>> {
        if self.is_scene() {
            map.to_scene()
        } else {
            map.encode(self.original.as_deref())
        }
    }
    pub fn save(&mut self, map: &WorldMap) -> io::Result<()> {
        let bytes = self.snapshot(map)?;
        if let Some(session) = &mut self.partial {
            session.save(&self.path, map)?;
            self.original = Some(bytes);
            return Ok(());
        }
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
                // Serialize replacements with incremental writers until rename.
                // Windows rejects reads through a second handle under this lock.
                let current = File::options()
                    .read(true)
                    .write(self.is_scene())
                    .open(&self.path)?;
                if self.is_scene() {
                    current.try_lock().map_err(io::Error::other)?;
                }
                if &read_file(&current, &self.path)? != original
                    || !still_at_path(&current, &self.path)?
                {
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

// A concurrent rename can leave the handle pointing at the old revision.
fn still_at_path(file: &File, path: &Path) -> io::Result<bool> {
    let opened = file.metadata()?;
    let live = fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((opened.dev(), opened.ino()) == (live.dev(), live.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(opened.len() == live.len()
            && opened.modified()? == live.modified()?
            && opened.created().ok() == live.created().ok())
    }
}

enum Revision<T> {
    Snapshot(T),
    Delta(Box<dyn FnMut(&mut T) + Send + Sync>),
}
impl<T> Revision<T> {
    fn swap(&mut self, current: &mut T) {
        match self {
            Self::Snapshot(old) => std::mem::swap(old, current),
            Self::Delta(change) => change(current),
        }
    }
}

/// An opaque destination survives trimming, unlike a row index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryPoint {
    pub id: u64,
    pub label: String,
}
impl HistoryPoint {
    fn new(label: impl Into<String>) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            label: label.into(),
        }
    }
}
/// Each accepted operation is a single undo step, including multi-object
/// brushes. Validate a draft before publishing it to the live preview.
pub struct History<T> {
    identity: u64,
    revision: u64,
    current: T,
    saved: Option<T>,
    undo: VecDeque<Revision<T>>,
    redo: Vec<Revision<T>>,
    points: VecDeque<HistoryPoint>,
    saved_id: Option<u64>,
    limit: usize,
}
impl<T: Clone + PartialEq> History<T> {
    pub fn new(initial: T, limit: usize) -> Self {
        let initial_point = HistoryPoint::new("Initial state");
        Self {
            identity: initial_point.id,
            revision: 0,
            current: initial,
            saved: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            points: VecDeque::from([initial_point]),
            saved_id: None,
            limit,
        }
    }
    pub fn current(&self) -> &T {
        &self.current
    }
    pub fn mark_saved(&mut self) {
        self.saved_id = Some(self.cursor());
        self.saved = Some(self.current.clone())
    }
    pub fn dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.current)
    }
    /// Peek at the destination of a snapshot-based undo or redo without
    /// publishing the change. Delta records must be applied locally.
    pub fn adjacent_snapshot(&self, redo: bool) -> Option<(u64, &T)> {
        let (index, entry) = if redo {
            (self.undo.len() + 1, self.redo.last()?)
        } else {
            (self.undo.len().checked_sub(1)?, self.undo.back()?)
        };
        match entry {
            Revision::Snapshot(value) => Some((self.points.get(index)?.id, value)),
            Revision::Delta(_) => None,
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn edit<E>(&mut self, change: impl FnOnce(&mut T) -> Result<(), E>) -> Result<bool, E> {
        self.transaction("Edit scene", change)
    }
    /// Apply related mutations to one unpublished draft. Errors and no-ops
    /// leave both the document and the redo branch untouched.
    pub fn transaction<E>(
        &mut self,
        label: impl Into<String>,
        change: impl FnOnce(&mut T) -> Result<(), E>,
    ) -> Result<bool, E> {
        let mut draft = self.current.clone();
        change(&mut draft)?;
        if draft == self.current {
            return Ok(false);
        }
        let old = std::mem::replace(&mut self.current, draft);
        self.record(Revision::Snapshot(old), label);
        Ok(true)
    }
    pub fn points(&self) -> impl DoubleEndedIterator<Item = &HistoryPoint> {
        self.points.iter()
    }
    pub fn cursor(&self) -> u64 {
        self.points[self.undo.len()].id
    }
    /// Stable across trimming, unlike the oldest retained history point.
    pub fn identity(&self) -> u64 {
        self.identity
    }
    /// Unlike a cursor this advances even if undo returns to the original point.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// The authoritative source changed without replacing local undo history.
    pub fn invalidate_saved_revision(&mut self) {
        self.saved_id = None;
    }
    pub fn saved_cursor(&self) -> Option<u64> {
        self.saved_id
    }
    pub fn label_last_edit(&mut self, previous: u64, label: impl Into<String>) {
        if self.redo.is_empty()
            && !self.undo.is_empty()
            && self.points[self.undo.len() - 1].id == previous
        {
            self.points[self.undo.len()].label = label.into();
        }
    }
    /// Invalid, discarded and foreign destinations cannot partially seek.
    pub fn seek(&mut self, id: u64) -> bool {
        let Some(pos) = self.points.iter().position(|p| p.id == id) else {
            return false;
        };
        while self.undo.len() > pos {
            self.undo();
        }
        while self.undo.len() < pos {
            self.redo();
        }
        true
    }
    /// Combine the applied edits after a retained point. Preserve the saved
    /// boundary and any future branch. Compact the group into one snapshot.
    pub fn group_since(&mut self, id: u64, label: impl Into<String>) -> bool {
        let Some(start) = self.points.iter().position(|p| p.id == id) else {
            return false;
        };
        let end = self.undo.len();
        if start + 1 >= end
            || self
                .points
                .iter()
                .take(end)
                .skip(start + 1)
                .any(|p| Some(p.id) == self.saved_id)
        {
            return false;
        }
        // Replay inverse deltas on an unpublished copy, dropping all
        // intermediate snapshots even when the same group is extended.
        let mut before = self.current.clone();
        for mut entry in self.undo.drain(start..).rev() {
            entry.swap(&mut before);
        }
        self.undo.push_back(Revision::Snapshot(before));
        self.points[end].label = label.into();
        self.points.drain(start + 1..end);
        self.revision += 1;
        true
    }
    fn record(&mut self, entry: Revision<T>, label: impl Into<String>) {
        self.revision += 1;
        self.points.truncate(self.undo.len() + 1);
        self.points.push_back(HistoryPoint::new(label));
        self.undo.push_back(entry);
        if self.undo.len() > self.limit {
            self.undo.pop_front();
            self.points.pop_front();
        }
        self.redo.clear();
    }
    pub fn undo(&mut self) -> bool {
        let Some(mut old) = self.undo.pop_back() else {
            return false;
        };
        old.swap(&mut self.current);
        self.revision += 1;
        self.redo.push(old);
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(mut next) = self.redo.pop() else {
            return false;
        };
        next.swap(&mut self.current);
        self.revision += 1;
        self.undo.push_back(next);
        true
    }
}

impl History<WorldMap> {
    /// Retain only the changed coordinates, even for prefab subtrees.
    pub fn translate(&mut self, roots: &[u32], delta: [i64; 2]) -> io::Result<bool> {
        let mut change = self.current.translate_roots(roots, delta)?;
        if change.is_empty() {
            return Ok(false);
        }
        self.record(
            Revision::Delta(Box::new(move |map| change.swap(map))),
            "Move object",
        );
        Ok(true)
    }
}

#[test]
fn history_groups_deltas_handles_trimming_and_drops_only_committed_branches() -> io::Result<()> {
    let mut m = WorldMap::new([8, 8], [16, 16])?;
    let id = m.place("actor", [12, 15])?;
    let mut h = History::new(m.clone(), 3);
    h.mark_saved();
    let start = h.cursor();
    h.translate(&[id], [1, 3])?;
    let mid = h.cursor();
    h.transaction("add", |m| m.place("b", [20, 25]).map(drop))?;
    let end = h.cursor();
    assert!(h.group_since(start, "pair"));
    assert!(!h.seek(mid));
    assert!(h.seek(start));
    assert_eq!(h.current(), &m);
    assert!(!h.dirty());
    assert!(
        h.transaction("failed", |doc| {
            doc.place("bad", [10, 10])?;
            Err(io::Error::other("reject"))
        })
        .is_err()
    );
    assert!(h.seek(end));
    assert_eq!(h.current().objects[0].at, [13, 18]);
    assert_eq!(h.current().objects.len(), 2);
    h.mark_saved();
    h.translate(&[id], [1, 0])?;
    assert!(!h.group_since(start, "cross save"));
    assert!(h.seek(start));
    h.translate(&[id], [4, 2])?;
    assert!(!h.seek(end));
    for _ in 0..4 {
        h.translate(&[id], [1, 0])?;
    }
    assert_eq!(h.points().count(), 4);
    assert!(!h.seek(start));
    Ok(())
}
#[test]
fn translations_interleave_with_topology_and_restore_prefab_origins() -> io::Result<()> {
    let mut map = WorldMap::new([16, 16], [16, 16])?;
    let a = map.place("a", [10, 10])?;
    let b = map.place("b", [15, 10])?;
    map.reparent(b, Some(a))?;
    let p = map.capture_prefab("pair".to_owned(), &[a, b])?;
    let ids = map.instantiate(p, [80, 80])?;
    let mut h = History::new(map.clone(), 8);
    h.mark_saved();
    assert!(h.translate(&ids, [5, 9])?);
    assert!(matches!(h.undo.back(), Some(Revision::Delta(_))));
    let shifted = h.current().clone();
    assert_eq!(shifted.objects[3].at, [88, 89]);
    assert_eq!(shifted.scene.instances().last().unwrap().origin(), [85, 89]);
    h.edit(|m| m.place("new", [5, 6]).map(drop))?;
    assert!(h.undo());
    assert_eq!(h.current(), &shifted);
    assert!(h.translate(&ids, [0, 240]).is_err());
    assert!(h.translate(&ids, [i64::MAX, 0]).is_err());
    assert!(!h.translate(&ids, [0, 0])?);
    assert_eq!(h.current(), &shifted);
    assert!(h.undo());
    assert_eq!(h.current(), &map);
    assert!(!h.dirty());
    assert!(h.redo() && h.redo());
    assert_eq!(h.current().objects.len(), 5);
    Ok(())
}

/// Instance identity is scoped to one map layer. Use one layer per loaded
/// level, and clear it before replacing the level with unrelated object IDs.
#[derive(Default)]
pub struct ObjectLayer {
    pub(crate) ids: BTreeMap<u32, xrack_ecs::Entity>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct MapChanges {
    pub spawned: Vec<xrack_ecs::Entity>,
    pub moved: Vec<xrack_ecs::Entity>,
    pub retired: Vec<xrack_ecs::Entity>,
    pub reparented: Vec<xrack_ecs::Entity>,
}
impl ObjectLayer {
    pub fn resolve(
        &self,
        world: &xrack_ecs::World,
        reference: xrack_ecs::EntityRef,
    ) -> Option<xrack_ecs::Entity> {
        let key = reference.id()?;
        let entity = self.entity(key)?;
        (world.get::<Placement>(entity)?.id == key).then_some(entity)
    }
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
        // Ordinary despawn orphans children immediately. Keep their old
        // links for reporting removals, even if the parent disappears first.
        let prior: BTreeMap<_, _> = self
            .ids
            .values()
            .filter_map(|&id| Some((id, world.parent(id)?)))
            .collect();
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
        // All members now have live handles, even if a child came before
        // its parent or a class change replaced the parent in this sync.
        // The map validator already checked these links for cycles.
        let links = map
            .objects
            .iter()
            .filter_map(|point| {
                let child = self.ids[&point.id];
                let parent = map.scene.parent_id(point.id).map(|p| self.ids[&p]);
                (prior.get(&child).copied() != parent || world.parent(child) != parent)
                    .then_some((child, parent))
            })
            .collect::<Vec<_>>();
        changes
            .reparented
            .extend(links.iter().map(|(child, _)| *child));
        world
            .set_parents(links)
            .map_err(|e| invalid(e.to_string()))?;
        Ok(changes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditConflict {
    pub actor: u32,
    pub path: String,
    pub base: String,
    pub local: String,
    pub remote: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditChoice {
    Local,
    Remote,
}

pub(crate) fn reconcile<T: Clone + PartialEq + std::fmt::Debug>(
    path: &str,
    base: &T,
    local: &T,
    remote: &T,
    choose: &mut impl FnMut(EditConflict) -> io::Result<EditChoice>,
) -> io::Result<T> {
    if base == local {
        return Ok(remote.clone());
    }
    if base == remote || local == remote {
        return Ok(local.clone());
    }
    let text = |v: &T| format!("{v:?}").chars().take(512).collect();
    let conflict = EditConflict {
        actor: 0,
        path: path.to_owned(),
        base: text(base),
        local: text(local),
        remote: text(remote),
    };
    Ok(match choose(conflict)? {
        EditChoice::Remote => remote,
        EditChoice::Local => local,
    }
    .clone())
}

fn reconcile_map<K: Ord + Clone + std::fmt::Display, V: Clone + PartialEq + std::fmt::Debug>(
    label: &str,
    [base, local, remote]: [BTreeMap<K, V>; 3],
    choose: &mut impl FnMut(EditConflict) -> io::Result<EditChoice>,
) -> io::Result<BTreeMap<K, V>> {
    let mut result = BTreeMap::new();
    let keys = base
        .keys()
        .chain(local.keys())
        .chain(remote.keys())
        .collect::<BTreeSet<_>>();
    for k in keys {
        if let Some(value) = reconcile(
            &format!("{label} · {k}"),
            &base.get(k),
            &local.get(k),
            &remote.get(k),
            choose,
        )? {
            result.insert(k.clone(), value.clone());
        }
    }
    Ok(result)
}

/// Three-way merge keyed by persistent object IDs. Replacement of a shared
/// ID never renumbers incoming references or silently drops a local edit.
impl WorldMap {
    pub fn merge_edits(
        &self,
        local: &Self,
        other: &Self,
        registry: &xrack_ecs::Registry,
    ) -> io::Result<Self> {
        self.merge_resolving(local, other, registry, |row| {
            Err(invalid(format!(
                "conflicting {} on object {}",
                row.path, row.actor
            )))
        })
    }
    /// The baseline and both inputs remain untouched, even if a choice
    /// produces an invalid reference, parent cycle or broken prefab.
    pub fn merge_resolving(
        &self,
        local: &Self,
        other: &Self,
        registry: &xrack_ecs::Registry,
        choose: impl FnMut(EditConflict) -> io::Result<EditChoice>,
    ) -> io::Result<Self> {
        let merged = self.merge_candidate(local, other, choose)?;
        merged.instantiate_world(registry)?;
        Ok(merged)
    }
    /// Produce a structurally valid proposal for a remote authoring host.
    /// The owner of the component registry must instantiate it before use.
    pub fn merge_candidate(
        &self,
        local: &Self,
        other: &Self,
        mut choose: impl FnMut(EditConflict) -> io::Result<EditChoice>,
    ) -> io::Result<Self> {
        for map in [self, local, other] {
            map.validate()?;
            if map.tiles != self.tiles || map.tile_size != self.tile_size {
                return Err(invalid(
                    "changed map dimensions require manual reconciliation",
                ));
            }
        }
        let [mut base_meta, mut local_meta, mut remote_meta] =
            [self, local, other].map(|m| m.scene.without_actors());
        // Extract independently authored settings before testing the remaining
        // prefab, cinematic and world metadata for incompatible changes.
        macro_rules! take {
            ($field:ident) => {
                [
                    std::mem::take(&mut base_meta.$field),
                    std::mem::take(&mut local_meta.$field),
                    std::mem::take(&mut remote_meta.$field),
                ]
            };
        }
        let gpu_models = reconcile_map("Geometry budget", take!(gpu_models), &mut choose)?;
        let layers = reconcile_map("Data layer", take!(layers), &mut choose)?;
        let material_calls = reconcile_map("Material call", take!(material_calls), &mut choose)?;
        let [a, b, c] = take!(indirect_light);
        let light = reconcile("Indirect light", &a, &b, &c, &mut choose)?;
        let [a, b, c] = take!(detail_budget);
        let budget = reconcile("Detail budget", &a, &b, &c, &mut choose)?;
        let [a, b, c] = take!(stream_quality);
        let quality = reconcile("Streaming quality", &a, &b, &c, &mut choose)?;
        let tile_layers = crate::atlas::merge_layers(take!(tile_layers), &mut choose)?;
        let [a, b, c] = take!(tileset);
        let tileset = reconcile("Tile artwork", &a, &b, &c, &mut choose)?;
        let [a, b, c] = take!(terrain);
        let terrain = if b == a {
            c
        } else if c == a || b == c {
            b
        } else if let (Some(a), Some(b), Some(c)) = (a, b, c) {
            Some(a.reconcile(b, c, &mut choose)?)
        } else {
            return Err(invalid(
                "Conflicting terrain addition or deletion, reconcile the terrain versions first",
            ));
        };
        let mut scene = if local_meta == base_meta {
            remote_meta
        } else if remote_meta == base_meta || remote_meta == local_meta {
            local_meta
        } else {
            return Err(invalid(
                "both editors changed scene-wide data, reconcile those changes first",
            ));
        };
        scene.gpu_models = gpu_models;
        scene.tileset = tileset;
        scene.tile_layers = tile_layers;
        scene.layers = layers;
        scene.material_calls = material_calls;
        scene.indirect_light = light;
        scene.detail_budget = budget;
        scene.stream_quality = quality;
        scene.terrain = terrain;
        let mut merged = WorldMap {
            tiles: self.tiles,
            tile_size: self.tile_size,
            objects: vec![],
            scene,
            labels: Default::default(),
            next_id: local.next_id.max(other.next_id).max(self.next_id),
        };
        let empty = BTreeMap::new();
        fn rows(map: &WorldMap) -> BTreeMap<u32, &Placement> {
            map.objects.iter().map(|p| (p.id, p)).collect()
        }
        let base = rows(self);
        let left = rows(local);
        let right = rows(other);
        let mut visited = BTreeSet::new();
        for id in self
            .objects
            .iter()
            .chain(&local.objects)
            .chain(&other.objects)
            .map(|o| o.id)
        {
            if !visited.insert(id) {
                continue;
            }
            let row = |m: &WorldMap, obj: Option<&&Placement>| -> String {
                let Some(obj) = obj else {
                    return "—".into();
                };
                let mut text = format!(
                    "{}  {:?}\n{}  ·  parent {:?}\n",
                    obj.kind,
                    obj.at,
                    m.label(id).unwrap_or(""),
                    m.scene.parent_id(id)
                );
                for (name, fields) in m.scene.components(id).into_iter().flatten() {
                    for (key, value) in fields {
                        if text.len() > 16384 {
                            text.push('…');
                            return text;
                        }
                        text.push_str(&format!("{name}.{key} = {value}\n"));
                    }
                }
                text
            };
            let (Some(&obj), Some(&ours), Some(&theirs)) =
                (base.get(&id), left.get(&id), right.get(&id))
            else {
                let same =
                    |a: &WorldMap, x: Option<&&Placement>, b: &WorldMap, y: Option<&&Placement>| {
                        x == y
                            && a.label(id) == b.label(id)
                            && a.scene.parent_id(id) == b.scene.parent_id(id)
                            && a.scene.components(id) == b.scene.components(id)
                    };
                let prefer_remote = if same(local, left.get(&id), other, right.get(&id)) {
                    false
                } else if same(self, base.get(&id), local, left.get(&id)) {
                    true
                } else if same(self, base.get(&id), other, right.get(&id)) {
                    false
                } else {
                    choose(EditConflict {
                        actor: id,
                        path: if base.contains_key(&id) {
                            "Delete vs edit".into()
                        } else {
                            "New object ID conflict".into()
                        },
                        base: row(self, base.get(&id)),
                        local: row(local, left.get(&id)),
                        remote: row(other, right.get(&id)),
                    })? == EditChoice::Remote
                };
                let (source, object) = if prefer_remote {
                    (other, right.get(&id))
                } else {
                    (local, left.get(&id))
                };
                if let Some(&point) = object {
                    merged.objects.push(point.clone());
                    if let Some(name) = source.label(id) {
                        merged.labels.insert(id, name.to_owned());
                    }
                    merged.scene.stage_parent(id, source.scene.parent_id(id));
                    merged
                        .scene
                        .assign(id, source.scene.components(id).cloned().unwrap_or_default());
                }
                continue;
            };
            let i = merged.objects.len();
            merged.objects.push(ours.clone());
            if let Some(label) = local.label(id) {
                merged.labels.insert(id, label.to_owned());
            }
            if theirs.kind != obj.kind
                && ours.kind != theirs.kind
                && (ours.kind == obj.kind
                    || choose(EditConflict {
                        actor: id,
                        path: "class".into(),
                        base: obj.kind.clone(),
                        local: ours.kind.clone(),
                        remote: theirs.kind.clone(),
                    })? == EditChoice::Remote)
            {
                merged.objects[i].kind.clone_from(&theirs.kind);
            }
            let [original_parent, local_parent, remote_parent] =
                [self, local, other].map(|m| m.scene.parent_id(id));
            let describe =
                |parent: Option<u32>| parent.map_or_else(|| "Root".into(), |k| format!("#{k}"));
            let parent = if original_parent == local_parent {
                remote_parent
            } else if original_parent == remote_parent || local_parent == remote_parent {
                local_parent
            } else if choose(EditConflict {
                actor: id,
                path: "parent".into(),
                base: describe(original_parent),
                local: describe(local_parent),
                remote: describe(remote_parent),
            })? == EditChoice::Remote
            {
                remote_parent
            } else {
                local_parent
            };
            merged.scene.stage_parent(id, parent);
            if other.label(id) != self.label(id) && local.label(id) != other.label(id) {
                let label = |m: &Self| m.label(id).unwrap_or("—").to_owned();
                if local.label(id) == self.label(id)
                    || choose(EditConflict {
                        actor: id,
                        path: "name".into(),
                        base: label(self),
                        local: label(local),
                        remote: label(other),
                    })? == EditChoice::Remote
                {
                    if let Some(s) = other.label(id) {
                        merged.labels.insert(id, s.to_owned());
                    } else {
                        merged.labels.remove(&id);
                    }
                }
            }
            let incoming = theirs.at;
            let current = ours.at;
            if self.transform3d(id)?.is_none()
                && incoming != obj.at
                && current != incoming
                && (current == obj.at
                    || choose(EditConflict {
                        actor: id,
                        path: "position".into(),
                        base: format!("{:?}", obj.at),
                        local: format!("{current:?}"),
                        remote: format!("{incoming:?}"),
                    })? == EditChoice::Remote)
            {
                merged.objects[i].at = incoming;
            }
            let original = self.scene.components(id).unwrap_or(&empty);
            let incoming = other.scene.components(id).unwrap_or(&empty);
            let mut data = local.scene.components(id).cloned().unwrap_or_default();
            for k in original
                .keys()
                .chain(incoming.keys())
                .collect::<BTreeSet<_>>()
            {
                if original.get(k) == incoming.get(k) || data.get(k) == incoming.get(k) {
                    continue;
                }
                if data.get(k) != original.get(k) {
                    // Merge distinct scalar edits only when the shape is stable.
                    // Adding/removing a record, switching a variant or rewriting
                    // a list requires a decision at component granularity.
                    if let (Some(old), Some(local), Some(remote)) =
                        (original.get(k), data.get_mut(k), incoming.get(k))
                        && old.keys().eq(local.keys())
                        && old.keys().eq(remote.keys())
                        && !old.keys().any(|path| path.contains('['))
                    {
                        for (path, base) in old {
                            if remote[path] == *base || remote[path] == local[path] {
                                continue;
                            }
                            if local[path] != *base
                                && choose(EditConflict {
                                    actor: id,
                                    path: format!("{k}.{path}"),
                                    base: base.clone(),
                                    local: local[path].clone(),
                                    remote: remote[path].clone(),
                                })? == EditChoice::Local
                            {
                                continue;
                            }
                            local.insert(path.clone(), remote[path].clone());
                        }
                        continue;
                    }
                    let view = |value: Option<&xrack_ecs::Fields>| {
                        value.map_or_else(
                            || "Removed".to_owned(),
                            |fields| {
                                fields
                                    .iter()
                                    .map(|(k, v)| format!("{k} = {v}"))
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            },
                        )
                    };
                    if choose(EditConflict {
                        actor: id,
                        path: format!("{k} (whole component)"),
                        base: view(original.get(k)),
                        local: view(data.get(k)),
                        remote: view(incoming.get(k)),
                    })? == EditChoice::Local
                    {
                        continue;
                    }
                }
                if let Some(fields) = incoming.get(k) {
                    data.insert(k.clone(), fields.clone());
                } else {
                    data.remove(k);
                }
            }
            merged.scene.assign(id, data);
        }
        merged.sync_anchors()?;
        merged.validate()?;
        Ok(merged)
    }
}
impl MapFile {
    /// Preserve unrelated Tiled properties from the local file. Reject
    /// incoming changes to unknown metadata instead of silently losing them.
    pub fn merge_into(
        base: &Path,
        local: &Path,
        other: &Path,
        output: &Path,
        registry: &xrack_ecs::Registry,
        validate: impl FnOnce(&WorldMap) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut original = Self::new(base);
        let mut mine = Self::new(local);
        let mut theirs = Self::new(other);
        let base = original.load(|_| Ok(()))?;
        let local = mine.load(|_| Ok(()))?;
        let incoming = theirs.load(|_| Ok(()))?;
        if original.snapshot(&incoming)? != theirs.snapshot(&incoming)? {
            return Err(invalid(
                "unrecognized Tiled properties changed in incoming map",
            ));
        }
        let merged = base.merge_edits(&local, &incoming, registry)?;
        validate(&merged)?;
        let bytes = mine.snapshot(&merged)?;
        let mut file = File::create_new(output)?;
        let result = file.write_all(&bytes).and_then(|_| file.sync_all());
        if result.is_err() {
            let _ = fs::remove_file(output);
        }
        result
    }
}
#[test]
fn independent_edits_merge_and_conflicts_keep_inputs() -> io::Result<()> {
    let mut base = WorldMap::new([16, 16], [16, 16])?;
    let a = base.place("a", [0, 0])?;
    let b = base.place("b", [1, 1])?;
    let reg = xrack_ecs::Registry::default();
    let mut ours = base.clone();
    let mut theirs = base.clone();
    ours.get_mut(a).unwrap().at = [7, 5];
    theirs.get_mut(b).unwrap().at = [4, 9];
    let result = base.merge_edits(&ours, &theirs, &reg)?;
    assert_eq!(result.objects[0], ours.objects[0]);
    assert_eq!(result.objects[1], theirs.objects[1]);
    theirs.get_mut(a).unwrap().at = [9, 6];
    assert!(base.merge_edits(&ours, &theirs, &reg).is_err());
    assert_eq!(ours.objects[0].at, [7, 5]);
    Ok(())
}

#[test]
fn topology_merges_by_identity_and_rejects_cycles() -> io::Result<()> {
    let mut base = WorldMap::new([8, 8], [16; 2])?;
    let x = base.place("tree", [8, 8])?;
    let y = base.place("rock", [30, 15])?;
    let z = base.place("arch", [18, 41])?;
    let reg = xrack_ecs::Registry::default();
    let mut left = base.clone();
    let mut right = base.clone();
    left.reparent(y, Some(x))?;
    right.remove(z);
    let id = right.place("gate", [80, 80])?;
    right.set_label(x, "grove")?;
    let next = base.merge_edits(&left, &right, &reg)?;
    assert_eq!(next.scene.parent_id(y), Some(x));
    assert_eq!(next.label(x), Some("grove"));
    assert!(next.objects.iter().any(|p| p.id == id));
    assert!(!next.objects.iter().any(|p| p.id == z));
    left.set_label(z, "local")?;
    assert!(base.merge_edits(&left, &right, &reg).is_err());
    let result = base.merge_resolving(&left, &right, &reg, |row| {
        assert_eq!(row.actor, z);
        Ok(EditChoice::Local)
    })?;
    assert_eq!(result.label(z), Some("local"));
    let mut a = base.clone();
    let mut b = base.clone();
    a.reparent(x, Some(y))?;
    b.reparent(y, Some(x))?;
    assert!(base.merge_edits(&a, &b, &reg).is_err());
    let mut a = base.clone();
    let mut b = base.clone();
    a.place("torch", [1, 1])?;
    b.place("gate", [4, 5])?;
    assert!(base.merge_edits(&a, &b, &reg).is_err());
    let next = base.merge_resolving(&a, &b, &reg, |_| Ok(EditChoice::Remote))?;
    assert_eq!(next.objects.last().unwrap().kind, "gate");
    Ok(())
}
