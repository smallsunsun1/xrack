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
    let paths = super::directory::with_activity(app, |env, activity| {
        let path = env.new_string(path)?;
        let result = env
            .call_method(
                activity,
                jni_str!("copyXrackOpenedDocuments"),
                jni_sig!("(Landroid/content/Intent;Ljava/lang/String;J)[Ljava/lang/String;"),
                &[
                    JValue::Object(intent),
                    JValue::Object(&path),
                    JValue::Long(limit),
                ],
            )?
            .l()?;
        let strings = env.cast_local::<JObjectArray<JString>>(result)?;
        let mut paths = Vec::with_capacity(strings.len(env)? as usize);
        for index in 0..strings.len(env)? {
            let path = strings.get_element(env, index)?.try_to_string(env)?;
            paths.push(PathBuf::from(path));
        }
        Ok(paths)
    })?;
    Ok(OpenedDocuments::new(directory, paths))
}
