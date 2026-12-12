use super::ActivePanel;
use crate::{
    android::directory::with_activity, calendar_selection::Request, native_dialog::until_canceled,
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
};
use tokio::sync::oneshot;

type Selection = Result<Option<i32>, String>;
static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static PENDING: LazyLock<Mutex<HashMap<i64, oneshot::Sender<Selection>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) async fn select_date_time(mut request: Request, app: AndroidApp) {
    let result = pick(&app, &mut request).await;
    let _ = request.reply.send(result);
}

async fn pick(app: &AndroidApp, request: &mut Request) -> Selection {
    if request.reply.is_closed() {
        return Ok(None);
    }
    let _presenting = ActivePanel::begin(app)?;
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let (send, receive) = oneshot::channel();
    PENDING
        .lock()
        .map_err(|error| error.to_string())?
        .insert(token, send);
    let _pending = Pending { app, token };
    let picker = request.picker;
    with_activity(app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: The callback has the instance JNI ABI declared in XRackActivity.
        let callback = unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("finishXrackDateTime"),
                jni_str!("(JILjava/lang/String;)V"),
                finish as *mut std::ffi::c_void,
            )
        };
        // SAFETY: The callback matches the name and descriptor registered here.
        unsafe { env.register_native_methods(&class, &[callback])? };
        env.call_method(
            activity,
            jni_str!("showXrackDateTimePicker"),
            jni_sig!("(JIIII)V"),
            &[
                JValue::Long(token),
                JValue::Int(picker.mode),
                JValue::Int(picker.initial),
                JValue::Int(picker.minimum),
                JValue::Int(picker.maximum),
            ],
        )?;
        Ok(())
    })?;
    match until_canceled(request.reply.closed(), receive).await {
        Some(result) => {
            result.map_err(|_| "The Android date and time picker closed.".to_owned())?
        }
        None => Ok(None),
    }
}

struct Pending<'a> {
    app: &'a AndroidApp,
    token: i64,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let removed = PENDING
            .lock()
            .ok()
            .and_then(|mut pending| pending.remove(&self.token));
        if removed.is_some() {
            let _ = with_activity(self.app, |env, activity| {
                env.call_method(
                    activity,
                    jni_str!("cancelXrackDateTimePicker"),
                    jni_sig!("(J)V"),
                    &[JValue::Long(self.token)],
                )?;
                Ok(())
            });
        }
    }
}

extern "system" fn finish<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    value: i32,
    error: JString<'local>,
) {
    let reply = PENDING
        .lock()
        .ok()
        .and_then(|mut pending| pending.remove(&token));
    if let Some(reply) = reply {
        env.with_env(|env| -> jni::errors::Result<()> {
            let result = if error.is_null() {
                Ok((value >= 0).then_some(value))
            } else {
                Err(error
                    .try_to_string(env)
                    .unwrap_or_else(|error| error.to_string()))
            };
            let _ = reply.send(result);
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
    }
}
