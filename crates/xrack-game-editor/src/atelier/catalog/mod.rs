//! Incremental project explorer. Edges are rebuilt on every refresh so that
//! restoring or deleting a leaf updates all of its owners, including owners
//! whose manifests have not changed.
use super::Result;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
mod operations;
mod references;
pub use operations::{Revision, Summary, Transaction, WriteKind};
mod maintenance;
mod rewrite;
mod selection;
pub use selection::Selection;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug)]
struct Metadata {
    kind: String,
    modified: Option<SystemTime>,
    bytes: u64,
    links: BTreeSet<String>,
    problem: Option<String>,
}
#[derive(Default, Debug)]
pub struct Entry {
    pub kind: String,
    pub bytes: u64,
    pub missing: bool,
    pub problem: Option<String>,
    pub dependencies: BTreeSet<String>,
    pub users: BTreeSet<String>,
}
impl Entry {
    pub fn manifest(&self) -> bool {
        references::manifest(&self.kind)
    }
}
#[derive(Default, Debug)]
pub struct Index {
    contexts: BTreeMap<String, BTreeSet<String>>,
    pub root: PathBuf,
    pub entries: BTreeMap<String, Entry>,
    pub refreshed: usize,
    pub reused: usize,
    pub skipped: usize,
    pub total_bytes: u64,
    cache: BTreeMap<String, Arc<Metadata>>,
}

