use super::directory::with_activity;
use crate::{
    LocationAuthorization, LocationFix,
    location::{LocationSample, LocationSink},
};
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JString, JValue},
};
use std::{
    collections::HashMap,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};
use tokio::sync::oneshot;

enum Reply {
    Fix(oneshot::Sender<LocationSample>),
    Watch {
        updates: LocationSink,
        finished: oneshot::Sender<String>,
    },
}
static NEXT_REQUEST: AtomicI64 = AtomicI64::new(1);
static PENDING: LazyLock<Mutex<HashMap<i64, Reply>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn authorization(app: &AndroidApp) -> Result<LocationAuthorization, String> {
    use super::native_dialog::runtime_permission_status;
    if runtime_permission_status(app, "android.permission.ACCESS_FINE_LOCATION")? == 1 {
        return Ok(LocationAuthorization::Precise);
    }
    let coarse = "android.permission.ACCESS_COARSE_LOCATION";
    match runtime_permission_status(app, coarse)? {
        1 => Ok(LocationAuthorization::Approximate),
        0 | 2 => Ok(LocationAuthorization::Denied),
        _ => Err(format!(
            "Declare {coarse} in the application's AndroidManifest.xml."
        )),
    }
}

pub(crate) async fn current(app: AndroidApp) -> Result<LocationFix, String> {
    let (send, receive) = oneshot::channel();
    let _request = begin(&app, None, Reply::Fix(send))?;
    receive
        .await
        .map_err(|_| "Android did not return a location.")?
}

pub(crate) async fn watch(
    app: AndroidApp,
    distance: f32,
    updates: LocationSink,
) -> Result<(), String> {
    let (finished, end) = oneshot::channel();
    let _request = begin(&app, Some(distance), Reply::Watch { updates, finished })?;
    Err(end
        .await
        .map_err(|_| "Android ended the location subscription.")?)
}

fn begin(app: &AndroidApp, distance: Option<f32>, reply: Reply) -> Result<Pending<'_>, String> {
    let token = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    PENDING
        .lock()
        .map_err(|error| error.to_string())?
        .insert(token, reply);
    let request = Pending { app, token };
    with_activity(app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: XRackActivity declares the callback with the same JNI signature.
        let method = unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("finishXrackLocation"),
                jni_str!("(JDDDJLjava/lang/String;)V"),
                finish as *mut std::ffi::c_void,
            )
        };
        // SAFETY: The function is an instance JNI callback for this Activity class.
        unsafe { env.register_native_methods(&class, &[method])? };
        env.call_method(
            activity,
            jni_str!("requestXrackLocation"),
            jni_sig!("(JZF)V"),
            &[
                JValue::Long(token),
                JValue::Bool(distance.is_some()),
                JValue::Float(distance.unwrap_or_default()),
            ],
        )?
        .v()
    })?;
    Ok(request)
}

struct Pending<'a> {
    app: &'a AndroidApp,
    token: i64,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Ok(mut replies) = PENDING.lock() {
            replies.remove(&self.token);
        }
        let _ = with_activity(self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("cancelXrackLocation"),
                jni_sig!("(J)V"),
                &[JValue::Long(self.token)],
            )?
            .v()
        });
    }
}

extern "system" fn finish<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    latitude: f64,
    longitude: f64,
    accuracy: f64,
    timestamp_ms: i64,
    error: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let result = if error.is_null() {
            let measured_at = u64::try_from(timestamp_ms)
                .ok()
                .and_then(|time| UNIX_EPOCH.checked_add(Duration::from_millis(time)));
            match measured_at {
                Some(time) => LocationFix::new(latitude, longitude, accuracy, time),
                None => Err("Android returned an invalid location timestamp.".into()),
            }
        } else {
            Err(error
                .try_to_string(env)
                .unwrap_or_else(|error| error.to_string()))
        };
        let Ok(mut replies) = PENDING.lock() else {
            return Ok(());
        };
        if let (Some(Reply::Watch { updates, .. }), Ok(fix)) = (replies.get(&token), &result) {
            let updates = updates.clone();
            drop(replies);
            let _ = updates.send(Some(Ok(*fix)));
            return Ok(());
        }
        let reply = replies.remove(&token);
        drop(replies);
        match reply {
            Some(Reply::Fix(send)) => {
                let _ = send.send(result);
            }
            Some(Reply::Watch { finished, .. }) => {
                if let Err(error) = result {
                    let _ = finished.send(error);
                }
            }
            None => {}
        }
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
