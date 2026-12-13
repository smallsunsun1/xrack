use super::host::EventLoopProxy;
use crate::desktop::DesktopEvent;
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JString, JValue},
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

pub(crate) fn first_frame_submitted(app: &AndroidApp) {
    if let Err(error) = super::directory::with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("xrackFrameSubmitted"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    }) {
        eprintln!("XRack frame notification failed: {error}");
    }
}

pub(crate) fn preferred_locale_tags(app: &AndroidApp) -> Result<String, String> {
    super::directory::with_activity(app, |env, activity| {
        let tags = env
            .call_method(
                activity,
                jni_str!("xrackPreferredLocaleTags"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        env.cast_local::<JString>(tags)?.try_to_string(env)
    })
}

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static HOSTS: LazyLock<Mutex<HashMap<i64, EventLoopProxy<DesktopEvent>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Lives for the Activity's event loop, including times without a render surface.
pub(crate) struct Registration {
    app: AndroidApp,
    token: i64,
}

impl Registration {
    pub(crate) fn new(
        app: AndroidApp,
        proxy: EventLoopProxy<DesktopEvent>,
        documents: bool,
    ) -> Result<Self, String> {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        HOSTS
            .lock()
            .map_err(|error| error.to_string())?
            .insert(token, proxy);
        let registration = Self { app, token };
        registration.call_activity(Some(documents))?;
        Ok(registration)
    }

    fn call_activity(&self, mount: Option<bool>) -> Result<(), String> {
        // SAFETY: AndroidApp keeps the VM and global Activity reference alive.
        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr().cast()) };
        let raw = self.app.activity_as_ptr().cast();
        vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<()> {
            // SAFETY: Borrow the retained Activity reference for this JNI frame.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            if let Some(documents) = mount {
                let class = env.get_object_class(&activity)?;
                // SAFETY: The callback matches the instance method on XRackActivity.
                let callback = unsafe {
                    NativeMethod::from_raw_parts(
                        jni_str!("openUrl"),
                        jni_str!("(JLjava/lang/String;)Z"),
                        open_url as *mut std::ffi::c_void,
                    )
                };
                // SAFETY: This instance callback matches XRackActivity's Intent descriptor.
                let open_documents = unsafe {
                    NativeMethod::from_raw_parts(
                        jni_str!("openDocuments"),
                        jni_str!("(JLandroid/content/Intent;)Z"),
                        open_documents as *mut std::ffi::c_void,
                    )
                };
                // SAFETY: The callback matches XRackActivity's private instance method.
                let trim = unsafe {
                    NativeMethod::from_raw_parts(
                        jni_str!("trimXrackRenderCaches"),
                        jni_str!("(J)V"),
                        trim_render_caches as *mut std::ffi::c_void,
                    )
                };
                // SAFETY: The callbacks use the declared descriptors.
                unsafe { env.register_native_methods(&class, &[callback, open_documents, trim])? };
                env.call_method(
                    activity,
                    jni_str!("mountApplicationEvents"),
                    jni_sig!("(JZ)V"),
                    &[JValue::Long(self.token), JValue::Bool(documents)],
                )?;
            } else {
                env.call_method(
                    activity,
                    jni_str!("unmountApplicationEvents"),
                    jni_sig!("(J)V"),
                    &[JValue::Long(self.token)],
                )?;
            }
            Ok(())
        })
        .map_err(|error| error.to_string())
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut hosts) = HOSTS.lock() {
            hosts.remove(&self.token);
        }
        let _ = self.call_activity(None);
    }
}

extern "system" fn trim_render_caches(_: EnvUnowned<'_>, _: JObject<'_>, token: i64) {
    let host = HOSTS
        .lock()
        .ok()
        .and_then(|hosts| hosts.get(&token).cloned());
    if let Some(host) = host {
        let _ = host.send_event(DesktopEvent::TrimRenderCaches);
    }
}

extern "system" fn open_url<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    url: JString<'local>,
) -> jboolean {
    let host = HOSTS
        .lock()
        .ok()
        .and_then(|hosts| hosts.get(&token).cloned());
    let Some(host) = host else { return false };
    let jni::Outcome::Ok(url) = env.with_env(|env| url.try_to_string(env)).into_outcome() else {
        return false;
    };
    host.send_event(DesktopEvent::OpenUrl(url)).is_ok()
}

extern "system" fn open_documents<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    intent: JObject<'local>,
) -> jboolean {
    let host = HOSTS
        .lock()
        .ok()
        .and_then(|hosts| hosts.get(&token).cloned());
    let Some(host) = host else { return false };
    let jni::Outcome::Ok(intent) = env
        .with_env(|env| env.new_global_ref(&intent))
        .into_outcome()
    else {
        return false;
    };
    host.send_event(DesktopEvent::OpenDocuments(intent)).is_ok()
}
