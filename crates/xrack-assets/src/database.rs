//! Explicit logical keys survive a source move. Only relative paths are
//! accepted in published manifests. Dependency sets include the main file.
use crate::{AssetEvent, AssetEvents, AssetPool, AssetUsage, notifications::Publisher};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    marker::PhantomData,
    path::{Component, Path, PathBuf},
    rc::Rc,
};
use xrack_runtime::SceneToken;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetSource {
    pub file: PathBuf,
    pub inputs: BTreeSet<PathBuf>,
    pub revision: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetDatabase(BTreeMap<String, AssetSource>);

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid resource manifest")
}
pub(crate) fn safe(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| !s.is_empty() && !s.contains([':', '\\', '\0']))
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

// Path::join and directory scans return native separators. Convert only
// paths supplied by a local importer. Never repair a serialized manifest
// while reading it, and leave resolved filesystem paths intact.
#[cfg(windows)]
fn registered_path(path: PathBuf) -> PathBuf {
    if let Some(s) = path.to_str()
        && s.contains('\\')
        && path.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return PathBuf::from(s.replace('\\', "/"));
    }
    path
}

impl AssetDatabase {
    pub fn register(
        &mut self,
        key: &str,
        file: PathBuf,
        mut inputs: BTreeSet<PathBuf>,
    ) -> io::Result<()> {
        if key.trim().is_empty() || key.len() > 256 || file.as_os_str().is_empty() {
            return Err(invalid());
        }
        #[cfg(windows)]
        let file = registered_path(file);
        #[cfg(windows)]
        {
            inputs = inputs.into_iter().map(registered_path).collect();
        }
        inputs.insert(file.clone());
        let revision = self
            .0
            .get(key)
            .map_or(Some(1), |s| s.revision.checked_add(1))
            .ok_or_else(invalid)?;
        self.0.insert(
            key.into(),
            AssetSource {
                file,
                inputs,
                revision,
            },
        );
        Ok(())
    }
    pub fn source(&self, key: &str) -> Option<&AssetSource> {
        self.0.get(key)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &AssetSource)> {
        self.0.iter().map(|(k, s)| (k.as_str(), s))
    }
    pub fn affected<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a str> {
        self.iter()
            .filter(move |(_, s)| s.inputs.contains(path))
            .map(|(k, _)| k)
    }
    /// Reverse dependencies include shared sidecars as well as the primary
    /// file. BTree keys make the result stable across imports and releases.
    pub fn dependents(&self) -> BTreeMap<&Path, Vec<&str>> {
        let mut graph = BTreeMap::<&Path, Vec<&str>>::new();
        for (name, source) in self.iter() {
            for path in &source.inputs {
                graph.entry(path.as_path()).or_default().push(name);
            }
        }
        graph
    }
    /// Apply a complete set of exact path substitutions to a relative
    /// manifest. A shared asset is invalidated at most once per batch.
    /// Keys stay stable, including when the physical filename changes.
    pub fn relocated(&self, changes: &BTreeMap<PathBuf, PathBuf>) -> io::Result<Self> {
        self.check()?;
        #[cfg(windows)]
        let changes = &changes
            .iter()
            .map(|(old, new)| (old.clone(), registered_path(new.clone())))
            .collect::<BTreeMap<_, _>>();
        let graph = self.dependents();
        if changes
            .iter()
            .any(|(old, new)| !graph.contains_key(old.as_path()) || !safe(new) || old == new)
        {
            return Err(io::Error::other("Unknown input or invalid relocation"));
        }
        let mut destinations = BTreeSet::new();
        for &file in graph.keys() {
            let path = changes.get(file).map_or(file, PathBuf::as_path);
            if !destinations.insert(path.to_string_lossy().to_lowercase()) {
                return Err(io::Error::other("Conflicting destination paths"));
            }
        }
        let mut result = self.clone();
        for source in result.0.values_mut() {
            if !source.inputs.iter().any(|p| changes.contains_key(p)) {
                continue;
            }
            source.revision = source.revision.checked_add(1).ok_or_else(invalid)?;
            if let Some(new) = changes.get(&source.file) {
                source.file = new.clone();
            }
            source.inputs = source
                .inputs
                .iter()
                .map(|p| changes.get(p).unwrap_or(p).clone())
                .collect();
        }
        result.check()?;
        Ok(result)
    }
    /// Include every importer reachable through a shared file. The visited
    /// set also handles aliases, diamonds and cyclic source manifests.
    pub fn affected_recursive<'a, 'p>(
        &'a self,
        paths: impl IntoIterator<Item = &'p Path>,
    ) -> BTreeSet<&'a str> {
        let graph = self.dependents();
        let mut stack: Vec<_> = paths
            .into_iter()
            .filter_map(|path| graph.get(path))
            .flatten()
            .copied()
            .collect();
        let mut keys = BTreeSet::new();
        while let Some(key) = stack.pop() {
            if keys.insert(key)
                && let Some(users) = graph.get(self.0[key].file.as_path())
            {
                stack.extend(users.iter().copied());
            }
        }
        keys
    }

    /// Dependencies before their users, with deterministic order for siblings.
    pub fn dependency_order(&self, key: &str) -> io::Result<Vec<String>> {
        self.dependency_closure([key])
    }
    pub fn dependency_closure<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a str>,
    ) -> io::Result<Vec<String>> {
        let mut files: BTreeMap<&Path, Vec<&str>> = BTreeMap::new();
        for (id, s) in self.iter() {
            files.entry(&s.file).or_default().push(id);
        }
        let mut stack = keys
            .into_iter()
            .map(|key| {
                self.0
                    .get_key_value(key)
                    .map(|(name, _)| (name.as_str(), false))
                    .ok_or_else(|| io::Error::other(format!("Missing scene input {key}")))
            })
            .collect::<io::Result<Vec<_>>>()?;
        stack.reverse();
        let (mut active, mut done) = (BTreeSet::new(), BTreeSet::new());
        let mut order = Vec::new();
        while let Some((id, leaving)) = stack.pop() {
            if leaving {
                active.remove(id);
                done.insert(id);
                order.push(id.to_owned());
                continue;
            }
            if done.contains(id) {
                continue;
            }
            if !active.insert(id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Asset dependency cycle at {id}"),
                ));
            }
            stack.push((id, true));
            let s = &self.0[id];
            for input in s.inputs.iter().rev().filter(|p| **p != s.file) {
                if let Some(deps) = files.get(input.as_path()) {
                    stack.extend(deps.iter().rev().map(|&dep| (dep, false)));
                }
            }
        }
        Ok(order)
    }
    pub fn invalidate(&mut self, path: &Path) -> io::Result<usize> {
        self.invalidate_many([path])
    }
    pub fn invalidate_many<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> io::Result<usize> {
        self.invalidate_keys(paths).map(|keys| keys.len())
    }
    fn invalidate_keys<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> io::Result<Vec<String>> {
        let keys: Vec<_> = self
            .affected_recursive(paths)
            .into_iter()
            .map(String::from)
            .collect();
        if keys.iter().any(|k| self.0[k].revision == u64::MAX) {
            return Err(invalid());
        }
        for k in &keys {
            if let Some(s) = self.0.get_mut(k) {
                s.revision += 1;
            }
        }
        Ok(keys)
    }
    fn check(&self) -> io::Result<()> {
        if self.iter().any(|(key, s)| {
            key.trim().is_empty()
                || key.len() > 256
                || s.revision == 0
                || !safe(&s.file)
                || !s.inputs.contains(&s.file)
                || s.inputs.iter().any(|p| !safe(p))
        }) {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn manifest(&self) -> io::Result<Vec<u8>> {
        self.check()?;
        Ok(serde_json::to_vec_pretty(&Manifest {
            version: 1,
            assets: &self.0,
        })?)
    }
    pub fn from_manifest(data: &[u8]) -> io::Result<Self> {
        let manifest: Manifest<BTreeMap<String, AssetSource>> = serde_json::from_slice(data)?;
        if manifest.version != 1 {
            return Err(invalid());
        }
        let db = Self(manifest.assets);
        db.check()?;
        Ok(db)
    }
    /// Resolve all inputs before invoking any importers. Reject escaped symlinks.
    pub fn resolve(&self, dir: &Path) -> io::Result<Self> {
        self.check()?;
        let root = dir.canonicalize()?;
        let resolve = |p: &PathBuf| {
            let abs = root.join(p).canonicalize()?;
            if !abs.starts_with(&root) || !abs.is_file() {
                return Err(invalid());
            }
            Ok(abs)
        };
        let mut db = self.clone();
        for s in db.0.values_mut() {
            s.file = resolve(&s.file)?;
            s.inputs = s.inputs.iter().map(resolve).collect::<io::Result<_>>()?;
        }
        Ok(db)
    }
}
#[derive(Serialize, Deserialize)]
struct Manifest<T> {
    version: u32,
    assets: T,
}

/// Handles identify a particular import, not the old bytes after a reload.
#[derive(Debug)]
pub struct AssetHandle<T> {
    key: String,
    revision: u64,
    owner: std::sync::Arc<()>,
    marker: PhantomData<fn() -> T>,
}
impl<T> Clone for AssetHandle<T> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            revision: self.revision,
            owner: self.owner.clone(),
            marker: PhantomData,
        }
    }
}
impl<T> AssetHandle<T> {
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
}
/// Stable, type-checked logical reference. A handle, by contrast, pins a revision number.
#[derive(Debug)]
pub struct AssetKey<T> {
    key: String,
    owner: std::sync::Arc<()>,
    marker: PhantomData<fn() -> T>,
}
impl<T> Clone for AssetKey<T> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            owner: self.owner.clone(),
            marker: PhantomData,
        }
    }
}
impl<T> AssetKey<T> {
    pub fn key(&self) -> &str {
        &self.key
    }
}
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum AssetStatus {
    Cold,
    Pending,
    Ready,
    Stale,
    Failed(String),
}

