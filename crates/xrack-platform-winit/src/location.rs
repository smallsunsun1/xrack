use crate::{ApplicationState, native_dialog::until_canceled};
use std::time::SystemTime;
use tokio::sync::{oneshot, watch};

/// The current foreground location grant and its precision.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocationAuthorization {
    Undetermined,
    Denied,
    Restricted,
    Approximate,
    Precise,
}

/// A geographic location fix reported by the platform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocationFix {
    /// Latitude in decimal degrees.
    pub latitude: f64,
    /// Longitude in decimal degrees.
    pub longitude: f64,
    /// Estimated horizontal uncertainty in meters.
    pub horizontal_accuracy_meters: f64,
    /// The system-reported time when the position was measured.
    pub measured_at: SystemTime,
}

impl LocationFix {
    pub(crate) fn new(
        latitude: f64,
        longitude: f64,
        horizontal_accuracy_meters: f64,
        measured_at: SystemTime,
    ) -> Result<Self, String> {
        if !(-90.0..=90.0).contains(&latitude)
            || !(-180.0..=180.0).contains(&longitude)
            || !horizontal_accuracy_meters.is_finite()
            || horizontal_accuracy_meters < 0.0
        {
            return Err("The system returned an invalid location.".into());
        }
        Ok(Self {
            latitude,
            longitude,
            horizontal_accuracy_meters,
            measured_at,
        })
    }
}

const LEFT_FOREGROUND: &str = "Location request stopped when the app left the foreground.";
pub(crate) type LocationSample = Result<LocationFix, String>;
pub(crate) type LocationSink = watch::Sender<Option<LocationSample>>;

/// The latest positions from a native foreground subscription.
///
/// Drop this handle to stop receiving updates and release the native listener.
pub struct LocationUpdates {
    updates: watch::Receiver<Option<LocationSample>>,
    lifecycle: watch::Receiver<ApplicationState>,
}

impl LocationUpdates {
    /// Wait for a new fix. If several have arrived, return the newest one.
    ///
    /// A provider failure or leaving the foreground ends the subscription.
    pub async fn next_fix(&mut self) -> Result<LocationFix, String> {
        if !matches!(self.lifecycle.has_changed(), Ok(false)) {
            return Err(LEFT_FOREGROUND.into());
        }
        self.updates
            .changed()
            .await
            .map_err(|_| "The location subscription has ended.")?;
        if !matches!(self.lifecycle.has_changed(), Ok(false)) {
            return Err(LEFT_FOREGROUND.into());
        }
        self.updates
            .borrow_and_update()
            .clone()
            .ok_or_else(|| "The location subscription returned no fix.".to_owned())?
    }
}

pub(crate) struct WatchRequest {
    pub(crate) distance: f32,
    pub(crate) updates: LocationSink,
    lifecycle: watch::Receiver<ApplicationState>,
}

impl WatchRequest {
    pub(crate) fn new(
        distance: f32,
        lifecycle: watch::Receiver<ApplicationState>,
    ) -> Result<(Self, LocationUpdates), String> {
        if !distance.is_finite() || distance < 0.0 {
            return Err("Minimum location distance must be finite and nonnegative.".into());
        }
        let (send, receive) = watch::channel(None);
        let updates = LocationUpdates {
            updates: receive,
            lifecycle: lifecycle.clone(),
        };
        Ok((
            Self {
                distance,
                updates: send,
                lifecycle,
            },
            updates,
        ))
    }

    pub(crate) async fn run(mut self, source: impl Future<Output = Result<(), String>>) {
        let interrupted = async {
            let _ = until_canceled(self.updates.closed(), self.lifecycle.changed()).await;
        };
        let error = match until_canceled(interrupted, source).await {
            Some(Ok(())) => return,
            Some(Err(error)) => error,
            None => LEFT_FOREGROUND.into(),
        };
        let _ = self.updates.send(Some(Err(error)));
    }
}

/// The caller's authorization to collect a fix lasts only through the current
/// active period. A watch notification also catches a quick leave-and-return.
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) struct Request {
    pub(crate) lifecycle: watch::Receiver<ApplicationState>,
    pub(crate) reply: oneshot::Sender<Result<LocationFix, String>>,
}

#[cfg(any(target_os = "android", target_os = "ios", test))]
impl Request {
    pub(crate) async fn run(mut self, fix: impl Future<Output = Result<LocationFix, String>>) {
        let interrupted = async {
            let _ = until_canceled(self.reply.closed(), self.lifecycle.changed()).await;
        };
        let result = until_canceled(interrupted, fix)
            .await
            .unwrap_or_else(|| Err(LEFT_FOREGROUND.into()));
        let _ = self.reply.send(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        future::pending,
        pin::pin,
        task::{Context, Waker},
        time::UNIX_EPOCH,
    };

    #[test]
    fn validates_provider_coordinates_and_accuracy() {
        assert!(LocationFix::new(37.33, -122.03, 12.0, UNIX_EPOCH).is_ok());
        assert!(LocationFix::new(91.0, -122.03, 12.0, UNIX_EPOCH).is_err());
        assert!(LocationFix::new(37.33, f64::NAN, 12.0, UNIX_EPOCH).is_err());
        assert!(LocationFix::new(37.33, -122.03, -1.0, UNIX_EPOCH).is_err());
    }

    #[test]
    fn a_quick_background_and_resume_still_cancels_a_fix() {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let (state, lifecycle) = watch::channel(ApplicationState::Active);
                let (reply, result) = oneshot::channel();
                state.send_replace(ApplicationState::Inactive);
                state.send_replace(ApplicationState::Background);
                state.send_replace(ApplicationState::Active);
                Request { lifecycle, reply }.run(pending()).await;
                assert!(result.await.unwrap().unwrap_err().contains("foreground"));
            });
    }

    #[test]
    fn subscription_keeps_the_newest_fix_and_clears_it_on_a_foreground_transition() {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let (state, lifecycle) = watch::channel(ApplicationState::Active);
                assert!(WatchRequest::new(f32::INFINITY, lifecycle.clone()).is_err());
                let (request, mut updates) = WatchRequest::new(5.0, lifecycle).unwrap();
                assert_eq!(request.distance, 5.0);
                let first = LocationFix::new(37.33, -122.03, 5.0, UNIX_EPOCH).unwrap();
                let newest = LocationFix::new(37.34, -122.04, 5.0, UNIX_EPOCH).unwrap();
                request.updates.send(Some(Ok(first))).unwrap();
                request.updates.send(Some(Ok(newest))).unwrap();
                assert_eq!(updates.next_fix().await.unwrap(), newest);
                request.updates.send(Some(Ok(first))).unwrap();
                state.send_replace(ApplicationState::Background);
                state.send_replace(ApplicationState::Active);
                assert_eq!(updates.next_fix().await.unwrap_err(), LEFT_FOREGROUND);
                request.run(pending()).await;
            });
    }

    #[test]
    fn dropping_the_subscription_releases_the_native_source() {
        let (_state, lifecycle) = watch::channel(ApplicationState::Active);
        let (request, updates) = WatchRequest::new(0.0, lifecycle).unwrap();
        struct Released<'a>(&'a Cell<bool>);
        impl Drop for Released<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let released = Cell::new(false);
        let mut task = pin!(request.run(async {
            let _native = Released(&released);
            pending().await
        }));
        let mut context = Context::from_waker(Waker::noop());
        assert!(task.as_mut().poll(&mut context).is_pending());
        assert!(!released.get());
        drop(updates);
        assert!(task.as_mut().poll(&mut context).is_ready());
        assert!(released.get());
    }
}
