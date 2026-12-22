//! Explicit logical keys survive a source move. Only relative paths are
//! accepted in published manifests. Dependency sets include the main file.
use crate::{AssetPool, AssetUsage};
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
    pub fn invalidate(&mut self, path: &Path) -> io::Result<usize> {
        let keys = self.affected(path).map(String::from).collect::<Vec<_>>();
        if keys.iter().any(|k| self.0[k].revision == u64::MAX) {
            return Err(invalid());
        }
        for k in &keys {
            if let Some(s) = self.0.get_mut(k) {
                s.revision += 1;
            }
        }
        Ok(keys.len())
    }
    fn check(&self) -> io::Result<()> {
        if self.iter().any(|(key, s)| {
            key.trim().is_empty()
                || key.len() > 256
                || s.revision == 0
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
pub struct AssetServer<T> {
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
    pub fn invalidate(&mut self, input: &Path) -> io::Result<usize> {
        self.db.invalidate(input)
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
        self.cache
            .preload((key.into(), revision), bytes, owner, move |token| {
                load(source, token)
            })?;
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
        self.cache
            .poll()
            .into_iter()
            .filter_map(|((key, revision), err)| {
                (self.db.source(&key)?.revision == revision).then_some((key, err))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
