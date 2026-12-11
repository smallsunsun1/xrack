use jni::{
    EnvUnowned,
    objects::{JByteArray, JObject, JString},
    sys::{jboolean, jbyteArray},
};
use xrack_platform_winit::ApplicationStateStore;

use crate::android_view::jni_result;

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
