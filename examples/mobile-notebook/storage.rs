use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};
use xrack_platform_winit::{ApplicationStateStore, ApplicationStateWriter, StateWriteOutcome};

pub const RECOVERY_KEY: &str = "notebook-recovery-v1";

#[derive(Serialize, Deserialize)]
struct Recovery {
    // Only restore edits against the saved text they actually came from. A
    // successful save may have been interrupted before removing the backup.
    base: String,
    draft: String,
}

pub struct Document {
    pub saved: String,
    pub draft: String,
    pub status: String,
}

pub fn restore(path: &Path, store: &ApplicationStateStore) -> io::Result<Document> {
    let saved = load(path)?;
    let status = if saved.is_some() {
        "Draft restored"
    } else {
        "New draft"
    };
    let saved = saved.unwrap_or_default();
    let mut document = Document {
        draft: saved.clone(),
        saved,
        status: status.into(),
    };
    match store.load(RECOVERY_KEY) {
        Ok(Some(bytes)) => match serde_json::from_slice::<Recovery>(&bytes) {
            Ok(recovery) if recovery.base == document.saved => {
                document.draft = recovery.draft;
                document.status = "Unsaved edits recovered".into();
            }
            Ok(_) => {
                if let Err(error) = store.remove(RECOVERY_KEY) {
                    document.status = format!("Could not remove old backup: {error}");
                }
            }
            Err(_) => document.status = "Could not read recovery copy".into(),
        },
        Ok(None) => {}
        Err(error) => document.status = format!("Could not load recovery copy: {error}"),
    }
    Ok(document)
}

pub fn stage_edit(
    writer: &ApplicationStateWriter,
    base: String,
    draft: String,
) -> impl Future<Output = io::Result<StateWriteOutcome>> + use<> {
    writer.stage_with(move || {
        if base == draft {
            return Ok(None);
        }
        serde_json::to_vec(&Recovery { base, draft })
            .map(Some)
            .map_err(io::Error::other)
    })
}

pub async fn clear_recovery(writer: &ApplicationStateWriter) -> io::Result<()> {
    let erase = writer.stage(None);
    writer.request_flush();
    match erase.await? {
        StateWriteOutcome::Applied => Ok(()),
        StateWriteOutcome::Superseded => Err(io::Error::other("new edits replaced the removal")),
    }
}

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
