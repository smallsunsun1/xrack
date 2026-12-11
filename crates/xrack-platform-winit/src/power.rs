//! Application-scoped power policy and thermal pressure monitoring.

use tokio::sync::watch;

#[cfg(target_os = "android")]
type Registration = crate::android::power::Registration;
#[cfg(target_os = "ios")]
type Registration = crate::ios::power::Registration;

/// Thermal pressure reported by the operating system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThermalState {
    Nominal,
    Fair,
    Serious,
    Critical,
}

/// Current power policy. Thermal state may be unavailable on some OS versions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerStatus {
    pub low_power_mode: bool,
    pub thermal_state: Option<ThermalState>,
}

pub(crate) type Sender = watch::Sender<Option<PowerStatus>>;

/// Subscribe to current power policy and thermal pressure until dropped.
pub struct PowerWatch {
    _registration: Registration,
    updates: watch::Receiver<Option<PowerStatus>>,
}

impl PowerWatch {
    pub(crate) fn new(
        #[cfg(target_os = "android")] app: &android_activity::AndroidApp,
    ) -> Result<Self, String> {
        let (sender, updates) = watch::channel(None);
        let registration = Registration::new(
            #[cfg(target_os = "android")]
            app,
            sender,
        )?;
        Ok(Self {
            _registration: registration,
            updates,
        })
    }

    /// Await the initial status or most recent change. Updates may be coalesced.
    pub async fn next(&mut self) -> Option<PowerStatus> {
        self.updates.changed().await.ok()?;
        *self.updates.borrow_and_update()
    }
}

pub(crate) fn publish(sender: &Sender, value: PowerStatus) {
    sender.send_if_modified(|previous| {
        if *previous == Some(value) {
            return false;
        }
        *previous = Some(value);
        true
    });
}
