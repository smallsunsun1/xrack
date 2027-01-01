//! Read index metadata and decode individual pack sections on demand.
use super::*;
use crate::native::{Source, value::Value};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::PathBuf,
    sync::OnceLock,
};

use crate::project::{ProjectArchive, directory};

struct Entry {
    file: Source,
    region: Region,
    loaded: OnceLock<Result<Value, String>>,
}

impl Entry {
    fn decode(&self, kind: Kind) -> io::Result<Value> {
        Value::read(kind, self.region.read(&self.file)?)
    }
}

/// A single immutable generation of the resources for an AOT library.
/// Open handles keep lazy loads on the same installation across replacement.
pub struct Pack {
    entries: BTreeMap<Kind, BTreeMap<String, Entry>>,
    project: Option<Box<ProjectArchive>>,
}

impl Pack {
    pub fn open(path: &Path, interface: u64) -> io::Result<Self> {
        let mut pack = Self {
            entries: BTreeMap::new(),
            project: None,
        };
        let main = pack.attach(path, None)?;
        if main.interface()? != interface {
            return Err(bad("native asset names do not match the generated UI"));
        }
        for (kind, files) in [(Kind::Mesh, &main.meshes), (Kind::Texture, &main.textures)] {
            let mut peers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for (key, name) in files {
                if !portable(name) {
                    return Err(bad("invalid external resource path"));
                }
                peers.entry(name).or_default().push(key);
            }
            for (name, keys) in peers {
                pack.attach(&path.with_file_name(name), Some((kind, &keys)))?;
            }
        }
        if let Some(name) = main.values {
            if !portable(&name) {
                return Err(bad("invalid AOT value table name"));
            }
            pack.attach(&path.with_file_name(name), Some((Kind::Values, &[""])))?;
        }
        Ok(pack)
    }

