//! Deliver foreground samples from the Activity's Kotlin sensor monitor.

use crate::{MotionSample, MotionSensor, motion::Samples};
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JString, JValue},
    refs::Global,
};
use std::{
    collections::HashMap,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static SUBSCRIPTIONS: LazyLock<Mutex<HashMap<i64, (MotionSensor, Samples)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) struct Registration {
    app: AndroidApp,
    token: i64,
    monitor: Option<Global<JObject<'static>>>,
}

impl Registration {
    pub(crate) fn new(
        app: &AndroidApp,
        sensor: MotionSensor,
        interval: Duration,
        samples: Samples,
    ) -> Result<Self, String> {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        SUBSCRIPTIONS
            .lock()
            .map_err(|error| error.to_string())?
            .insert(token, (sensor, samples));
        let mut registration = Self {
            app: app.clone(),
            token,
            monitor: None,
        };
        let kind = match sensor {
            MotionSensor::Accelerometer => 0,
            MotionSensor::Gyroscope => 1,
        };
        let monitor = super::directory::with_activity(app, |env, activity| {
            let class = env.get_object_class(activity)?;
            // SAFETY: Both functions use the instance JNI ABI and descriptors in XRackActivity.
            let methods = unsafe {
                [
                    NativeMethod::from_raw_parts(
                        jni_str!("publishXrackMotion"),
                        jni_str!("(JDDDD)V"),
                        publish_motion as *mut std::ffi::c_void,
                    ),
                    NativeMethod::from_raw_parts(
                        jni_str!("finishXrackMotion"),
                        jni_str!("(JLjava/lang/String;)V"),
                        finish_motion as *mut std::ffi::c_void,
                    ),
                ]
            };
            // SAFETY: The callbacks and their descriptors are kept alive for the class.
            unsafe { env.register_native_methods(&class, &methods)? };
            let monitor = env
                .call_method(
                    activity,
                    jni_str!("startXrackMotionWatch"),
                    jni_sig!("(JII)Ldev/xrack/platform/XRackMotionMonitor;"),
                    &[
                        JValue::Long(token),
                        JValue::Int(kind),
                        JValue::Int(interval.as_millis() as i32),
                    ],
                )?
                .l()?;
            if monitor.is_null() {
                return Ok(None);
            }
            env.new_global_ref(&monitor).map(Some)
        })?;
        registration.monitor =
            Some(monitor.ok_or_else(|| format!("The {sensor:?} is unavailable."))?);
        Ok(registration)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut subscriptions) = SUBSCRIPTIONS.lock() {
            subscriptions.remove(&self.token);
        }
        if let Some(monitor) = self.monitor.take() {
            let _ = super::directory::with_activity(&self.app, |env, _| {
                env.call_method(&monitor, jni_str!("close"), jni_sig!("()V"), &[])?;
                Ok(())
            });
        }
    }
}

extern "system" fn publish_motion<'local>(
    _env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    timestamp_seconds: f64,
    x: f64,
    y: f64,
    z: f64,
) {
    let subscription = SUBSCRIPTIONS
        .lock()
        .ok()
        .and_then(|subscriptions| subscriptions.get(&token).cloned());
    if let Some((sensor, samples)) = subscription
        && let Some(sample) = MotionSample::new(sensor, timestamp_seconds, [x, y, z])
    {
        let _ = samples.send(Some(Ok(sample)));
    }
}

extern "system" fn finish_motion<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    error: JString<'local>,
) {
    let subscription = SUBSCRIPTIONS
        .lock()
        .ok()
        .and_then(|mut subscriptions| subscriptions.remove(&token));
    if let Some((_, samples)) = subscription
        && !error.is_null()
    {
        env.with_env(|env| -> jni::errors::Result<()> {
            let detail = error
                .try_to_string(env)
                .unwrap_or_else(|error| error.to_string());
            let _ = samples.send(Some(Err(detail)));
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
    }
}
