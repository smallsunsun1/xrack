//! Copy grants from content providers on the application document worker.

use crate::open_documents::{self, Documents, OpenedDocuments};
use android_activity::AndroidApp;
use jni::{
    jni_sig, jni_str,
    objects::{JObjectArray, JString, JValue},
};
use std::path::PathBuf;

pub(crate) fn copy(
    app: &AndroidApp,
    intent: &Documents,
    limit: u64,
) -> Result<OpenedDocuments, String> {
    let cache = super::directory::application_cache_dir(app)?;
    let directory = open_documents::staging(&cache)?;
    let path = directory
        .path()
        .to_str()
        .ok_or("The document cache path is not UTF-8.")?;
    let limit = i64::try_from(limit).map_err(|_| "The document byte limit is out of range.")?;
    let (paths, shared_text) = super::directory::with_activity(app, |env, activity| {
        let path = env.new_string(path)?;
        let result = env
            .call_method(
                activity,
                jni_str!("copyXrackOpenedContent"),
                jni_sig!("(Landroid/content/Intent;Ljava/lang/String;J)[Ljava/lang/String;"),
                &[
                    JValue::Object(intent),
                    JValue::Object(&path),
                    JValue::Long(limit),
                ],
            )?
            .l()?;
        let strings = env.cast_local::<JObjectArray<JString>>(result)?;
        let slots = strings.len(env)? as usize;
        let text = strings.get_element(env, 0)?;
        let shared_text = if text.is_null() {
            None
        } else {
            Some(text.try_to_string(env)?)
        };
        let mut paths = Vec::with_capacity(slots.saturating_sub(1));
        for index in 1..slots {
            let path = strings.get_element(env, index)?.try_to_string(env)?;
            paths.push(PathBuf::from(path));
        }
        Ok((paths, shared_text))
    })?;
    Ok(OpenedDocuments::new(directory, paths, shared_text))
}

pub(crate) fn save(
    app: &AndroidApp,
    intent: &Documents,
    limit: u64,
) -> Result<crate::ReceivedShare, String> {
    let root = app
        .internal_data_path()
        .ok_or("Android application storage is unavailable")?;
    let limit = i64::try_from(limit).map_err(|_| "The document byte limit is out of range.")?;
    let id = super::directory::with_activity(app, |env, activity| {
        let result = env
            .call_method(
                activity,
                jni_str!("saveXrackOpenedContent"),
                jni_sig!("(Landroid/content/Intent;J)Ljava/lang/String;"),
                &[JValue::Object(intent), JValue::Long(limit)],
            )?
            .l()?;
        env.cast_local::<JString>(result)?.try_to_string(env)
    })?;
    crate::ShareInbox::in_container(&root)
        .delivery(&id)
        .map_err(|error| error.to_string())
}
