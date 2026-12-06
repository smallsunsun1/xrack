use std::{path::PathBuf, sync::Arc};
use tempfile::TempDir;

/// App-local copies of the images picked by the user.
pub struct PhotoSelection {
    paths: Vec<PathBuf>,
    _directory: Arc<TempDir>,
}

impl PhotoSelection {
    pub(crate) fn new(directory: Arc<TempDir>, paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            _directory: directory,
        }
    }

    /// Files in the order returned by the picker. Keep the selection alive while using them.
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

pub(crate) struct Request {
    pub(crate) limit: usize,
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<Option<PhotoSelection>, String>>,
}
