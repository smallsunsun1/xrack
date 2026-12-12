use crate::android_view::jni_result;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JClass, JFloatArray, JLongArray, JObject, JString},
    sys::{jint, jlong},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};
use xrack_mobile_voice::{
    SAMPLES_PER_FRAME, VoiceCapture, VoicePlaybackWorker, VoiceRead, VoiceRecorder, enqueue,
};

static NEXT_CAPTURE: AtomicI64 = AtomicI64::new(1);
static CAPTURES: Mutex<BTreeMap<i64, Arc<VoiceCapture>>> = Mutex::new(BTreeMap::new());
static NEXT_RECORDER: AtomicI64 = AtomicI64::new(1);
static RECORDERS: Mutex<BTreeMap<i64, VoiceRecorder>> = Mutex::new(BTreeMap::new());
static NEXT_PLAYBACK: AtomicI64 = AtomicI64::new(1);
static PLAYBACKS: Mutex<BTreeMap<i64, Arc<VoicePlaybackWorker>>> = Mutex::new(BTreeMap::new());

fn playback_registry() -> std::sync::MutexGuard<'static, BTreeMap<i64, Arc<VoicePlaybackWorker>>> {
    PLAYBACKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn registry() -> std::sync::MutexGuard<'static, BTreeMap<i64, Arc<VoiceCapture>>> {
    CAPTURES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn recorders() -> std::sync::MutexGuard<'static, BTreeMap<i64, VoiceRecorder>> {
    RECORDERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_openRecorder<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    path: JString<'local>,
    max_seconds: jint,
) -> jlong {
    env.with_env(|env| -> jni::errors::Result<jlong> {
        let path = path.try_to_string(env)?;
        let max_seconds = jni_result(
            env,
            u32::try_from(max_seconds).map_err(|error| error.to_string()),
        )?;
        let recorder = jni_result(env, xrack_mobile_voice::start_recording(&path, max_seconds))?;
        let token = NEXT_RECORDER.fetch_add(1, Ordering::Relaxed);
        recorders().insert(token, recorder);
        Ok(token)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_recorderStatus<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    token: jlong,
    samples: JLongArray<'local>,
) -> jint {
    env.with_env(|env| -> jni::errors::Result<jint> {
        let result = recorders()
            .get(&token)
            .ok_or_else(|| "The voice recorder has been closed.".to_owned())
            .and_then(xrack_mobile_voice::recording_status);
        let (status, count) = jni_result(env, result)?;
        samples.set_region(env, 0, &[count as i64])?;
        Ok(status)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_stopRecorder(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    token: jlong,
) {
    if let Some(recorder) = recorders().get(&token) {
        recorder.stop();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_closeRecorder(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    token: jlong,
) {
    drop(recorders().remove(&token));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_start<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
) -> jlong {
    env.with_env(|env| -> jni::errors::Result<jlong> {
        let capture = jni_result(
            env,
            VoiceCapture::start(None).map_err(|error| error.to_string()),
        )?;
        let token = NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed);
        registry().insert(token, Arc::new(capture));
        Ok(token)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_read<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    token: jlong,
    samples: JFloatArray<'local>,
    sequence: JLongArray<'local>,
) -> jint {
    env.with_env(|env| -> jni::errors::Result<jint> {
        let capture = registry().get(&token).cloned();
        let Some(capture) = capture else { return Ok(0) };
        match jni_result(env, xrack_mobile_voice::read(&capture))? {
            VoiceRead::Frame(frame) => {
                samples.set_region(env, 0, &frame.samples)?;
                sequence.set_region(env, 0, &[frame.sequence as i64])?;
                Ok(1)
            }
            VoiceRead::Pending => Ok(2),
            VoiceRead::Finished => Ok(0),
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_close(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    token: jlong,
) {
    let capture = registry().remove(&token);
    if let Some(capture) = capture {
        capture.stop();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_openPlayback<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    context: JObject<'local>,
) -> jlong {
    env.with_env(|env| -> jni::errors::Result<jlong> {
        xrack_mobile_voice::register_android_focus(env, &context)?;
        let playback = jni_result(
            env,
            VoicePlaybackWorker::start().map_err(|error| error.to_string()),
        )?;
        let token = NEXT_PLAYBACK.fetch_add(1, Ordering::Relaxed);
        playback_registry().insert(token, Arc::new(playback));
        Ok(token)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_pushPlayback<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    token: jlong,
    sequence: jlong,
    samples: JFloatArray<'local>,
) -> jint {
    env.with_env(|env| {
        let playback = playback_registry().get(&token).cloned();
        let Some(playback) = playback else {
            return Ok(0);
        };
        if samples.len(env)? as usize != SAMPLES_PER_FRAME {
            return jni_result(
                env,
                Err("XRack voice frames require exactly 480 samples.".into()),
            );
        }
        let mut data = [0.0; SAMPLES_PER_FRAME];
        samples.get_region(env, 0, &mut data)?;
        jni_result(env, enqueue(&playback, sequence as u64, data))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_playedSamples<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    token: jlong,
) -> jlong {
    env.with_env(|env| {
        let playback = playback_registry().get(&token).cloned();
        let Some(playback) = playback else {
            return Ok(0);
        };
        jni_result(
            env,
            playback
                .played_samples()
                .map(|count| count.min(i64::MAX as u64) as i64)
                .map_err(|error| error.to_string()),
        )
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackVoiceNative_closePlayback(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    token: jlong,
) {
    let playback = playback_registry().remove(&token);
    if let Some(playback) = playback {
        playback.stop();
    }
}
