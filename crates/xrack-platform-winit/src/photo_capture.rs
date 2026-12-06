use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

pub(crate) const FILE_NAME: &str = "capture.jpg";

/// A JPEG taken with the mobile system camera, stored in the app's temporary storage.
pub struct CapturedPhoto {
    path: PathBuf,
    _directory: TempDir,
}

impl CapturedPhoto {
    /// Keep this capture alive while reading, sharing, or exporting the file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn finish(directory: TempDir) -> Result<Self, String> {
        let path = directory.path().join(FILE_NAME);
        let mut file = fs::File::open(&path)
            .map_err(|error| format!("The camera did not write a photo: {error}"))?;
        let mut header = [0; 3];
        file.read_exact(&mut header)
            .map_err(|error| format!("Cannot read the captured photo: {error}"))?;
        if header != [0xff, 0xd8, 0xff] {
            return Err("The camera did not return a JPEG photo.".into());
        }
        Ok(Self {
            path,
            _directory: directory,
        })
    }
}

pub(crate) struct Request {
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<Option<CapturedPhoto>, String>>,
}
