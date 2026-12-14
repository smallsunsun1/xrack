use crate::c::{array, ffi, write};
use std::ptr;
use xrack_mobile_voice::{
    SAMPLES_PER_FRAME, VoiceCapture, VoicePlaybackWorker, VoiceRead, VoiceRecorder, enqueue,
};

#[unsafe(no_mangle)]
pub extern "C" fn xrack_ios_voice_open() -> *mut VoiceCapture {
    ffi(ptr::null_mut(), || {
        VoiceCapture::start(None)
            .map(|capture| Box::into_raw(Box::new(capture)))
            .map_err(|error| error.to_string())
    })
}

/// # Safety
/// The caller must keep the capture alive for the call and provide valid output buffers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_read(
    capture: *const VoiceCapture,
    samples: *mut f32,
    capacity: usize,
    sequence: *mut u64,
) -> i32 {
    ffi(-1, || {
        // SAFETY: The capture is owned by the caller for the duration of this read.
        let capture = unsafe { capture.as_ref() }.ok_or("null XRack voice capture")?;
        if samples.is_null() || capacity < SAMPLES_PER_FRAME {
            return Err("the XRack voice output buffer is too small".into());
        }
        match xrack_mobile_voice::read(capture)? {
            VoiceRead::Frame(frame) => {
                // SAFETY: The caller provides SAMPLES_PER_FRAME writable floats and one sequence.
                unsafe {
                    write(sequence, frame.sequence)?;
                    ptr::copy_nonoverlapping(frame.samples.as_ptr(), samples, frame.samples.len());
                }
                Ok(1)
            }
            VoiceRead::Pending => Ok(2),
            VoiceRead::Finished => Ok(0),
        }
    })
}

/// # Safety
/// A nonnull capture must be live for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_stop(capture: *const VoiceCapture) {
    // SAFETY: The caller retains the capture while requesting shutdown.
    if let Some(capture) = unsafe { capture.as_ref() } {
        capture.stop();
    }
}

/// # Safety
/// A nonnull capture must be owned by the caller, with no concurrent reads or stops.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_drop(capture: *mut VoiceCapture) {
    if !capture.is_null() {
        // SAFETY: This reclaims the single owning pointer returned by xrack_ios_voice_open.
        drop(unsafe { Box::from_raw(capture) });
    }
}

/// # Safety
/// The path must address a valid UTF-8 byte buffer of the supplied length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_recording_open(
    path: *const u8,
    length: usize,
    max_seconds: u32,
) -> *mut VoiceRecorder {
    ffi(ptr::null_mut(), || {
        let path = std::str::from_utf8(unsafe { array(path, length) }?)
            .map_err(|_| "invalid recording path")?;
        xrack_mobile_voice::start_recording(path, max_seconds)
            .map(|recorder| Box::into_raw(Box::new(recorder)))
    })
}

/// # Safety
/// The recorder must remain alive and samples must be writable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_recording_status(
    recorder: *const VoiceRecorder,
    samples: *mut u64,
) -> i32 {
    ffi(-1, || {
        let recorder = unsafe { recorder.as_ref() }.ok_or("null XRack voice recorder")?;
        let (status, recorded) = xrack_mobile_voice::recording_status(recorder)?;
        unsafe { write(samples, recorded)? };
        Ok(status)
    })
}

/// # Safety
/// A nonnull recorder must be live during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_recording_stop(recorder: *const VoiceRecorder) {
    if let Some(recorder) = unsafe { recorder.as_ref() } {
        recorder.stop();
    }
}

/// # Safety
/// A nonnull recorder must be owned by the caller with no concurrent calls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_recording_drop(recorder: *mut VoiceRecorder) {
    if !recorder.is_null() {
        drop(unsafe { Box::from_raw(recorder) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_ios_voice_playback_open() -> *mut VoicePlaybackWorker {
    ffi(ptr::null_mut(), || {
        VoicePlaybackWorker::start()
            .map(|playback| Box::into_raw(Box::new(playback)))
            .map_err(|error| error.to_string())
    })
}

/// # Safety
/// The playback handle and input sample buffer must remain valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_playback_enqueue(
    playback: *const VoicePlaybackWorker,
    samples: *const f32,
    count: usize,
    sequence: u64,
) -> i32 {
    ffi(-1, || {
        // SAFETY: The caller keeps the playback handle and samples alive through this call.
        let playback = unsafe { playback.as_ref() }.ok_or("null XRack voice playback")?;
        if count != SAMPLES_PER_FRAME {
            return Err("XRack voice frames require exactly 480 samples.".into());
        }
        let samples = unsafe { array(samples, count) }?
            .try_into()
            .map_err(|_| "invalid XRack voice frame")?;
        enqueue(playback, sequence, samples)
    })
}

/// # Safety
/// The playback handle and output pointer must remain valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_playback_samples(
    playback: *const VoicePlaybackWorker,
    count: *mut u64,
) -> i32 {
    ffi(-1, || {
        // SAFETY: The caller keeps both the playback handle and count alive.
        let playback = unsafe { playback.as_ref() }.ok_or("null XRack voice playback")?;
        let samples = playback
            .played_samples()
            .map_err(|error| error.to_string())?;
        unsafe { write(count, samples) }
    })
}

/// # Safety
/// A nonnull handle must remain live through the stop request.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_playback_stop(playback: *const VoicePlaybackWorker) {
    // SAFETY: The caller retains the handle while stopping the worker.
    if let Some(playback) = unsafe { playback.as_ref() } {
        playback.stop();
    }
}

/// # Safety
/// A nonnull handle must be owned by the caller, with no concurrent calls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_playback_drop(playback: *mut VoicePlaybackWorker) {
    if !playback.is_null() {
        // SAFETY: Reclaim the owning pointer from xrack_ios_voice_playback_open.
        drop(unsafe { Box::from_raw(playback) });
    }
}
