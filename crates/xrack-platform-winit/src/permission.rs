use crate::{UserEvent, desktop::WindowEvents};
use std::{
    future::{Future, poll_fn},
    pin::pin,
    task::Poll,
};
use tokio::sync::{oneshot, watch};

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

/// Changes to a mobile setting while the owning window is active.
pub struct MobileSettingsUpdates<T>(pub(crate) watch::Receiver<Option<Result<T, String>>>);

impl<T: Clone> MobileSettingsUpdates<T> {
    /// Wait for the initial status or a changed result. Closing the window ends the observation.
    pub async fn next(&mut self) -> Option<Result<T, String>> {
        while self.0.changed().await.is_ok() {
            if let Some(result) = self.0.borrow_and_update().clone() {
                return Some(result);
            }
        }
        None
    }
}

pub type PermissionUpdates = MobileSettingsUpdates<PermissionStatus>;

pub(crate) type SettingResult<T> = oneshot::Sender<Result<T, String>>;
pub(crate) type Updates<T> = watch::Sender<Option<Result<T, String>>>;

pub(crate) enum Observation {
    Permission(MobilePermission, Updates<PermissionStatus>),
    Location(Updates<crate::LocationAuthorization>),
    Notifications(Updates<crate::MobileNotificationSettings>),
}

pub(crate) async fn run(
    events: &WindowEvents,
    permission: MobilePermission,
    operation: Operation,
) -> Result<PermissionStatus, String> {
    read(events, |reply| {
        UserEvent::MobilePermission(Request {
            permission,
            operation,
            reply,
        })
    })
    .await
}

pub(crate) async fn read<T>(
    events: &WindowEvents,
    event: impl FnOnce(SettingResult<T>) -> UserEvent,
) -> Result<T, String> {
    let (reply, result) = oneshot::channel();
    if !events.post(event(reply)) {
        return Err("the XRack desktop is closed".into());
    }
    result
        .await
        .map_err(|_| "the window closed before the permission operation finished")?
}

pub(crate) async fn observe(
    request: Observation,
    events: WindowEvents,
    active: watch::Receiver<bool>,
) {
    match request {
        Observation::Permission(permission, updates) => {
            observe_active(updates, active, || {
                run(&events, permission, Operation::Query)
            })
            .await
        }
        Observation::Location(updates) => {
            observe_active(updates, active, || {
                read(&events, UserEvent::LocationAuthorization)
            })
            .await
        }
        Observation::Notifications(updates) => {
            observe_active(updates, active, || {
                read(&events, UserEvent::NotificationSettings)
            })
            .await
        }
    }
}

async fn observe_active<T: PartialEq, F: Future<Output = Result<T, String>>>(
    updates: Updates<T>,
    mut active: watch::Receiver<bool>,
    read: impl Fn() -> F,
) {
    loop {
        if updates.is_closed() {
            return;
        }
        let ready = *active.borrow_and_update();
        if ready {
            let result = read().await;
            match active.has_changed() {
                Ok(true) => continue,
                Err(_) => return,
                Ok(false) => {}
            };
            updates.send_if_modified(|previous| {
                if previous.as_ref() == Some(&result) {
                    return false;
                }
                *previous = Some(result);
                true
            });
        }
        let mut changed = pin!(active.changed());
        let mut cancelled = pin!(updates.closed());
        let ready = poll_fn(|context| {
            if cancelled.as_mut().poll(context).is_ready() {
                return Poll::Ready(false);
            }
            changed.as_mut().poll(context).map(|change| change.is_ok())
        })
        .await;
        if !ready {
            return;
        }
    }
}