struct Pending<T> {
    priority: i32,
    handle: AssetHandle<T>,
    owner: SceneToken,
    bytes: usize,
    load: Box<dyn FnOnce(AssetSource, SceneToken) -> Result<T, String> + Send>,
}
pub struct AssetServer<T> {
    pending: Vec<Pending<T>>,
    pub(crate) events: Publisher<T>,
    pub(crate) live: crate::live::Watches<T>,

    failures: BTreeMap<String, (u64, String)>,
    owner: std::sync::Arc<()>,
    db: AssetDatabase,
    cache: AssetPool<(String, u64), T>,
}
impl<T: Send + 'static> AssetServer<T> {
    pub fn new(db: AssetDatabase, budget: usize, workers: usize) -> Self {
        Self {
            db,
            owner: std::sync::Arc::new(()),
            cache: AssetPool::new(budget, workers),
            failures: Default::default(),
            pending: Vec::new(),
            events: Publisher::default(),
            live: Default::default(),
        }
    }
    pub fn set_runtime(&mut self, runtime: Option<tokio::runtime::Handle>) {
        self.cache.set_runtime(runtime);
    }
    pub fn database(&self) -> &AssetDatabase {
        &self.db
    }
    pub fn usage(&self) -> AssetUsage {
        self.cache.usage()
    }
    /// Subscribe to future imports and invalidations. Each reader advances
    /// independently. Continue polling this server to publish worker results.
    pub fn subscribe(&mut self) -> AssetEvents<T> {
        self.events.subscribe()
    }
    pub fn invalidate(&mut self, input: &Path) -> io::Result<usize> {
        self.invalidate_many([input])
    }
    pub fn invalidate_many<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> io::Result<usize> {
        let expired = self.db.invalidate_keys(paths)?;
        for key in &expired {
            self.failures.remove(key);
            self.events.send(|| {
                AssetEvent::Invalidated(AssetHandle {
                    key: key.clone(),
                    revision: self.db.0[key].revision,
                    owner: self.owner.clone(),
                    marker: PhantomData,
                })
            });
        }
        self.prune_pending();
        Ok(expired.len())
    }
    pub fn key(&self, key: &str) -> Option<AssetKey<T>> {
        self.db.source(key)?;
        Some(AssetKey {
            key: key.into(),
            owner: self.owner.clone(),
            marker: PhantomData,
        })
    }
    pub fn resolve(&self, key: &AssetKey<T>) -> Option<AssetHandle<T>> {
        if !std::sync::Arc::ptr_eq(&key.owner, &self.owner) {
            return None;
        }
        Some(AssetHandle {
            key: key.key.clone(),
            revision: self.db.source(&key.key)?.revision,
            owner: self.owner.clone(),
            marker: PhantomData,
        })
    }
    pub fn status(&mut self, handle: &AssetHandle<T>) -> AssetStatus {
        if !std::sync::Arc::ptr_eq(&handle.owner, &self.owner)
            || self.db.source(&handle.key).map(|s| s.revision) != Some(handle.revision)
        {
            return AssetStatus::Stale;
        }
        if self.get(handle).is_some() {
            return AssetStatus::Ready;
        }
        if self.cache.pending(&(handle.key.clone(), handle.revision))
            || self.pending.iter().any(|p| {
                p.handle.key == handle.key
                    && p.handle.revision == handle.revision
                    && p.owner.is_alive()
            })
        {
            return AssetStatus::Pending;
        }
        if let Some((revision, message)) = self.failures.get(&handle.key)
            && *revision == handle.revision
        {
            return AssetStatus::Failed(message.clone());
        }
        AssetStatus::Cold
    }
    pub fn trim(&mut self) {
        self.cache.trim();
    }
    /// Stage a bounded request queue. Poll chooses higher priority first
    /// and preserves arrival order for ties. Active jobs are never preempted.
    pub fn enqueue(
        &mut self,
        key: &AssetKey<T>,
        bytes: usize,
        priority: i32,
        owner: SceneToken,
        load: impl FnOnce(AssetSource, SceneToken) -> Result<T, String> + Send + 'static,
    ) -> Result<AssetHandle<T>, String> {
        if !owner.is_alive() {
            return Err("scene is no longer active".into());
        }
        let handle = self.resolve(key).ok_or("foreign asset key")?;
        self.prune_pending();
        if self.get(&handle).is_some()
            || self
                .cache
                .pending_for(&(handle.key.clone(), handle.revision), &owner)
        {
            return Ok(handle);
        }
        if let Some(old) = self.pending.iter_mut().find(|p| {
            p.handle.key == handle.key
                && p.handle.revision == handle.revision
                && p.owner.same_scope(&owner)
        }) {
            old.priority = old.priority.max(priority);
            return Ok(handle);
        }
        if self.pending.len() >= 256 {
            return Err("asset queue is full".into());
        }
        self.pending.push(Pending {
            priority,
            handle: handle.clone(),
            owner,
            bytes,
            load: Box::new(load),
        });
        Ok(handle)
    }
    fn prune_pending(&mut self) {
        self.pending.retain(|p| {
            p.owner.is_alive()
                && self
                    .db
                    .source(&p.handle.key)
                    .is_some_and(|s| s.revision == p.handle.revision)
        });
    }
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Existing strong leases survive invalidation. No old worker may
    /// publish into a different revision of a logical key.
    pub fn load_now(
        &mut self,
        key: &AssetKey<T>,
        load: impl FnOnce(&AssetSource) -> io::Result<(T, usize)>,
    ) -> io::Result<Rc<T>> {
        let handle = self.resolve(key).ok_or_else(invalid)?;
        if let Some(value) = self.get(&handle) {
            return Ok(value);
        }
        if self.status(&handle) == AssetStatus::Pending {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Asset load in progress",
            ));
        }
        let result = load(&self.db.0[&key.key]).and_then(|(data, bytes)| {
            self.cache
                .insert((key.key.clone(), handle.revision), bytes, data)
                .map_err(io::Error::other)
        });
        match &result {
            Ok(_) => {
                self.failures.remove(&key.key);
                self.events.send(|| AssetEvent::Ready(handle.clone()));
            }
            Err(err) => {
                self.events
                    .send(|| AssetEvent::Failed(handle.clone(), err.to_string()));
                self.failures
                    .insert(key.key.clone(), (handle.revision, err.to_string()));
            }
        }
        result
    }
    pub fn request(
        &mut self,
        key: &str,
        bytes: usize,
        owner: SceneToken,
        load: impl FnOnce(AssetSource, SceneToken) -> Result<T, String> + Send + 'static,
    ) -> Result<AssetHandle<T>, String> {
        let source = self.db.source(key).ok_or("unknown asset")?.clone();
        let revision = source.revision;
        // Keep the second mount's loader until the first one has either
        // published a shareable result or released its reservation.
        let slot = (key.to_owned(), revision);
        if self.cache.pending(&slot) && !self.cache.pending_for(&slot, &owner) {
            let stable = self.key(key).ok_or("unknown asset")?;
            return self.enqueue(&stable, bytes, 0, owner, load);
        }
        self.cache
            .preload(slot, bytes, owner, move |token| load(source, token))?;
        self.failures.remove(key);
        Ok(AssetHandle {
            key: key.into(),
            revision,
            owner: self.owner.clone(),
            marker: PhantomData,
        })
    }
    pub fn get(&mut self, handle: &AssetHandle<T>) -> Option<Rc<T>> {
        if !std::sync::Arc::ptr_eq(&handle.owner, &self.owner)
            || self.db.source(&handle.key)?.revision != handle.revision
        {
            return None;
        }
        self.cache.get(&(handle.key.clone(), handle.revision))
    }
    pub fn poll(&mut self) -> Vec<(String, String)> {
        self.poll_gpu();
        let mut errors = Vec::new();
        let imports = self.cache.poll_ready(|(key, rev)| {
            if self.db.source(key).is_some_and(|s| s.revision == *rev) {
                self.failures.remove(key);
                self.events.send(|| {
                    AssetEvent::Ready(AssetHandle {
                        key: key.clone(),
                        revision: *rev,
                        owner: self.owner.clone(),
                        marker: PhantomData,
                    })
                });
            }
        });
        for ((key, rev), err) in imports {
            if self.db.source(&key).is_some_and(|s| s.revision == rev) {
                self.events.send(|| {
                    AssetEvent::Failed(
                        AssetHandle {
                            key: key.clone(),
                            revision: rev,
                            owner: self.owner.clone(),
                            marker: PhantomData,
                        },
                        err.clone(),
                    )
                });
                self.failures.insert(key.clone(), (rev, err.clone()));
                errors.push((key, err));
            }
        }
        self.prune_pending();
        while self.cache.worker_available() && !self.pending.is_empty() {
            let Some((i, _)) = self
                .pending
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    !self
                        .cache
                        .pending(&(p.handle.key.clone(), p.handle.revision))
                })
                .min_by_key(|(_, p)| std::cmp::Reverse(p.priority))
            else {
                break;
            };
            let Pending {
                owner,
                handle,
                bytes,
                load,
                ..
            } = self.pending.remove(i);
            if let Err(err) = self.request(&handle.key, bytes, owner, load) {
                self.events
                    .send(|| AssetEvent::Failed(handle.clone(), err.clone()));
                self.failures
                    .insert(handle.key.clone(), (handle.revision, err.clone()));
                errors.push((handle.key, err));
            }
        }
        if self.live.due() {
            errors.extend(self.poll_files());
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_imports_and_moves_keep_portable_paths_and_logical_keys() -> io::Result<()> {
        let mut db = AssetDatabase::default();
        let root = Path::new("assets").join("cut scenes");
        let sound = root.join("声道.wav");
        let movie = root.join("clip.mp4");
        db.register("intro", movie.clone(), [sound.clone()].into())?;
        db.register("dialog", sound.clone(), Default::default())?;
        let db = AssetDatabase::from_manifest(&db.manifest()?)?;
        let renamed = db.relocated(&[(sound, root.join("长音频.wav"))].into())?;
        let bytes = renamed.manifest()?;
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains("assets/cut scenes/长音频.wav"));
        assert!(!text.contains('\\'));
        let reloaded = AssetDatabase::from_manifest(&bytes)?;
        assert_eq!(reloaded.source("intro").unwrap().file, movie);
        assert_eq!(reloaded.source("intro").unwrap().revision, 2);
        assert_eq!(reloaded.source("dialog").unwrap().revision, 2);
        assert_eq!(reloaded.affected(&root.join("长音频.wav")).count(), 2);
        Ok(())
    }

    #[test]
    fn serialized_paths_must_be_portable_even_with_matching_native_inputs() {
        for bad in [
            r"assets\file.wav",
            "../file.wav",
            "C:/file.wav",
            "/file.wav",
        ] {
            let manifest = serde_json::json!({
                "version": 1,
                "assets": {"track": {"file": bad, "revision": 1, "inputs": ["assets/file.wav"]}}
            });
            assert!(AssetDatabase::from_manifest(&serde_json::to_vec(&manifest).unwrap()).is_err());
        }
    }

    #[test]
    fn shared_dependency_expires_handles_but_not_leases() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut db = AssetDatabase::default();
        for key in ["tree", "home"] {
            db.register(
                key,
                format!("{key}.obj").into(),
                BTreeSet::from(["wood.mtl".into()]),
            )?;
        }
        assert_eq!(AssetDatabase::from_manifest(&db.manifest()?)?, db);
        let mut server = AssetServer::new(db.clone(), 16, 1);
        let owner = xrack_runtime::SceneScope::new();
        let h = server.request("tree", 8, owner.token(), |_, _| Ok(7))?;
        let start = std::time::Instant::now();
        let lease = loop {
            assert!(server.poll().is_empty());
            if let Some(v) = server.get(&h) {
                break v;
            }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::yield_now();
        };
        let mut other = AssetServer::new(db.clone(), 16, 1);
        other.cache.insert(("tree".to_owned(), 1), 8, 33)?;
        assert!(other.get(&h).is_none());
        assert_eq!(server.invalidate(Path::new("wood.mtl"))?, 2);
        assert!(server.get(&h).is_none());
        assert_eq!(*lease, 7);
        db.register("tree", "new.obj".into(), BTreeSet::new())?;
        assert_eq!(db.source("tree").unwrap().revision, 2);
        db.register("tree", "../escape".into(), BTreeSet::new())?;
        assert!(db.manifest().is_err());
        Ok(())
    }
}

