//! Voice I/O adapters for mobile runtimes with their own async executors.

use std::time::Duration;
#[cfg(target_os = "android")]
pub use xrack_media::register_android_focus;
use xrack_media::voice::CaptureStatus;
pub use xrack_media::voice::{
    SAMPLE_RATE, SAMPLES_PER_FRAME, VoiceCapture, VoiceFrame, VoicePlaybackWorker,
    VoicePlaybackWrite, VoiceRecorder,
};

pub enum VoiceRead {
    Frame(VoiceFrame),
    Pending,
    Finished,
}

pub fn read(capture: &VoiceCapture) -> Result<VoiceRead, String> {
    if let Some(frame) = capture.wait_frame(Duration::from_millis(80)) {
        return Ok(VoiceRead::Frame(frame));
    }
    match capture.status() {
        CaptureStatus::Opening | CaptureStatus::Capturing => Ok(VoiceRead::Pending),
        CaptureStatus::Stopping | CaptureStatus::Stopped => Ok(VoiceRead::Finished),
        CaptureStatus::Failed(message) => Err(message),
    }
}

pub fn start_recording(path: &str, max_seconds: u32) -> Result<VoiceRecorder, String> {
    let capture = VoiceCapture::start(None).map_err(|error| error.to_string())?;
    VoiceRecorder::start(capture, path.into(), max_seconds).map_err(|error| error.to_string())
}

pub fn recording_status(recorder: &VoiceRecorder) -> Result<(i32, u64), String> {
    match recorder.result_now() {
        Some(Ok(recording)) => Ok((1, recording.samples())),
        Some(Err(error)) => Err(error.to_string()),
        None => Ok((0, recorder.samples())),
    }
}

pub fn enqueue(
    playback: &VoicePlaybackWorker,
    sequence: u64,
    samples: [f32; SAMPLES_PER_FRAME],
) -> Result<i32, String> {
    match playback
        .push(&VoiceFrame { sequence, samples })
        .map_err(|error| error.to_string())?
    {
        VoicePlaybackWrite::Stopped => Ok(0),
        VoicePlaybackWrite::Accepted => Ok(1),
        VoicePlaybackWrite::Opening => Ok(2),
    }
}
