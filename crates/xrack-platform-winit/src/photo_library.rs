use std::path::PathBuf;
use tokio::sync::oneshot;

pub(crate) struct Request {
    pub(crate) path: PathBuf,
    pub(crate) reply: oneshot::Sender<Result<(), String>>,
}
