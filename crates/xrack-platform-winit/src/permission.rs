use tokio::sync::oneshot;

/// A device capability for which an Android or iOS app can request system authorization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MobilePermission {
    Camera,
    /// Location while the application is in use.
    Location,
    Microphone,
    Notifications,
}

/// The operating system's current authorization for a mobile capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionStatus {
    /// The system reports that the user has yet to make a choice.
    Undetermined,
    /// The application currently has the grant.
    Granted,
    /// The application does not currently have a grant. Android also reports this before a prompt.
    Denied,
    /// Device policy or system restrictions prevent access.
    Restricted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    Query,
    Request,
}

pub(crate) struct Request {
    pub(crate) permission: MobilePermission,
    pub(crate) operation: Operation,
    pub(crate) reply: oneshot::Sender<Result<PermissionStatus, String>>,
}
