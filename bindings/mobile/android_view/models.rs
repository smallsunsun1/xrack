//! JNI operations on live record models and their stable row keys.

use super::{
    jni_result, state,
    values::{from_java, to_java},
};
use jni::{
    EnvUnowned,
    objects::{JLongArray, JObject, JString},
    sys::jobject,
};
use xrack_interpreter::RecordRowEdit;
use xrack_runtime::Value;

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelCount<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
) -> i32 {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let count = state(token).and_then(|state| {
            let (target, name) = xrack_host::member(&state.component, &name)?;
            let list = target
                .record_model(name)
                .map_err(|error| error.to_string())?;
            i32::try_from(list.model().len()).map_err(|error| error.to_string())
        });
        jni_result(env, count)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelRow<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    index: i32,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let name = name.try_to_string(env)?;
        let row = state(token).and_then(|state| {
            let index = usize::try_from(index).map_err(|_| "negative XRack model index")?;
            let (target, name) = xrack_host::member(&state.component, &name)?;
            let list = target
                .record_model(name)
                .map_err(|error| error.to_string())?;
            list.model()
                .row(index)
                .ok_or_else(|| "XRack model index out of bounds".into())
        });
        let row = jni_result(env, row)?;
        Ok(to_java(env, &Value::Record(row))?.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelKey<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    index: i32,
) -> JLongArray<'local> {
    env.with_env(|env| -> jni::errors::Result<_> {
        let name = name.try_to_string(env)?;
        let result = state(token).and_then(|state| {
            let index = usize::try_from(index).map_err(|_| "negative XRack model index")?;
            let (target, name) = xrack_host::member(&state.component, &name)?;
            target
                .record_model_row_key(name, index)
                .map_err(|error| error.to_string())
        });
        let key = jni_result(env, result)?.into_parts();
        let output = env.new_long_array(3)?;
        output.set_region(env, 0, &key.map(|part| part as i64))?;
        Ok(output)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelIndexOfKey<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    model: i64,
    row: i64,
    scope: i64,
) -> i32 {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let key = xrack_runtime::RowKey::from_parts([model as u64, row as u64, scope as u64]);
        let result = state(token).and_then(|state| {
            let (target, name) = xrack_host::member(&state.component, &name)?;
            let index = target
                .record_model_row_index(name, key)
                .map_err(|error| error.to_string())?;
            index
                .map(i32::try_from)
                .transpose()
                .map(|index| index.unwrap_or(-1))
                .map_err(|error| error.to_string())
        });
        jni_result(env, result)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelEdit<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    action: i32,
    index: i32,
    destination: i32,
    row: JObject<'local>,
) {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let index = jni_result(
            env,
            usize::try_from(index).map_err(|_| "negative XRack model index".into()),
        )?;
        let edit = match action {
            0 | 1 => {
                let Value::Record(row) = from_java(env, row)? else {
                    return Err(jni::errors::Error::WrongObjectType);
                };
                if action == 0 {
                    RecordRowEdit::Insert(index, row)
                } else {
                    RecordRowEdit::Replace(index, row)
                }
            }
            2 => RecordRowEdit::Remove(index),
            3 => {
                let to = jni_result(
                    env,
                    usize::try_from(destination)
                        .map_err(|_| "negative XRack model destination".into()),
                )?;
                RecordRowEdit::Move { from: index, to }
            }
            _ => return jni_result(env, Err("unknown XRack model edit".into())),
        };
        jni_result(
            env,
            state(token).and_then(|state| {
                let (target, name) = xrack_host::member(&state.component, &name)?;
                target
                    .edit_record_rows(name, edit)
                    .map_err(|error| error.to_string())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
