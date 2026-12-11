use super::ActivePanel;
use crate::{
    ContactField, SelectedContact,
    android::directory::with_activity,
    contact_selection::{Request, Selection},
    native_dialog::until_canceled,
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

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static PENDING: LazyLock<Mutex<HashMap<i64, oneshot::Sender<Selection>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) async fn select_contact(mut request: Request, app: AndroidApp) {
    let selection = pick(&app, &mut request).await;
    let _ = request.reply.send(selection);
}

async fn pick(app: &AndroidApp, request: &mut Request) -> Selection {
    if request.reply.is_closed() {
        return Ok(None);
    }
    let _dialog = ActivePanel::begin(app)?;
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let (send, receive) = oneshot::channel();
    PENDING
        .lock()
        .map_err(|error| error.to_string())?
        .insert(token, send);
    let _pending = Pending { app, token };
    let field = match request.field {
        ContactField::Phone => 0,
        ContactField::Email => 1,
    };
    with_activity(app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: The callback uses the instance JNI ABI and signature declared in XRackActivity.
        let callback = unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("finishXrackContact"),
                jni_str!("(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                finish as *mut std::ffi::c_void,
            )
        };
        // SAFETY: The callback points to a function that matches this static descriptor.
        unsafe { env.register_native_methods(&class, &[callback])? };
        env.call_method(
            activity,
            jni_str!("showXrackContactPicker"),
            jni_sig!("(JI)V"),
            &[JValue::Long(token), JValue::Int(field)],
        )?;
        Ok(())
    })?;
    match until_canceled(request.reply.closed(), receive).await {
        Some(result) => result.map_err(|_| "The Android contact picker closed.".to_owned())?,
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
                    jni_str!("cancelXrackContactPicker"),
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
    name: JString<'local>,
    value: JString<'local>,
    error: JString<'local>,
) {
    let reply = PENDING
        .lock()
        .ok()
        .and_then(|mut pending| pending.remove(&token));
    if let Some(reply) = reply {
        env.with_env(|env| -> jni::errors::Result<()> {
            let read =
                |value: &JString<'_>| value.try_to_string(env).map_err(|error| error.to_string());
            let selection = if !error.is_null() {
                Err(read(&error).unwrap_or_else(|error| error))
            } else if value.is_null() {
                Ok(None)
            } else {
                read(&name).and_then(|name| {
                    read(&value).map(|value| Some(SelectedContact { name, value }))
                })
            };
            let _ = reply.send(selection);
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
    }
}
