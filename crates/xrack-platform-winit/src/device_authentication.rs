use tokio::sync::oneshot;

/// The result of asking the operating system to verify the device owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceAuthentication {
    Authenticated,
    Canceled,
    Unavailable,
}

pub(crate) struct Request {
    pub(crate) reason: String,
    pub(crate) reply: oneshot::Sender<Result<DeviceAuthentication, String>>,
}
