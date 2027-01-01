//! Reproducible sharded input bundles. Fingerprints detect changed files.
//! Remote packages still need an authenticated distribution channel.
use crate::AssetDatabase;
pub use crate::project::CookIndex;
use crate::project::{
    BundleReader,
    bundle::{INDEX, Stamp, bad, hash, read, valid},
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
fn input<'a>(
    root: &Path,
    path: &Path,
    documents: &'a BTreeMap<PathBuf, Vec<u8>>,
) -> io::Result<Box<dyn Read + 'a>> {
    match documents.get(path) {
        Some(data) => Ok(Box::new(data.as_slice())),
        None => Ok(Box::new(read(root, path)?)),
    }
}
// Publish a finished tree in one rename on the destination volume. Readers
// must never discover a partially installed build, even during a slow fetch.
struct Staging {
    path: PathBuf,
    published: bool,
}

fn require_new(out: &Path) -> io::Result<()> {
    match fs::symlink_metadata(out) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Bundle output already exists",
        )),
    }
}

impl Staging {
    fn new(out: &Path) -> io::Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        require_new(out)?;
        let parent = out.parent().ok_or_else(|| bad("missing bundle parent"))?;
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".xrack-stage-{}-{id}", std::process::id()));
            if path == out {
                continue;
            }
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        published: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn publish(mut self, out: &Path) -> io::Result<()> {
        require_new(out)?;
        fs::rename(&self.path, out)?;
        self.published = true;
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

impl CookIndex {
    pub fn build(db: &AssetDatabase, root: &Path, profile: &str) -> io::Result<Self> {
        Self::shard(db, root, profile, 0, 1)
    }
    pub fn shard(
        db: &AssetDatabase,
        root: &Path,
        profile: &str,
        part: usize,
        count: usize,
    ) -> io::Result<Self> {
        Self::index(db, root, profile, part, count, &BTreeMap::new())
    }
    fn index(
        db: &AssetDatabase,
        root: &Path,
        profile: &str,
        part: usize,
        count: usize,
        documents: &BTreeMap<PathBuf, Vec<u8>>,
    ) -> io::Result<Self> {
        if part >= count {
            return Err(bad("invalid cook shard"));
        }
        let root = root.canonicalize()?;
        let mut index = Self {
            version: 1,
            profile: profile.into(),
            files: BTreeMap::new(),
            deps: BTreeMap::new(),
        };
        for (i, (key, source)) in db.iter().enumerate() {
            if i % count != part {
                continue;
            }
            for path in &source.inputs {
                if !valid(path) {
                    return Err(bad("invalid input path"));
                }
                if !index.files.contains_key(path) {
                    index.files.insert(
                        path.clone(),
                        hash(input(&root, path, documents)?, io::sink())?,
                    );
                }
            }
            index.deps.insert(key.to_string(), source.inputs.clone());
        }
        index.validate()?;
        Ok(index)
    }
    pub fn merge(db: &AssetDatabase, parts: impl IntoIterator<Item = Self>) -> io::Result<Self> {
        let mut iter = parts.into_iter();
        let mut result = iter.next().ok_or_else(|| bad("no cook results"))?;
        for part in iter {
            part.validate()?;
            if part.profile != result.profile {
                return Err(bad("mixed cook profiles"));
            }
            for (k, files) in part.deps {
                if result.deps.insert(k, files).is_some() {
                    return Err(bad("duplicate cook job"));
                }
            }
            for (p, stamp) in part.files {
                if result
                    .files
                    .insert(p, stamp)
                    .is_some_and(|prev| prev != stamp)
                {
                    return Err(bad("shared input changed during cook"));
                }
            }
        }
        result.validate()?;
        if db.iter().count() != result.deps.len()
            || db
                .iter()
                .any(|(k, s)| result.deps.get(k) != Some(&s.inputs))
        {
            return Err(bad("incomplete cook jobs"));
        }
        Ok(result)
    }
    /// Stream a complete installation from an authenticated manifest. The
    /// callback opens only changed payloads. The budget includes reused bytes,
    /// because an active tree is never overwritten or hard-linked to a patch.
    pub fn install_from<'a, R: Read + 'a>(
        &self,
        base: Option<(&Self, &Path)>,
        out: &Path,
        max_bytes: u64,
        mut fetch: impl FnMut(&Path, u64) -> io::Result<R>,
    ) -> io::Result<usize> {
        let mut remaining = max_bytes;
        for stamp in self.files.values() {
            remaining = remaining
                .checked_sub(stamp.0)
                .ok_or_else(|| bad("installation exceeds byte budget"))?;
        }
        let base = base
            .filter(|(index, _)| index.profile == self.profile)
            .map(|(index, path)| path.canonicalize().map(|p| (index, p)))
            .transpose()?;
        self.copy_into(out, None, |path, stamp| {
            let stream: Box<dyn Read + 'a> = match &base {
                Some((index, root)) if index.files.get(path) == Some(stamp) => {
                    Box::new(read(root, path)?)
                }
                _ => Box::new(fetch(path, stamp.0)?),
            };
            Ok(Some(stream))
        })
    }
    /// Publish only changed files. The manifest describes the entire target.
    pub fn publish(&self, root: &Path, previous: Option<&Self>, out: &Path) -> io::Result<usize> {
        self.publish_inputs(root, previous, out, &BTreeMap::new())
    }
    /// Hash and publish the exact same resolved documents. Large referenced
    /// assets still stream from disk and undergo the usual stamp checks.
    pub fn publish_snapshot(
        db: &AssetDatabase,
        root: &Path,
        profile: &str,
        documents: &BTreeMap<PathBuf, Vec<u8>>,
        previous: Option<&Self>,
        out: &Path,
    ) -> io::Result<usize> {
        let index = Self::index(db, root, profile, 0, 1, documents)?;
        if documents.keys().any(|path| !index.files.contains_key(path)) {
            return Err(bad("snapshot contains an undeclared input"));
        }
        index.publish_inputs(root, previous, out, documents)
    }
    fn publish_inputs(
        &self,
        root: &Path,
        previous: Option<&Self>,
        out: &Path,
        documents: &BTreeMap<PathBuf, Vec<u8>>,
    ) -> io::Result<usize> {
        let root = root.canonicalize()?;
        let prev = previous.filter(|prev| prev.profile == self.profile);
        self.copy_into(out, Some(self.encode()?), |path, stamp| {
            if prev.and_then(|v| v.files.get(path)) == Some(stamp) {
                if hash(input(&root, path, documents)?, io::sink())? != *stamp {
                    return Err(bad("base input changed during cook"));
                }
                return Ok(None);
            }
            input(&root, path, documents).map(Some)
        })
    }
    /// Verify and assemble a new tree. Removed entries do not carry over.
    pub fn install(bundle: &Path, base: Option<&Path>, out: &Path) -> io::Result<usize> {
        let source = BundleReader::open(bundle, base)?;
        source
            .index()
            .copy_into(out, None, |path, _| source.payload(path).map(Some))
    }

    fn copy_into<R: Read>(
        &self,
        out: &Path,
        index: Option<Vec<u8>>,
        mut open: impl FnMut(&Path, &Stamp) -> io::Result<Option<R>>,
    ) -> io::Result<usize> {
        self.validate()?;
        let stage = Staging::new(out)?;
        let prefix = if index.is_some() {
            stage.path.join("payload")
        } else {
            stage.path.clone()
        };
        let mut copied = 0;
        for (path, stamp) in &self.files {
            let Some(f) = open(path, stamp)? else {
                continue;
            };
            let dest = prefix.join(path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?
            }
            let mut target = File::create_new(dest)?;
            if hash(f.take(stamp.0.saturating_add(1)), &mut target)? != *stamp {
                return Err(bad("input does not match index"));
            }
            target.sync_all()?;
            copied += 1;
        }
        if let Some(bytes) = index {
            let mut manifest = File::create_new(stage.path.join(INDEX))?;
            manifest.write_all(&bytes)?;
            manifest.sync_all()?;
        }
        stage.publish(out)?;
        Ok(copied)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    #[test]
    fn shards_delta_install_and_corruption() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("cook-{}", std::process::id()));
        fs::create_dir(&root)?;
        let mut db = AssetDatabase::default();
        for name in ["a", "b"] {
            db.register(name, name.into(), BTreeSet::from(["shared".into()]))?;
            fs::write(root.join(name), name)?;
        }
        fs::write(root.join("shared"), "v1")?;
        let a = CookIndex::shard(&db, &root, "desktop", 0, 2)?;
        let b = CookIndex::shard(&db, &root, "desktop", 1, 2)?;
        assert!(CookIndex::merge(&db, [a.clone()]).is_err());
        let first = CookIndex::merge(&db, [a.clone(), b])?;
        assert_eq!(first, CookIndex::build(&db, &root, "desktop")?);
        let full = root.join("full");
        assert_eq!(first.publish(&root, None, &full)?, 3);
        let base = root.join("base");
        CookIndex::install(&full, None, &base)?;
        fs::write(root.join("shared"), "v2")?;
        assert!(
            CookIndex::merge(&db, [a, CookIndex::shard(&db, &root, "desktop", 1, 2)?]).is_err()
        );
        let second = CookIndex::build(&db, &root, "desktop")?;
        assert_eq!(second.changed_keys(&first).len(), 2);
        let patch = root.join("patch");
        assert_eq!(second.publish(&root, Some(&first), &patch)?, 1);
        let direct = BundleReader::open(&patch, Some(&base))?;
        assert_eq!(direct.read("a", 1)?, b"a");
        assert_eq!(direct.read("shared", 2)?, b"v2");
        assert!(direct.read("shared", 1).is_err());
        assert!(direct.read("../a", 100).is_err());
        assert!(direct.read("./a", 100).is_err());
        assert!(direct.read("not_declared", 100).is_err());
        assert!(BundleReader::open(&patch, None)?.read("b", 8).is_err());
        fs::write(base.join("b"), "x")?;
        assert!(direct.read("b", 1).is_err());
        // A corrupt peer does not prevent reading an independent level.
        assert_eq!(direct.read("a", 1)?, b"a");
        fs::write(base.join("b"), "b")?;
        CookIndex::install(&patch, Some(&base), &root.join("new"))?;
        assert_eq!(fs::read(root.join("new/shared"))?, b"v2");
        let mut requested = Vec::new();
        let staged = root.join("staged");
        second.install_from(Some((&first, &base)), &staged, 4, |path, bytes| {
            assert!(!staged.exists(), "a pending fetch must stay private");
            requested.push((path.to_owned(), bytes));
            File::open(patch.join("payload").join(path))
        })?;
        assert_eq!(requested, vec![(PathBuf::from("shared"), 2)]);
        second.verify(&staged)?;
        let too_large = root.join("too-large");
        assert!(
            second
                .install_from(None, &too_large, 3, |_, _| -> io::Result<File> {
                    panic!("budget checked too late")
                })
                .is_err()
        );
        assert!(!too_large.exists());
        let incomplete = root.join("incomplete");
        assert!(
            second
                .install_from(Some((&first, &base)), &incomplete, 4, |_, _| Ok(
                    io::repeat(0)
                ))
                .is_err()
        );
        assert!(!incomplete.exists());
        assert!(fs::read_dir(&root)?.flatten().all(|item| {
            !item
                .file_name()
                .to_string_lossy()
                .starts_with(".xrack-stage-")
        }));
        let competing = root.join("competing");
        assert!(
            second
                .install_from(Some((&first, &base)), &competing, 4, |_, _| {
                    fs::create_dir(&competing)?;
                    fs::write(competing.join("keep"), b"active")?;
                    Ok(&b"v2"[..])
                })
                .is_err()
        );
        assert_eq!(fs::read(competing.join("keep"))?, b"active");
        assert!(!competing.join("shared").exists());
        assert!(CookIndex::install(&patch, Some(&base), &staged).is_err());
        fs::write(base.join("a"), "corrupt")?;
        assert!(first.verify(&base).is_err());
        second.verify(&staged)?;
        assert!(CookIndex::install(&patch, Some(&base), &root.join("bad")).is_err());
        assert!(!root.join("bad").exists());
        fs::remove_dir_all(root)
    }
}
