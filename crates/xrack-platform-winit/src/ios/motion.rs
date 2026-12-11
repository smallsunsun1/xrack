//! Share one Core Motion manager and pause its streams with the app lifecycle.

use crate::{MotionSample, MotionSensor, motion::Samples};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2_core_motion::{CMAccelerometerData, CMGyroData, CMMotionManager};
use objc2_foundation::{MainThreadMarker, NSError, NSOperationQueue};
use std::{
    cell::{Cell, OnceCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default)]
pub(crate) struct MotionService {
    manager: OnceCell<Retained<CMMotionManager>>,
    acceleration: OnceCell<Rc<SensorStream>>,
    rotation: OnceCell<Rc<SensorStream>>,
    active: Cell<bool>,
}

impl MotionService {
    pub(crate) fn watch(
        &self,
        sensor: MotionSensor,
        period: Duration,
        samples: Samples,
    ) -> Result<Registration, String> {
        MainThreadMarker::new().ok_or("Motion sensing requires the UIKit main thread.")?;
        // SAFETY: A single manager is initialized and used on the UIKit thread.
        let manager = self
            .manager
            .get_or_init(|| unsafe { CMMotionManager::new() });
        // SAFETY: The availability queries use the live, main-thread-owned manager.
        let available = unsafe {
            match sensor {
                MotionSensor::Accelerometer => manager.isAccelerometerAvailable(),
                MotionSensor::Gyroscope => manager.isGyroAvailable(),
            }
        };
        if !available {
            return Err(format!("The {sensor:?} is unavailable."));
        }
        let stream = match sensor {
            MotionSensor::Accelerometer => &self.acceleration,
            MotionSensor::Gyroscope => &self.rotation,
        }
        .get_or_init(|| {
            Rc::new(SensorStream {
                manager: manager.clone(),
                sensor,
                active: Cell::new(self.active.get()),
                period: Cell::new(None),
                next_id: Cell::new(0),
                delivery: Arc::default(),
            })
        });
        let id = stream.next_id.get();
        stream.next_id.set(id + 1);
        stream
            .delivery
            .lock()
            .map_err(|error| error.to_string())?
            .subscribers
            .insert(
                id,
                Subscriber {
                    period,
                    samples,
                    next_sample: None,
                },
            );
        stream.refresh();
        Ok(Registration {
            stream: Rc::downgrade(stream),
            id,
        })
    }

    pub(crate) fn set_active(&self, active: bool) {
        self.active.set(active);
        for stream in [self.acceleration.get(), self.rotation.get()]
            .into_iter()
            .flatten()
        {
            stream.active.set(active);
            stream.refresh();
        }
    }
}

pub(crate) struct Registration {
    stream: Weak<SensorStream>,
    id: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(stream) = self.stream.upgrade() {
            if let Ok(mut delivery) = stream.delivery.lock() {
                delivery.subscribers.remove(&self.id);
            }
            stream.refresh();
        }
    }
}

struct SensorStream {
    manager: Retained<CMMotionManager>,
    sensor: MotionSensor,
    active: Cell<bool>,
    period: Cell<Option<Duration>>,
    next_id: Cell<u64>,
    delivery: Arc<Mutex<Delivery>>,
}

impl SensorStream {
    fn refresh(&self) {
        let Ok(mut delivery) = self.delivery.lock() else {
            self.stop();
            return;
        };
        let period = if self.active.get() {
            delivery
                .subscribers
                .values()
                .map(|subscriber| subscriber.period)
                .min()
        } else {
            None
        };
        if self.period.get() == period {
            return;
        }
        // Callbacks queued by the preceding native run must not enter the new run.
        delivery.generation = delivery.generation.wrapping_add(1);
        let generation = delivery.generation;
        for subscriber in delivery.subscribers.values_mut() {
            subscriber.next_sample = None;
            let _ = subscriber.samples.send(None);
        }
        drop(delivery);
        self.stop();
        if let Some(period) = period {
            self.start(period, generation);
            self.period.set(Some(period));
        }
    }

