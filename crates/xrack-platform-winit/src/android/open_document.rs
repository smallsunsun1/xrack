use android_activity::AndroidApp;
use jni::{
    jni_sig, jni_str,
    objects::{JByteArray, JString, JValue},
};

use super::directory::with_activity;

/// A document selected for in-place access with Android's Storage Access Framework.
/// Read, write and bookmark operations may block on the provider.
#[derive(Clone)]
pub struct MobileDocument {
    app: AndroidApp,
    uri: String,
    name: String,
    writable: bool,
}

impl MobileDocument {
    pub(crate) fn selected(app: AndroidApp, uri: String, writable: bool) -> Result<Self, String> {
        Self::open(app, uri, writable, false)
    }

    pub(crate) fn restore(app: AndroidApp, data: &[u8], writable: bool) -> Result<Self, String> {
        let uri = std::str::from_utf8(data).map_err(|_| "Invalid Android document bookmark.")?;
        Self::open(app, uri.to_owned(), writable, true)
    }

    fn open(app: AndroidApp, uri: String, writable: bool, persisted: bool) -> Result<Self, String> {
        let name = with_activity(&app, |env, activity| {
            let location = env.new_string(&uri)?;
            let name = env
                .call_method(
                    activity,
                    jni_str!("describeOpenDocument"),
                    jni_sig!("(Ljava/lang/String;ZZ)Ljava/lang/String;"),
                    &[
                        JValue::Object(location.as_ref()),
                        JValue::Bool(writable),
                        JValue::Bool(persisted),
                    ],
                )?
                .l()?;
            env.cast_local::<JString>(name)?.try_to_string(env)
        })?;
        Ok(Self {
            app,
            uri,
            name,
            writable,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_writable(&self) -> bool {
        self.writable
    }

    /// Read the current provider content up to the specified byte limit.
    pub fn read(&self, max_bytes: usize) -> Result<Vec<u8>, String> {
        let max_bytes =
            i32::try_from(max_bytes).map_err(|_| "Android document limit is too large.")?;
        with_activity(&self.app, |env, activity| {
            let uri = env.new_string(&self.uri)?;
            let bytes = env
                .call_method(
                    activity,
                    jni_str!("readOpenDocument"),
                    jni_sig!("(Ljava/lang/String;I)[B"),
                    &[JValue::Object(uri.as_ref()), JValue::Int(max_bytes)],
                )?
                .l()?;
            let bytes = env.cast_local::<JByteArray>(bytes)?;
            env.convert_byte_array(&bytes)
        })
    }

    /// Replace the original document through its provider.
    pub fn replace(&self, contents: &[u8]) -> Result<(), String> {
        if !self.writable {
            return Err("This handle was opened for reading.".into());
        }
        i32::try_from(contents.len()).map_err(|_| "Android document payload is too large.")?;
        with_activity(&self.app, |env, activity| {
            let uri = env.new_string(&self.uri)?;
            let payload = env.byte_array_from_slice(contents)?;
            env.call_method(
                activity,
                jni_str!("replaceOpenDocument"),
                jni_sig!("(Ljava/lang/String;[B)V"),
                &[
                    JValue::Object(uri.as_ref()),
                    JValue::Object(payload.as_ref()),
                ],
            )?;
            Ok(())
        })
    }

    /// Keep the selected grant across app launches. Store the result in private app data.
    pub fn bookmark_data(&self) -> Result<Vec<u8>, String> {
        with_activity(&self.app, |env, activity| {
            let uri = env.new_string(&self.uri)?;
            env.call_method(
                activity,
                jni_str!("retainOpenDocument"),
                jni_sig!("(Ljava/lang/String;Z)V"),
                &[JValue::Object(uri.as_ref()), JValue::Bool(self.writable)],
            )?;
            Ok(())
        })?;
        Ok(self.uri.as_bytes().to_vec())
    }

    pub(crate) fn forget(app: &AndroidApp, data: &[u8]) -> Result<(), String> {
        let uri = std::str::from_utf8(data).map_err(|_| "Invalid Android document bookmark.")?;
        with_activity(app, |env, activity| {
            let uri = env.new_string(uri)?;
            env.call_method(
                activity,
                jni_str!("forgetOpenDocument"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(uri.as_ref())],
            )?;
            Ok(())
        })
    }
}
