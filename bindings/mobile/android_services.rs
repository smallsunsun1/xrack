//! JNI boundary for mobile SDK services. Arrays are borrowed only within a call.
use crate::android_view::jni_result;
use jni::{
    Env, EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JByteArray, JClass, JLongArray, JString},
    sys::{jboolean, jbyteArray, jdoubleArray, jint, jlong, jstring},
};
use xrack_host::mobile::{self, FrameSamples};

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackServices_validDelivery<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    id: JString<'local>,
    route: JString<'local>,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        Ok(mobile::valid_delivery(
            &id.try_to_string(env)?,
            &route.try_to_string(env)?,
        ))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackServices_delivery<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    data: JByteArray<'local>,
    id: JString<'local>,
    route: JString<'local>,
) -> jbyteArray {
    env.with_env(|env| -> jni::errors::Result<jbyteArray> {
        let bytes = (!data.is_null())
            .then(|| env.convert_byte_array(&data))
            .transpose()?;
        let id = (!id.is_null()).then(|| id.try_to_string(env)).transpose()?;
        let route = (!route.is_null())
            .then(|| route.try_to_string(env))
            .transpose()?;
        let result = mobile::delivery_update(bytes.as_deref(), id.as_deref(), route.as_deref());
        match jni_result(env, result)? {
            None => Ok(std::ptr::null_mut()),
            Some(bytes) => Ok(env.byte_array_from_slice(bytes.as_slice())?.into_raw()),
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackServices_jitter<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    words: JLongArray<'local>,
    prefill: jint,
    sequence: jlong,
) -> jint {
    use xrack_mobile_voice::{JITTER_HEADER, MAX_JITTER_CAPACITY};
    env.with_env(|env| -> jni::errors::Result<jint> {
        let mut storage = [0_i64; JITTER_HEADER + MAX_JITTER_CAPACITY];
        let len = words.len(env)?;
        let Some(raw) = storage.get_mut(..len) else {
            return Ok(-1);
        };
        words.get_region(env, 0, raw)?;
        // SAFETY: i64 and u64 have identical layout and all bit patterns are
        // valid. The stack slice is exclusively borrowed until scheduling ends.
        let state = unsafe { std::slice::from_raw_parts_mut(raw.as_mut_ptr().cast::<u64>(), len) };
        let slot = xrack_mobile_voice::schedule(
            state,
            prefill as usize,
            u64::try_from(sequence).ok(),
            i64::MAX as u64,
        );
        words.set_region(env, 0, raw)?;
        Ok(slot)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

fn export<T>(
    env: &mut Env<'_>,
    data: JLongArray<'_>,
    written: jlong,
    f: impl FnOnce(FrameSamples<'_>) -> Result<T, String>,
) -> jni::errors::Result<T> {
    let capacity = data.len(env)?;
    if !(10..=655_360).contains(&capacity) || capacity % 10 != 0 || written < 0 {
        return jni_result(env, Err("Invalid XRack profiler storage".into()));
    }
    // Up to the first wrap the unwritten suffix has no samples. In
    // particular a short trace should not copy a 65,536-entry buffer.
    let len = capacity.min((written.clamp(1, 65_536) as usize) * 10);
    let mut storage = vec![0_i64; len];
    data.get_region(env, 0, &mut storage)?;
    // SAFETY: reinterpret the initialized integer bit patterns without
    // changing ownership or mutating the array while it is borrowed.
    let words = unsafe { std::slice::from_raw_parts(storage.as_ptr().cast::<u64>(), len) };
    jni_result(env, FrameSamples::new(words, written as u64).and_then(f))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackServices_profileCsv<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    data: JLongArray<'local>,
    written: jlong,
) -> jstring {
    env.with_env(|env| -> jni::errors::Result<jstring> {
        let csv = export(env, data, written, |s| Ok(s.csv()))?;
        Ok(env.new_string(csv)?.into_raw())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackServices_profileSummary<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    data: JLongArray<'local>,
    written: jlong,
    budget: f64,
) -> jdoubleArray {
    env.with_env(|env| -> jni::errors::Result<jdoubleArray> {
        let summary = export(env, data, written, |s| s.summary(budget))?;
        let result = env.new_double_array(summary.len())?;
        result.set_region(env, 0, &summary)?;
        Ok(result.into_raw())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
