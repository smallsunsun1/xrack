//! Voice I/O adapters for mobile runtimes with their own async executors.

use std::time::Duration;
use xrack_media::voice::CaptureStatus;
pub use xrack_media::voice::{
    SAMPLE_RATE, SAMPLES_PER_FRAME, VoiceCapture, VoiceFrame, VoicePlaybackWorker,
    VoicePlaybackWrite,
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