#[test]
fn dependencies_reload_once_and_logical_keys_outlive_handles() -> io::Result<()> {
    let mut db = AssetDatabase::default();
    for (key, deps) in [
        ("image", vec!["source"]),
        ("mesh", vec!["image"]),
        ("mat", vec!["image"]),
        ("map", vec!["mat", "mesh"]),
    ] {
        db.register(
            key,
            key.into(),
            deps.into_iter().map(PathBuf::from).collect(),
        )?;
    }
    assert_eq!(db.dependency_order("map")?, ["image", "mat", "mesh", "map"]);
    assert_eq!(
        db.invalidate_many([Path::new("source"), Path::new("mat")])?,
        4
    );
    assert_eq!(db.source("map").unwrap().revision, 2);
    let mut server = AssetServer::<u32>::new(db.clone(), 32, 1);
    let stable = server.key("map").unwrap();
    let first = server.resolve(&stable).unwrap();
    let old = server.load_now(&stable, |_| Ok((7, 4)))?;
    assert_eq!(server.status(&first), AssetStatus::Ready);
    server.invalidate(Path::new("source"))?;
    assert_eq!(server.status(&first), AssetStatus::Stale);
    let next = server.resolve(&stable).unwrap();
    assert!(server.load_now(&stable, |_| Err(invalid())).is_err());
    assert!(matches!(server.status(&next), AssetStatus::Failed(_)));
    assert_eq!(*server.load_now(&stable, |_| Ok((8, 4)))?, 8);
    assert_eq!(*old, 7);
    db.register("image", "image".into(), BTreeSet::from(["map".into()]))?;
    assert!(db.dependency_order("map").is_err());
    assert!(
        AssetServer::<u32>::new(db, 16, 1)
            .resolve(&stable)
            .is_none()
    );
    Ok(())
}

