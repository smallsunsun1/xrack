//! Voice I/O with bounded queues for ten-millisecond PCM frames.

pub use crate::MediaError;
use crate::audio_device::{AudioDevice, PLAYBACK_CHANNELS, interruption_generation};
#[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
use crate::{
    VideoDecoder,
    player::{AudioDecoder, RATE},
};
#[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
use std::ffi::CString;
#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
use std::ptr::NonNull;
use std::{
    collections::VecDeque,
    ffi::{CStr, c_void},
    sync::{
        Arc, Condvar, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

mod jitter;
mod recording;
pub use jitter::{JITTER_HEADER, JitterWindow, MAX_JITTER_CAPACITY, Playout};
pub use recording::{VoiceRecorder, VoiceRecording};

#[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
pub const SAMPLE_RATE: u32 = RATE;
#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
pub const SAMPLE_RATE: u32 = xrack_audio_sys::XRACK_VOICE_RATE;
pub const SAMPLES_PER_FRAME: usize = SAMPLE_RATE as usize / 100;
#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
const _: () = assert!(SAMPLES_PER_FRAME == xrack_audio_sys::XRACK_VOICE_SAMPLES as usize);
const QUEUE_FRAMES: usize = 12;

/// Ten milliseconds of normalized mono PCM at 48 kHz.
#[derive(Clone, Debug)]
pub struct VoiceFrame {
    /// Gaps indicate frames dropped to keep capture latency bounded.
    pub sequence: u64,
    pub samples: [f32; SAMPLES_PER_FRAME],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureStatus {
    Opening,
    Capturing,
    Stopping,
    Stopped,
    Failed(String),
}

impl CaptureStatus {
    fn is_reading(&self) -> bool {
        matches!(self, Self::Opening | Self::Capturing)
    }

    fn is_terminal(&self) -> bool {
        matches!(self, Self::Stopped | Self::Failed(_))
    }
}

struct CaptureData {
    status: CaptureStatus,
    frames: VecDeque<VoiceFrame>,
}

struct CaptureQueue {
    data: Mutex<CaptureData>,
    changed: Condvar,
    ready: Notify,
}

impl CaptureQueue {
    fn notify_readers(&self) {
        self.changed.notify_all();
        self.ready.notify_waiters();
    }

    fn set_status(&self, status: CaptureStatus) {
        let mut data = self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        data.status = match (&data.status, status) {
            (CaptureStatus::Stopping, CaptureStatus::Capturing) => return,
            (CaptureStatus::Stopping, CaptureStatus::Failed(_)) => CaptureStatus::Stopped,
            (_, status) => status,
        };
        drop(data);
        self.notify_readers();
    }

    fn push(&self, frame: VoiceFrame, cancelled: &AtomicBool) {
        let mut data = self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        if data.frames.len() == QUEUE_FRAMES {
            data.frames.pop_front();
        }
        data.frames.push_back(frame);
        drop(data);
        self.notify_readers();
    }
}

/// A microphone owned by its capture thread. Dropping the handle requests shutdown.
pub struct VoiceCapture {
    queue: Arc<CaptureQueue>,
    cancelled: Arc<AtomicBool>,
}

impl VoiceCapture {
    /// Start opening a microphone without blocking the calling thread.
    /// The name selects an FFmpeg device on desktop. Mobile uses the default input and
    /// requires microphone authorization before capture starts.
    pub fn start(device: Option<&str>) -> Result<Self, MediaError> {
        #[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
        {
            let (format, source) = microphone_source(device)?;
            Self::start_source(format, source)
        }
        #[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
        {
            if device.is_some() {
                return Err(MediaError(
                    "Mobile voice capture uses the system's current input route.".into(),
                ));
            }
            Self::start_worker(|queue, cancelled| capture_native(queue, cancelled, false))
        }
    }

    fn opening() -> Self {
        Self {
            queue: Arc::new(CaptureQueue {
                data: Mutex::new(CaptureData {
                    status: CaptureStatus::Opening,
                    frames: VecDeque::with_capacity(QUEUE_FRAMES),
                }),
                changed: Condvar::new(),
                ready: Notify::new(),
            }),
            cancelled: Arc::default(),
        }
    }

    #[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
    fn start_source(format: &'static CStr, source: Option<CString>) -> Result<Self, MediaError> {
        Self::start_worker(move |queue, cancelled| {
            capture_voice(format, source.as_deref(), queue, cancelled)
        })
    }

    fn start_worker(
        capture_input: impl FnOnce(&CaptureQueue, &Arc<AtomicBool>) -> Result<(), MediaError>
        + Send
        + 'static,
    ) -> Result<Self, MediaError> {
        let capture = Self::opening();
        let queue = capture.queue.clone();
        let cancelled = capture.cancelled.clone();
        std::thread::Builder::new()
            .name("xrack-microphone".into())
            .spawn(move || {
                let result = capture_input(&queue, &cancelled);
                let status = match result {
                    Err(error) if !cancelled.load(Ordering::Relaxed) => {
                        CaptureStatus::Failed(error.to_string())
                    }
                    _ => CaptureStatus::Stopped,
                };
                queue.set_status(status);
            })
            .map_err(|error| MediaError(format!("start voice capture thread: {error}")))?;
        Ok(capture)
    }

    pub fn status(&self) -> CaptureStatus {
        self.queue
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .status
            .clone()
    }

    /// Take the oldest available frame without waiting.
    pub fn try_frame(&self) -> Option<VoiceFrame> {
        self.wait_frame(Duration::ZERO)
    }

    /// Receive the oldest available frame without blocking the executor.
    ///
    /// After queued frames are drained, returns `Ok(None)` on shutdown or the
    /// capture error on failure. Calling [`Self::stop`] discards queued frames
    /// and wakes pending receivers immediately. Dropping a pending receive does
    /// not consume a frame. Each frame is delivered to at most one receiver.
    pub async fn recv(&self) -> Result<Option<VoiceFrame>, MediaError> {
        loop {
            // Register before inspecting the queue so a push or stop racing
            // with this inspection also wakes the future's first poll.
            let ready = self.queue.ready.notified();
            {
                let mut data = self
                    .queue
                    .data
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if self.cancelled.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                if let Some(frame) = data.frames.pop_front() {
                    return Ok(Some(frame));
                }
                match &data.status {
                    CaptureStatus::Opening | CaptureStatus::Capturing => {}
                    CaptureStatus::Stopping | CaptureStatus::Stopped => return Ok(None),
                    CaptureStatus::Failed(reason) => return Err(MediaError(reason.clone())),
                }
            }
            ready.await;
        }
    }

    /// Wait on a worker thread for a frame, the timeout, or the end of capture.
    pub fn wait_frame(&self, timeout: Duration) -> Option<VoiceFrame> {
        self.wait_for_frame(timeout, false)
    }

    fn wait_for_frame(&self, timeout: Duration, drain: bool) -> Option<VoiceFrame> {
        let data = self
            .queue
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (mut data, _) = self
            .queue
            .changed
            .wait_timeout_while(data, timeout, |data| {
                data.frames.is_empty()
                    && data.status.is_reading()
                    && !self.cancelled.load(Ordering::Relaxed)
            })
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !drain && self.cancelled.load(Ordering::Relaxed) {
            return None;
        }
        data.frames.pop_front()
    }

    /// Request shutdown immediately. The worker releases the device before publishing `Stopped`.
    pub fn stop(&self) {
        self.stop_input(true);
    }

    fn stop_input(&self, discard: bool) {
        self.cancelled.store(true, Ordering::Relaxed);
        let mut data = self
            .queue
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if data.status.is_reading() {
            data.status = CaptureStatus::Stopping;
        }
        if discard {
            data.frames.clear();
        }
        drop(data);
        self.queue.notify_readers();
    }

    /// Wait on a worker thread for capture to release the device.
    /// Returns false if the timeout expires before capture stops or fails.
    pub fn wait_stopped(&self, timeout: Duration) -> bool {
        let data = self
            .queue
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (data, _) = self
            .queue
            .changed
            .wait_timeout_while(data, timeout, |data| !data.status.is_terminal())
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        data.status.is_terminal()
    }
}

impl Drop for VoiceCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
fn microphone_source(device: Option<&str>) -> Result<(&'static CStr, Option<CString>), MediaError> {
    if device.is_some_and(|name| name.is_empty() || name.contains('\0')) {
        return Err(MediaError(
            "voice device name must be nonempty and contain no NUL".into(),
        ));
    }
    if cfg!(any(target_os = "macos", target_os = "windows"))
        && device.is_some_and(|name| name.contains(':'))
    {
        return Err(MediaError(
            "voice device names may not contain the FFmpeg device separator ':'".into(),
        ));
    }
    let (format, source) = if cfg!(target_os = "macos") {
        (
            c"avfoundation",
            Some(format!("none:{}", device.unwrap_or("default"))),
        )
    } else if cfg!(target_os = "windows") {
        (c"dshow", device.map(|name| format!("audio={name}")))
    } else if cfg!(target_os = "linux") {
        (c"alsa", Some(device.unwrap_or("default").to_owned()))
    } else {
        return Err(MediaError(
            "voice capture is currently available on desktop platforms".into(),
        ));
    };
    let source = source
        .map(CString::new)
        .transpose()
        .map_err(|error| MediaError(error.to_string()))?;
    Ok((format, source))
}

#[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
fn capture_voice(
    format: &CStr,
    source: Option<&CStr>,
    queue: &CaptureQueue,
    cancelled: &Arc<AtomicBool>,
) -> Result<(), MediaError> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(());
    }
    let decoder = VideoDecoder::open_voice(format, source, cancelled.clone())?;
    let mut decoder = AudioDecoder::with_channels(decoder, 1);
    queue.set_status(CaptureStatus::Capturing);
    let mut samples = [0.0; SAMPLES_PER_FRAME];
    let mut filled = 0;
    let mut sequence = 0;
    while !cancelled.load(Ordering::Relaxed) {
        let Some(block) = decoder.next()? else { break };
        let mut remaining = block.samples.as_slice();
        while !remaining.is_empty() {
            let count = remaining.len().min(SAMPLES_PER_FRAME - filled);
            samples[filled..filled + count].copy_from_slice(&remaining[..count]);
            filled += count;
            remaining = &remaining[count..];
            if filled == SAMPLES_PER_FRAME {
                queue.push(VoiceFrame { sequence, samples }, cancelled);
                sequence += 1;
                filled = 0;
            }
        }
    }
    Ok(())
}

#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
struct MobileInput(NonNull<xrack_audio_sys::XrackVoiceInput>);

#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
impl Drop for MobileInput {
    fn drop(&mut self) {
        // SAFETY: The worker owns the input. Closing it joins the native callback.
        unsafe { xrack_audio_sys::xr_voice_input_close(self.0.as_ptr()) }
    }
}

#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
fn capture_native(
    queue: &CaptureQueue,
    cancelled: &AtomicBool,
    fixture: bool,
) -> Result<(), MediaError> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(());
    }
    let mut error = 0;
    // SAFETY: The error output is valid, and the native device is confined to this worker.
    let input = unsafe { xrack_audio_sys::xr_voice_input_open(i32::from(fixture), &mut error) };
    let input = MobileInput(NonNull::new(input).ok_or_else(|| {
        // SAFETY: Miniaudio provides a static NUL-terminated description for every result code.
        let reason = unsafe { CStr::from_ptr(xrack_audio_sys::xr_voice_input_error(error)) };
        MediaError(format!("open microphone: {}", reason.to_string_lossy()))
    })?);
    queue.set_status(CaptureStatus::Capturing);
    while !cancelled.load(Ordering::Relaxed) {
        let mut frame = VoiceFrame {
            sequence: 0,
            samples: [0.0; SAMPLES_PER_FRAME],
        };
        // SAFETY: The outputs hold one sequence and exactly XRACK_VOICE_SAMPLES floats.
        let result = unsafe {
            xrack_audio_sys::xr_voice_input_read(
                input.0.as_ptr(),
                &mut frame.sequence,
                frame.samples.as_mut_ptr(),
            )
        };
        match result {
            1 => queue.push(frame, cancelled),
            0 => std::thread::sleep(Duration::from_millis(3)),
            _ => return Err(MediaError("the microphone input was interrupted".into())),
        }
    }
    Ok(())
}

