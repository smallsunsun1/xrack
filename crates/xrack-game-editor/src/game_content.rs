//! Assets owned by a standalone game. Stable logical keys are independent
//! of the source path and the Studio process that opens the project.
use crate::ipc::invalid;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use xrack_assets::AssetDatabase;
use xrack_game::{map::WorldMap, project::read_file};

const MAX: usize = 16 * 1024 * 1024;
const FILE: &str = "assets.json";

/// Replace an existing catalog while its verified handle is still locked.
/// The staged file must be in the destination directory. Creation of new
/// files still uses persist_noclobber.
pub fn replace_locked_manifest(staged: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        // tempfile uses MoveFileExW, which fails on an open destination.
        // Clear its temporary attribute, close the staged handle, then use
        // std's rename, which handles open files on supported Windows volumes.
        let source = staged.into_temp_path().keep().map_err(|e| e.error)?;
        if let Err(error) = fs::rename(&source, path) {
            let _ = fs::remove_file(source);
            return Err(error);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    staged.persist(path).map(drop).map_err(|e| e.error)
}

pub struct Library {
    root: PathBuf,
    baseline: Option<Vec<u8>>,
    pub db: AssetDatabase,
}
impl Library {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let path = root.join(FILE);
        let baseline = if path.try_exists()? {
            Some(read_file(&path, MAX)?)
        } else {
            None
        };
        let db = baseline
            .as_deref()
            .map(AssetDatabase::from_manifest)
            .transpose()?
            .unwrap_or_default();
        Ok(Self { root, baseline, db })
    }
    pub fn validate(&self) -> io::Result<()> {
        self.db.resolve(&self.root)?;
        for (_, asset) in self.db.iter() {
            for file in &asset.inputs {
                if !file.starts_with("assets")
                    || !self
                        .root
                        .join(file)
                        .canonicalize()?
                        .starts_with(self.root.join("assets"))
                {
                    return Err(invalid(
                        "Game assets must stay under the project's assets folder",
                    ));
                }
            }
        }
        Ok(())
    }
    pub fn references(&self, map: &WorldMap) -> io::Result<BTreeSet<String>> {
        let mut keys = BTreeSet::new();
        map.validate_assets(&xrack_ecs::Registry::default(), |key| {
            let key = key.strip_prefix("asset://").unwrap_or(key);
            keys.insert(key.to_owned());
            self.db.source(key).is_some()
        })?;
        for data in map.scene.component_sets() {
            for field in data.values().flat_map(|fields| fields.values()) {
                if let Some(key) = field.strip_prefix("asset://") {
                    if self.db.source(key).is_none() {
                        return Err(invalid(format!("Missing asset {key}")));
                    }
                    keys.insert(key.to_owned());
                }
            }
        }
        Ok(keys)
    }
    pub fn publish(
        &self,
        db: &mut AssetDatabase,
        frozen: &mut BTreeMap<PathBuf, Vec<u8>>,
    ) -> io::Result<()> {
        self.validate()?;
        if let Some(bytes) = &self.baseline {
            frozen.insert(PathBuf::from(FILE), bytes.clone());
        }
        for (key, source) in self.db.iter() {
            db.register(
                &format!("asset/{key}"),
                source.file.clone(),
                source.inputs.clone(),
            )?;
        }
        Ok(())
    }
    /// Index regular files only. A rename must use relink, otherwise an
    /// unresolved reference should remain visible instead of changing IDs.
    pub fn scan(&mut self) -> io::Result<usize> {
        let mut known = self
            .db
            .dependents()
            .keys()
            .map(|p| p.to_path_buf())
            .collect::<BTreeSet<_>>();
        let root = self.root.join("assets");
        let mut stack = vec![root];
        let mut added = 0;
        let mut next = self.db.clone();
        while let Some(dir) = stack.pop() {
            if !dir.symlink_metadata()?.is_dir() {
                return Err(invalid("Expected an assets directory"));
            }
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let path = entry.path();
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                if entry.file_type()?.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !entry.file_type()?.is_file() {
                    return Err(invalid("Expected regular asset inputs"));
                }
                let relative = path
                    .strip_prefix(&self.root)
                    .map_err(io::Error::other)?
                    .to_owned();
                if !known.insert(relative.clone()) {
                    continue;
                }
                let key = relative
                    .strip_prefix("assets")
                    .map_err(io::Error::other)?
                    .to_str()
                    .ok_or_else(|| invalid("Expected UTF-8 asset path"))?
                    .replace(std::path::MAIN_SEPARATOR, "/");
                if next.source(&key).is_some() {
                    return Err(invalid(format!("Asset key already in use: {key}")));
                }
                next.register(&key, relative, Default::default())?;
                added += 1;
            }
        }
        self.db = next;
        Ok(added)
    }
    pub fn save(&mut self) -> io::Result<()> {
        self.validate()?;
        let bytes = self.db.manifest()?;
        if bytes.len() > MAX {
            return Err(invalid("Asset catalog too large"));
        }
        let path = self.root.join(FILE);
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if let Some(baseline) = self.baseline.as_ref() {
            if &read_file(&path, MAX)? != baseline {
                return Err(invalid("Asset catalog changed externally"));
            }
            tmp.persist(&path).map_err(|e| e.error)?;
        } else {
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        self.baseline = Some(bytes);
        Ok(())
    }
}

#[test]
fn catalog_replacement_holds_the_original_lock_and_cleans_failed_writes() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("目录.json");
    fs::write(&path, b"first")?;
    let current = fs::File::options().read(true).write(true).open(&path)?;
    current.try_lock().map_err(io::Error::other)?;
    let mut pending = tempfile::NamedTempFile::new_in(folder.path())?;
    pending.write_all(b"next")?;
    pending.as_file().sync_all()?;
    replace_locked_manifest(pending, &path)?;
    assert_eq!(fs::read(&path)?, b"next");
    let mut original = Vec::new();
    io::Read::read_to_end(&mut &current, &mut original)?;
    assert_eq!(original, b"first");
    let blocked = folder.path().join("directory");
    fs::create_dir(&blocked)?;
    let pending = tempfile::NamedTempFile::new_in(folder.path())?;
    let staged = pending.path().to_owned();
    assert!(replace_locked_manifest(pending, &blocked).is_err());
    assert!(!staged.try_exists()?);
    assert!(blocked.is_dir());
    Ok(())
}
