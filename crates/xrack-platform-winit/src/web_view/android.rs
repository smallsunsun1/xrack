use super::{Bridge, Origin};
use crate::{Window, android::directory::with_activity};
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JString, JValue},
};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicI64, Ordering},
    },
};
use xrack_layout::Rect;

static VIEWS: Mutex<BTreeMap<i64, Bridge>> = Mutex::new(BTreeMap::new());

pub(super) struct NativeView {
    app: AndroidApp,
    bridge: Bridge,
    token: i64,
    placement: Option<[i32; 4]>,
}

impl NativeView {
    pub(super) fn new(window: &Window, url: &str, bridge: Bridge) -> Result<Self, String> {
        static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let app = window.android_app().clone();
        VIEWS
            .lock()
            .map_err(|_| "Android WebView registry is unavailable")?
            .insert(token, bridge.clone());
        let view = Self {
            app,
            bridge,
            token,
            placement: None,
        };
        with_activity(&view.app, |env, activity| {
            let class = env.get_object_class(activity)?;
            // XRackActivity.webViewEvent uses this instance JNI signature.
            let callback = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("webViewEvent"),
                    jni_str!("(JILjava/lang/String;)V"),
                    web_view_event as *mut std::ffi::c_void,
                )
            };
            unsafe { env.register_native_methods(&class, &[callback])? };
            let url = env.new_string(url)?;
            let origin =
                env.new_string(view.bridge.origin().map(Origin::url).unwrap_or_default())?;
            env.call_method(
                activity,
                jni_str!("mountWebView"),
                jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"),
                &[
                    JValue::Long(token),
                    JValue::Object(url.as_ref()),
                    JValue::Object(origin.as_ref()),
                ],
            )?;
            Ok(())
        })?;
        Ok(view)
    }

    pub(super) fn navigate(&self, url: &str) -> Result<(), String> {
        with_activity(&self.app, |env, activity| {
            let url = env.new_string(url)?;
            env.call_method(
                activity,
                jni_str!("navigateWebView"),
                jni_sig!("(JLjava/lang/String;)V"),
                &[JValue::Long(self.token), JValue::Object(url.as_ref())],
            )?;
            Ok(())
        })
    }

    pub(super) fn evaluate(&self, script: &str) -> Result<(), String> {
        with_activity(&self.app, |env, activity| {
            let script = env.new_string(script)?;
            env.call_method(
                activity,
                jni_str!("evaluateWebView"),
                jni_sig!("(JLjava/lang/String;)V"),
                &[JValue::Long(self.token), JValue::Object(script.as_ref())],
            )?;
            Ok(())
        })
    }

    pub(super) fn place(&mut self, bounds: Option<Rect>, scale: f64) -> Result<bool, String> {
        let placement = bounds.map(|rect| super::pixel_bounds(rect, scale));
        if self.placement != placement {
            let [x, y, width, height] = placement.unwrap_or_default();
            with_activity(&self.app, |env, activity| {
                env.call_method(
                    activity,
                    jni_str!("placeWebView"),
                    jni_sig!("(JIIIIZ)V"),
                    &[
                        JValue::Long(self.token),
                        JValue::Int(x),
                        JValue::Int(y),
                        JValue::Int(width),
                        JValue::Int(height),
                        JValue::Bool(placement.is_some()),
                    ],
                )?;
                Ok(())
            })?;
            self.placement = placement;
        }
        Ok(placement.is_some())
    }
}

impl Drop for NativeView {
    fn drop(&mut self) {
        if let Ok(mut views) = VIEWS.lock() {
            views.remove(&self.token);
        }
        let _ = with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("unmountWebView"),
                jni_sig!("(J)V"),
                &[JValue::Long(self.token)],
            )?;
            Ok(())
        });
    }
}

extern "system" fn web_view_event<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    kind: i32,
    text: JString<'local>,
) {
    let result = env.with_env(|env| -> jni::errors::Result<()> {
        let Some(view) = VIEWS
            .lock()
            .ok()
            .and_then(|views| views.get(&token).cloned())
        else {
            return Ok(());
        };
        match kind {
            0 => view.mounted(),
            1 => view.fail(text.try_to_string(env)?),
            2 if let Some(origin) = view.origin() => view.receive(origin, text.try_to_string(env)?),
            3 => view.close(),
            _ => {}
        }
        Ok(())
    });
    let _ = result.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
