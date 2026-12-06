use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};

pub fn load(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(draft) => Ok(Some(draft)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn save(path: &Path, draft: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("The draft path has no parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut staged = NamedTempFile::new_in(parent)?;
    staged.write_all(draft.as_bytes())?;
    staged.as_file().sync_all()?;
    staged.persist(path)?;
    Ok(())
}

pub struct ExportCopy {
    path: PathBuf,
    _directory: TempDir,
}

impl ExportCopy {
    pub fn stage(cache: &Path, draft: &str) -> io::Result<Self> {
        fs::create_dir_all(cache)?;
        let directory = tempfile::Builder::new()
            .prefix("notebook-export-")
            .tempdir_in(cache)?;
        let path = directory.path().join("note.txt");
        fs::write(&path, draft)?;
        Ok(Self {
            path,
            _directory: directory,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}
