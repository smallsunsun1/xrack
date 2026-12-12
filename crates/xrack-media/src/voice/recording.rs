use super::{CaptureStatus, MediaError, SAMPLE_RATE, SAMPLES_PER_FRAME, VoiceCapture};
use std::{
    io::{BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::watch;

const RECORDING: u8 = 0;
const FINISHING: u8 = 1;
const ABANDONED: u8 = 2;
const HEADER_SIZE: usize = 44;
const MAX_SAMPLES: u64 = (u32::MAX as u64 - 36) / 2;

/// A completed, app-owned 48 kHz mono PCM WAV file.
#[derive(Clone, Debug)]
pub struct VoiceRecording {
    path: PathBuf,
    samples: u64,
}

impl VoiceRecording {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.samples as f64 / f64::from(SAMPLE_RATE))
    }
}

type Completion = Option<Result<VoiceRecording, String>>;

/// Owns a microphone capture and writes a bounded WAV file on a worker thread.
/// The destination appears atomically once recording finishes successfully.
pub struct VoiceRecorder {
    capture: Arc<VoiceCapture>,
    state: Arc<RecordingState>,
    completion: watch::Receiver<Completion>,
}

#[derive(Default)]
struct RecordingState {
    decision: AtomicU8,
    samples: AtomicU64,
}

impl VoiceRecorder {
    /// Take ownership of a running capture and record to a new local file.
    /// The destination's parent must exist and the WAV size must fit in RIFF.
    pub fn start(
        capture: VoiceCapture,
        destination: PathBuf,
        max_seconds: u32,
    ) -> Result<Self, MediaError> {
        let max_samples = u64::from(max_seconds) * u64::from(SAMPLE_RATE);
        if !(1..=MAX_SAMPLES).contains(&max_samples) {
            return Err(MediaError(
                "The recording length must fit in a PCM WAV file.".into(),
            ));
        }
        if !destination.is_absolute() || destination.file_name().is_none() {
            return Err(MediaError(
                "Provide an absolute recording file path.".into(),
            ));
        }
        let capture = Arc::new(capture);
        let state = Arc::new(RecordingState::default());
        let (send, completion) = watch::channel(None);
        let worker_capture = capture.clone();
        let worker_state = state.clone();
        std::thread::Builder::new()
            .name("xrack-voice-recorder".into())
            .spawn(move || {
                let result = record(&worker_capture, &worker_state, destination, max_samples);
                worker_capture.stop();
                send.send_replace(Some(result.map_err(|error| error.0)));
            })
            .map_err(|error| MediaError(format!("start voice recorder thread: {error}")))?;
        Ok(Self {
            capture,
            state,
            completion,
        })
    }

    /// Request an orderly stop. Pending frames are written before the file is published.
    pub fn stop(&self) {
        if self
            .state
            .decision
            .compare_exchange(RECORDING, FINISHING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.capture.stop_input(false);
        }
    }

    /// Samples written so far, including silence inserted for dropped frames.
    pub fn samples(&self) -> u64 {
        self.state.samples.load(Ordering::Relaxed)
    }

    /// Inspect completion without blocking the calling thread.
    pub fn result_now(&self) -> Option<Result<VoiceRecording, MediaError>> {
        self.completion
            .borrow()
            .clone()
            .map(|result| result.map_err(MediaError))
    }

    /// Wait for recording to finish, including when it reaches the duration limit.
    pub async fn wait(&self) -> Result<VoiceRecording, MediaError> {
        let mut completion = self.completion.clone();
        loop {
            if let Some(result) = completion.borrow_and_update().clone() {
                return result.map_err(MediaError);
            }
            completion.changed().await.map_err(|_| {
                MediaError("The recording worker stopped before reporting a result.".into())
            })?;
        }
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        if self
            .state
            .decision
            .compare_exchange(RECORDING, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.capture.stop();
        }
    }
}

fn record(
    capture: &VoiceCapture,
    state: &RecordingState,
    destination: PathBuf,
    max_samples: u64,
) -> Result<VoiceRecording, MediaError> {
    let parent = destination.parent().ok_or_else(|| {
        MediaError("The recording requires an existing destination directory.".into())
    })?;
    if destination.exists() {
        return Err(MediaError(
            "The recording destination already exists.".into(),
        ));
    }
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    let mut output = BufWriter::new(temporary.as_file_mut());
    output.write_all(&[0; HEADER_SIZE]).map_err(io_error)?;
    let mut written = 0;
    let mut next_sequence = None;
    while written < max_samples && state.decision.load(Ordering::Acquire) != ABANDONED {
        match capture.wait_for_frame(Duration::from_millis(80), true) {
            Some(frame) => {
                if let Some(expected) = next_sequence {
                    let gap = frame.sequence.wrapping_sub(expected);
                    let silence = gap
                        .saturating_mul(SAMPLES_PER_FRAME as u64)
                        .min(max_samples - written);
                    write_silence(&mut output, silence).map_err(io_error)?;
                    written += silence;
                }
                let count = (max_samples - written).min(SAMPLES_PER_FRAME as u64) as usize;
                let mut pcm = [0; SAMPLES_PER_FRAME * 2];
                for (sample, bytes) in frame.samples[..count].iter().zip(pcm.chunks_exact_mut(2)) {
                    let sample = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
                    bytes.copy_from_slice(&sample.to_le_bytes());
                }
                output.write_all(&pcm[..count * 2]).map_err(io_error)?;
                written += count as u64;
                next_sequence = Some(frame.sequence.wrapping_add(1));
                state.samples.store(written, Ordering::Relaxed);
            }
            None => match capture.status() {
                CaptureStatus::Opening | CaptureStatus::Capturing => continue,
                CaptureStatus::Stopping | CaptureStatus::Stopped => break,
                CaptureStatus::Failed(reason) => return Err(MediaError(reason)),
            },
        }
    }
    if state
        .decision
        .compare_exchange(RECORDING, FINISHING, Ordering::AcqRel, Ordering::Acquire)
        == Err(ABANDONED)
    {
        return Err(MediaError("Recording canceled.".into()));
    }
    capture.stop();
    if !capture.wait_stopped(Duration::from_secs(3)) {
        return Err(MediaError("The microphone did not stop.".into()));
    }
    if written == 0 {
        return Err(MediaError("The microphone returned no samples.".into()));
    }
    output.seek(SeekFrom::Start(0)).map_err(io_error)?;
    output
        .write_all(&wav_header((written * 2) as u32))
        .map_err(io_error)?;
    output.flush().map_err(io_error)?;
    drop(output);
    temporary.as_file().sync_all().map_err(io_error)?;
    temporary
        .persist_noclobber(&destination)
        .map_err(|error| io_error(error.error))?;
    Ok(VoiceRecording {
        path: destination,
        samples: written,
    })
}

