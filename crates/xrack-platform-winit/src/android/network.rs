//! Bridge the Kotlin default network monitor into the Rust watch channel.

use crate::{NetworkAvailability, NetworkStatus, network::publish};
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JValue},
    refs::Global,
};
use std::{
    collections::HashMap,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};
use tokio::sync::watch;

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static MONITORS: LazyLock<Mutex<HashMap<i64, watch::Sender<NetworkStatus>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) struct Registration {
    app: AndroidApp,
    token: i64,
    monitor: Option<Global<JObject<'static>>>,
}

impl Registration {
    pub(crate) fn new(
        app: &AndroidApp,
        sender: watch::Sender<NetworkStatus>,
    ) -> Result<Self, String> {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        MONITORS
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
            // SAFETY: The callback has the instance method ABI and signature declared in XRackActivity.
            let method = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("publishXrackNetwork"),
                    jni_str!("(JII)V"),
                    publish_network as *mut std::ffi::c_void,
                )
            };
            // SAFETY: The method points to a static JNI callback with the descriptor above.
            unsafe { env.register_native_methods(&class, &[method])? };
            let monitor = env
                .call_method(
                    activity,
                    jni_str!("startXrackNetworkWatch"),
                    jni_sig!("(J)Ldev/xrack/platform/XRackNetworkMonitor;"),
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
        if let Ok(mut monitors) = MONITORS.lock() {
            monitors.remove(&self.token);
        }
        if let Some(monitor) = self.monitor.take() {
            let _ = super::directory::with_activity(&self.app, |env, _| {
                env.call_method(&monitor, jni_str!("close"), jni_sig!("()V"), &[])?;
                Ok(())
            });
        }
    }
}

extern "system" fn publish_network<'local>(
    _env: EnvUnowned<'local>,
    _activity: JObject<'local>,
    token: i64,
    availability: i32,
    metered: i32,
) {
    let sender = MONITORS
        .lock()
        .ok()
        .and_then(|monitors| monitors.get(&token).cloned());
    if let Some(sender) = sender {
        publish(
            &sender,
            NetworkStatus {
                availability: match availability {
                    1 => NetworkAvailability::Unavailable,
                    2 => NetworkAvailability::Available,
                    _ => NetworkAvailability::Unknown,
                },
                metered: match metered {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                },
                constrained: None,
            },
        );
    }
}
