use crate::{
    Window,
    android::directory::with_activity,
    file_drag::{FileDragStatus, Port, Source},
};
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString, JValue},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use xrack_layout::Rect;

static SOURCES: Mutex<BTreeMap<i64, Arc<Port>>> = Mutex::new(BTreeMap::new());

pub(crate) struct NativeFileDrag {
    app: AndroidApp,
    token: i64,
    bounds: Option<[i32; 4]>,
}

impl NativeFileDrag {
    pub(crate) fn new(window: &Window, source: &Source) -> Result<Self, String> {
        let app = window.android_app().clone();
        let token = source.port.id as i64;
        let limit = i64::try_from(source.max_total_bytes)
            .map_err(|_| "The Android drag byte limit is out of range.")?;
        SOURCES
            .lock()
            .map_err(|_| "The Android file drag registry is unavailable.")?
            .insert(token, source.port.clone());
        let drag = Self {
            app,
            token,
            bounds: None,
        };
        with_activity(&drag.app, |env, activity| {
            let class = env.get_object_class(activity)?;
            // SAFETY: XRackActivity declares this instance native with the same descriptor.
            let prepared = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("fileDragPrepared"),
                    jni_str!("(JLjava/lang/String;)V"),
                    file_drag_prepared as *mut std::ffi::c_void,
                )
            };
            unsafe { env.register_native_methods(&class, &[prepared])? };
            let paths = JObjectArray::<JString>::new(env, source.paths.len(), JString::null())?;
            for (index, path) in source.paths.iter().enumerate() {
                let path = env.new_string(path.to_string_lossy())?;
                paths.set_element(env, index, &path)?;
                env.delete_local_ref(path);
            }
            env.call_method(
                activity,
                jni_str!("mountFileDrag"),
                jni_sig!("(J[Ljava/lang/String;J)V"),
                &[
                    JValue::Long(token),
                    JValue::Object(paths.as_ref()),
                    JValue::Long(limit),
                ],
            )?;
            Ok(())
        })?;
        Ok(drag)
    }

    pub(crate) fn place(&mut self, bounds: Option<Rect>, scale: f64) -> Result<(), String> {
        let next = bounds.map(|rect| crate::web_view::pixel_bounds(rect, scale));
        if self.bounds == next {
            return Ok(());
        }
        let [x, y, width, height] = next.unwrap_or_default();
        with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("placeFileDrag"),
                jni_sig!("(JIIIIZ)V"),
                &[
                    JValue::Long(self.token),
                    JValue::Int(x),
                    JValue::Int(y),
                    JValue::Int(width),
                    JValue::Int(height),
                    JValue::Bool(next.is_some()),
                ],
            )?;
            Ok(())
        })?;
        self.bounds = next;
        Ok(())
    }

    pub(crate) fn begin(&self) -> Result<(), String> {
        with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("beginFileDrag"),
                jni_sig!("(J)V"),
                &[JValue::Long(self.token)],
            )?;
            Ok(())
        })
    }
}

impl Drop for NativeFileDrag {
    fn drop(&mut self) {
        if let Ok(mut sources) = SOURCES.lock() {
            sources.remove(&self.token);
        }
        let _ = with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("unmountFileDrag"),
                jni_sig!("(J)V"),
                &[JValue::Long(self.token)],
            )?;
            Ok(())
        });
    }
}

extern "system" fn file_drag_prepared(
    mut env: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    error: JString<'_>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let Some(port) = SOURCES
            .lock()
            .ok()
            .and_then(|sources| sources.get(&token).cloned())
        else {
            return Ok(());
        };
        let status = if error.is_null() {
            FileDragStatus::Ready
        } else {
            FileDragStatus::Failed(error.try_to_string(env)?)
        };
        port.update(status);
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
