//! Conditional publication of a stage and its sidecars. A watcher is a UI
//! hint. File revisions used by saves live outside the undo history.
use super::{Result, folder, publish, read};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use xrack_game::asset_id::digest;

#[derive(Default, Clone)]
pub struct Revisions {
    stage: Option<PathBuf>,
    known: BTreeMap<PathBuf, String>,
}

fn key(p: &Path) -> Result<PathBuf> {
    let dir = folder(p).canonicalize().map_err(|e| e.to_string())?;
    Ok(dir.join(p.file_name().ok_or("Choose a file name")?))
}
impl Revisions {
    /// Never associate a draft with a newer version read during linking.
    /// Record the digest of exactly the bytes that passed the comparison.
    pub(super) fn remember(
        &mut self,
        file: &Path,
        matches: impl FnOnce(&[u8]) -> Result<bool>,
    ) -> Result<()> {
        let file = key(file)?;
        if let std::collections::btree_map::Entry::Vacant(slot) = self.known.entry(file) {
            let source = read(slot.key(), 8 << 20)?;
            if !matches(&source)? {
                return Err(format!(
                    "{} changed while loading. Reopen the stage.",
                    slot.key().display()
                ));
            }
            slot.insert(digest(&source));
        }
        Ok(())
    }
    pub(super) fn stage(file: Option<&Path>, scene: &xrack_game::stage2d::Scene) -> Result<Self> {
        let mut versions = Self::default();
        if let Some(file) = file {
            versions.remember(file, |bytes| {
                Ok(&xrack_game::stage2d::Scene::decode(bytes)? == scene)
            })?;
            versions.stage = Some(key(file)?);
        }
        Ok(versions)
    }
}

struct Pending {
    path: PathBuf,
    content: tempfile::NamedTempFile,
    before: Option<Vec<u8>>,
    written: String,
}
#[derive(Default)]
pub(super) struct Batch {
    inputs: Vec<(PathBuf, PathBuf)>,
    files: Vec<Pending>,
    reserved: BTreeSet<PathBuf>,
}
fn safe(p: &Path) -> Result<()> {
    if p.is_symlink() || (p.exists() && !p.is_file()) {
        return Err(format!(
            "Cannot replace a linked asset or folder: {}",
            p.display()
        ));
    }
    Ok(())
}