    fn attach(&mut self, path: &Path, expected: Option<(Kind, &[&str])>) -> io::Result<Index> {
        let file = File::open(path).and_then(Source::file).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("open native resources {}: {e}", path.display()),
            )
        })?;
        let index = directory(&file).map_err(|e| bad(format!("{}: {e}", path.display())))?;
        if let Some((kind, keys)) = expected
            && (!index.meshes.is_empty()
                || !index.textures.is_empty()
                || index.values.is_some()
                || index.entries.len() != 1
                || !index.entries.get(&kind).is_some_and(|entries| {
                    entries.keys().map(String::as_str).eq(keys.iter().copied())
                }))
        {
            return Err(bad(format!(
                "wrong resource inventory in {}",
                path.display()
            )));
        }
        self.insert(&file, &index)?;
        Ok(index)
    }

    fn insert(&mut self, file: &Source, index: &Index) -> io::Result<()> {
        for (&kind, entries) in &index.entries {
            if kind == Kind::File {
                if self.project.is_some() {
                    return Err(bad("duplicate project file directory"));
                }
                self.project = Some(Box::new(ProjectArchive::from_files(
                    file.clone(),
                    entries.clone(),
                )?));
                continue;
            }
            let table = self.entries.entry(kind).or_default();
            for (name, &region) in entries {
                let entry = Entry {
                    file: file.clone(),
                    region,
                    loaded: OnceLock::new(),
                };
                if table.insert(name.clone(), entry).is_some() {
                    return Err(bad("duplicate native asset"));
                }
            }
        }
        Ok(())
    }

    /// Open an individual UI archive on platforms without a regular
    /// filesystem. A detached shard is never a complete view.
    pub fn from_source(file: Source, interface: u64) -> io::Result<Self> {
        let (pack, index) = Self::single(file)?;
        if index.interface()? != interface || index.entries.contains_key(&Kind::File) {
            return Err(bad("native asset names do not match the generated UI"));
        }
        Ok(pack)
    }

    /// Check a standalone view when the exporter does not own its generated schema.
    pub fn verify_view(file: Source) -> io::Result<()> {
        let (pack, index) = Self::single(file)?;
        if index.entries.contains_key(&Kind::File) {
            return Err(bad("expected a view archive"));
        }
        pack.verify()
    }

    /// Open a project archive independently of the generated view schema.
    pub fn project(file: Source) -> io::Result<Self> {
        Ok(Self {
            entries: BTreeMap::new(),
            project: Some(Box::new(ProjectArchive::open(file)?)),
        })
    }

    fn single(file: Source) -> io::Result<(Self, Index)> {
        let index = directory(&file)?;
        if !index.meshes.is_empty() || !index.textures.is_empty() || index.values.is_some() {
            return Err(bad("expected a self-contained resource archive"));
        }
        let mut pack = Self {
            entries: BTreeMap::new(),
            project: None,
        };
        pack.insert(&file, &index)?;
        Ok((pack, index))
    }

    /// Resolve a logical entry from this installation only.
    pub fn project_file(&self, name: &str) -> io::Result<&[u8]> {
        self.project
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no project files"))?
            .file(name, usize::MAX)
    }

    /// Locate installed files beside the player, in macOS Resources or
    /// under Bazel's runfiles. Never search an arbitrary working directory.
    pub fn locate(name: &str, runfile: &str, interface: u64) -> io::Result<Self> {
        if !portable(name) {
            return Err(bad("invalid native resource name"));
        }
        let exe = std::env::current_exe()?;
        let dir = exe
            .parent()
            .ok_or_else(|| bad("missing executable directory"))?;
        let mut paths = vec![dir.join(name), dir.join("content").join(name)];
        if dir.ends_with("Contents/MacOS") {
            paths.insert(0, dir.with_file_name("Resources").join(name));
        }
        // Cargo passes this only to its own child processes. Installed
        // content always wins and may not fall back after a decode error.
        if runfile == name
            && let Some(root) = std::env::var_os("XRACK_CARGO_ASSET_DIR")
            && Path::new(&root).is_absolute()
        {
            paths.push(PathBuf::from(root).join(name));
        }
        for var in ["RUNFILES_DIR", "TEST_SRCDIR"] {
            if let Some(root) = std::env::var_os(var) {
                paths.push(PathBuf::from(root).join(runfile));
            }
        }
        paths.push(exe.with_added_extension("runfiles").join(runfile));
        if let Some(path) = paths.iter().find(|p| p.is_file()) {
            return Self::open(path, interface);
        }
        if let Some(manifest) = std::env::var_os("RUNFILES_MANIFEST_FILE") {
            for line in BufReader::new(File::open(manifest)?).lines() {
                let line = line?;
                if let Some(full) = line.strip_prefix(runfile).and_then(|v| v.strip_prefix(' ')) {
                    return Self::open(Path::new(full), interface);
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "missing required XRack resources {name} for {}",
                exe.display()
            ),
        ))
    }

    pub(in crate::native) fn value(&self, kind: Kind, key: &str) -> Option<&Value> {
        let entry = self.entries.get(&kind)?.get(key)?;
        entry
            .loaded
            .get_or_init(|| {
                entry.decode(kind).map_err(|e| {
                    let error = format!("invalid {kind:?} resource {key:?}: {e}");
                    eprintln!("XRack {error}");
                    error
                })
            })
            .as_ref()
            .ok()
    }

    /// Check every payload and decoder without retaining the whole game.
    pub fn verify(&self) -> io::Result<()> {
        if let Some(project) = &self.project {
            project.verify()?;
        }
        for (&kind, entries) in &self.entries {
            for (key, v) in entries {
                v.decode(kind)
                    .map_err(|e| bad(format!("invalid {kind:?} resource {key:?}: {e}")))?;
            }
        }
        Ok(())
    }
}

pub(in crate::native) fn verify_member(
    path: &Path,
    files: &std::collections::BTreeSet<&str>,
) -> io::Result<()> {
    let file = Source::file(File::open(path)?)?;
    let index = directory(&file)?;
    for peer in index
        .meshes
        .values()
        .chain(index.textures.values())
        .chain(index.values.iter())
    {
        if !files.contains(peer.as_str()) {
            return Err(bad(format!("missing native resource dependency {peer}")));
        }
    }
    for region in index.entries.values().flatten().map(|(_, region)| region) {
        region
            .verify(&file)
            .map_err(|e| bad(format!("damaged native resource {}: {e}", path.display())))?;
    }
    Ok(())
}