fn extension(file: &str) -> String {
    Path::new(file)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

fn resolve(base: &str, link: &str, relative: bool) -> Result<String> {
    if link.is_empty()
        || link.contains([':', char::from(92), '\0'])
        || link.starts_with('/')
        || link.len() > 4096
    {
        return Err(format!("Invalid local reference '{link}'"));
    }
    let mut parts = base
        .split('/')
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>();
    for part in link.split('/') {
        match part {
            "." if relative => {}
            ".." if relative && parts.pop().is_some() => {}
            "" | "." | ".." => return Err(format!("Reference outside project '{link}'")),
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err("Expected a project file".into());
    }
    Ok(parts.join("/"))
}
fn directory(path: &str) -> String {
    path.rsplit_once('/')
        .map_or(String::new(), |(d, _)| d.to_owned())
}

impl Index {
    /// The previous snapshot remains usable on errors. A full rescan also
    /// reparses manifests whose size and timestamp were deliberately preserved.
    pub fn scan(root: &Path, previous: Option<&Self>) -> Result<Self> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let previous = previous.filter(|v| v.root == root);
        let mut next = Self {
            root: root.clone(),
            ..Default::default()
        };
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for item in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let item = item.map_err(|e| e.to_string())?;
                let path = item.path();
                let name = item.file_name();
                let Some(name) = name.to_str() else {
                    next.skipped += 1;
                    continue;
                };
                if name.starts_with('.') {
                    next.skipped += 1;
                    continue;
                }
                let meta =
                    fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                if linked(&meta) {
                    next.skipped += 1;
                    continue;
                }
                if meta.is_dir() {
                    if name.starts_with("bazel-") || matches!(name, "node_modules" | "target") {
                        next.skipped += 1;
                    } else {
                        stack.push(path);
                    }
                } else if meta.is_file() {
                    let relative = path.strip_prefix(&root).map_err(|e| e.to_string())?;
                    let key = relative
                        .to_str()
                        .ok_or("Expected Unicode asset names")?
                        .replace(char::from(92), "/");
                    let old = previous.and_then(|v| v.cache.get(&key));
                    next.add(key, &path, &meta, old);
                }
            }
        }
        next.connect();
        next.diagnose();
        Ok(next)
    }
    fn add(
        &mut self,
        key: String,
        path: &Path,
        metadata: &fs::Metadata,
        old: Option<&Arc<Metadata>>,
    ) {
        let modified = metadata.modified().ok();
        let bytes = metadata.len();
        let record = if let Some(old) = old.filter(|v| {
            modified.is_some() && v.modified == modified && v.bytes == bytes && v.problem.is_none()
        }) {
            self.reused += 1;
            old.clone()
        } else {
            self.refreshed += 1;
            let kind = references::classify(path, extension(&key), bytes);
            let (links, problem) = match references::discover(path, &kind, bytes) {
                Ok(v) => (v, None),
                Err(e) => (BTreeSet::new(), Some(e)),
            };
            Arc::new(Metadata {
                kind,
                modified,
                bytes,
                links,
                problem,
            })
        };
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.entries.insert(
            key.clone(),
            Entry {
                kind: record.kind.clone(),
                bytes,
                problem: record.problem.clone(),
                ..Default::default()
            },
        );
        self.cache.insert(key, record);
    }
    fn connect(&mut self) {
        let mut queue: VecDeque<_> = self
            .entries
            .iter()
            .filter(|(_, v)| v.manifest() && v.kind != "xrvfxlib")
            .map(|(k, _)| (k.clone(), directory(k)))
            .collect();
        let mut visited = BTreeSet::new();
        let mut standalone = false;
        loop {
            while let Some((key, base)) = queue.pop_front() {
                if !visited.insert((key.clone(), base.clone())) {
                    continue;
                }
                let Some(record) = self.cache.get(&key) else {
                    continue;
                };
                self.contexts
                    .entry(key.clone())
                    .or_default()
                    .insert(base.clone());
                let relative = matches!(
                    record.kind.as_str(),
                    "tmx" | "tsx" | "tmj" | "tsj" | "tx" | "tj" | "gltf"
                );
                for raw in &record.links {
                    let target = match resolve(&base, raw, relative) {
                        Ok(v) => v,
                        Err(error) => {
                            if let Some(entry) = self.entries.get_mut(&key) {
                                entry.problem.get_or_insert(error);
                            }
                            continue;
                        }
                    };
                    if let Some(entry) = self.entries.get_mut(&key) {
                        entry.dependencies.insert(target.clone());
                    }
                    let dest = self.entries.entry(target.clone()).or_insert_with(|| Entry {
                        kind: extension(&target),
                        missing: true,
                        problem: Some("Missing asset".into()),
                        ..Default::default()
                    });
                    dest.users.insert(key.clone());
                    // A nested library path is relative to its importing graph,
                    // even when the immediate parent sits in a subdirectory.
                    if dest.kind == "xrvfxlib" && !dest.missing && !standalone {
                        queue.push_back((target, base.clone()));
                    }
                }
            }
            if standalone {
                break;
            }
            standalone = true;
            let modules = visited.iter().map(|(k, _)| k).collect::<BTreeSet<_>>();
            queue.extend(
                self.entries
                    .iter()
                    .filter(|(k, v)| v.kind == "xrvfxlib" && !v.missing && !modules.contains(k))
                    .map(|(k, _)| (k.clone(), directory(k))),
            );
        }
    }
    fn diagnose(&mut self) {
        let mut pending = self
            .entries
            .iter()
            .map(|(k, e)| (k.clone(), e.dependencies.len()))
            .collect::<BTreeMap<_, _>>();
        let mut queue: VecDeque<_> = pending
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(k, _)| k.clone())
            .collect();
        while let Some(key) = queue.pop_front() {
            let broken = self.entries[&key].problem.is_some();
            for parent in self.entries[&key].users.clone() {
                if broken && let Some(e) = self.entries.get_mut(&parent) {
                    e.problem.get_or_insert_with(|| format!("Check {key}"));
                }
                if let Some(n) = pending.get_mut(&parent) {
                    *n -= 1;
                    if *n == 0 {
                        queue.push_back(parent);
                    }
                }
            }
        }
        for (key, n) in pending {
            if n > 0
                && let Some(e) = self.entries.get_mut(&key)
            {
                e.problem
                    .get_or_insert_with(|| "Dependency cycle in this branch".into());
            }
        }
    }
    /// Breadth-first traversal gives the shortest path to every affected
    /// resource. Each entry stores just its parent, even on deep graphs.
    pub fn trace(&self, key: &str, users: bool) -> BTreeMap<String, (usize, String)> {
        let mut found = BTreeMap::new();
        let mut queue = VecDeque::from([(key, 0)]);
        while let Some((name, depth)) = queue.pop_front() {
            let Some(entry) = self.entries.get(name) else {
                continue;
            };
            for next in if users {
                &entry.users
            } else {
                &entry.dependencies
            } {
                if next != key && !found.contains_key(next) {
                    found.insert(next.clone(), (depth + 1, name.into()));
                    queue.push_back((next, depth + 1));
                }
            }
        }
        found
    }
    pub fn file(&self, key: &str) -> Result<PathBuf> {
        let entry = self.entries.get(key).ok_or("Not in this project")?;
        if entry.missing {
            return Err(format!("Missing asset {key}"));
        }
        let mut path = self.root.clone();
        for part in key.split('/') {
            path.push(part);
            if linked(&fs::symlink_metadata(&path).map_err(|e| e.to_string())?) {
                return Err("Asset was replaced by a link. Refresh the index.".into());
            }
        }
        let real = path.canonicalize().map_err(|e| e.to_string())?;
        if !real.starts_with(&self.root) || !real.is_file() {
            return Err("Asset outside project".into());
        }
        Ok(real)
    }
}
