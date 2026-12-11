use std::{path::PathBuf, sync::Arc};
use tempfile::TempDir;

/// App-local copies of the images picked by the user.
pub struct PhotoSelection(pub(crate) MediaSelection);

impl PhotoSelection {
    /// Files in the order returned by the picker. Keep the selection alive while using them.
    pub fn paths(&self) -> &[PathBuf] {
        &self.0.paths
    }
}

/// App-local copies of the videos picked by the user.
pub struct VideoSelection(pub(crate) MediaSelection);

impl VideoSelection {
    /// Files in the order returned by the picker. Keep the selection alive while playing them.
    pub fn paths(&self) -> &[PathBuf] {
        &self.0.paths
    }
}

pub(crate) struct MediaSelection {
    paths: Vec<PathBuf>,
    _directory: Arc<TempDir>,
}

impl MediaSelection {
    pub(crate) fn new(directory: Arc<TempDir>, paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            _directory: directory,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum MediaKind {
    Photos,
    Videos,
}

pub(crate) struct Request {
    pub(crate) kind: MediaKind,
    pub(crate) limit: usize,
    pub(crate) max_total_bytes: Option<u64>,
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<Option<MediaSelection>, String>>,
}
