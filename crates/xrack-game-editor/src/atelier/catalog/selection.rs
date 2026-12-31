//! Export a round-trippable set of authoring files without recooking pages.
//! The destination is a newly created folder. Never merge into or replace
//! existing files, including an artist's older export with the same name.
use super::*;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Write};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Selection {
    pub marked: BTreeSet<String>,
    pub files: BTreeSet<String>,
    pub bytes: u64,
}
impl Index {
    pub fn selection(&self, marked: &BTreeSet<String>) -> Result<Selection> {
        if marked.is_empty() {
            return Err("Select at least one project resource".into());
        }
        let mut result = Selection {
            marked: marked.clone(),
            files: Default::default(),
            bytes: 0,
        };
        let mut todo = marked.iter().cloned().collect::<Vec<_>>();
        while let Some(key) = todo.pop() {
            if !result.files.insert(key.clone()) {
                continue;
            }
            let asset = self
                .entries
                .get(&key)
                .ok_or_else(|| format!("Refresh the index. Missing {key}"))?;
            if let Some(problem) = &asset.problem {
                return Err(format!("{key}: {problem}"));
            }
            result.bytes = result
                .bytes
                .checked_add(asset.bytes)
                .ok_or("Project size overflow")?;
            todo.extend(asset.dependencies.iter().cloned());
            if matches!(asset.kind.as_str(), "xrvfx" | "xreffect") {
                let layout = format!("{key}.layout");
                if self.entries.contains_key(&layout) {
                    todo.push(layout);
                }
            }
        }
        Ok(result)
    }
    pub fn read_selection(&self, path: &Path) -> Result<BTreeSet<String>> {
        #[derive(Deserialize)]
        struct Saved {
            marked: BTreeSet<String>,
        }
        let selected: Saved = serde_json::from_slice(&crate::atelier::read(path, 64 << 20)?)
            .map_err(|e| e.to_string())?;
        if selected.marked.is_empty() {
            return Err("No saved asset selection".into());
        }
        for key in &selected.marked {
            if !self.entries.contains_key(key) {
                return Err(format!("Unknown project entry '{key}'"));
            }
        }
        Ok(selected.marked)
    }
    pub(super) fn unchanged(&self, key: &str) -> Result<PathBuf> {
        let file = self.file(key)?;
        let measured = self.cache.get(key).ok_or("File was not indexed")?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if measured.bytes != meta.len()
            || measured.modified.is_none()
            || meta.modified().ok() != measured.modified
        {
            return Err(format!("{key} changed. Refresh before copying."));
        }
        Ok(file)
    }
    /// Only relative project keys are accepted. Recompute the closure on
    /// this snapshot, then verify the inputs again after the last copy.
    pub fn copy_selection(
        &self,
        marked: &BTreeSet<String>,
        parent: &Path,
        mut copied: impl FnMut(usize) -> Result<()>,
    ) -> Result<PathBuf> {
        let set = self.selection(marked)?;
        let base = parent.canonicalize().map_err(|e| e.to_string())?;
        if !base.is_dir() {
            return Err("Choose an export directory".into());
        }
        for key in &set.files {
            self.unchanged(key)?;
        }
        let mut out = Output::create(&base)?;
        for (i, key) in set.files.iter().enumerate() {
            let file = self.unchanged(key)?;
            let mut src = File::open(&file).map_err(|e| format!("{key}: {e}"))?;
            let mut dest = out.open(key)?;
            let n = io::copy(&mut src, &mut dest).map_err(|e| format!("{key}: {e}"))?;
            dest.flush().map_err(|e| format!("{key}: {e}"))?;
            if n != self.entries[key].bytes {
                return Err(format!("Incomplete copy of {key}"));
            }
            if self.entries[key].manifest() {
                let check = references::discover(&out.root.join(key), &self.entries[key].kind, n)?;
                if check != self.cache[key].links {
                    return Err(format!(
                        "The dependencies of {key} changed. Rescan the project."
                    ));
                }
            }
            copied(i + 1)?;
        }
        for key in &set.files {
            self.unchanged(key)?;
        }
        let mut manifest = out.open(".xrack-selection.json")?;
        serde_json::to_writer_pretty(&mut manifest, &set).map_err(|e| e.to_string())?;
        manifest.flush().map_err(|e| e.to_string())?;
        out.complete = true;
        Ok(out.root.clone())
    }
}

struct Output {
    root: PathBuf,
    directories: BTreeSet<PathBuf>,
    files: Vec<PathBuf>,
    complete: bool,
}
impl Output {
    fn create(base: &Path) -> Result<Self> {
        for i in 1..=9999 {
            let root = base.join(format!("XRack-Assets-{i:04}"));
            match fs::create_dir(&root) {
                Ok(()) => {
                    return Ok(Self {
                        root,
                        files: vec![],
                        directories: Default::default(),
                        complete: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("Choose another output directory".into())
    }
    fn open(&mut self, key: &str) -> Result<File> {
        let key = resolve("", key, false)?;
        let path = self.root.join(&key);
        let mut dir = self.root.clone();
        if !path.starts_with(&dir) {
            return Err("Invalid export path".into());
        }
        if let Some((prefix, _)) = key.rsplit_once('/') {
            for leaf in prefix.split('/') {
                dir.push(leaf);
                if !self.directories.contains(&dir) {
                    fs::create_dir(&dir).map_err(|e| e.to_string())?;
                    self.directories.insert(dir.clone());
                }
            }
        }
        if dir.canonicalize().map_err(|e| e.to_string())? != dir {
            return Err(format!("Unsafe destination for {key}"));
        }
        let file = File::create_new(&path).map_err(|e| format!("{key}: {e}"))?;
        self.files.push(path);
        Ok(file)
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if self.complete {
            return;
        }
        // Remove only paths created by this operation. A new file added to
        // the folder by anyone else will also prevent its directory removal.
        for path in self.files.iter().rev() {
            if path
                .parent()
                .is_some_and(|dir| dir.canonicalize().is_ok_and(|v| v == dir))
            {
                let _ = fs::remove_file(path);
            }
        }
        for dir in self
            .directories
            .iter()
            .rev()
            .chain(std::iter::once(&self.root))
        {
            if dir.canonicalize().is_ok_and(|v| v == *dir) {
                let _ = fs::remove_dir(dir);
            }
        }
    }
}