/// Plays voice frames on the default output device. Keep this handle alive while playing.
pub struct VoicePlayback {
    device: AudioDevice<PlaybackQueue>,
    #[cfg(target_os = "android")]
    _focus: crate::android_focus::AudioFocusLease,
}

struct PlaybackQueue {
    generation: u32,
    samples: Mutex<VecDeque<f32>>,
    played_samples: AtomicU64,
}

impl PlaybackQueue {
    fn new(generation: u32) -> Self {
        Self {
            generation,
            samples: Mutex::new(VecDeque::with_capacity(QUEUE_FRAMES * SAMPLES_PER_FRAME)),
            played_samples: AtomicU64::new(0),
        }
    }

    fn interrupted(&self) -> bool {
        self.generation != interruption_generation()
    }
}

/// A voice output queue that can be used by the application's transport worker.
#[derive(Clone)]
pub struct VoicePlaybackSender(Weak<PlaybackQueue>);

impl VoicePlayback {
    /// Open the default output device on the thread that will own it.
    pub fn open() -> Result<Self, MediaError> {
        Self::open_at(interruption_generation())
    }

    fn open_at(generation: u32) -> Result<Self, MediaError> {
        #[cfg(target_os = "android")]
        let focus = crate::android_focus::AudioFocusLease::acquire_voice()
            .map_err(|error| MediaError(error.into()))?;
        #[cfg(target_os = "android")]
        if !focus.is_current() {
            return Err(MediaError("voice playback lost audio focus".into()));
        }
        let queue = Arc::new(PlaybackQueue::new(generation));
        let device = AudioDevice::open(queue, render_voice)?;
        if device.state.interrupted() {
            return Err(MediaError(
                "voice playback interrupted while opening".into(),
            ));
        }
        Ok(Self {
            device,
            #[cfg(target_os = "android")]
            _focus: focus,
        })
    }

