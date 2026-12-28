//! Video is presented against the audio device clock when a soundtrack exists.
#[cfg(target_os = "android")]
use crate::android_focus::AudioFocusLease;
use crate::{
    MediaError, VideoDecoder, VideoFrame,
    audio_device::interruption_generation,
    decoder::{LiveWindow, check, is_network},
    subtitles,
};
use crate::{
    ff,
    native::{AudioDevice, media_function},
};
use std::{
    collections::VecDeque,
    ffi::c_void,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use xrack_runtime::{
    MediaCommand, MediaFrame, MediaOptions, MediaSession, MediaState, MediaStatus,
};

pub(super) use crate::audio_device::{PLAYBACK_CHANNELS as CHANNELS, PLAYBACK_RATE as RATE};
const AUDIO_AHEAD: u64 = RATE as u64 / 3;
// Up to 1.5 seconds of device time for playing local files. At 4x this
// targets 2.2 MiB of stereo PCM plus the final decoder block.
const LOCAL_AUDIO_AHEAD: u64 = RATE as u64 * 3 / 2;
const AUDIO_PRIME: u64 = RATE as u64 / 20;
// Also bound the packet count for tiny or discontinuous network packets.
const AUDIO_PACKETS: usize = 512;
const VIDEO_AHEAD: f64 = 0.25;
const VIDEO_BYTES_AHEAD: usize = 64 * 1024 * 1024;

impl AudioDevice<Shared> {
    fn last_callback_elapsed(&self) -> Duration {
        let millis = self.state.audio_callback.load(Ordering::Relaxed);
        self.state
            .started
            .elapsed()
            .saturating_sub(Duration::from_millis(millis))
    }
}

pub(super) struct AudioBlock {
    pub(super) start: u64,
    pub(super) samples: Vec<f32>,
}

impl AudioBlock {
    pub(super) fn end(&self) -> u64 {
        self.start + (self.samples.len() / CHANNELS) as u64
    }
}

#[derive(Default)]
struct Playback {
    state: MediaState,
    requested_play: bool,
    local_file: bool,
    volume: f32,
    options: MediaOptions,
    stopped: bool,
    buffering: bool,
    completed: i64,
    subtitle_dirty: bool,
    audio_track_dirty: bool,
    reopen: bool,
    go_live: bool,
    live_edge: f64,
    subtitles: Vec<subtitles::Cue>,
    clock: crate::playout::Clock,
    published: Option<crate::playout::Control>,
    underruns: u64,
    dirty: bool,
    request: Option<f64>,
    epoch: u64,
    audio_generation: u32,

    audio: bool,
    audio_eof: bool,
    audio_blocks: VecDeque<Arc<AudioBlock>>,
    // The callback only advances this index. The producer retires PCM.
    consumed: usize,
    video: VecDeque<(f64, MediaFrame)>,
    video_eof: bool,
    anchor: Option<(f64, Instant)>,
}

impl Playback {
    fn update_window(&mut self, window: LiveWindow) {
        self.dirty |= !self.state.seekable
            || self.state.seek_start != window.start
            || self.state.seek_end != window.end;
        self.state.seekable = true;
        self.state.seek_start = window.start;
        self.state.seek_end = window.end;
        self.live_edge = window.edge;
    }

    fn seek_window(&self) -> LiveWindow {
        LiveWindow {
            start: self.state.seek_start,
            end: self.state.seek_end,
            edge: self.live_edge,
        }
    }

    fn reset(&mut self, position: f64) {
        self.epoch = self.epoch.wrapping_add(1);
        self.request = Some(position);
        self.state.position = position;
        self.state.frame = None;
        self.state.subtitle.clear();
        self.state.ready = false;
        self.state.status = MediaStatus::Seeking;
        self.state.buffer_progress = 0.0;
        self.buffering = false;
        self.clock.fraction = 0.0;
        self.state.playing = false;
        self.state.ended = false;
        self.audio_blocks.clear();
        self.consumed = 0;
        self.clock.cursor = sample_index(position);
        self.clock.submitted.clear();
        self.clock.resume_at = self.clock.tail_until.take().or(self.clock.resume_at);
        self.audio_eof = false;
        self.video.clear();
        self.video_eof = false;
        self.anchor = None;
    }

    // Seeking to the endpoint is an explicit request to finish. Normal
    // playback can reach the declared duration with pictures still queued.
    fn seeking_end(&self) -> bool {
        !self.state.ready
            && self.state.status == MediaStatus::Seeking
            && self.state.duration > 0.
            && self.state.position >= self.state.duration
    }

    fn position(&self, now: Instant) -> f64 {
        if let Some(&(start, end, at, rate)) =
            self.clock.submitted.iter().rev().find(|span| span.2 <= now)
        {
            let played = sample_index(now.saturating_duration_since(at).as_secs_f64() * rate);
            return seconds(start.saturating_add(played).min(end));
        }
        self.anchor.map_or(self.state.position, |(position, at)| {
            position + now.saturating_duration_since(at).as_secs_f64() * self.options.playback_rate
        })
    }

    fn pause(&mut self, now: Instant) {
        if self.state.playing {
            self.state.position = self.position(now).max(self.state.position);
            if self.state.duration > 0. {
                self.state.position = self.state.position.min(self.state.duration);
            }
            self.state.playing = false;
            self.anchor = None;
        }
        // An ordinary pause keeps the decoder and the queued samples. An
        // immediate Play can resume without a seek or a stale preview.
        self.requested_play = false;
    }

    fn audio_ahead(&self) -> u64 {
        self.audio_blocks
            .back()
            .map_or(0, |block| block.end().saturating_sub(self.clock.cursor))
    }

    fn audio_empty(&self) -> bool {
        self.consumed == self.audio_blocks.len()
    }

    fn audio_target(&self, frames: u64) -> u64 {
        (frames as f64 * self.options.playback_rate.clamp(1., 4.)).ceil() as u64
    }

    fn audio_goal(&self) -> u64 {
        let ordinary = self.audio_target(AUDIO_AHEAD);
        if !self.local_file || self.state.live || !self.state.seekable || !self.requested_play {
            return ordinary;
        }
        // Avoid reading most of a short movie to fill a long-file reserve.
        // Readiness still uses AUDIO_PRIME, even after a seek or track change.
        let extra = self
            .audio_target(LOCAL_AUDIO_AHEAD)
            .min(sample_index(self.state.duration) / 4);
        ordinary.max(extra)
    }

    fn primed(&self) -> bool {
        !self.audio
            || self.audio_eof
            || self.audio_ahead() >= self.audio_target(AUDIO_PRIME)
            || self.audio_blocks.len().saturating_sub(self.consumed) >= AUDIO_PACKETS
    }

    fn update_buffer(&mut self) {
        if self.buffering || !self.state.ready {
            if self.primed() {
                self.dirty |= self.buffering;
                self.buffering = false;
                self.state.buffer_progress = 1.;
            } else {
                self.state.buffer_progress =
                    self.audio_ahead() as f64 / self.audio_target(AUDIO_PRIME) as f64;
            }
        }
    }

    fn observe_audio_interruption(&mut self, generation: u32, now: Instant) {
        if std::mem::replace(&mut self.audio_generation, generation) != generation
            && (self.state.has_audio || self.state.status == MediaStatus::Loading)
        {
            let reseek = self.state.playing && self.state.seekable;
            self.pause(now);
            if reseek {
                // A device interruption, unlike a user pause, can lose the
                // already submitted tail. Seek back to the audible sample.
                self.reset(self.state.position);
            }
        }
    }

    fn control(&self) -> crate::playout::Control {
        crate::playout::Control {
            epoch: self.epoch,
            active: self.audio
                && self.state.playing
                && self.requested_play
                && !self.buffering
                && !(self.audio_eof && self.audio_empty()),
            rate: self.options.playback_rate,
            volume: self.volume,
            generation: self.audio_generation,
            underruns: self.underruns,
            eof: self.audio_eof,
            end: self.audio_blocks.back().map_or(0, |b| b.end()),
            refill: self.audio_goal() / 2,
        }
    }

    fn consume(&mut self) {
        while self
            .audio_blocks
            .get(self.consumed)
            .is_some_and(|b| b.end() <= self.clock.cursor)
        {
            self.consumed += 1;
        }
    }

    fn collect(&mut self, output: &crate::playout::Output) {
        if let Some(report) = output.progress()
            && report.epoch == Some(self.epoch)
            && self.audio
        {
            self.clock.copy(&report.clock);
            self.consume();
            if report.underruns != self.underruns {
                self.underruns = report.underruns;
                self.buffering = true;
            }
        }
    }

    fn publish(&mut self, output: &crate::playout::Output) {
        if !self.audio && self.published.is_none() {
            return;
        }
        let key = self.control();
        if self.published != Some(key) {
            output.submit(key, &self.clock, &self.audio_blocks);
            self.published = Some(key);
        }
    }

    #[cfg(test)]
    fn fill_audio(&mut self, output: &mut [f32], delay: u32, now: Instant) {
        let key = self.control();
        if self
            .clock
            .fill(&key, &self.audio_blocks, output, delay, now)
        {
            self.buffering = true;
            self.underruns = self.underruns.wrapping_add(1);
        }
        self.consume();
    }
}

struct Shared {
    output: crate::playout::Output,
    state: Mutex<Playback>,
    wake: Condvar,
    cancelled: Arc<AtomicBool>,
    audio_callback: std::sync::atomic::AtomicU64,
    started: Instant,
}

unsafe extern "C" fn render_audio(user: *mut c_void, samples: *mut f32, frames: u32, delay: u32) {
    // The device guarantees a writable interleaved stereo buffer for this callback.
    let output = unsafe { std::slice::from_raw_parts_mut(samples, frames as usize * CHANNELS) };
    output.fill(0.0);
    let shared = unsafe { &*user.cast::<Shared>() };
    shared.audio_callback.store(
        shared.started.elapsed().as_millis() as u64,
        Ordering::Relaxed,
    );
    if !shared.cancelled.load(Ordering::Relaxed)
        && shared
            .output
            .render(output, delay, Instant::now(), interruption_generation())
    {
        shared.wake.notify_one();
    }
}

pub(super) fn seconds(samples: u64) -> f64 {
    samples as f64 / f64::from(RATE)
}

fn sample_index(seconds: f64) -> u64 {
    (seconds * f64::from(RATE)).round() as u64
}

// Host and worker mutations publish a complete window before releasing
// the state lock. Publication never runs on the device callback.
struct Access<'a> {
    output: &'a crate::playout::Output,
    guard: Option<std::sync::MutexGuard<'a, Playback>>,
}
impl std::ops::Deref for Access<'_> {
    type Target = Playback;
    #[expect(
        clippy::expect_used,
        reason = "only into_wait consumes the guard along with self"
    )]
    fn deref(&self) -> &Playback {
        self.guard.as_deref().expect("live playback guard")
    }
}
impl std::ops::DerefMut for Access<'_> {
    #[expect(
        clippy::expect_used,
        reason = "only into_wait consumes the guard along with self"
    )]
    fn deref_mut(&mut self) -> &mut Playback {
        self.guard.as_deref_mut().expect("live playback guard")
    }
}
impl Drop for Access<'_> {
    fn drop(&mut self) {
        if let Some(playback) = self.guard.as_deref_mut() {
            playback.publish(self.output);
        }
    }
}
impl<'a> Access<'a> {
    #[expect(
        clippy::expect_used,
        reason = "the guard has not been taken until self is consumed"
    )]
    fn into_wait(mut self) -> std::sync::MutexGuard<'a, Playback> {
        let mut guard = self.guard.take().expect("live playback guard");
        guard.publish(self.output);
        guard
    }
}
impl Shared {
    fn access<'a>(&'a self, mut state: std::sync::MutexGuard<'a, Playback>) -> Access<'a> {
        state.collect(&self.output);
        Access {
            output: &self.output,
            guard: Some(state),
        }
    }
    fn playback(&self) -> Access<'_> {
        self.access(
            self.state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

struct Session(
    Arc<Shared>,
    #[cfg(target_os = "android")] Option<AudioFocusLease>,
);

impl Session {
    fn new(shared: Arc<Shared>) -> Self {
        Self(
            shared,
            #[cfg(target_os = "android")]
            None,
        )
    }

    #[cfg(target_os = "android")]
    fn refresh_audio_focus(&mut self, now: Instant) {
        let (request, ready) = {
            let mut playback = self.0.playback();
            playback.observe_audio_interruption(interruption_generation(), now);
            (
                playback.requested_play && playback.audio,
                playback.state.ready,
            )
        };
        if !request || self.1.as_ref().is_some_and(|lease| !lease.is_current()) {
            self.1.take();
        }
        if request && ready && self.1.is_none() {
            match AudioFocusLease::acquire() {
                Ok(lease) => {
                    self.1 = Some(lease);
                    let mut playback = self.0.playback();
                    if playback.state.audio_error == "Android did not grant audio focus" {
                        playback.state.audio_error.clear();
                    }
                }
                Err(error) => {
                    let mut playback = self.0.playback();
                    playback.pause(now);
                    playback.state.audio_error = error.into();
                }
            }
        }
    }
}

pub fn install() {
    xrack_runtime::register_media_backend(open);
    crate::install_sound_effects();
}

fn open(path: &Path, autoplay: bool, volume: f64) -> Result<Box<dyn MediaSession>, String> {
    let (session, _worker) = start_session(path, autoplay, volume)?;
    Ok(Box::new(session))
}

fn start_session(
    path: &Path,
    autoplay: bool,
    volume: f64,
) -> Result<(Session, std::thread::JoinHandle<()>), String> {
    let shared = Arc::new(Shared {
        output: Default::default(),
        state: Mutex::new(Playback {
            requested_play: autoplay,
            local_file: !is_network(path),
            state: MediaState {
                status: MediaStatus::Loading,
                ..MediaState::default()
            },
            volume: volume as f32,
            audio_generation: interruption_generation(),
            ..Playback::default()
        }),
        wake: Condvar::new(),
        cancelled: Arc::default(),
        audio_callback: Default::default(),
        started: Instant::now(),
    });
    let producer = shared.clone();
    let path = path.to_path_buf();
    let worker = std::thread::Builder::new()
        .name("xrack-media".into())
        .spawn(move || {
            if let Err(error) = decode(path, &producer) {
                let mut playback = producer.playback();
                if producer.cancelled.load(Ordering::Relaxed) {
                    return;
                }
                playback.state.error = error.to_string();
                playback.state.status = MediaStatus::Failed;
                playback.dirty = true;
                playback.state.playing = false;
                playback.state.ready = false;
                playback.requested_play = false;
            }
        })
        .map_err(|error| error.to_string())?;
    Ok((Session::new(shared), worker))
}

impl Drop for Session {
    fn drop(&mut self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
        let _state = self.0.playback();
        self.0.wake.notify_one();
    }
}

impl MediaSession for Session {
    fn command(&mut self, command: MediaCommand) {
        let mut playback = self.0.playback();
        match command {
            MediaCommand::Play => {
                playback.observe_audio_interruption(interruption_generation(), Instant::now());
                let was_stopped = std::mem::take(&mut playback.stopped);
                if playback.state.live {
                    playback.go_live |= was_stopped || playback.state.ended;
                } else {
                    playback.reopen |= was_stopped && !playback.state.seekable;
                }
                if playback.state.ended || playback.seeking_end() {
                    playback.completed = 0;
                    if playback.state.live {
                        playback.go_live = true;
                    } else if playback.state.seekable {
                        playback.reset(0.0);
                    } else {
                        playback.reopen = true;
                    }
                }
                playback.requested_play = true;
            }
            MediaCommand::Pause => playback.pause(Instant::now()),
            MediaCommand::Stop => {
                playback.requested_play = false;
                playback.stopped = true;
                playback.go_live = false;
                playback.completed = 0;
                if playback.state.live {
                    let position = playback.position(Instant::now());
                    playback.reset(position);
                    playback.request = None;
                    playback.state.ready = true;
                } else if playback.state.seekable {
                    playback.reset(0.0);
                } else {
                    playback.state.playing = false;
                    playback.anchor = None;
                    playback.audio_blocks.clear();
                    playback.consumed = 0;
                    playback.video.clear();
                    playback.state.frame = None;
                    playback.state.subtitle.clear();
                    playback.epoch = playback.epoch.wrapping_add(1);
                }
            }
            MediaCommand::Seek(position) if position.is_finite() && playback.state.seekable => {
                playback.go_live = false;
                playback.stopped = false;
                let duration = playback.state.duration;
                let position = if playback.state.live {
                    playback.seek_window().clamp(position)
                } else if duration > 0.0 {
                    position.clamp(0.0, duration)
                } else {
                    position.max(0.0)
                };
                if playback.state.duration > 0.0 && position == playback.state.duration {
                    playback.requested_play = false;
                    playback.reset((position - 1.0 / f64::from(RATE)).max(0.0));
                    playback.state.position = position;
                } else {
                    playback.reset(position);
                }
            }
            MediaCommand::Seek(_) => {}
            MediaCommand::GoLive if playback.state.live => {
                playback.stopped = false;
                playback.requested_play = true;
                playback.go_live = true;
                playback.request = None;
            }
            MediaCommand::GoLive => {}
        }
        self.0.wake.notify_one();
    }

    fn set_volume(&mut self, volume: f64) {
        self.0.playback().volume = volume as f32;
    }

    fn configure(&mut self, options: &MediaOptions) {
        let mut playback = self.0.playback();
        let now = Instant::now();
        let changed_rate = playback.options.playback_rate != options.playback_rate;
        if changed_rate && playback.state.playing && playback.anchor.is_some() {
            let position = playback.position(now);
            playback.anchor = Some((position, now));
        }
        playback.subtitle_dirty |= playback.options.subtitle_file != options.subtitle_file
            || playback.options.subtitle_track != options.subtitle_track;
        playback.audio_track_dirty |= playback.options.audio_track != options.audio_track;
        playback.options = options.clone();
        self.0.wake.notify_one();
    }

    fn sample(&mut self, now: Instant) -> MediaState {
        #[cfg(target_os = "android")]
        self.refresh_audio_focus(now);
        let mut playback = self.0.playback();
        playback.observe_audio_interruption(interruption_generation(), now);
        if playback.state.ready {
            playback.update_buffer();
            if playback.requested_play && !playback.state.playing {
                playback.state.playing = true;
                if !playback.audio {
                    playback.anchor = Some((playback.state.position, now));
                }
            }
            if playback.state.playing {
                if playback.audio
                    && playback.audio_eof
                    && playback.audio_empty()
                    && playback.clock.tail_until.is_none_or(|at| now >= at)
                    && playback.anchor.is_none()
                {
                    let position = playback.position(now);
                    playback.clock.submitted.clear();
                    playback.anchor = Some((position, now));
                }
                let position = playback.position(now).max(playback.state.position);
                let duration = playback.state.duration;
                playback.state.position = if duration > 0.0 {
                    position.min(duration)
                } else if playback.state.live && playback.state.seekable {
                    position.min(playback.state.seek_end)
                } else {
                    position
                };
                // A muxer can report a duration slightly before the last
                // reordered picture. Only clamp the public playhead. Keep
                // using the playback clock to present that picture at its
                // actual PTS before finishing or looping.
                let video_position = if playback.state.live {
                    playback.state.position
                } else {
                    position
                } + 0.006;
                let mut presented = false;
                while playback
                    .video
                    .front()
                    .is_some_and(|(timestamp, _)| *timestamp <= video_position)
                    && let Some((_, frame)) = playback.video.pop_front()
                {
                    playback.state.frame = Some(frame);
                    presented = true;
                }
                if playback.video_eof
                    && playback.video.is_empty()
                    && (!playback.audio
                        || playback.audio_eof
                            && playback.audio_empty()
                            && playback.clock.tail_until.is_none_or(|at| now >= at))
                    && (duration == 0.0 || position >= duration)
                {
                    let next = playback.completed.saturating_add(1);
                    let repeat = playback.state.seekable
                        && !playback.state.live
                        && (playback.options.loops == -1 || next < playback.options.loops.max(1));
                    // Publish a newly dequeued last frame before rewinding.
                    if repeat {
                        if !presented {
                            playback.completed = next;
                            playback.reset(0.0);
                        }
                    } else {
                        playback.completed = next;
                        playback.state.ended = true;
                        playback.state.playing = false;
                        playback.requested_play = false;
                    }
                }
                self.0.wake.notify_one();
            } else if playback.state.frame.is_none()
                && playback
                    .video
                    .front()
                    .is_some_and(|(timestamp, _)| *timestamp <= playback.state.position)
            {
                playback.state.frame = playback.video.pop_front().map(|(_, frame)| frame);
            }
        }
        playback.state.at_live_edge = playback.state.live
            && playback.state.seekable
            && playback.seek_window().is_near_edge(playback.state.position);
        if playback.state.ready {
            playback.state.status = if playback.state.ended {
                MediaStatus::Ended
            } else if playback.stopped {
                MediaStatus::Stopped
            } else if playback.state.playing && playback.buffering {
                MediaStatus::Buffering
            } else if playback.state.playing {
                MediaStatus::Playing
            } else {
                MediaStatus::Paused
            };
        }
        playback.dirty = false;
        if playback.state.ready && !playback.stopped {
            playback.state.subtitle = subtitles::at(&playback.subtitles, playback.state.position);
        } else {
            playback.state.subtitle.clear();
        }
        let state = playback.state.clone();
        #[cfg(target_os = "android")]
        if !playback.requested_play {
            drop(playback);
            self.1.take();
        }
        state
    }

    fn active(&self) -> bool {
        let state = self.0.playback();
        !self.0.cancelled.load(Ordering::Relaxed)
            && (state.dirty
                || state.state.error.is_empty()
                    && (!state.state.ready
                        || state.requested_play
                        || state.state.live
                        || state.audio_track_dirty
                        || state.subtitle_dirty
                        || state.reopen))
    }

    fn poll_interval(&self) -> Duration {
        let playback = self.0.playback();
        if playback.state.live
            && playback.state.ready
            && !playback.requested_play
            && !playback.dirty
        {
            Duration::from_millis(250)
        } else {
            Duration::from_millis(15)
        }
    }
}

fn video_frame(frame: VideoFrame) -> Result<MediaFrame, MediaError> {
    MediaFrame::new(frame.size, frame.rgba)
        .ok_or_else(|| MediaError("invalid decoded video frame".into()))
}

fn live_window(
    video: Option<&VideoDecoder>,
    audio: Option<&AudioDecoder>,
    refresh: bool,
) -> Option<LiveWindow> {
    match (video, audio) {
        (Some(video), Some(audio)) => video
            .live_window(refresh)?
            .intersect(audio.decoder.live_window(refresh)?),
        (Some(video), None) => video.live_window(refresh),
        (None, Some(audio)) => audio.decoder.live_window(refresh),
        (None, None) => None,
    }
}

/// Pace the selected HLS input by encoded packet bytes. The second demuxer
/// reads the same multiplexed data for audio and must not be charged again.
fn pace_input(shared: &Shared, bytes: u64, epoch: u64) {
    let mut remaining = bytes as f64 * 8.0;
    let mut playback = shared.playback();
    while remaining > 0.0
        && playback.epoch == epoch
        && !playback.go_live
        && !shared.cancelled.load(Ordering::Relaxed)
    {
        let bandwidth = playback.options.network_bandwidth as f64;
        if bandwidth == 0.0 || !playback.requested_play {
            break;
        }
        let start = Instant::now();
        let delay = Duration::from_secs_f64((remaining / bandwidth).min(0.1));
        let (raw, _) = shared
            .wake
            .wait_timeout(playback.into_wait(), delay)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        playback = shared.access(raw);
        remaining -= start.elapsed().as_secs_f64() * bandwidth;
    }
}

/// Start at the lowest rendition and change one step at a time. Queue
/// underruns drive downshifts; sustained playback with headroom drives upshifts.
struct Adaptive {
    last_change: Instant,
    underruns: u64,
}

impl Adaptive {
    fn choose(
        &mut self,
        now: Instant,
        current: usize,
        count: usize,
        underruns: u64,
        ahead: f64,
    ) -> Option<usize> {
        let elapsed = now.saturating_duration_since(self.last_change);
        let next =
            if current > 0 && underruns != self.underruns && elapsed >= Duration::from_secs(1) {
                current - 1
            } else if current + 1 < count
                && elapsed >= Duration::from_secs(8)
                && ahead >= 0.08
                && underruns == self.underruns
            {
                current + 1
            } else {
                if elapsed >= Duration::from_secs(8) && underruns != self.underruns {
                    self.last_change = now;
                    self.underruns = underruns;
                }
                return None;
            };
        self.underruns = underruns;
        self.last_change = now;
        Some(next)
    }
}

fn decode(path: PathBuf, shared: &Arc<Shared>) -> Result<(), MediaError> {
    let cancel = &shared.cancelled;
    let mut video = VideoDecoder::open_video(&path, cancel.clone())?;
    let mut variant = video.as_ref().map_or(0, |video| video.variants().0);
    let mut adaptive = Adaptive {
        last_change: Instant::now(),
        underruns: 0,
    };
    let track = shared.playback().options.audio_track;
    let selected = VideoDecoder::open_audio_track(&path, track, variant, cancel.clone());
    let mut audio = match selected {
        Ok(audio) => audio.map(AudioDecoder::new),
        Err(error) if video.is_some() => {
            shared.playback().state.audio_error = error.to_string();
            None
        }
        Err(error) => return Err(error),
    };
    {
        let mut state = shared.playback();
        if state.options.audio_track == track {
            state.audio_track_dirty = false;
        }
    }
    let input = video
        .as_ref()
        .or(audio.as_ref().map(|audio| &audio.decoder))
        .ok_or_else(|| MediaError("no playable audio or video streams".into()))?;
    let live = input.is_live();
    let mut origin = input.origin();
    if live && let Some(window) = input.live_window(false) {
        origin += window.start;
    }
    if let Some(video) = &mut video {
        video.set_live_origin(origin);
    }
    if let Some(audio) = &mut audio {
        audio.decoder.set_live_origin(origin);
    }
    let mut device = None;
    {
        let mut state = shared.playback();
        let input = video
            .as_ref()
            .or(audio.as_ref().map(|audio| &audio.decoder))
            .ok_or_else(|| MediaError("no playable audio or video streams".into()))?;
        state.state.duration = input.duration();
        state.state.live = live;
        if live {
            if let Some(window) = live_window(video.as_ref(), audio.as_ref(), false) {
                state.update_window(window);
                state.reset(window.clamp(window.edge));
            }
        } else {
            state.state.seekable =
                input.seekable() && audio.as_ref().is_none_or(|audio| audio.decoder.seekable());
            state.state.seek_end = input.duration();
        }
        state.state.has_video = video.is_some();
        state.state.has_audio = audio.is_some();
        state.state.audio_tracks = input.audio_tracks();
        state.state.subtitle_tracks = input.subtitle_tracks();
        state.state.title = input.title().into();
        state.state.bitrate = input.variants().2;
        state.video_eof = video.is_none();
        state.audio_eof = audio.is_none();
        state.audio = audio.is_some();
    }
    if audio.is_some() {
        match AudioDevice::open_effect(shared.clone(), render_audio) {
            Ok(output) => device = Some(output),
            Err(error) if video.is_some() => {
                let mut state = shared.playback();
                state.state.audio_error = error.to_string();
                state.audio = false;
                state.audio_eof = true;
            }
            Err(error) => return Err(error),
        }
    }
    let mut retry_audio = Instant::now() + Duration::from_secs(2);
    let mut next_video = None;
    let mut last_video = -1.0 / 30.0;
    let mut have_preview = false;
    let network = is_network(&path);
    let mut retries = 0u8;
    let mut refresh_at = Instant::now();
    let mut rendition = None;
    let mut subtitle_decoder = None;
    let mut next_cue: Option<subtitles::Cue> = None;
    'decode: loop {
        let mut playback = shared.playback();
        let consumed = std::mem::take(&mut playback.consumed);
        playback.audio_blocks.drain(..consumed);
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        if live && Instant::now() >= refresh_at {
            drop(playback);
            let window = live_window(video.as_ref(), audio.as_ref(), true);
            refresh_at = Instant::now() + Duration::from_millis(500);
            playback = shared.playback();
            if let Some(window) = window {
                if !playback.state.seekable && !have_preview && playback.state.position == 0.0 {
                    origin += window.start;
                    if let Some(video) = &mut video {
                        video.set_live_origin(origin);
                    }
                    if let Some(audio) = &mut audio {
                        audio.decoder.set_live_origin(origin);
                    }
                    playback.reset((window.edge - window.start).max(0.0));
                }
                let window = live_window(video.as_ref(), audio.as_ref(), false).unwrap_or(window);
                playback.update_window(window);
                if playback.requested_play && playback.state.position < window.start {
                    playback.reset(window.start);
                }
            }
        }
        if playback.go_live && playback.state.seekable {
            let window = playback.seek_window();
            playback.go_live = false;
            playback.reset(window.clamp(window.edge));
        }
        if playback.state.playing
            && playback.state.seekable
            && let Some(input) = video
                .as_ref()
                .or(audio.as_ref().map(|audio| &audio.decoder))
        {
            let (_, count, _) = input.variants();
            let video_ahead = playback
                .video
                .back()
                .map_or(0.0, |(pts, _)| *pts - playback.state.position);
            let audio_ahead = playback.audio_blocks.back().map_or(0.0, |block| {
                seconds(block.end().saturating_sub(playback.clock.cursor))
            });
            let ahead = if video.is_some() {
                video_ahead
            } else {
                audio_ahead
            };
            if let Some(next) =
                adaptive.choose(Instant::now(), variant, count, playback.underruns, ahead)
            {
                rendition = Some(next);
                playback.reopen = true;
            }
        }
        if std::mem::take(&mut playback.reopen) {
            playback.subtitle_dirty |= playback.options.subtitle_track >= 0;
            let position = playback.state.position;
            let seekable = playback.state.seekable;
            let track = playback.options.audio_track;
            let target = rendition.take().unwrap_or(variant);
            playback.reset(if seekable { position } else { 0.0 });
            playback.state.status = MediaStatus::Buffering;
            drop(playback);
            let reopened = (|| {
                let video = VideoDecoder::open_video_variant(&path, target, cancel.clone())?;
                let audio = VideoDecoder::open_audio_track(&path, track, target, cancel.clone())?
                    .map(AudioDecoder::new);
                if video.is_none() && audio.is_none() {
                    return Err(MediaError(
                        "media streams disappeared during reconnect".into(),
                    ));
                }
                Ok((video, audio))
            })();
            match reopened {
                Ok((next_video, next_audio)) => {
                    video = next_video;
                    audio = next_audio;
                    variant = target;
                }
                Err(_) if target != variant && !cancel.load(Ordering::Relaxed) => {
                    // Keep decoding the selected rendition if the alternative
                    // playlist or its probe segments are temporarily unavailable.
                }
                Err(error) => return Err(error),
            }
            if let Some(video) = &mut video {
                video.set_live_origin(origin);
            }
            if let Some(audio) = &mut audio {
                audio.decoder.set_live_origin(origin);
            }
            let window = live_window(video.as_ref(), audio.as_ref(), false);
            playback = shared.playback();
            if let Some(window) = window {
                playback.update_window(window);
            }
            if !seekable {
                playback.request = None;
            }
            playback.video_eof = video.is_none();
            playback.audio_eof = !playback.audio || audio.is_none();
            playback.state.bitrate = video
                .as_ref()
                .or(audio.as_ref().map(|audio| &audio.decoder))
                .map_or(0, |input| input.variants().2);
            have_preview = false;
            next_video = None;
            last_video = playback.state.position - 1.0 / 30.0;
        }
        if playback.stopped && (live || !playback.state.seekable) {
            playback.state.ready = true;
            playback.dirty = true;
            drop(
                shared
                    .wake
                    .wait_timeout(playback.into_wait(), Duration::from_millis(500))
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            continue;
        }
        macro_rules! receive {
            ($frame:expr) => {
                match $frame {
                    Ok(frame) => frame,
                    Err(_) if cancel.load(Ordering::Relaxed) => return Ok(()),
                    Err(_) if network && retries < 2 => {
                        retries += 1;
                        let mut playback = shared.playback();
                        if variant > 0 {
                            rendition = Some(variant - 1);
                            adaptive.last_change = Instant::now();
                            adaptive.underruns = playback.underruns;
                        }
                        playback.reopen = true;
                        continue 'decode;
                    }
                    Err(error) => return Err(error),
                }
            };
        }
        if std::mem::take(&mut playback.subtitle_dirty) {
            let file = playback.options.subtitle_file.clone();
            let track = playback.options.subtitle_track;
            let position = playback.state.position;
            drop(playback);
            next_cue = None;
            subtitle_decoder = None;
            let (cues, error) = if let Some(file) = &file {
                match subtitles::load(file) {
                    Ok(cues) => (cues, String::new()),
                    Err(error) => (Vec::new(), error),
                }
            } else if track >= 0 {
                match VideoDecoder::open_subtitle_track(&path, track, variant, cancel.clone()) {
                    Ok(Some(mut decoder)) => {
                        decoder.set_live_origin(origin);
                        if position > 0.0 && decoder.seekable() {
                            let _ = decoder.seek((position - 5.0).max(0.0));
                        }
                        subtitle_decoder = Some(decoder);
                        (Vec::new(), String::new())
                    }
                    Ok(None) => (Vec::new(), "subtitle track is unavailable".into()),
                    Err(error) => (Vec::new(), error.to_string()),
                }
            } else {
                (Vec::new(), String::new())
            };
            playback = shared.playback();
            if playback.options.subtitle_file == file && playback.options.subtitle_track == track {
                playback.subtitles = cues;
                playback.state.subtitle_error = error;
                playback.dirty = true;
            } else {
                subtitle_decoder = None;
            }
        }
        if std::mem::take(&mut playback.audio_track_dirty) && playback.state.seekable {
            let track = playback.options.audio_track;
            drop(playback);
            let selected = VideoDecoder::open_audio_track(&path, track, variant, cancel.clone());
            playback = shared.playback();
            if playback.options.audio_track == track {
                match selected {
                    Ok(Some(mut selected)) => {
                        selected.set_live_origin(origin);
                        audio = Some(AudioDecoder::new(selected));
                        let position = playback.state.position;
                        playback.reset(position);
                        playback.audio = device.is_some();
                    }
                    Err(error) => {
                        playback.state.audio_error = error.to_string();
                        playback.dirty = true;
                    }
                    Ok(None) => {}
                }
            }
        }
        #[cfg(target_os = "ios")]
        if playback.requested_play
            && let Some(output) = device.as_mut()
            && output.generation != playback.audio_generation
        {
            let generation = playback.audio_generation;
            drop(playback);
            let resumed = output.resume(generation);
            let mut playback = shared.playback();
            match resumed {
                Ok(()) => {
                    shared.audio_callback.store(
                        shared.started.elapsed().as_millis() as u64,
                        Ordering::Relaxed,
                    );
                    playback.state.audio_error.clear();
                }
                Err(error) => {
                    playback.pause(Instant::now());
                    playback.state.audio_error = error.to_string();
                }
            }
            playback.dirty = true;
            continue;
        }
        if playback.state.playing
            && device
                .as_ref()
                .is_some_and(|output| output.last_callback_elapsed() >= Duration::from_secs(2))
        {
            let position = playback.position(Instant::now());
            playback.state.audio_error = "audio output stopped; reconnecting".into();
            playback.state.position = position;
            playback.audio = false;
            playback.audio_eof = true;
            playback.buffering = false;
            playback.clock.submitted.clear();
            playback.anchor = Some((position, Instant::now()));
            drop(playback);
            drop(device.take());
            continue;
        }
        if device.is_none()
            && audio.is_some()
            && playback.state.seekable
            && playback.requested_play
            && Instant::now() >= retry_audio
        {
            drop(playback);
            retry_audio = Instant::now() + Duration::from_secs(2);
            if let Ok(output) = AudioDevice::open_effect(shared.clone(), render_audio) {
                device = Some(output);
                let mut state = shared.playback();
                let position = state.state.position;
                state.reset(position);
                state.audio = true;
                state.state.audio_error.clear();
            }
            continue;
        }
        let epoch = playback.epoch;
        if let Some(mut position) = playback.request.take() {
            if live {
                let window = live_window(video.as_ref(), audio.as_ref(), false);
                if let Some(window) = window {
                    position = window.clamp(position);
                    playback.state.position = position;
                    playback.clock.cursor = sample_index(position);
                }
            }
            drop(playback);
            if let Some(video) = &mut video {
                video.seek(position)?;
            }
            if let Some(audio) = &mut audio {
                audio.seek(position)?;
            }
            if let Some(decoder) = &mut subtitle_decoder
                && decoder.seekable()
            {
                let _ = decoder.seek((position - 5.0).max(0.0));
                next_cue = None;
                shared.playback().subtitles.clear();
            }
            let mut state = shared.playback();
            if state.epoch != epoch {
                continue;
            }
            state.video_eof = video.is_none();
            state.audio_eof = !state.audio;
            drop(state);
            have_preview = false;
            next_video = None;
            last_video = position - 1.0 / 30.0;
            continue;
        }
        let target = if playback.state.playing {
            playback
                .position(Instant::now())
                .max(playback.state.position)
        } else {
            playback.state.position
        };
        // Keep one frame at or before the clock. Drain stale successors on
        // the worker if the UI has not sampled for many display intervals.
        while playback.video.get(1).is_some_and(|v| v.0 <= target) {
            playback.video.pop_front();
        }
        let fill_audio = playback.audio
            && audio.is_some()
            && !playback.audio_eof
            && playback.audio_blocks.len() < AUDIO_PACKETS
            && playback.audio_ahead() < playback.audio_goal();
        let priority_audio = fill_audio && !playback.primed();
        let fill_subtitle = !priority_audio
            && subtitle_decoder.is_some()
            && next_cue
                .as_ref()
                .is_none_or(|cue| cue.start <= target + 0.5);
        let fill_video = !priority_audio
            && video.is_some()
            && !playback.video_eof
            && (!have_preview
                || (playback.video.len() < 8
                    && playback
                        .video
                        .iter()
                        .map(|(_, frame)| frame.rgba().len())
                        .sum::<usize>()
                        < VIDEO_BYTES_AHEAD
                    && playback
                        .video
                        .back()
                        .is_none_or(|frame| frame.0 < target + VIDEO_AHEAD)));
        if !fill_video && !fill_audio && !fill_subtitle {
            if live || playback.requested_play && audio.is_some() {
                drop(
                    shared
                        .wake
                        .wait_timeout(playback.into_wait(), Duration::from_millis(400))
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                );
            } else {
                drop(
                    shared
                        .wake
                        .wait(playback.into_wait())
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                );
            }
            continue;
        }
        drop(playback);

        if fill_subtitle && let Some(decoder) = &mut subtitle_decoder {
            let cue = next_cue
                .take()
                .map_or_else(|| decoder.next_cue(), |cue| Ok(Some(cue)));
            let mut state = shared.playback();
            if let Ok(Some(cue)) = cue {
                if cue.start > target + 0.5 {
                    next_cue = Some(cue);
                } else if state.epoch == epoch {
                    state.subtitles.retain(|cue| cue.end > target);
                    if cue.end > target {
                        state.subtitles.push(cue);
                        state
                            .subtitles
                            .sort_by(|left, right| left.start.total_cmp(&right.start));
                        state.dirty = true;
                    }
                }
            } else {
                if let Err(error) = cue {
                    state.state.subtitle_error = error.to_string();
                    state.dirty = true;
                }
                subtitle_decoder = None;
            }
        }

        if fill_audio && let Some(audio) = &mut audio {
            let block = receive!(audio.next());
            if network && video.is_none() {
                pace_input(shared, audio.decoder.take_packet_bytes(), epoch);
            }
            let mut playback = shared.playback();
            if playback.epoch == epoch {
                if let Some(block) = block {
                    if block.end() > playback.clock.cursor {
                        playback.audio_blocks.push_back(Arc::new(block));
                    }
                } else {
                    playback.audio_eof = true;
                }
            }
        }
        if fill_video && let Some(video) = &mut video {
            let frame = receive!(
                video.frame_at(target, &mut last_video, &mut next_video, || {
                    cancel.load(Ordering::Relaxed) || shared.playback().epoch != epoch
                })
            );
            if network {
                pace_input(shared, video.take_packet_bytes(), epoch);
            }
            let image = frame
                .map(|(timestamp, frame)| video_frame(frame).map(|v| (timestamp, v)))
                .transpose()?;
            let mut playback = shared.playback();
            if playback.epoch != epoch {
                continue;
            }
            if let Some((timestamp, image)) = image {
                if !have_preview && (live || timestamp <= target) {
                    playback.state.frame = Some(image);
                } else {
                    playback.video.push_back((timestamp, image));
                }
                have_preview = true;
            } else {
                playback.video_eof = true;
            }
        }
        let mut playback = shared.playback();
        if playback.epoch == epoch && (have_preview || playback.video_eof) && playback.primed() {
            // A paused seek can finish between sampling and the host's next-frame
            // check. Keep polling until the host has published the new ready state.
            playback.dirty |= !playback.state.ready;
            if playback.seeking_end() {
                playback.state.ended = true;
            }
            playback.state.ready = true;
            playback.update_buffer();
            playback.state.buffer_progress = 1.0;
        }
    }
}

pub(super) struct AudioDecoder {
    decoder: VideoDecoder,
    resample: *mut ff::SwrContext,
    cursor: u64,
    initialized: bool,
    channels: usize,
}

impl AudioDecoder {
    pub(super) fn new(decoder: VideoDecoder) -> Self {
        Self::with_channels(decoder, CHANNELS)
    }

    pub(super) fn with_channels(decoder: VideoDecoder, channels: usize) -> Self {
        Self {
            decoder,
            resample: ptr::null_mut(),
            cursor: 0,
            initialized: false,
            channels,
        }
    }

    fn seek(&mut self, position: f64) -> Result<(), MediaError> {
        self.decoder.seek(position)?;
        unsafe { media_function!(swr_free)(&mut self.resample) };
        self.initialized = false;
        self.cursor = sample_index(position);
        Ok(())
    }

    pub(super) fn next(&mut self) -> Result<Option<AudioBlock>, MediaError> {
        loop {
            let has_frame = self.decoder.receive()?;
            if !has_frame && self.resample.is_null() {
                return Ok(None);
            }
            let frame = has_frame.then(|| self.decoder.frame());
            unsafe {
                if let Some(frame) = frame
                    && self.resample.is_null()
                {
                    let mut layout = std::mem::zeroed();
                    media_function!(av_channel_layout_default)(&mut layout, self.channels as i32);
                    check(
                        media_function!(swr_alloc_set_opts2)(
                            &mut self.resample,
                            &layout,
                            ff::AVSampleFormat_AV_SAMPLE_FMT_FLT,
                            RATE as i32,
                            &frame.ch_layout,
                            frame.format as ff::AVSampleFormat,
                            frame.sample_rate,
                            0,
                            ptr::null_mut(),
                        ),
                        "configure audio resampler",
                    )?;
                    check(
                        media_function!(swr_init)(self.resample),
                        "start audio resampler",
                    )?;
                }
                let count = frame.map_or(0, |frame| frame.nb_samples);
                let capacity = media_function!(swr_get_out_samples)(self.resample, count);
                check(capacity, "size audio buffer")?;
                if capacity > RATE as i32 * 2 {
                    return Err(MediaError("excessive audio frame size".into()));
                }
                let mut samples = vec![0.0f32; capacity as usize * self.channels];
                let mut output = samples.as_mut_ptr().cast();
                let input = frame
                    .map_or(ptr::null_mut(), |frame| frame.extended_data)
                    .cast();
                let written = media_function!(swr_convert)(
                    self.resample,
                    &mut output,
                    capacity,
                    input,
                    count,
                );
                check(written, "resample audio")?;
                if let Some(timestamp) = frame.and_then(|_| self.decoder.timestamp()) {
                    let index = sample_index(timestamp);
                    if !self.initialized || index.abs_diff(self.cursor) > RATE as u64 / 10 {
                        self.cursor = index;
                    }
                }
                self.initialized = true;
                if written == 0 {
                    if has_frame {
                        continue;
                    }
                    return Ok(None);
                }
                samples.truncate(written as usize * self.channels);
                let start = self.cursor;
                self.cursor += written as u64;
                return Ok(Some(AudioBlock { start, samples }));
            }
        }
    }
}

impl Drop for AudioDecoder {
    fn drop(&mut self) {
        unsafe { media_function!(swr_free)(&mut self.resample) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_path(suffix: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("xrack-{}-{suffix}.mp4", std::process::id()));
        std::fs::write(&path, include_bytes!("../tests/sync.mp4")).unwrap();
        path
    }

    #[test]
    fn a_playlist_step_keeps_playback_near_the_live_edge() {
        let current = LiveWindow {
            start: 40.0,
            end: 52.0,
            edge: 49.0,
        };
        assert!(current.is_near_edge(49.0));
        assert!(current.is_near_edge(47.97));
        assert!(!current.is_near_edge(46.0));

        let short_segments = LiveWindow {
            start: 40.0,
            end: 52.0,
            edge: 51.4,
        };
        assert!(short_segments.is_near_edge(51.0));
        assert!(!short_segments.is_near_edge(50.5));
    }

    #[test]
    fn an_audio_interruption_pauses_at_the_current_position() {
        let now = Instant::now();
        let mut playback = Playback {
            state: MediaState {
                position: 3.0,
                has_audio: true,
                ready: true,
                seekable: true,
                playing: true,
                ..MediaState::default()
            },
            audio_generation: 1,
            requested_play: true,
            ..Playback::default()
        };
        playback.observe_audio_interruption(1, now);
        assert!(playback.requested_play);
        playback.observe_audio_interruption(2, now);
        assert!(!playback.requested_play);
        assert!(!playback.state.playing);
        assert_eq!(playback.state.position, 3.0);
        assert_eq!(playback.request, Some(3.0));
    }

    #[test]
    fn adaptive_hls_uses_headroom_and_underruns() {
        let now = Instant::now();
        let mut policy = Adaptive {
            last_change: now,
            underruns: 0,
        };
        assert_eq!(
            policy.choose(now + Duration::from_secs(1), 0, 3, 0, 0.2),
            None
        );
        assert_eq!(
            policy.choose(now + Duration::from_secs(8), 0, 3, 0, 0.2),
            Some(1)
        );
        assert_eq!(
            policy.choose(now + Duration::from_secs(10), 1, 3, 1, 0.0),
            Some(0)
        );
        assert_eq!(
            policy.choose(now + Duration::from_secs(16), 0, 3, 1, 0.2),
            None
        );
    }

    #[test]
    fn audio_device_timeline_drives_video_and_seek_discards_old_audio() {
        let now = Instant::now();
        let flash = MediaFrame::new([1, 1], vec![0, 255, 0, 255]).unwrap();
        let mut playback = Playback {
            state: MediaState {
                ready: true,
                playing: true,
                ..MediaState::default()
            },
            requested_play: true,
            volume: 0.25,
            audio: true,
            audio_blocks: VecDeque::from([Arc::new(AudioBlock {
                start: 480,
                samples: vec![1.0; 960],
            })]),
            video: VecDeque::from([(0.02, flash.clone())]),
            ..Playback::default()
        };
        let mut output = vec![0.0; 1920];
        playback.fill_audio(&mut output, 480, now);
        assert!(output[..960].iter().all(|value| *value == 0.0));
        assert!(output[960..].iter().all(|value| *value == 0.25));
        let mut session = Session::new(Arc::new(Shared {
            output: Default::default(),
            state: Mutex::new(playback),
            wake: Condvar::new(),
            cancelled: Arc::default(),
            audio_callback: Default::default(),
            started: now,
        }));
        let early = session.sample(now + Duration::from_millis(5));
        assert_eq!(early.position, 0.0);
        assert!(early.frame.is_none());
        let due = session.sample(now + Duration::from_millis(25));
        assert!((due.position - 0.015).abs() < 1e-5);
        assert_eq!(due.frame, Some(flash));
        let mut playback = session.0.playback();
        playback.reset(1.5);
        assert!(playback.audio_empty());
        assert_eq!(playback.position(now), 1.5);
        playback.fill_audio(&mut output, 480, now);
        assert!(playback.clock.submitted.is_empty());
    }

    #[test]
    #[ignore = "Set XRACK_RF64_FIXTURE to a local RF64 WAV longer than 25 hours"]
    fn long_rf64_seeks_to_the_tail_without_decoding_the_entire_track() {
        let path = PathBuf::from(std::env::var_os("XRACK_RF64_FIXTURE").unwrap());
        let raw = VideoDecoder::open_audio(&path).unwrap().unwrap();
        let duration = raw.duration();
        assert!(duration > 25. * 3600. && raw.seekable());
        let mut audio = AudioDecoder::new(raw);
        let target = duration - 0.15;
        audio.seek(target).unwrap();
        let mut last = 0;
        while let Some(block) = audio.next().unwrap() {
            assert!(block.start > u64::from(u32::MAX));
            last = block.end();
        }
        assert!(last.abs_diff(sample_index(duration)) < 4);
        eprintln!("RF64 duration {duration}, last sample {last}");
    }

    #[test]
    #[ignore = "Set XRACK_LONG_MEDIA_FIXTURE to a long local audio/video file"]
    fn long_local_session_seeks_past_the_32_bit_audio_sample_boundary() {
        let path = std::path::PathBuf::from(std::env::var_os("XRACK_LONG_MEDIA_FIXTURE").unwrap());
        let (mut session, worker) = start_session(&path, false, 0.).unwrap();
        let wait = |session: &mut Session| {
            let deadline = Instant::now() + Duration::from_secs(12);
            loop {
                let s = session.sample(Instant::now());
                assert!(s.error.is_empty(), "{s:?}");
                if s.ready {
                    return s;
                }
                assert!(Instant::now() < deadline, "media timeout: {s:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let first = wait(&mut session);
        assert!(
            first.duration > 26. * 3600. && first.seekable && first.has_video && first.has_audio
        );
        // Exercise the real output callback crossing 2^32 frames. Seeking
        // beyond it alone would miss a wrapping mixer or presentation clock.
        let boundary = seconds(1u64 << 32);
        session.command(MediaCommand::Seek(boundary - 0.75));
        let mut position = wait(&mut session).position;
        assert!(position < boundary);
        session.command(MediaCommand::Play);
        let deadline = Instant::now() + Duration::from_secs(10);
        while position < boundary + 0.75 {
            let state = session.sample(Instant::now());
            assert!(
                state.error.is_empty() && state.audio_error.is_empty(),
                "{state:?}"
            );
            assert!(state.position >= position && !state.ended);
            position = state.position;
            let playback = session.0.playback();
            assert!(playback.audio && playback.video.len() <= 8);
            assert!(playback.audio_blocks.len() <= AUDIO_PACKETS);
            drop(playback);
            assert!(Instant::now() < deadline, "clock stopped at {position}");
            std::thread::sleep(Duration::from_millis(10));
        }
        session.command(MediaCommand::Pause);
        assert!(session.0.playback().clock.cursor > u64::from(u32::MAX));
        eprintln!("Device clock crossed frame 2^32 at {position:.3}s");
        for target in [1.5, 7200.25, 26. * 3600. + 5.25, 3.0, first.duration - 0.35] {
            session.command(MediaCommand::Seek(target));
            let state = wait(&mut session);
            assert!(state.frame.is_some() && !state.playing);
            assert!((state.position - target).abs() < 0.01);
            let playback = session.0.playback();
            assert_eq!(playback.clock.cursor, sample_index(target));
            assert!(playback.video.len() <= 8);
            eprintln!(
                "Seek {:.3}s of {:.3}s at audio frame {}",
                target, state.duration, playback.clock.cursor
            );
        }
        session.command(MediaCommand::Play);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let s = session.sample(Instant::now());
            if s.ended {
                assert!(s.frame.is_some());
                break;
            }
            assert!(Instant::now() < deadline, "did not drain: {s:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(session);
        worker.join().unwrap();
    }
    #[test]
    fn seek_and_late_frame_selection_match_sequential_decoding() {
        let file = fixture_path("lookahead");
        let mut sequential = VideoDecoder::open(&file).unwrap();
        let mut frames = Vec::new();
        while let Some(frame) = sequential.next_frame().unwrap() {
            frames.push(frame);
        }
        let mut video = VideoDecoder::open(&file).unwrap();
        let mut pending = None;
        let mut last = -1. / 30.;
        for target in [0., 0.091, 0.55, 2.05, 2.11, 2.999] {
            let expected = frames
                .iter()
                .rfind(|v| v.timestamp_seconds.unwrap() <= target)
                .unwrap();
            let (pts, actual) = video
                .frame_at(target, &mut last, &mut pending, || false)
                .unwrap()
                .unwrap();
            assert_eq!(Some(pts), expected.timestamp_seconds);
            assert_eq!(actual.rgba, expected.rgba);
        }
        assert!(
            video
                .frame_at(3., &mut last, &mut pending, || false)
                .unwrap()
                .is_none()
        );
        video.seek(0.).unwrap();
        assert!(
            video
                .frame_at(2., &mut last, &mut pending, || true)
                .unwrap()
                .is_none()
        );
        drop((sequential, video));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn same_tick_pause_play_and_seek_do_not_expose_a_stale_frame() {
        let now = Instant::now();
        let frame = MediaFrame::new([1, 1], vec![255, 0, 0, 255]).unwrap();
        let playback = Playback {
            requested_play: true,
            video_eof: true,
            state: MediaState {
                playing: true,
                ready: true,
                seekable: true,
                duration: 1.,
                frame: Some(frame.clone()),
                ..Default::default()
            },
            anchor: Some((0.2, now)),
            ..Default::default()
        };
        let mut session = Session::new(Arc::new(Shared {
            output: Default::default(),
            state: Mutex::new(playback),
            wake: Condvar::new(),
            cancelled: Arc::default(),
            audio_callback: Default::default(),
            started: now,
        }));
        session.command(MediaCommand::Pause);
        session.command(MediaCommand::Play);
        let state = session.sample(Instant::now());
        assert!(state.ready && state.playing);
        assert_eq!(state.frame, Some(frame));
        assert_eq!(session.0.playback().epoch, 0);
        let last = MediaFrame::new([1, 1], vec![0, 0, 255, 255]).unwrap();
        {
            let mut playback = session.0.playback();
            playback.video.push_back((0.96, last.clone()));
            playback.options.loops = 2;
        }
        let final_sample = session.sample(now + Duration::from_secs(2));
        assert_eq!(final_sample.frame, Some(last));
        let looped = session.sample(now + Duration::from_secs(3));
        assert!(!looped.ready && looped.frame.is_none());
        assert_eq!(looped.position, 0.);
        assert_eq!(session.0.playback().completed, 1);
        session.command(MediaCommand::Seek(0.8));
        session.command(MediaCommand::Seek(0.1));
        let latest = session.sample(Instant::now());
        assert_eq!(latest.position, 0.1);
        assert!(latest.frame.is_none() && !latest.ready);
        assert_eq!(session.0.playback().request, Some(0.1));
    }

    #[test]
    fn a_reordered_last_frame_can_outlive_the_reported_duration() {
        let start = Instant::now();
        let last = MediaFrame::new([1, 1], vec![38, 104, 203, 255]).unwrap();
        for loops in [1, 2] {
            let mut session = Session::new(Arc::new(Shared {
                output: Default::default(),
                state: Mutex::new(Playback {
                    requested_play: true,
                    video_eof: true,
                    video: VecDeque::from([(1.033, last.clone())]),
                    options: MediaOptions {
                        loops,
                        ..Default::default()
                    },
                    state: MediaState {
                        playing: true,
                        ready: true,
                        seekable: true,
                        duration: 1.,
                        ..Default::default()
                    },
                    anchor: Some((0., start)),
                    ..Default::default()
                }),
                wake: Condvar::new(),
                cancelled: Arc::default(),
                audio_callback: Default::default(),
                started: start,
            }));
            let before = session.sample(start + Duration::from_millis(1001));
            assert_eq!(before.position, 1.);
            assert!(before.playing && !before.ended && before.frame.is_none());
            if loops == 1 {
                session.command(MediaCommand::Pause);
            }
            session.command(MediaCommand::Play);
            assert_eq!(session.0.playback().epoch, 0);
            assert!(session.sample(start + Duration::from_millis(1002)).playing);
            let end = session.sample(start + Duration::from_millis(1038));
            assert_eq!(end.position, 1.);
            assert_eq!(end.frame.as_ref(), Some(&last));
            assert_eq!(end.ended, loops == 1);
            if loops == 2 {
                let next = session.sample(start + Duration::from_millis(1050));
                assert!(!next.ready && next.frame.is_none() && !next.ended);
                assert_eq!(next.position, 0.);
            } else {
                assert!(!end.playing);
                assert_eq!(end.status, MediaStatus::Ended);
                session.command(MediaCommand::Seek(1.));
                assert!(session.0.playback().seeking_end());
                session.command(MediaCommand::Play);
                assert_eq!(session.0.playback().request, Some(0.));
            }
        }
    }

    #[test]
    fn device_consumes_published_audio_while_the_host_is_busy() {
        let now = Instant::now();
        let start = u64::from(u32::MAX) - 239;
        let shared = Shared {
            output: Default::default(),
            state: Mutex::new(Playback {
                state: MediaState {
                    playing: true,
                    ready: true,
                    seekable: true,
                    ..Default::default()
                },
                requested_play: true,
                audio: true,
                volume: 0.5,
                clock: crate::playout::Clock {
                    cursor: start,
                    ..Default::default()
                },
                audio_blocks: VecDeque::from([Arc::new(AudioBlock {
                    start,
                    samples: [0.5, -0.5].repeat(960),
                })]),
                ..Default::default()
            }),
            wake: Condvar::new(),
            cancelled: Arc::default(),
            audio_callback: Default::default(),
            started: now,
        };
        drop(shared.playback());
        let host = shared.playback();
        let render = |n: u64| {
            let mut out = [0.; 960];
            shared
                .output
                .render(&mut out, 0, now + Duration::from_millis(n * 10), 0);
            out
        };
        // Keep the control mutex locked across several device callbacks.
        for n in 0..2 {
            assert!(
                render(n)
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|v| *v == [0.25, -0.25])
            );
        }
        assert_eq!(render(2), [0.; 960]);
        assert_eq!(render(3), [0.; 960]);
        drop(host);
        {
            let mut p = shared.playback();
            assert_eq!(p.clock.cursor, start + 960);
            assert_eq!(p.underruns, 1);
            assert!(p.buffering);
            assert!(p.audio_empty());
            p.audio_blocks.push_back(Arc::new(AudioBlock {
                start: start + 960,
                samples: [-0.25, 0.25].repeat(4800),
            }));
            p.update_buffer();
            assert!(!p.buffering);
        }
        let mut host = shared.playback();
        assert_eq!(render(4)[..2], [-0.125, 0.125]);
        // An old device receipt must not move the new cursor back.
        host.reset(2.);
        drop(host);
        assert_eq!(render(5), [0.; 960]);
        let state = shared.playback();
        assert_eq!(state.clock.cursor, 2 * u64::from(RATE));
        assert!(state.clock.submitted.is_empty());
    }

    #[test]
    fn local_playback_reserve_covers_slow_reads_without_delaying_first_audio() {
        let mut p = Playback {
            local_file: true,
            requested_play: true,
            audio: true,
            volume: 1.,
            ..Default::default()
        };
        p.state.seekable = true;
        p.state.playing = true;
        p.state.duration = 97215.;
        p.options.playback_rate = 4.;
        let ordinary = p.audio_target(AUDIO_AHEAD);
        let prime = p.audio_target(AUDIO_PRIME);
        let lead = p.audio_goal();
        assert_eq!(lead, 6 * u64::from(RATE));
        p.audio_blocks.push_back(Arc::new(AudioBlock {
            start: 0,
            samples: vec![0.25; prime as usize * CHANNELS],
        }));
        assert!(p.primed());
        assert!(p.audio_ahead() < lead);
        for start in (prime..lead).step_by(4096) {
            let n = (lead - start).min(4096);
            p.audio_blocks.push_back(Arc::new(AudioBlock {
                start,
                samples: vec![0.25; n as usize * CHANNELS],
            }));
        }
        let mut out = [0.; 480 * CHANNELS];
        let now = Instant::now();
        for index in 0..90 {
            out.fill(0.);
            p.fill_audio(&mut out, 0, now + Duration::from_millis(index * 10));
            assert!(out.iter().all(|&sample| sample == 0.25));
        }
        assert_eq!(p.underruns, 0);
        assert_eq!(p.clock.cursor, 4 * 90 * 480);
        p.state.live = true;
        assert_eq!(p.audio_goal(), ordinary);
        p.state.live = false;
        p.local_file = false;
        assert_eq!(p.audio_goal(), ordinary);
        p.local_file = true;
        p.requested_play = false;
        assert_eq!(p.audio_goal(), ordinary);
        p.requested_play = true;
        p.state.duration = 3.;
        assert_eq!(p.audio_goal(), ordinary);
        p.state.duration = 30.;
        p.state.seekable = false;
        assert_eq!(p.audio_goal(), ordinary);
        p.state.seekable = true;
        p.options.playback_rate = 1.;
        assert_eq!(p.audio_goal(), LOCAL_AUDIO_AHEAD);
    }

    #[test]
    fn audio_refills_during_a_ui_stall_at_double_speed() {
        let path = fixture_path("stall");
        let (mut session, worker) = start_session(&path, true, 0.).unwrap();
        session.configure(&MediaOptions {
            playback_rate: 2.,
            ..Default::default()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state = session.sample(Instant::now());
            assert!(state.error.is_empty(), "{}", state.error);
            assert!(state.audio_error.is_empty(), "{}", state.audio_error);
            if state.playing && state.position > 0.05 {
                break;
            }
            assert!(Instant::now() < deadline, "failed to start");
            std::thread::sleep(Duration::from_millis(10));
        }
        let (cursor, underruns) = {
            let playback = session.0.playback();
            (playback.clock.cursor, playback.underruns)
        };
        // More than twice the maximum queued wall time, without sample().
        std::thread::sleep(Duration::from_millis(850));
        {
            let playback = session.0.playback();
            assert!(playback.clock.cursor > cursor + u64::from(RATE));
            assert_eq!(playback.underruns, underruns);
            assert!(playback.video.len() <= 8);
            assert!(playback.audio_blocks.len() <= AUDIO_PACKETS);
            assert!(!playback.buffering);
        }
        let state = session.sample(Instant::now());
        assert!(state.position > 1. && state.frame.is_some());
        drop(session);
        worker.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn decodes_synchronized_h264_and_aac_and_seeks_both_tracks() {
        let fixture = fixture_path("decode");
        let mut video = VideoDecoder::open(&fixture).unwrap();
        let mut audio = AudioDecoder::new(VideoDecoder::open_audio(&fixture).unwrap().unwrap());
        assert!((video.duration() - 3.0).abs() < 0.03);
        let first = video.next_frame().unwrap().unwrap();
        assert!(first.rgba[(45 * 160 + 80) * 4 + 1] > 180);
        let block = audio.next().unwrap().unwrap();
        assert!(block.start < 2048);
        assert!(block.samples.iter().any(|sample| sample.abs() > 0.02));
        video.seek(2.0).unwrap();
        audio.seek(2.0).unwrap();
        let mut frame = video.next_frame().unwrap().unwrap();
        while frame.timestamp_seconds.unwrap() < 2.0 {
            frame = video.next_frame().unwrap().unwrap();
        }
        assert!(frame.timestamp_seconds.unwrap() < 2.06);
        let mut block = audio.next().unwrap().unwrap();
        while block.end() < sample_index(2.0) {
            block = audio.next().unwrap().unwrap();
        }
        assert!(seconds(block.start) < 2.03);
        drop((video, audio));
        std::fs::remove_file(fixture).unwrap();
    }

    #[test]
    fn plays_audio_only_file_and_exposes_status() {
        let path = std::env::temp_dir().join(format!("xrack-audio-{}.wav", std::process::id()));
        let mut wav = b"RIFF".to_vec();
        let samples = 24_000_u32;
        let bytes = samples * 2;
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(RATE.to_le_bytes());
        wav.extend((RATE * 2).to_le_bytes());
        wav.extend(2_u16.to_le_bytes());
        wav.extend(16_u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(44 + bytes as usize, 0);
        std::fs::write(&path, wav).unwrap();
        let (mut player, worker) = start_session(&path, true, 0.0).unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            let state = player.sample(Instant::now());
            assert!(state.error.is_empty(), "{state:?}");
            if state.position > 0.05 {
                assert!(
                    state.has_audio && !state.has_video && state.seekable && state.frame.is_none()
                );
                assert_eq!(state.audio_tracks, 1);
                assert_eq!(state.status, MediaStatus::Playing);
                break;
            }
            assert!(Instant::now() < until, "{state:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        player.command(MediaCommand::Stop);
        assert_eq!(player.sample(Instant::now()).position, 0.0);
        drop(player);
        worker.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn audio_backend_advances_the_session_and_preserves_pause_and_seek() {
        let fixture = fixture_path("device");
        let (mut session, worker) = start_session(&fixture, false, 0.0).unwrap();
        let wait = |session: &mut dyn MediaSession, condition: fn(&MediaState) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                let now = Instant::now();
                let state = session.sample(now);
                assert!(state.error.is_empty(), "{}", state.error);
                assert!(state.audio_error.is_empty(), "{}", state.audio_error);
                if condition(&state) {
                    return state;
                }
                assert!(now < deadline, "playback timeout: {state:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let green =
            |state: &MediaState| state.frame.as_ref().unwrap().rgba()[(45 * 160 + 80) * 4 + 1];
        // The first flash lasts only 150 ms. Check its preview before starting
        // the audio clock so a delayed poll cannot skip that short interval.
        let initial = wait(&mut session, |state| state.ready);
        assert!(initial.has_audio && !initial.playing);
        assert_eq!(initial.position, 0.0);
        assert!(green(&initial) > 180);
        session.command(MediaCommand::Play);
        wait(&mut session, |state| state.playing && state.position > 0.07);
        session.command(MediaCommand::Pause);
        let paused = wait(&mut session, |state| state.ready && !state.playing);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(session.sample(Instant::now()).position, paused.position);
        session.command(MediaCommand::Seek(2.1));
        let sought = wait(&mut session, |state| state.ready && state.position == 2.1);
        assert!(!sought.playing);
        assert!(green(&sought) > 180, "seek must present the flash at 2.1 s");
        session.command(MediaCommand::Play);
        let after_flash = wait(&mut session, |state| state.position > 2.55);
        assert!(
            green(&after_flash) < 100,
            "the post-seek clock must present the dark frame"
        );
        drop(session);
        worker.join().unwrap();
        std::fs::remove_file(fixture).unwrap();
    }
}
