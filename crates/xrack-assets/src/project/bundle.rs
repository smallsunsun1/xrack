//! Read and validate cooked data without importing the editor or renderer.
//! As with installation, the host establishes trust in the supplied index.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
pub(crate) const INDEX: &str = "bundle.json";
const MAX: usize = 16 * 1024 * 1024;
pub(crate) fn bad(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Stamp(pub(crate) u64, u64);
pub(crate) fn hash(mut input: impl Read, mut output: impl Write) -> io::Result<Stamp> {
    let mut buf = [0; 32768];
    let mut hash = 0xcbf29ce484222325u64;
    let mut bytes = 0;
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
        bytes += n as u64;
        output.write_all(&buf[..n])?;
    }
    Ok(Stamp(bytes, hash))
}
pub(crate) fn read(root: &Path, path: &Path) -> io::Result<File> {
    let p = root.join(path).canonicalize()?;
    if !p.starts_with(root) || !p.is_file() {
        return Err(bad("input outside bundle root"));
    }
    File::open(p)
}
pub(crate) fn safe(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| !s.is_empty() && !s.contains([':', '\\', '\0']))
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

pub(crate) fn valid(p: &Path) -> bool {
    safe(p)
        && p.to_str()
            .is_some_and(|s| s.split('/').all(|c| !matches!(c, "" | "." | "..")))
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CookIndex {
    pub(crate) version: u32,
    pub(crate) profile: String,
    pub(crate) files: BTreeMap<PathBuf, Stamp>,
    pub(crate) deps: BTreeMap<String, BTreeSet<PathBuf>>,
}
impl CookIndex {
    pub(crate) fn validate(&self) -> io::Result<()> {
        if self.version != 1 || self.profile.trim().is_empty() || self.profile.len() > 128 {
            return Err(bad("invalid cook index"));
        }
        let mut names = BTreeMap::new();
        for path in self.files.keys() {
            if !valid(path) {
                return Err(bad("invalid bundle path"));
            }
            for name in path.ancestors().take_while(|p| !p.as_os_str().is_empty()) {
                let key = name.to_string_lossy().to_lowercase();
                let file = name == path;
                if names
                    .insert(key, (name, file))
                    .is_some_and(|old| old != (name, file))
                {
                    return Err(bad("conflicting bundle paths"));
                }
            }
        }
        let mut unique = BTreeSet::new();
        for (key, paths) in &self.deps {
            if key.trim().is_empty() || paths.is_empty() {
                return Err(bad("invalid bundle key"));
            }
            for p in paths {
                if !valid(p) || !self.files.contains_key(p) {
                    return Err(bad("invalid bundle dependency"));
                }
                unique.insert(p);
            }
        }
        if unique.len() != self.files.len() {
            return Err(bad("orphan input"));
        }
        Ok(())
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let data = serde_json::to_vec(self)?;
        if data.len() > MAX {
            return Err(bad("oversized index"));
        }
        Ok(data)
    }
    pub fn decode(data: &[u8]) -> io::Result<Self> {
        if data.len() > MAX {
            return Err(bad("oversized index"));
        }
        let index: Self = serde_json::from_slice(data)?;
        index.validate()?;
        Ok(index)
    }
    pub fn read(dir: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        read(&dir.canonicalize()?, Path::new(INDEX))?
            .take(MAX as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::decode(&bytes)
    }
    pub fn changed_keys(&self, old: &Self) -> BTreeSet<String> {
        self.deps
            .keys()
            .chain(old.deps.keys())
            .filter(|k| {
                self.profile != old.profile
                    || self.deps.get(*k) != old.deps.get(*k)
                    || self.deps.get(*k).is_some_and(|paths| {
                        paths.iter().any(|p| self.files.get(p) != old.files.get(p))
                    })
            })
            .cloned()
            .collect()
    }
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }
    pub fn profile(&self) -> &str {
        &self.profile
    }
    /// Verify all declared payloads in an installed tree, including files
    /// shared between several keys. The index must come from a trusted host.
    pub fn verify(&self, installed: &Path) -> io::Result<()> {
        let root = installed.canonicalize()?;
        for (path, stamp) in &self.files {
            let input = read(&root, path)?.take(stamp.0.saturating_add(1));
            if hash(input, io::sink())? != *stamp {
                return Err(bad("installed input does not match index"));
            }
        }
        Ok(())
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
}

/// A view of a full release or a delta over an installed project directory.
/// The target index is authoritative. Never fall back to a removed file.
pub struct BundleReader {
    index: CookIndex,
    root: PathBuf,
    base: Option<PathBuf>,
}

impl BundleReader {
    pub fn open(bundle: &Path, installed_base: Option<&Path>) -> io::Result<Self> {
        let root = bundle.canonicalize()?;
        let index = CookIndex::read(&root)?;
        let base = installed_base.map(Path::canonicalize).transpose()?;
        Ok(Self { index, root, base })
    }

    pub fn index(&self) -> &CookIndex {
        &self.index
    }

    pub(crate) fn payload(&self, path: &Path) -> io::Result<File> {
        match read(&self.root, &Path::new("payload").join(path)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => read(
                self.base
                    .as_deref()
                    .ok_or_else(|| bad("missing patch base"))?,
                path,
            ),
            other => other,
        }
    }

    /// Verify only the selected file. The byte budget is checked before
    /// opening the payload, even when the caller supplies a base directory.
    pub fn read(&self, name: &str, limit: usize) -> io::Result<Vec<u8>> {
        let path = Path::new(name);
        if !valid(path) {
            return Err(bad("invalid bundle path"));
        }
        let expected =
            self.index.files.get(path).ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "file not in target bundle")
            })?;
        if expected.0 > limit as u64 {
            return Err(bad("bundle input exceeds the size limit"));
        }
        let input = self.payload(path)?.take(expected.0.saturating_add(1));
        let mut data = Vec::new();
        data.try_reserve_exact(expected.0 as usize)
            .map_err(io::Error::other)?;
        if hash(input, &mut data)? != *expected {
            return Err(bad("input does not match index"));
        }
        Ok(data)
    }
}
