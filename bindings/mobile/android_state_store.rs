use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JByteArray, JObject, JString, JValue},
    sys::{jboolean, jbyteArray, jlong},
};
use std::{sync::Arc, time::Duration};
use xrack_platform_winit::{
    ApplicationStateStore, ApplicationStateWriter, StateWriteConflict, StateWriteOutcome,
};

use crate::android_view::jni_result;

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateWriter_nativeOpen<'local>(
    env: EnvUnowned<'local>,
    _: JObject<'local>,
    directory: JString<'local>,
    key: JString<'local>,
    interval_ms: jlong,
) -> jlong {
    open_writer(env, directory, key, None, interval_ms)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateWriter_nativeOpenGuarded<'local>(
    env: EnvUnowned<'local>,
    _: JObject<'local>,
    directory: JString<'local>,
    key: JString<'local>,
    expected: JByteArray<'local>,
    interval_ms: jlong,
) -> jlong {
    open_writer(env, directory, key, Some(expected), interval_ms)
}

fn open_writer<'local>(
    mut env: EnvUnowned<'local>,
    directory: JString<'local>,
    key: JString<'local>,
    expected: Option<JByteArray<'local>>,
    interval_ms: jlong,
) -> jlong {
    env.with_env(|env| -> jni::errors::Result<jlong> {
        let store = ApplicationStateStore::new(directory.try_to_string(env)?);
        let key = key.try_to_string(env)?;
        let delay = jni_result(env, u64::try_from(interval_ms).map_err(|e| e.to_string()))?;
        let interval = Duration::from_millis(delay);
        let result = match expected {
            Some(bytes) => {
                let base = (!bytes.is_null())
                    .then(|| env.convert_byte_array(&bytes))
                    .transpose()?;
                store.guarded_writer(&key, base, interval)
            }
            None => store.writer(&key, interval),
        };
        let writer = jni_result(env, result.map_err(|e| e.to_string()))?;
        Ok(Box::into_raw(Box::new(Arc::new(writer))) as jlong)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

fn writer(handle: jlong) -> Result<Arc<ApplicationStateWriter>, String> {
    // Kotlin synchronizes these calls with close(). Hold a separate strong
    // reference while delivering a superseded result, which can reenter Kotlin.
    unsafe { (handle as *const Arc<ApplicationStateWriter>).as_ref() }
        .cloned()
        .ok_or_else(|| "The XRack state writer is closed".into())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateWriter_nativeStage<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: jlong,
    state: JByteArray<'local>,
    callback: JObject<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let writer = jni_result(env, writer(handle))?;
        let bytes = if state.is_null() {
            None
        } else {
            Some(env.convert_byte_array(&state)?)
        };
        let vm = env.get_java_vm()?;
        let callback = env.new_global_ref(&callback)?;
        writer.stage_with_completion(bytes, move |result| {
            let delivery =
                vm.attach_current_thread_for_scope(move |env| -> jni::errors::Result<()> {
                    let (code, message) = match result {
                        Ok(StateWriteOutcome::Applied) => (1, JString::null()),
                        Ok(StateWriteOutcome::Superseded) => (0, JString::null()),
                        Err(error) if StateWriteConflict::is(&error) => (-2, JString::null()),
                        Err(error) => (-1, env.new_string(error.to_string())?),
                    };
                    env.call_method(
                        &callback,
                        jni_str!("finish"),
                        jni_sig!("(ILjava/lang/String;)V"),
                        &[JValue::Int(code), JValue::Object(message.as_ref())],
                    )?;
                    Ok(())
                });
            if let Err(error) = delivery {
                eprintln!("Could not deliver XRack state write result: {error}");
            }
        });
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateWriter_nativeFlush<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: jlong,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        jni_result(env, writer(handle))?.request_flush();
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateWriter_nativeClose(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    handle: jlong,
) {
    if handle != 0 {
        // The synchronized owner relinquishes this handle exactly once.
        unsafe { drop(Box::from_raw(handle as *mut Arc<ApplicationStateWriter>)) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateStore_nativeLoad<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    directory: JString<'local>,
    key: JString<'local>,
) -> jbyteArray {
    env.with_env(|env| -> jni::errors::Result<jbyteArray> {
        let store = ApplicationStateStore::new(directory.try_to_string(env)?);
        let key = key.try_to_string(env)?;
        let state = jni_result(env, store.load(&key).map_err(|error| error.to_string()))?;
        match state {
            Some(state) => Ok(env.byte_array_from_slice(&state)?.into_raw()),
            None => Ok(std::ptr::null_mut()),
        }
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateStore_nativeSave<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    directory: JString<'local>,
    key: JString<'local>,
    state: JByteArray<'local>,
) {
    env.with_env(|env| {
        let store = ApplicationStateStore::new(directory.try_to_string(env)?);
        let key = key.try_to_string(env)?;
        let state = env.convert_byte_array(&state)?;
        jni_result(
            env,
            store.save(&key, &state).map_err(|error| error.to_string()),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateStore_nativeCompareExchange<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    directory: JString<'local>,
    key: JString<'local>,
    expected: JByteArray<'local>,
    replacement: JByteArray<'local>,
) -> jboolean {
    env.with_env(|env| {
        let store = ApplicationStateStore::new(directory.try_to_string(env)?);
        let key = key.try_to_string(env)?;
        let expected = (!expected.is_null())
            .then(|| env.convert_byte_array(&expected))
            .transpose()?;
        let replacement = (!replacement.is_null())
            .then(|| env.convert_byte_array(&replacement))
            .transpose()?;
        jni_result(
            env,
            store
                .compare_exchange(&key, expected.as_deref(), replacement.as_deref())
                .map_err(|error| error.to_string()),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackStateStore_nativeRemove<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    directory: JString<'local>,
    key: JString<'local>,
) -> jboolean {
    env.with_env(|env| {
        let store = ApplicationStateStore::new(directory.try_to_string(env)?);
        let key = key.try_to_string(env)?;
        jni_result(env, store.remove(&key).map_err(|error| error.to_string()))
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}
