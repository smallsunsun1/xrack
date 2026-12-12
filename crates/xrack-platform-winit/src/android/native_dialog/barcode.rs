use super::ActivePanel;
use crate::{
    BarcodeFormat, DecodedBarcode,
    android::directory::with_activity,
    barcode::{ScanRequest, ScanResult},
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
static PENDING: LazyLock<Mutex<HashMap<i64, oneshot::Sender<ScanResult>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) async fn scan_barcode(mut request: ScanRequest, app: AndroidApp) {
    let result = scan(&app, &mut request).await;
    let _ = request.reply.send(result);
}

async fn scan(app: &AndroidApp, request: &mut ScanRequest) -> ScanResult {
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
    with_activity(app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: The callback has the declared instance JNI layout in XRackActivity.
        let callback = unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("finishXrackBarcode"),
                jni_str!("(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                finish as *mut std::ffi::c_void,
            )
        };
        // SAFETY: finish matches the descriptor and is valid for the lifetime of the Activity.
        unsafe { env.register_native_methods(&class, &[callback])? };
        env.call_method(
            activity,
            jni_str!("showXrackBarcodeScanner"),
            jni_sig!("(J)V"),
            &[JValue::Long(token)],
        )?;
        Ok(())
    })?;
    match until_canceled(request.reply.closed(), receive).await {
        Some(result) => result.map_err(|_| "The Android barcode scanner closed.".to_owned())?,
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
                    jni_str!("cancelXrackBarcodeScanner"),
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
    format: JString<'local>,
    text: JString<'local>,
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
            let result = if !error.is_null() {
                Err(read(&error).unwrap_or_else(|error| error))
            } else if text.is_null() {
                Ok(None)
            } else {
                read(&format).and_then(|format| {
                    let format = BarcodeFormat::from_wire(&format)
                        .ok_or("Android returned an unknown barcode format.")?;
                    read(&text).map(|text| Some(DecodedBarcode { format, text }))
                })
            };
            let _ = reply.send(result);
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
    }
}
