//! Compiled, independently editable world cells. One snapshot is the
//! unit of publication. Readers keep opening immutable files by digest.
use crate::partition::{Cell, PersistentId, WorldPosition};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

mod cache;
pub mod geometry;
pub mod hlod;
pub use crate::audio::mix;
mod release;
pub mod studio;
pub use cache::{Artifact, Cache, CacheStats, PixelFormat, SharedAccess, Texture};
pub use release::*;
const MAX_CHUNK: usize = 64 << 20;
const MAX_OBJECTS: usize = 65536;
fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
/// Stable fingerprint for comparing content or decoded frame buffers.
pub fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
/// Compute the same identity as digest without buffering a complete asset.
pub fn digest_reader(mut input: impl Read) -> io::Result<String> {
    let mut state = Sha256::new();
    let mut block = [0u8; 64 * 1024];
    loop {
        let count = input.read(&mut block)?;
        if count == 0 {
            return Ok(hex(&state.finalize()));
        }
        state.update(&block[..count]);
    }
}
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|&v| {
            [
                DIGITS[(v >> 4) as usize] as char,
                DIGITS[(v & 15) as usize] as char,
            ]
        })
        .collect()
}
fn valid_key(k: &str) -> bool {
    k.len() == 64
        && k.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn limited(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > limit as u64 {
        return Err(bad("invalid content file size"));
    }
    let mut v = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut v)?;
    if v.len() > limit {
        return Err(bad("content file grew during read"));
    }
    Ok(v)
}
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let parent = path.parent().ok_or_else(|| bad("missing parent"))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".write-{}-{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Blob {
    pub hash: String,
    pub bytes: u64,
}
impl Blob {
    fn check(&self) -> io::Result<()> {
        if !valid_key(&self.hash) || self.bytes > MAX_CHUNK as u64 {
            return Err(bad("invalid object descriptor"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Object {
    pub id: PersistentId,
    pub asset: u32,
    pub position: [f64; 3],
    pub yaw: f64,
    #[serde(default)]
    pub pitch: f64,
    #[serde(default)]
    pub roll: f64,
    #[serde(default = "unit_axes")]
    pub axis_scale: [f64; 3],
    pub scale: f64,
    pub layers: u64,
    pub tint: [u8; 3],
    /// Box half extents in mesh space.
    pub collision: Option<[f64; 3]>,
}
fn unit_axes() -> [f64; 3] {
    [1.; 3]
}
impl Object {
    pub fn orientation(&self) -> xrack_runtime::Quaternion3D {
        xrack_runtime::Quaternion3D::from_euler(xrack_runtime::scene3d::Vector3D::new(
            self.pitch, self.yaw, self.roll,
        ))
    }
    pub fn dimensions(&self) -> [f64; 3] {
        self.axis_scale.map(|v| v * self.scale)
    }
    pub fn transform(&self) -> xrack_runtime::scene3d::Transform3D {
        use xrack_runtime::scene3d::{Point3D, Transform3D, Vector3D};
        let [x, y, z] = self.position;
        let [sx, sy, sz] = self.dimensions();
        Transform3D::from_trs(
            Point3D::new(x, y, z),
            self.orientation(),
            Vector3D::new(sx, sy, sz),
        )
    }
    pub fn new(id: PersistentId, asset: u32, position: [f64; 3]) -> Self {
        Self {
            id,
            asset,
            position,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
            axis_scale: unit_axes(),
            scale: 1.,
            layers: 1,
            tint: [255; 3],
            collision: None,
        }
    }
    fn check(&self, cell: Cell) -> io::Result<()> {
        if self.id.0 == 0
            || self.asset == 0
            || self.layers == 0
            || !self.yaw.is_finite()
            || !self.pitch.is_finite()
            || !self.roll.is_finite()
            || !self.dimensions().iter().all(|v| (1e-6..=1e6).contains(v))
            || !(1e-6..=1e6).contains(&self.scale)
            || self.position[1].abs() > 1e9
            || self
                .collision
                .is_some_and(|v| !v.iter().all(|x| (1e-6..=1e6).contains(x)))
            || WorldPosition::new(cell, self.position)?.cell != cell
        {
            return Err(bad("invalid cell-local object"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub cell: Cell,
    pub payload: Blob,
    pub objects: Vec<PersistentId>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    cells: Vec<Entry>,
    assets: BTreeMap<u32, Blob>,
    #[serde(default)]
    geometry: BTreeSet<u32>,
}
impl Manifest {
    fn validate(&self) -> io::Result<()> {
        if self.version != 1 || !self.cells.windows(2).all(|v| v[0].cell < v[1].cell) {
            return Err(bad("invalid world catalog"));
        }
        let mut ids = BTreeSet::new();
        for e in &self.cells {
            e.payload.check()?;
            if e.objects.is_empty()
                || e.objects.len() > MAX_OBJECTS
                || !e.objects.windows(2).all(|v| v[0] < v[1])
                || e.objects.iter().any(|id| id.0 == 0 || !ids.insert(*id))
            {
                return Err(bad("duplicate or invalid persistent object"));
            }
        }
        if self.geometry.iter().any(|id| !self.assets.contains_key(id)) {
            return Err(bad("unbound geometry"));
        }
        for (key, a) in &self.assets {
            if *key == 0 {
                return Err(bad("invalid asset key"));
            }
            a.check()?;
        }
        Ok(())
    }
}
#[derive(Clone)]
pub struct Snapshot {
    cache: Cache,
    manifest: Manifest,
    revision: Option<String>,
}
impl Snapshot {
    /// Read only the catalog. No object payload or mesh is opened here.
    pub fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        let cache = Cache::new(root);
        let path = cache.root.join("world.json");
        let (manifest, revision) = match limited(&path, MAX_CHUNK) {
            Ok(data) => (
                serde_json::from_slice::<Manifest>(&data)?,
                Some(digest(&data)),
            ),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (
                Manifest {
                    version: 1,
                    cells: vec![],
                    assets: BTreeMap::new(),
                    geometry: BTreeSet::new(),
                },
                None,
            ),
            Err(e) => return Err(e),
        };
        manifest.validate()?;
        Ok(Self {
            cache,
            manifest,
            revision,
        })
    }
    pub fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }
    pub fn cells(&self) -> &[Entry] {
        &self.manifest.cells
    }
    pub fn entry(&self, cell: Cell) -> Option<&Entry> {
        self.cells()
            .binary_search_by_key(&cell, |e| e.cell)
            .ok()
            .map(|i| &self.cells()[i])
    }
    pub fn assets(&self) -> impl ExactSizeIterator<Item = (u32, &Blob)> {
        self.manifest
            .assets
            .iter()
            .map(|(&key, value)| (key, value))
    }
    pub fn is_geometry(&self, key: u32) -> bool {
        self.manifest.geometry.contains(&key)
    }
    pub fn asset(&self, key: u32) -> Option<&Blob> {
        self.manifest.assets.get(&key)
    }
    pub fn cache(&self) -> &Cache {
        &self.cache
    }
    pub fn read(&self, cell: Cell) -> io::Result<Vec<Object>> {
        let Some(e) = self.entry(cell) else {
            return Ok(vec![]);
        };
        let raw = self.cache.read(&e.payload)?;
        let objects: Vec<Object> = serde_json::from_slice(&raw)?;
        if !objects.iter().map(|x| x.id).eq(e.objects.iter().copied()) {
            return Err(bad("catalog mismatch"));
        }
        for item in &objects {
            item.check(cell)?;
        }
        Ok(objects)
    }
    pub fn edit(&self) -> Edit {
        Edit {
            base: self.clone(),
            cells: BTreeMap::new(),
            assets: BTreeMap::new(),
            geometry: BTreeSet::new(),
        }
    }
    pub fn changed_cells(&self, base: &Self) -> Vec<Cell> {
        self.cells()
            .iter()
            .chain(base.cells())
            .map(|e| e.cell)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|c| self.entry(*c) != base.entry(*c))
            .collect()
    }
    pub fn validate(&self) -> io::Result<()> {
        for entry in self.cells() {
            self.read(entry.cell)?;
        }
        for blob in self.manifest.assets.values() {
            self.cache.read(blob)?;
        }
        Ok(())
    }
}

/// Disjoint cell edits merge against the latest published revision. Conflicting
/// changes leave the previous catalog intact. An empty cell means deletion.
pub struct Edit {
    base: Snapshot,
    cells: BTreeMap<Cell, Vec<Object>>,
    assets: BTreeMap<u32, Option<Blob>>,
    geometry: BTreeSet<u32>,
}
impl Edit {
    pub fn set(&mut self, cell: Cell, mut objects: Vec<Object>) -> io::Result<()> {
        if objects.len() > MAX_OBJECTS {
            return Err(bad("split oversized cell"));
        }
        objects.sort_by_key(|o| o.id);
        for row in &objects {
            row.check(cell)?;
        }
        if objects.windows(2).any(|w| w[0].id == w[1].id) {
            return Err(bad("duplicate object"));
        }
        self.cells.insert(cell, objects);
        Ok(())
    }
    pub fn bind(&mut self, id: u32, value: Option<Blob>) -> io::Result<()> {
        if id == 0 {
            return Err(bad("zero asset id"));
        }
        if let Some(blob) = &value {
            self.base.cache.read(blob)?;
        }
        self.geometry.remove(&id);
        self.assets.insert(id, value);
        Ok(())
    }
    pub fn checkout(&self, cell: Cell) -> io::Result<Vec<Object>> {
        if let Some(v) = self.cells.get(&cell) {
            return Ok(v.clone());
        }
        self.base.read(cell)
    }
    /// Both endpoints are staged together. Do not change IDs on cell crossings.
    pub fn relocate(&mut self, from: Cell, id: PersistentId, to: WorldPosition) -> io::Result<()> {
        let mut a = self.checkout(from)?;
        let i = a
            .iter()
            .position(|o| o.id == id)
            .ok_or_else(|| bad("missing object"))?;
        a[i].position = to.local;
        a[i].check(to.cell)?;
        if from != to.cell {
            let mut b = self.checkout(to.cell)?;
            b.push(a.remove(i));
            self.set(to.cell, b)?;
        }
        self.set(from, a)
    }
    /// Import one Tiled region, allowing the resolver to choose the asset and
    /// collision semantics for each kind. Jobs may author other regions separately.
    pub fn import(
        &mut self,
        source: &crate::map::WorldMap,
        namespace: u32,
        origin: Cell,
        meters_per_pixel: f64,
        mut resolve: impl FnMut(&crate::map::Placement, WorldPosition) -> io::Result<Object>,
    ) -> io::Result<()> {
        source.validate()?;
        if !meters_per_pixel.is_finite() || meters_per_pixel <= 0. {
            return Err(bad("invalid map scale"));
        }
        let mut changes = BTreeMap::<Cell, Vec<Object>>::new();
        let frame = source.scene_frame()?;
        for p in &source.objects {
            let pose = frame
                .objects
                .get(&p.id)
                .map(|node| crate::scene::SceneTransform::from_matrix(node.world))
                .transpose()?;
            // Native scene coordinates are already in meters and may be
            // negative. Only point-map coordinates require a pixel scale.
            let xyz = pose.map_or(
                [
                    f64::from(p.at[0]) * meters_per_pixel,
                    0.,
                    f64::from(p.at[1]) * meters_per_pixel,
                ],
                |v| [v.x, v.y, v.z],
            );
            let pos = WorldPosition::new(origin, xyz)?;
            let mut row = resolve(p, pos)?;
            if let Some(pose) = pose {
                row.pitch = pose.pitch;
                row.yaw = pose.yaw;
                row.roll = pose.roll;
                row.axis_scale = [pose.scale_x, pose.scale_y, pose.scale_z];
            }
            row.id = PersistentId::authored(namespace, p.id);
            row.check(pos.cell)?;
            changes.entry(pos.cell).or_default().push(row);
        }
        if changes.values().any(|v| v.len() > MAX_OBJECTS) {
            return Err(bad("split oversized cell"));
        }
        // Reimport replaces exactly this namespace, including removed
        // objects. Only load cells containing affected object IDs.
        let belongs = |id: PersistentId| (id.0 >> 32) == u64::from(namespace);
        let keys = self
            .base
            .cells()
            .iter()
            .filter(|e| e.objects.iter().copied().any(belongs))
            .map(|e| e.cell)
            .chain(changes.keys().copied())
            .chain(self.cells.keys().copied())
            .collect::<BTreeSet<_>>();
        for key in keys {
            let mut rows = self.checkout(key)?;
            rows.retain(|row| !belongs(row.id));
            let group = changes.entry(key).or_default();
            group.extend(rows);
            if group.len() > MAX_OBJECTS {
                return Err(bad("split oversized cell"));
            }
            group.sort_by_key(|row| row.id);
        }
        self.cells.extend(changes);
        Ok(())
    }
    pub fn commit(&self) -> io::Result<Snapshot> {
        let mut cooked = BTreeMap::new();
        for (&cell, group) in &self.cells {
            let mut group = group.clone();
            group.sort_by_key(|o| o.id);
            let entry = if group.is_empty() {
                None
            } else {
                Some(Entry {
                    cell,
                    payload: self.base.cache.store(&serde_json::to_vec(&group)?)?,
                    objects: group.iter().map(|o| o.id).collect(),
                })
            };
            cooked.insert(cell, entry);
        }
        let root = &self.base.cache.root;
        fs::create_dir_all(root)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("world.lock"))?;
        lock.lock()?;
        let mut next = Snapshot::open(root)?;
        let mut index = next
            .cells()
            .iter()
            .map(|e| (e.cell, e.clone()))
            .collect::<BTreeMap<_, _>>();
        let conflict = || io::Error::new(io::ErrorKind::AlreadyExists, "content revision conflict");
        for (key, value) in cooked {
            if next.entry(key) != self.base.entry(key) && next.entry(key) != value.as_ref() {
                return Err(conflict());
            }
            if let Some(e) = value {
                index.insert(key, e);
            } else {
                index.remove(&key);
            }
        }
        next.manifest.cells = index.into_values().collect();
        for (&key, blob) in &self.assets {
            let actual = (next.asset(key), next.manifest.geometry.contains(&key));
            let ours = (blob.as_ref(), self.geometry.contains(&key));
            if actual
                != (
                    self.base.asset(key),
                    self.base.manifest.geometry.contains(&key),
                )
                && actual != ours
            {
                return Err(conflict());
            }
            if self.geometry.contains(&key) {
                next.manifest.geometry.insert(key);
            } else {
                next.manifest.geometry.remove(&key);
            }
            if let Some(data) = blob {
                next.manifest.assets.insert(key, data.clone());
            } else {
                next.manifest.assets.remove(&key);
            }
        }
        next.manifest.validate()?;
        let bytes = serde_json::to_vec(&next.manifest)?;
        if bytes.len() > MAX_CHUNK {
            return Err(bad("oversized catalog"));
        }
        if next.revision() != Some(digest(&bytes).as_str()) {
            replace(&root.join("world.json"), &bytes)?;
        }
        next.revision = Some(digest(&bytes));
        Ok(next)
    }
}

#[cfg(test)]
mod tests;