#[test]
fn queued_assets_prioritize_live_requests_and_drop_stale_work()
-> Result<(), Box<dyn std::error::Error>> {
    let mut db = AssetDatabase::default();
    for k in ["near", "far", "cancelled", "revised"] {
        db.register(k, k.into(), Default::default())?;
    }
    let mut server = AssetServer::<u32>::new(db, 32, 1);
    let scope = xrack_runtime::SceneScope::new();
    let transient = xrack_runtime::SceneScope::new();
    let (sender, rx) = std::sync::mpsc::channel();
    for (k, priority) in [("far", 1), ("near", 20), ("cancelled", 30), ("revised", 40)] {
        let owner = if k == "cancelled" {
            transient.token()
        } else {
            scope.token()
        };
        let tx = sender.clone();
        server.enqueue(&server.key(k).unwrap(), 4, priority, owner, move |_, _| {
            let _ = tx.send(k);
            Ok(1)
        })?;
    }
    drop(transient);
    server.invalidate(Path::new("revised"))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        assert!(server.poll().is_empty());
        if server.pending_count() == 0 && server.usage().loading_bytes == 0 {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["near", "far"]);
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn shared_asset_survives_cancellation_of_first_mount() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    use xrack_runtime::SceneScope;
    let mut db = AssetDatabase::default();
    db.register("mesh", "mesh".into(), Default::default())?;
    for in_flight in [false, true] {
        let mut server = AssetServer::<u32>::new(db.clone(), 32, 2);
        let key = server.key("mesh").unwrap();
        let first = SceneScope::new();
        let next = SceneScope::new();
        let (tx, rx) = mpsc::channel();
        let timeout = Duration::from_secs(5);
        server.enqueue(&key, 4, 1, first.token(), move |_, _| {
            rx.recv_timeout(timeout).map_err(|e| e.to_string())?;
            Ok(1)
        })?;
        if in_flight {
            assert!(server.poll().is_empty());
            assert_eq!(server.usage().loading_bytes, 4);
            server.request("mesh", 4, next.token(), |_, _| Ok(2))?;
            assert!(server.poll().is_empty());
        }
        let held = server.enqueue(&key, 4, 10, next.token(), |_, _| Ok(2))?;
        assert_eq!(server.pending_count(), if in_flight { 1 } else { 2 });
        drop(first);
        let _ = tx.send(());
        let deadline = Instant::now() + timeout;
        while server.status(&held) == AssetStatus::Pending {
            assert!(server.poll().is_empty());
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(server.get(&held).as_deref(), Some(&2));
    }
    Ok(())
}
