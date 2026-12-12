use crate::downloads::{DownloadStatus, status_from_native};
use android_activity::AndroidApp;
use jni::{
    jni_sig, jni_str,
    objects::{JLongArray, JString, JValue},
};
use std::{io, path::PathBuf};
use tokio::sync::oneshot;

pub(crate) async fn enqueue(
    app: AndroidApp,
    url: String,
    title: Option<String>,
) -> Result<String, String> {
    let (reply, result) = oneshot::channel();
    let (accepted, receipt) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("xrack-download-enqueue".into())
        .spawn(move || {
            let enqueued = super::directory::with_activity(&app, |env, activity| {
                let url = env.new_string(url)?;
                let title = title.map(|text| env.new_string(text)).transpose()?;
                env.call_method(
                    activity,
                    jni_str!("enqueueXrackDownload"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)J"),
                    &[
                        JValue::Object(url.as_ref()),
                        JValue::Object(title.as_ref().unwrap_or(&JString::null()).as_ref()),
                    ],
                )?
                .j()
            });
            let id = enqueued.as_ref().ok().copied();
            if reply.send(enqueued).is_ok() && receipt.recv().is_ok() {
                return;
            }
            if let Some(id) = id {
                // The UI future was dropped before the ID could be saved.
                let _ = remove_on_worker(&app, id);
            }
        })
        .map_err(|error| error.to_string())?;
    let id = result
        .await
        .map_err(|_| "The Android download worker stopped.")?;
    let _ = accepted.send(());
    id.map(|id| id.to_string())
}

pub(crate) async fn status(app: AndroidApp, id: &str) -> Result<Option<DownloadStatus>, String> {
    let id = parse_id(id)?;
    crate::native_dialog::file_worker(move || {
        super::directory::with_activity(&app, |env, activity| {
            let fields = JLongArray::new(env, 4)?;
            let result = env
                .call_method(
                    activity,
                    jni_str!("queryXrackDownload"),
                    jni_sig!("(J[J)Ljava/lang/String;"),
                    &[JValue::Long(id), JValue::Object(fields.as_ref())],
                )?
                .l()?;
            let path = if result.is_null() {
                None
            } else {
                Some(PathBuf::from(
                    env.cast_local::<JString>(result)?.try_to_string(env)?,
                ))
            };
            let mut snapshot = [0; 4];
            fields.get_region(env, 0, &mut snapshot)?;
            let [state, received, total, error] = snapshot;
            Ok(status_from_native(
                state as i32,
                received,
                total,
                error,
                path,
            ))
        })
        .map_err(io::Error::other)
    })
    .await
    .map_err(|error| error.to_string())
}

pub(crate) async fn remove(app: AndroidApp, id: &str) -> Result<bool, String> {
    let id = parse_id(id)?;
    crate::native_dialog::file_worker(move || remove_on_worker(&app, id).map_err(io::Error::other))
        .await
        .map_err(|error| error.to_string())
}

fn parse_id(id: &str) -> Result<i64, String> {
    id.parse::<i64>()
        .ok()
        .filter(|id| *id >= 0)
        .ok_or_else(|| "Invalid Android download identifier.".into())
}

fn remove_on_worker(app: &AndroidApp, id: i64) -> Result<bool, String> {
    super::directory::with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("removeXrackDownload"),
            jni_sig!("(J)Z"),
            &[JValue::Long(id)],
        )?
        .z()
    })
}