    pub fn sender(&self) -> VoicePlaybackSender {
        VoicePlaybackSender(Arc::downgrade(&self.device.state))
    }
}

impl VoicePlaybackSender {
    /// Returns false after device closure, loss of focus, or output interruption.
    pub fn push(&self, frame: &VoiceFrame) -> bool {
        let Some(queue) = self.0.upgrade() else {
            return false;
        };
        let mut samples = queue
            .samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if queue.interrupted() {
            samples.clear();
            return false;
        }
        let excess =
            (samples.len() + SAMPLES_PER_FRAME).saturating_sub(QUEUE_FRAMES * SAMPLES_PER_FRAME);
        samples.drain(..excess);
        samples.extend(frame.samples.iter().map(|sample| {
            if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }));
        true
    }

    /// Mono samples consumed by the device callback, excluding silence used on underrun.
    pub fn played_samples(&self) -> Option<u64> {
        let queue = self.0.upgrade()?;
        (!queue.interrupted()).then(|| queue.played_samples.load(Ordering::Relaxed))
    }

    fn clear(&self) {
        if let Some(queue) = self.0.upgrade() {
            queue
                .samples
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
        }
    }
}

/// The result of offering a frame to a background playback device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoicePlaybackWrite {
    Accepted,
    Opening,
    Stopped,
}

