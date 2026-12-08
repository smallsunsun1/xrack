use crate::android_view::jni_result;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JClass, JFloatArray, JLongArray},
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
    SAMPLES_PER_FRAME, VoiceCapture, VoicePlaybackWorker, VoiceRead, enqueue,
};

static NEXT_CAPTURE: AtomicI64 = AtomicI64::new(1);
static CAPTURES: Mutex<BTreeMap<i64, Arc<VoiceCapture>>> = Mutex::new(BTreeMap::new());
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
) -> jlong {
    env.with_env(|env| -> jni::errors::Result<jlong> {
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
