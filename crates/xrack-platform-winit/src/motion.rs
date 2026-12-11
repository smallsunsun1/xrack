//! Foreground motion sensing for mobile Rust applications.

use std::time::Duration;
use tokio::sync::watch;

/// A raw motion sensor in the device's coordinate system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotionSensor {
    /// Acceleration including gravity, in m/s².
    Accelerometer,
    /// Angular velocity, in rad/s.
    Gyroscope,
}

/// A sample expressed in device axes, independent of screen orientation.
///
/// The acceleration convention reports positive Z for a device lying face up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionSample {
    pub sensor: MotionSensor,
    /// Monotonic time in seconds since the device started.
    pub timestamp_seconds: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl MotionSample {
    pub(crate) fn new(
        sensor: MotionSensor,
        timestamp_seconds: f64,
        axes: [f64; 3],
    ) -> Option<Self> {
        let [x, y, z] = axes;
        [timestamp_seconds, x, y, z]
            .into_iter()
            .all(f64::is_finite)
            .then_some(Self {
                sensor,
                timestamp_seconds,
                x,
                y,
                z,
            })
    }
}

type Reading = Option<Result<MotionSample, String>>;
pub(crate) type Samples = watch::Sender<Reading>;

/// A foreground subscription. Dropping the handle releases the native listener.
pub struct MotionUpdates {
    #[cfg(target_os = "android")]
    native: Option<crate::android::motion::Registration>,
    #[cfg(target_os = "ios")]
    native: Option<crate::ios::motion::Registration>,
    samples: watch::Receiver<Reading>,
}

impl MotionUpdates {
    pub(crate) fn new(
        #[cfg(target_os = "android")] app: &android_activity::AndroidApp,
        #[cfg(target_os = "ios")] service: &crate::ios::motion::MotionService,
        sensor: MotionSensor,
        interval: Duration,
    ) -> Result<Self, String> {
        if interval.is_zero() {
            return Err("Motion sampling interval must be positive.".into());
        }
        // Keep requests within Android's permission-free rate and native period range.
        let period = interval.clamp(
            Duration::from_millis(5),
            Duration::from_micros(i32::MAX as u64),
        );
        let (sender, samples) = watch::channel(None);
        #[cfg(target_os = "android")]
        let native = crate::android::motion::Registration::new(app, sensor, period, sender)?;
        #[cfg(target_os = "ios")]
        let native = service.watch(sensor, period, sender)?;
        Ok(Self {
            native: Some(native),
            samples,
        })
    }

    /// Await the latest sample. A slow consumer can skip intermediate readings.
    /// Returns `Ok(None)` when the subscription ends.
    pub async fn next_sample(&mut self) -> Result<Option<MotionSample>, String> {
        while self.samples.changed().await.is_ok() {
            let reading = self.samples.borrow_and_update().clone();
            match reading {
                Some(Ok(sample)) => return Ok(Some(sample)),
                Some(Err(error)) => {
                    self.native.take();
                    return Err(error);
                }
                None => {}
            }
        }
        self.native.take();
        Ok(None)
    }
}