enum PlaybackState {
    Opening,
    Ready(VoicePlaybackSender),
    Failed(MediaError),
    Stopped,
}

struct PlaybackControl {
    generation: u32,
    state: Mutex<PlaybackState>,
    changed: Condvar,
}

impl PlaybackControl {
    fn interrupted(&self) -> bool {
        self.generation != interruption_generation()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PlaybackState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn run(&self, open: impl FnOnce() -> Result<VoicePlayback, MediaError>) {
        {
            let mut state = self.lock();
            if self.interrupted() || matches!(*state, PlaybackState::Stopped) {
                *state = PlaybackState::Stopped;
                return;
            }
        }
        let playback = open();
        let mut state = self.lock();
        if self.interrupted() || matches!(*state, PlaybackState::Stopped) {
            *state = PlaybackState::Stopped;
            return;
        }
        let device = match playback {
            Ok(device) => device,
            Err(error) => {
                *state = PlaybackState::Failed(error);
                return;
            }
        };
        *state = PlaybackState::Ready(device.sender());
        while matches!(*state, PlaybackState::Ready(_)) && !self.interrupted() {
            // An OS interruption may stop the device callbacks entirely. The
            // worker must release the output even if the transport is idle.
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                state = self
                    .changed
                    .wait_timeout(state, Duration::from_millis(100))
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
        *state = PlaybackState::Stopped;
        drop(state);
        drop(device);
    }
}

/// Opens and closes the native device on an audio worker. Frames can be queued by
/// any transport thread once the device is ready.
pub struct VoicePlaybackWorker(Arc<PlaybackControl>);

impl VoicePlaybackWorker {
    pub fn start() -> Result<Self, MediaError> {
        let control = Arc::new(PlaybackControl {
            generation: interruption_generation(),
            state: Mutex::new(PlaybackState::Opening),
            changed: Condvar::new(),
        });
        let worker = control.clone();
        std::thread::Builder::new()
            .name("xrack-voice-playback".into())
            .spawn(move || worker.run(|| VoicePlayback::open_at(worker.generation)))
            .map_err(|error| MediaError(format!("start voice playback thread: {error}")))?;
        Ok(Self(control))
    }

    /// An interrupted stream is terminal. Start a new worker to resume with fresh frames.
    pub fn push(&self, frame: &VoiceFrame) -> Result<VoicePlaybackWrite, MediaError> {
        if self.0.interrupted() {
            self.stop();
            return Ok(VoicePlaybackWrite::Stopped);
        }
        match &*self.0.lock() {
            PlaybackState::Opening => Ok(VoicePlaybackWrite::Opening),
            PlaybackState::Ready(sender) if sender.push(frame) => Ok(VoicePlaybackWrite::Accepted),
            PlaybackState::Failed(error) => Err(MediaError(error.to_string())),
            PlaybackState::Ready(_) | PlaybackState::Stopped => Ok(VoicePlaybackWrite::Stopped),
        }
    }

    pub fn played_samples(&self) -> Result<u64, MediaError> {
        match &*self.0.lock() {
            PlaybackState::Ready(sender) => Ok(sender.played_samples().unwrap_or(0)),
            PlaybackState::Failed(error) => Err(MediaError(error.to_string())),
            PlaybackState::Opening | PlaybackState::Stopped => Ok(0),
        }
    }

    /// Stop accepting frames immediately and request that the worker release the device.
    pub fn stop(&self) {
        let mut state = self.0.lock();
        if let PlaybackState::Ready(sender) = &*state {
            sender.clear();
        }
        *state = PlaybackState::Stopped;
        drop(state);
        self.0.changed.notify_all();
    }
}

impl Drop for VoicePlaybackWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

unsafe extern "C" fn render_voice(user: *mut c_void, output: *mut f32, frames: u32, _delay: u32) {
    // AudioDevice keeps the queue alive and miniaudio supplies interleaved stereo.
    let queue = unsafe { &*user.cast::<PlaybackQueue>() };
    let output =
        unsafe { std::slice::from_raw_parts_mut(output, frames as usize * PLAYBACK_CHANNELS) };
    let Ok(mut samples) = queue.samples.try_lock() else {
        output.fill(0.0);
        return;
    };
    if queue.interrupted() {
        samples.clear();
        output.fill(0.0);
        return;
    }
    let consumed = samples.len().min(frames as usize);
    for stereo in output.as_chunks_mut::<PLAYBACK_CHANNELS>().0 {
        stereo.fill(samples.pop_front().unwrap_or(0.0));
    }
    if queue.interrupted() {
        samples.clear();
        output.fill(0.0);
        return;
    }
    queue
        .played_samples
        .fetch_add(consumed as u64, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::Future,
        task::{Context, Poll, Wake, Waker},
    };

    struct ReceiveWake(AtomicBool);

    impl Wake for ReceiveWake {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    #[test]
    fn async_receive_wakes_on_frame_failure_and_explicit_stop() {
        let capture = VoiceCapture::opening();
        let notification = Arc::new(ReceiveWake(AtomicBool::new(false)));
        let waker = Waker::from(notification.clone());
        let mut cx = Context::from_waker(&waker);
        let mut discarded = Box::pin(capture.recv());
        assert!(discarded.as_mut().poll(&mut cx).is_pending());
        drop(discarded);

        let mut receive = Box::pin(capture.recv());
        assert!(receive.as_mut().poll(&mut cx).is_pending());
        capture.queue.push(
            VoiceFrame {
                sequence: 3,
                samples: [0.25; SAMPLES_PER_FRAME],
            },
            &capture.cancelled,
        );
        assert!(notification.0.swap(false, Ordering::Relaxed));
        assert!(matches!(
            receive.as_mut().poll(&mut cx),
            Poll::Ready(Ok(Some(VoiceFrame { sequence: 3, .. })))
        ));

        let mut receive = Box::pin(capture.recv());
        assert!(receive.as_mut().poll(&mut cx).is_pending());
        capture
            .queue
            .set_status(CaptureStatus::Failed("device disconnected".into()));
        assert!(notification.0.swap(false, Ordering::Relaxed));
        assert!(matches!(
            receive.as_mut().poll(&mut cx),
            Poll::Ready(Err(MediaError(reason))) if reason == "device disconnected"
        ));

        let capture = VoiceCapture::opening();
        let mut receive = Box::pin(capture.recv());
        assert!(receive.as_mut().poll(&mut cx).is_pending());
        capture.stop();
        assert!(notification.0.load(Ordering::Relaxed));
        assert!(matches!(
            receive.as_mut().poll(&mut cx),
            Poll::Ready(Ok(None))
        ));
        assert_eq!(capture.status(), CaptureStatus::Stopping);
    }

    #[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
    #[test]
    fn ffmpeg_input_becomes_10ms_mono_frames_without_opening_a_microphone() {
        use std::io::Write;
        let mut source = tempfile::NamedTempFile::new().unwrap();
        let frames = 1_764_u32;
        let bytes = frames * 4;
        source.write_all(b"RIFF").unwrap();
        source.write_all(&(36 + bytes).to_le_bytes()).unwrap();
        source.write_all(b"WAVEfmt ").unwrap();
        for value in [
            16_u32.to_le_bytes(),
            [1, 0, 2, 0],
            44_100_u32.to_le_bytes(),
            176_400_u32.to_le_bytes(),
            [4, 0, 16, 0],
        ] {
            source.write_all(&value).unwrap();
        }
        source.write_all(b"data").unwrap();
        source.write_all(&bytes.to_le_bytes()).unwrap();
        for index in 0..frames {
            let signal = if index % 32 < 16 {
                8_000_i16
            } else {
                -8_000_i16
            };
            source.write_all(&signal.to_le_bytes()).unwrap();
            source.write_all(&(signal / 2).to_le_bytes()).unwrap();
        }
        source.flush().unwrap();
        let source = source.into_temp_path();
        let name = CString::new(source.to_str().unwrap()).unwrap();
        let capture = VoiceCapture::start_source(c"wav", Some(name)).unwrap();
        for sequence in 0..4 {
            let frame = capture
                .wait_frame(Duration::from_secs(3))
                .unwrap_or_else(|| panic!("capture frame {sequence}: {:?}", capture.status()));
            assert_eq!(frame.sequence, sequence);
            assert!(frame.samples.iter().any(|value| value.abs() > 0.05));
            assert!(
                frame
                    .samples
                    .iter()
                    .all(|value| value.is_finite() && value.abs() < 1.0)
            );
        }
        assert!(capture.wait_frame(Duration::from_secs(3)).is_none());
        assert!(capture.wait_stopped(Duration::from_secs(3)));
        assert_eq!(capture.status(), CaptureStatus::Stopped);
        capture.stop();
        assert!(capture.try_frame().is_none());
    }

    #[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
    #[test]
    fn native_null_input_delivers_pcm_and_can_release_the_device() {
        let capture =
            VoiceCapture::start_worker(|queue, cancelled| capture_native(queue, cancelled, true))
                .unwrap();
        let first = capture.wait_frame(Duration::from_secs(3)).unwrap();
        let next = capture.wait_frame(Duration::from_secs(3)).unwrap();
        assert!(next.sequence > first.sequence);
        assert_eq!(first.samples, [0.0; SAMPLES_PER_FRAME]);
        assert_eq!(next.samples, [0.0; SAMPLES_PER_FRAME]);
        capture.stop();
        assert!(capture.wait_stopped(Duration::from_secs(3)));
        assert_eq!(capture.status(), CaptureStatus::Stopped);
    }

    #[test]
    fn stop_clears_frames_and_prevents_a_late_open_from_reviving_capture() {
        let capture = VoiceCapture::opening();
        let frame = VoiceFrame {
            sequence: 0,
            samples: [0.5; SAMPLES_PER_FRAME],
        };
        capture.queue.push(frame.clone(), &capture.cancelled);
        capture.stop();
        capture.queue.set_status(CaptureStatus::Capturing);
        capture.queue.push(frame, &capture.cancelled);
        assert_eq!(capture.status(), CaptureStatus::Stopping);
        assert!(capture.try_frame().is_none());
        assert!(capture.queue.data.lock().unwrap().frames.is_empty());
        assert!(!capture.wait_stopped(Duration::ZERO));
        capture
            .queue
            .set_status(CaptureStatus::Failed("cancelled opening device".into()));
        assert!(capture.wait_stopped(Duration::ZERO));
        assert_eq!(capture.status(), CaptureStatus::Stopped);
    }

    #[test]
    fn interrupted_output_discards_the_queue_and_rejects_late_packets() {
        let previous = interruption_generation().wrapping_sub(1);
        let queue = Arc::new(PlaybackQueue::new(previous));
        queue
            .samples
            .lock()
            .unwrap()
            .extend([0.9; SAMPLES_PER_FRAME]);
        let sender = VoicePlaybackSender(Arc::downgrade(&queue));
        let mut output = [1.0; 8];
        // SAFETY: The queue lives for the callback and the output contains four stereo frames.
        unsafe {
            render_voice(
                Arc::as_ptr(&queue).cast_mut().cast(),
                output.as_mut_ptr(),
                4,
                0,
            );
        }
        assert_eq!(output, [0.0; 8]);
        assert_eq!(queue.played_samples.load(Ordering::Relaxed), 0);
        assert!(queue.samples.lock().unwrap().is_empty());
        let frame = VoiceFrame {
            sequence: 3,
            samples: [0.5; SAMPLES_PER_FRAME],
        };
        assert!(!sender.push(&frame));
        let worker = VoicePlaybackWorker(Arc::new(PlaybackControl {
            generation: previous,
            state: Mutex::new(PlaybackState::Ready(sender)),
            changed: Condvar::new(),
        }));
        assert_eq!(worker.push(&frame).unwrap(), VoicePlaybackWrite::Stopped);
        assert_eq!(worker.played_samples().unwrap(), 0);
        let fresh = Arc::new(PlaybackQueue::new(interruption_generation()));
        assert!(VoicePlaybackSender(Arc::downgrade(&fresh)).push(&frame));
        assert_eq!(worker.push(&frame).unwrap(), VoicePlaybackWrite::Stopped);
    }

    #[test]
    fn an_interruption_during_startup_cannot_open_an_obsolete_output() {
        let control = PlaybackControl {
            generation: interruption_generation().wrapping_sub(1),
            state: Mutex::new(PlaybackState::Opening),
            changed: Condvar::new(),
        };
        control.run(|| panic!("stale output opened the device"));
        assert!(matches!(*control.lock(), PlaybackState::Stopped));
    }

    #[test]
    fn voice_output_is_bounded_and_supplies_stereo_or_silence() {
        let queue = Arc::new(PlaybackQueue::new(interruption_generation()));
        let sender = VoicePlaybackSender(Arc::downgrade(&queue));
        for sequence in 0..=QUEUE_FRAMES {
            let frame = VoiceFrame {
                sequence: sequence as u64,
                samples: [sequence as f32 / QUEUE_FRAMES as f32; SAMPLES_PER_FRAME],
            };
            assert!(sender.push(&frame));
        }
        assert_eq!(
            queue.samples.lock().unwrap().len(),
            QUEUE_FRAMES * SAMPLES_PER_FRAME
        );
        let mut output = [0.0; 4];
        unsafe {
            render_voice(
                Arc::as_ptr(&queue).cast_mut().cast(),
                output.as_mut_ptr(),
                2,
                0,
            )
        };
        assert_eq!(output, [1.0 / QUEUE_FRAMES as f32; 4]);
        assert_eq!(sender.played_samples(), Some(2));
        queue.samples.lock().unwrap().clear();
        unsafe {
            render_voice(
                Arc::as_ptr(&queue).cast_mut().cast(),
                output.as_mut_ptr(),
                2,
                0,
            )
        };
        assert_eq!(output, [0.0; 4]);
        drop(queue);
        assert!(!sender.push(&VoiceFrame {
            sequence: 0,
            samples: [0.0; SAMPLES_PER_FRAME]
        }));
    }
}
