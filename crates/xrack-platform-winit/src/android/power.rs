//! Bridge the shared Kotlin power monitor into the Rust watch channel.

use crate::{
    PowerStatus, ThermalState,
    power::{Sender, publish},
};
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JValue},
    refs::Global,
    sys::jboolean,
};
use std::{
    collections::HashMap,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static WATCHES: LazyLock<Mutex<HashMap<i64, Sender>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) struct Registration {
    app: AndroidApp,
    token: i64,
    monitor: Option<Global<JObject<'static>>>,
}

impl Registration {
    pub(crate) fn new(app: &AndroidApp, sender: Sender) -> Result<Self, String> {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        WATCHES
            .lock()
            .map_err(|error| error.to_string())?
            .insert(token, sender);
        let mut registration = Self {
            app: app.clone(),
            token,
            monitor: None,
        };
        let monitor = super::directory::with_activity(app, |env, activity| {
            let class = env.get_object_class(activity)?;
            // SAFETY: The callback implements XRackActivity's instance JNI method with this descriptor.
            let method = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("publishXrackPower"),
                    jni_str!("(JZI)V"),
                    publish_power as *mut std::ffi::c_void,
                )
            };
            // SAFETY: The descriptor and callback are static and use the declared ABI.
            unsafe { env.register_native_methods(&class, &[method])? };
            let monitor = env
                .call_method(
                    activity,
                    jni_str!("startXrackPowerWatch"),
                    jni_sig!("(J)Ldev/xrack/platform/XRackPowerMonitor;"),
                    &[JValue::Long(token)],
                )?
                .l()?;
            env.new_global_ref(&monitor)
        })?;
        registration.monitor = Some(monitor);
        Ok(registration)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut watches) = WATCHES.lock() {
            watches.remove(&self.token);
        }
        if let Some(monitor) = self.monitor.take() {
            let _ = super::directory::with_activity(&self.app, |env, _| {
                env.call_method(&monitor, jni_str!("close"), jni_sig!("()V"), &[])?;
                Ok(())
            });
        }
    }
}

extern "system" fn publish_power<'local>(
    _env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    low_power_mode: jboolean,
    thermal: i32,
) {
    let sender = WATCHES
        .lock()
        .ok()
        .and_then(|watches| watches.get(&token).cloned());
    if let Some(sender) = sender {
        publish(
            &sender,
            PowerStatus {
                low_power_mode,
                thermal_state: match thermal {
                    0 => Some(ThermalState::Nominal),
                    1 => Some(ThermalState::Fair),
                    2 => Some(ThermalState::Serious),
                    3 => Some(ThermalState::Critical),
                    _ => None,
                },
            },
        );
    }
}