    fn start(&self, period: Duration, generation: u64) {
        let delivery = self.delivery.clone();
        let sensor = self.sensor;
        // SAFETY: Core Motion copies the block and delivers typed callback data on
        // the provided queue. The sample and error pointers are borrowed only within
        // its call. The block owns thread-safe state even when copied or released.
        unsafe {
            let queue = NSOperationQueue::mainQueue();
            match sensor {
                MotionSensor::Accelerometer => {
                    let block =
                        RcBlock::new(move |data: *mut CMAccelerometerData, error: *mut NSError| {
                            let sample = data.as_ref().and_then(|data| {
                                let value = data.acceleration();
                                MotionSample::new(
                                    sensor,
                                    data.timestamp(),
                                    [value.x, value.y, value.z].map(|g| g * -9.80665),
                                )
                            });
                            deliver(&delivery, generation, period, sample, error.as_ref());
                        });
                    self.manager
                        .setAccelerometerUpdateInterval(period.as_secs_f64());
                    self.manager.startAccelerometerUpdatesToQueue_withHandler(
                        &queue,
                        std::ptr::from_ref(&*block).cast_mut(),
                    );
                }
                MotionSensor::Gyroscope => {
                    let block = RcBlock::new(move |data: *mut CMGyroData, error: *mut NSError| {
                        let sample = data.as_ref().and_then(|data| {
                            let value = data.rotationRate();
                            MotionSample::new(sensor, data.timestamp(), [value.x, value.y, value.z])
                        });
                        deliver(&delivery, generation, period, sample, error.as_ref());
                    });
                    self.manager.setGyroUpdateInterval(period.as_secs_f64());
                    self.manager.startGyroUpdatesToQueue_withHandler(
                        &queue,
                        std::ptr::from_ref(&*block).cast_mut(),
                    );
                }
            }
        }
    }

    fn stop(&self) {
        if self.period.take().is_some() {
            // SAFETY: The same UIKit-thread manager started the sensor.
            unsafe {
                match self.sensor {
                    MotionSensor::Accelerometer => self.manager.stopAccelerometerUpdates(),
                    MotionSensor::Gyroscope => self.manager.stopGyroUpdates(),
                }
            }
        }
    }
}

impl Drop for SensorStream {
    fn drop(&mut self) {
        if let Ok(mut delivery) = self.delivery.lock() {
            delivery.subscribers.clear();
        }
        self.stop();
    }
}

#[derive(Default)]
struct Delivery {
    generation: u64,
    subscribers: BTreeMap<u64, Subscriber>,
}

struct Subscriber {
    period: Duration,
    samples: Samples,
    next_sample: Option<f64>,
}

fn deliver(
    delivery: &Mutex<Delivery>,
    generation: u64,
    native_period: Duration,
    sample: Option<MotionSample>,
    error: Option<&NSError>,
) {
    let Ok(mut delivery) = delivery.lock() else {
        return;
    };
    if generation != delivery.generation {
        return;
    }
    if let Some(error) = error {
        let message = error.localizedDescription().to_string();
        for (_, subscriber) in std::mem::take(&mut delivery.subscribers) {
            let _ = subscriber.samples.send(Some(Err(message.clone())));
        }
    } else if let Some(sample) = sample {
        for subscriber in delivery.subscribers.values_mut() {
            let next = subscriber.next_sample.unwrap_or(sample.timestamp_seconds);
            if subscriber.period > native_period {
                if sample.timestamp_seconds < next {
                    continue;
                }
                let period = subscriber.period.as_secs_f64();
                let elapsed_periods = ((sample.timestamp_seconds - next) / period).floor();
                subscriber.next_sample = Some(next + (elapsed_periods + 1.0) * period);
            }
            let _ = subscriber.samples.send(Some(Ok(sample)));
        }
    }
}