fn write_silence(output: &mut impl Write, mut samples: u64) -> std::io::Result<()> {
    let silence = [0; SAMPLES_PER_FRAME * 2];
    while samples > 0 {
        let count = samples.min(SAMPLES_PER_FRAME as u64);
        output.write_all(&silence[..count as usize * 2])?;
        samples -= count;
    }
    Ok(())
}

fn wav_header(data_bytes: u32) -> [u8; HEADER_SIZE] {
    let mut header = [0; HEADER_SIZE];
    header[..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&(data_bytes + 36).to_le_bytes());
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16_u32.to_le_bytes());
    header[20..22].copy_from_slice(&1_u16.to_le_bytes());
    header[22..24].copy_from_slice(&1_u16.to_le_bytes());
    header[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    header[28..32].copy_from_slice(&(2 * SAMPLE_RATE).to_le_bytes());
    header[32..34].copy_from_slice(&2_u16.to_le_bytes());
    header[34..36].copy_from_slice(&16_u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    header
}

fn io_error(error: std::io::Error) -> MediaError {
    MediaError(format!("write voice recording: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{super::VoiceFrame, *};
    use std::{fs, thread, time::Instant};

    fn await_result(completion: &watch::Receiver<Completion>) -> Result<VoiceRecording, String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = completion.borrow().clone() {
                return result;
            }
            assert!(Instant::now() < deadline, "recording worker timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn queue(recorder: &VoiceRecorder, sequence: u64, sample: f32) {
        recorder.capture.queue.push(
            VoiceFrame {
                sequence,
                samples: [sample; SAMPLES_PER_FRAME],
            },
            &recorder.capture.cancelled,
        );
    }

    #[test]
    fn stop_drains_pending_frames_and_keeps_the_timeline_across_gaps() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("note.wav");
        let recorder = VoiceRecorder::start(VoiceCapture::opening(), file.clone(), 10).unwrap();
        queue(&recorder, 1, 0.5);
        queue(&recorder, 3, -0.5);
        assert!(!file.exists());
        recorder.stop();
        recorder.capture.queue.set_status(CaptureStatus::Stopped);
        let recording = await_result(&recorder.completion).unwrap();
        assert_eq!(recording.path(), file);
        assert_eq!(recording.duration(), Duration::from_millis(30));
        let wav = fs::read(file).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[24..28], &48_000_u32.to_le_bytes());
        let data = &wav[HEADER_SIZE..];
        assert_eq!(data.len(), SAMPLES_PER_FRAME * 2 * 3);
        assert_ne!(&data[..2], [0, 0]);
        assert!(
            data[SAMPLES_PER_FRAME * 2..SAMPLES_PER_FRAME * 4]
                .iter()
                .all(|byte| *byte == 0)
        );
        assert_ne!(
            &data[SAMPLES_PER_FRAME * 4..SAMPLES_PER_FRAME * 4 + 2],
            [0, 0]
        );
    }

    #[test]
    fn the_recording_limit_caps_large_gaps_and_never_overwrites_the_destination() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("limited.wav");
        let recorder = VoiceRecorder::start(VoiceCapture::opening(), file.clone(), 1).unwrap();
        queue(&recorder, 1, 0.5);
        queue(&recorder, 1_000, 0.5);
        recorder.capture.queue.set_status(CaptureStatus::Stopped);
        let recording = await_result(&recorder.completion).unwrap();
        assert_eq!(recording.samples(), u64::from(SAMPLE_RATE));
        let wav = fs::read(&file).unwrap();
        assert_eq!(wav.len(), HEADER_SIZE + SAMPLE_RATE as usize * 2);
        let collision = VoiceRecorder::start(VoiceCapture::opening(), file.clone(), 1).unwrap();
        assert!(await_result(&collision.completion).is_err());
        assert_eq!(fs::read(&file).unwrap(), wav);
    }

    #[test]
    fn dropping_an_active_recording_discards_its_file() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("canceled.wav");
        let recorder = VoiceRecorder::start(VoiceCapture::opening(), file.clone(), 1).unwrap();
        queue(&recorder, 1, 0.5);
        let completion = recorder.completion.clone();
        drop(recorder);
        assert!(await_result(&completion).is_err());
        assert!(!file.exists());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }
}
