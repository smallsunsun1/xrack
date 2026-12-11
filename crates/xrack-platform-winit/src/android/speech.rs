use crate::{SpeechOptions, SpeechOutcome, android::directory::with_activity};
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

type Reply = Result<SpeechOutcome, String>;
static NEXT: AtomicI64 = AtomicI64::new(1);
static PENDING: LazyLock<Mutex<HashMap<i64, oneshot::Sender<Reply>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) async fn speak(app: &AndroidApp, text: &str, options: &SpeechOptions) -> Reply {
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    let (send, receive) = oneshot::channel();
    PENDING
        .lock()
        .map_err(|error| error.to_string())?
        .insert(token, send);
    let _pending = Pending { app, token };
    with_activity(app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: The instance callback matches XRackActivity.finishXrackSpeech's JNI signature.
        let callback = unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("finishXrackSpeech"),
                jni_str!("(JZLjava/lang/String;)V"),
                finish as *mut std::ffi::c_void,
            )
        };
        // SAFETY: The callback above points to a function with this instance ABI.
        unsafe { env.register_native_methods(&class, &[callback])? };
        let text = env.new_string(text)?;
        let language = env.new_string(options.language.as_deref().unwrap_or_default().trim())?;
        env.call_method(
            activity,
            jni_str!("startXrackSpeech"),
            jni_sig!("(JLjava/lang/String;Ljava/lang/String;F)V"),
            &[
                JValue::Long(token),
                JValue::Object(text.as_ref()),
                JValue::Object(language.as_ref()),
                JValue::Float(options.rate),
            ],
        )?;
        Ok(())
    })?;
    receive
        .await
        .map_err(|_| "The speech engine closed.".to_owned())?
}

pub(crate) fn stop(app: &AndroidApp) -> Result<(), String> {
    cancel(app, 0)
}

fn cancel(app: &AndroidApp, token: i64) -> Result<(), String> {
    with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("stopXrackSpeech"),
            jni_sig!("(J)V"),
            &[JValue::Long(token)],
        )?;
        Ok(())
    })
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
            let _ = cancel(self.app, self.token);
        }
    }
}

extern "system" fn finish<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    completed: jni::sys::jboolean,
    error: JString<'local>,
) {
    let reply = PENDING
        .lock()
        .ok()
        .and_then(|mut pending| pending.remove(&token));
    if let Some(reply) = reply {
        env.with_env(|env| -> jni::errors::Result<()> {
            let result = if !error.is_null() {
                Err(error
                    .try_to_string(env)
                    .unwrap_or_else(|error| error.to_string()))
            } else if completed {
                Ok(SpeechOutcome::Completed)
            } else {
                Ok(SpeechOutcome::Stopped)
            };
            let _ = reply.send(result);
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
    }
}