fn lock_directory(dir: &Path) -> Result<fs::File> {
    // Use a process-shared file outside the exported tree. The OS releases
    // its lock on process exit, including after a crash.
    let root = std::env::temp_dir().join("xrack-stage-writers");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let name = digest(dir.to_string_lossy().to_lowercase().as_bytes());
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))
        .map_err(|e| e.to_string())?;
    file.try_lock()
        .map_err(|_| format!("A stage is being saved in {}", dir.display()))?;
    Ok(file)
}
impl Batch {
    fn reserve(&mut self, file: &Path) -> Result<()> {
        safe(file)?;
        if !self.reserved.insert(file.to_owned()) {
            return Err(format!("Duplicate output file: {}", file.display()));
        }
        Ok(())
    }
    pub(super) fn copy(&mut self, src: PathBuf, dest: PathBuf) -> Result<()> {
        self.reserve(&dest)?;
        self.inputs.push((src, dest));
        Ok(())
    }
    pub(super) fn add(
        &mut self,
        path: &Path,
        bytes: &[u8],
        revisions: &Revisions,
        stage: &Path,
    ) -> Result<()> {
        let file = key(path)?;
        self.reserve(&file)?;
        let before = if file.exists() {
            let current = read(&file, bytes.len().max(8 << 20))?;
            if current == bytes {
                return Ok(());
            }
            if revisions.stage.as_ref() != Some(&key(stage)?)
                || revisions.known.get(&file) != Some(&digest(&current))
            {
                return Err(format!(
                    "Save conflict for {}. Reload or save to a new directory. A different scene name alone does not copy its shared skills.",
                    file.display()
                ));
            }
            Some(current)
        } else {
            if revisions.known.contains_key(&file) {
                return Err(format!(
                    "{} was removed on disk. Save to a new directory.",
                    file.display()
                ));
            }
            None
        };
        let mut content =
            tempfile::NamedTempFile::new_in(folder(&file)).map_err(|e| e.to_string())?;
        content
            .write_all(bytes)
            .and_then(|_| content.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        self.files.push(Pending {
            path: file,
            content,
            before,
            written: digest(bytes),
        });
        Ok(())
    }
    pub(super) fn finish<T>(self, verify: impl FnOnce() -> Result<T>) -> Result<T> {
        let dirs: BTreeSet<_> = self.reserved.iter().map(|p| folder(p)).collect();
        let _guards = dirs
            .into_iter()
            .map(lock_directory)
            .collect::<Result<Vec<_>>>()?;
        for item in &self.files {
            safe(&item.path)?;
            let valid = match &item.before {
                None => !item.path.exists(),
                Some(old) => read(&item.path, old.len()).is_ok_and(|now| now == *old),
            };
            if !valid {
                return Err(format!("Save conflict for {}", item.path.display()));
            }
        }
        let mut copies = Vec::new();
        for (src, dst) in self.inputs {
            let mut f = fs::File::open(&src).map_err(|e| e.to_string())?;
            let mut tmp =
                tempfile::NamedTempFile::new_in(folder(&dst)).map_err(|e| e.to_string())?;
            std::io::copy(&mut f, &mut tmp)
                .and_then(|_| tmp.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            copies.push((tmp, dst, src));
        }
        let mut created = Vec::new();
        let mut applied = vec![];
        let attempt = (|| {
            for (file, path, src) in copies {
                file.persist_noclobber(&path).map_err(|e| e.to_string())?;
                created.push((path, src));
            }
            for item in self.files {
                if item.before.is_some() {
                    item.content
                        .persist(&item.path)
                        .map_err(|e| e.to_string())?;
                } else {
                    item.content
                        .persist_noclobber(&item.path)
                        .map_err(|e| e.to_string())?;
                }
                applied.push((item.path, item.before, item.written));
            }
            verify()
        })();
        if let Err(error) = attempt {
            let mut failed = vec![];
            for (path, prior, version) in applied.into_iter().rev() {
                let same = !path.is_symlink()
                    && read(&path, 256 << 20).is_ok_and(|v| digest(&v) == version);
                let restored = same
                    && match prior {
                        Some(bytes) => publish(&path, &bytes).is_ok(),
                        None => fs::remove_file(&path).is_ok(),
                    };
                if !restored {
                    failed.push(path);
                }
            }
            for (path, src) in created.into_iter().rev() {
                if path.is_symlink()
                    || !super::production::same_file(&src, &path).unwrap_or(false)
                    || fs::remove_file(&path).is_err()
                {
                    failed.push(path);
                }
            }
            if !failed.is_empty() {
                return Err(format!("{error}. Check changed files: {failed:?}"));
            }
            return Err(error);
        }
        attempt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_publication_restores_every_written_document() -> Result<()> {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let stage = root.join("world.xrstage");
        let skill = root.join("skill.xrskill");
        let new_asset = root.join("copy.xrskill");
        fs::write(&stage, b"old stage").unwrap();
        fs::write(&skill, b"old skill").unwrap();
        let mut versions = Revisions {
            stage: Some(key(&stage)?),
            ..Default::default()
        };
        versions.remember(&stage, |v| Ok(v == b"old stage"))?;
        versions.remember(&skill, |v| Ok(v == b"old skill"))?;
        let mut batch = Batch::default();
        batch.add(&skill, b"new skill", &versions, &stage)?;
        batch.add(&new_asset, b"created", &versions, &stage)?;
        batch.add(&stage, b"new stage", &versions, &stage)?;
        let result: Result<()> = batch.finish(|| {
            assert_eq!(read(&skill, 100)?, b"new skill");
            assert_eq!(read(&stage, 100)?, b"new stage");
            Err("manifest validation failed".into())
        });
        assert_eq!(result.unwrap_err(), "manifest validation failed");
        assert_eq!(read(&skill, 100)?, b"old skill");
        assert_eq!(read(&stage, 100)?, b"old stage");
        assert!(!new_asset.exists());
        let mut batch = Batch::default();
        batch.add(&stage, b"new stage", &versions, &stage)?;
        batch.add(&skill, b"new skill", &versions, &stage)?;
        fs::write(&skill, b"external!").unwrap();
        assert!(batch.finish(|| Ok(())).is_err());
        assert_eq!(read(&stage, 100)?, b"old stage");
        assert_eq!(read(&skill, 100)?, b"external!");
        Ok(())
    }
}
