//! Application-scoped default network path monitoring.

use tokio::sync::watch;

#[cfg(target_os = "android")]
type Registration = crate::android::network::Registration;
#[cfg(target_os = "ios")]
type Registration = crate::ios::network::Registration;

/// The operating system's view of the application's default network path.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NetworkAvailability {
    /// The operating system has yet to report a path.
    #[default]
    Unknown,
    Unavailable,
    Available,
}

/// Default path metadata for presentation and sync policy.
/// The status does not establish connectivity to a particular server.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NetworkStatus {
    pub availability: NetworkAvailability,
    /// Android meteredness or iOS expensive-path status, when available.
    pub metered: Option<bool>,
    /// iOS Low Data Mode. Other hosts can leave this unspecified.
    pub constrained: Option<bool>,
}

/// A live subscription owned by the application. Dropping it stops native monitoring.
pub struct NetworkWatch {
    _registration: Registration,
    receiver: watch::Receiver<NetworkStatus>,
}

impl NetworkWatch {
    pub(crate) fn new(
        #[cfg(target_os = "android")] app: &android_activity::AndroidApp,
    ) -> Result<Self, String> {
        let (sender, receiver) = watch::channel(NetworkStatus::default());
        let registration = Registration::new(
            #[cfg(target_os = "android")]
            app,
            sender,
        )?;
        Ok(Self {
            _registration: registration,
            receiver,
        })
    }

    /// Read the latest snapshot without consuming a pending update.
    pub fn current(&self) -> NetworkStatus {
        *self.receiver.borrow()
    }

    /// Wait for the newest changed snapshot. Intermediate updates may be coalesced.
    /// Returns `None` if the native subscription ends.
    pub async fn next(&mut self) -> Option<NetworkStatus> {
        self.receiver.changed().await.ok()?;
        Some(*self.receiver.borrow_and_update())
    }
}

pub(crate) fn publish(sender: &watch::Sender<NetworkStatus>, status: NetworkStatus) {
    sender.send_if_modified(|previous| {
        if *previous == status {
            return false;
        }
        *previous = status;
        true
    });
}
