//! Buffered and streaming WAV effects sharing one miniaudio output per UI thread.
use crate::audio_device::{
    AudioDevice, PLAYBACK_CHANNELS as CHANNELS, PLAYBACK_RATE as RATE, interruption_generation,
};
#[cfg(target_os = "ios")]
use std::sync::atomic::AtomicU32;
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::BTreeMap,
    ffi::c_void,
    path::Path,
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};
use xrack_runtime::{MediaCommand, MediaOptions, MediaSession, MediaState, MediaStatus};

mod wav;
pub use wav::decode_effect_blocks;
const MIX_RAMP_FRAMES: usize = RATE as usize / 200;
const STEREO_IDENTITY: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

struct StereoRouting {
    current: [f32; 4],
    target: [f32; 4],
    remaining: usize,
}

impl StereoRouting {
    fn coefficients(gains: Option<[f32; 2]>) -> [f32; 4] {
        gains.map_or(STEREO_IDENTITY, |[left, right]| {
            let [left, right] = [left * 0.5, right * 0.5];
            [left, left, right, right]
        })
    }

    fn new(spatial: Option<[f32; 2]>) -> Self {
        let current = Self::coefficients(spatial);
        Self {
            current,
            target: current,
            remaining: 0,
        }
    }

    fn advance(&mut self) -> [f32; 4] {
        if self.remaining > 0 {
            for (current, target) in self.current.iter_mut().zip(self.target) {
                *current += (target - *current) / self.remaining as f32;
            }
            self.remaining -= 1;
            if self.remaining == 0 {
                self.current = self.target;
            }
        }
        self.current
    }
}

mod stream;
pub use stream::{StereoStream, StreamStats};
#[derive(Default)]
struct Voices {
    clips: Mutex<BTreeMap<u64, Voice>>,
    streams: Mutex<BTreeMap<u64, stream::Queue>>,
}

struct LowPass {
    coefficient: f32,
    target: f32,
    remaining: usize,
    history: [f32; 2],
}

impl LowPass {
    fn coefficient(cutoff_hz: f64) -> f32 {
        let rate = f64::from(RATE);
        if cutoff_hz.is_finite() && cutoff_hz > 0.0 && cutoff_hz < rate * 0.5 {
            -(-std::f64::consts::TAU * cutoff_hz / rate).exp_m1() as f32
        } else {
            1.0
        }
    }

    fn new(cutoff_hz: f64) -> Self {
        let coefficient = Self::coefficient(cutoff_hz);
        Self {
            coefficient,
            target: coefficient,
            remaining: 0,
            history: [0.0; 2],
        }
    }

    fn set_cutoff(&mut self, cutoff_hz: f64) {
        let target = Self::coefficient(cutoff_hz);
        if self.target != target {
            self.target = target;
            self.remaining = MIX_RAMP_FRAMES;
        }
    }

    fn active(&self) -> bool {
        self.remaining != 0 || self.coefficient < 1.0
    }

    fn apply(&mut self, input: [f32; 2]) -> [f32; 2] {
        if self.remaining > 0 {
            self.coefficient += (self.target - self.coefficient) / self.remaining as f32;
            self.remaining -= 1;
            if self.remaining == 0 {
                self.coefficient = self.target;
            }
        }
        if self.coefficient == 1.0 {
            self.history = input;
        } else {
            for (sample, prior) in input.into_iter().zip(&mut self.history) {
                *prior += (sample - *prior) * self.coefficient;
            }
        }
        self.history
    }
}

struct VolumeRamp {
    current: f32,
    target: f32,
    remaining: usize,
}

impl VolumeRamp {
    fn new(volume: f32) -> Self {
        Self {
            current: volume,
            target: volume,
            remaining: 0,
        }
    }

    fn set(&mut self, volume: f32) {
        if self.target != volume {
            self.target = volume;
            self.remaining = MIX_RAMP_FRAMES;
        }
    }

    fn advance(&mut self) -> f32 {
        if self.remaining > 0 {
            self.current += (self.target - self.current) / self.remaining as f32;
            self.remaining -= 1;
            if self.remaining == 0 {
                self.current = self.target;
            }
        }
        self.current
    }
}

struct Voice {
    reader: Option<wav::Reader>,
    samples: Arc<[f32]>,
    // Sample position is independent of the target's address space. Only a
    // resident block is indexed by usize, including on 32-bit mobile hosts.
    cursor: u64,
    audio_generation: u32,
    volume: VolumeRamp,
    loops_remaining: i64,
    routing: Option<StereoRouting>,
    low_pass: LowPass,
}

impl Voice {
    fn set_spatial(&mut self, gains: Option<[f32; 2]>) {
        if self.routing.is_none() && gains.is_none() {
            return;
        }
        let routing = self.routing.get_or_insert_with(|| StereoRouting::new(None));
        let target = StereoRouting::coefficients(gains);
        if routing.target != target {
            routing.target = target;
            routing.remaining = MIX_RAMP_FRAMES;
        }
    }

    fn mix(&mut self, mut output: &mut [f32]) {
        if let Some(mut reader) = self.reader.take() {
            reader.mix(self, output);
            self.reader = Some(reader);
            return;
        }
        let samples = self.samples.clone();
        while self.playing() && !output.is_empty() {
            let remaining = &samples[self.cursor as usize..];
            let count = remaining.len().min(output.len());
            let (current, rest) = output.split_at_mut(count);
            self.mix_block(current, &remaining[..count]);
            self.cursor += count as u64;
            output = rest;
            if self.cursor == samples.len() as u64 {
                self.finish_loop();
            }
        }
    }

    fn finish_loop(&mut self) {
        self.cursor = 0;
        if self.loops_remaining > 0 {
            self.loops_remaining -= 1;
        }
    }

    fn mix_block(&mut self, current: &mut [f32], remaining: &[f32]) {
        let filtering = self.low_pass.active();
        if filtering || self.routing.is_some() || self.volume.remaining > 0 {
            for (dest, source) in current
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(remaining.as_chunks::<2>().0)
            {
                let input = [source[0], source[1]];
                let [left, right] = if filtering {
                    self.low_pass.apply(input)
                } else {
                    input
                };
                let volume = self.volume.advance();
                if let Some(routing) = &mut self.routing {
                    let [ll, lr, rl, rr] = routing.advance();
                    dest[0] += (ll * left + lr * right) * volume;
                    dest[1] += (rl * left + rr * right) * volume;
                } else {
                    dest[0] += left * volume;
                    dest[1] += right * volume;
                }
            }
            if self
                .routing
                .as_ref()
                .is_some_and(|routing| routing.remaining == 0 && routing.current == STEREO_IDENTITY)
            {
                self.routing = None;
            }
        } else {
            for (dest, &sample) in current.iter_mut().zip(remaining) {
                *dest += sample * self.volume.current;
            }
        }
        if !filtering && current.len() >= CHANNELS {
            self.low_pass
                .history
                .copy_from_slice(&remaining[current.len() - CHANNELS..current.len()]);
        }
    }

    fn playing(&self) -> bool {
        self.loops_remaining != 0
    }
}

unsafe extern "C" fn render(user: *mut c_void, data: *mut f32, frames: u32, _delay: u32) {
    let output = unsafe { std::slice::from_raw_parts_mut(data, frames as usize * CHANNELS) };
    output.fill(0.0);
    let voices = unsafe { &*user.cast::<Voices>() };
    let generation = interruption_generation();
    if let Ok(mut voices) = voices.clips.try_lock() {
        for voice in voices
            .values_mut()
            .filter(|voice| voice.audio_generation == generation)
        {
            voice.mix(output);
        }
    }
    if let Ok(mut streams) = voices.streams.try_lock() {
        for stream in streams.values_mut() {
            stream.mix(output, generation);
        }
    }
    for sample in output {
        *sample = sample.clamp(-1.0, 1.0);
    }
}

struct Mixer {
    voices: Arc<Voices>,
    next_id: Cell<u64>,
    ready: Arc<OnceLock<Result<(), String>>>,
    lifetime: OnceCell<mpsc::Sender<OutputCommand>>,
    #[cfg(target_os = "ios")]
    output_generation: Arc<AtomicU32>,
}

enum OutputCommand {
    #[cfg(target_os = "ios")]
    Resume {
        generation: u32,
        reply: mpsc::SyncSender<Result<(), String>>,
    },
}

thread_local! {
    static MIXER: RefCell<Weak<Mixer>> = const { RefCell::new(Weak::new()) };
}

impl Mixer {
    fn reserve_id(&self) -> Result<u64, String> {
        let id = self.next_id.get();
        self.next_id
            .set(id.checked_add(1).ok_or("Sound voice ID exhausted")?);
        Ok(id)
    }

    fn current() -> Result<Rc<Self>, String> {
        MIXER.with_borrow_mut(|cached| {
            if let Some(mixer) = cached.upgrade() {
                return Ok(mixer);
            }
            let mixer = Rc::new(Self {
                voices: Arc::default(),
                next_id: Cell::new(0),
                ready: Arc::default(),
                lifetime: OnceCell::new(),
                #[cfg(target_os = "ios")]
                output_generation: Arc::default(),
            });
            #[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
            mixer.start()?;
            *cached = Rc::downgrade(&mixer);
            Ok(mixer)
        })
    }

    fn start(&self) -> Result<(), String> {
        if self.lifetime.get().is_some() {
            return Ok(());
        }
        let (lifetime, shutdown) = mpsc::channel();
        let voices = self.voices.clone();
        let ready = self.ready.clone();
        #[cfg(target_os = "ios")]
        let output_generation = self.output_generation.clone();
        std::thread::Builder::new()
            .name("xrack-sound-output".into())
            .spawn(move || match AudioDevice::open_effect(voices, render) {
                Ok(device) => {
                    #[cfg(target_os = "ios")]
                    output_generation.store(device.generation, Ordering::Release);
                    let _ = ready.set(Ok(()));
                    #[cfg(target_os = "ios")]
                    {
                        let mut device = device;
                        while let Ok(OutputCommand::Resume { generation, reply }) = shutdown.recv()
                        {
                            let result =
                                device.resume(generation).map_err(|error| error.to_string());
                            if result.is_ok() {
                                output_generation.store(generation, Ordering::Release);
                            }
                            let _ = reply.send(result);
                        }
                    }
                    #[cfg(not(target_os = "ios"))]
                    {
                        let _device = device;
                        let _ = shutdown.recv();
                    }
                }
                Err(error) => {
                    let _ = ready.set(Err(error.to_string()));
                }
            })
            .map_err(|error| error.to_string())?;
        let _ = self.lifetime.set(lifetime);
        Ok(())
    }
}

type Samples = Result<wav::Clip, String>;

struct Sound {
    mixer: Rc<Mixer>,
    id: u64,
    volume: f32,
    spatial: Option<[f32; 2]>,
    cutoff_hz: f64,
    loops: i64,
    preload: Option<mpsc::Receiver<Samples>>,
    samples: Option<Samples>,
    audio_generation: u32,
    #[cfg(target_os = "ios")]
    resume: Option<mpsc::Receiver<Result<(), String>>>,
    play_pending: bool,
    cancelled: Arc<AtomicBool>,
    state: MediaState,
}

pub(super) fn open(path: &Path, volume: f64) -> Result<Box<dyn MediaSession>, String> {
    let mixer = Mixer::current()?;
    let id = mixer.reserve_id()?;
    let (loaded, preload) = mpsc::sync_channel(1);
    let path = path.to_owned();
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = cancelled.clone();
    std::thread::Builder::new()
        .name("xrack-sound-decode".into())
        .spawn(move || {
            let _ = loaded.send(wav::load(&path, worker_cancelled, false));
        })
        .map_err(|error| error.to_string())?;
    Ok(Box::new(Sound {
        mixer,
        id,
        volume: volume as f32,
        spatial: None,
        cutoff_hz: 0.0,
        loops: 1,
        preload: Some(preload),
        samples: None,
        audio_generation: interruption_generation(),
        #[cfg(target_os = "ios")]
        resume: None,
        play_pending: false,
        cancelled,
        state: MediaState {
            status: MediaStatus::Loading,
            ..MediaState::default()
        },
    }))
}

#[cfg(target_os = "ios")]
impl Sound {
    fn prepare_output(&mut self) -> bool {
        if !self.play_pending
            || self.mixer.output_generation.load(Ordering::Acquire) == self.audio_generation
        {
            self.resume = None;
            return true;
        }
        if let Some(resume) = &self.resume {
            match resume.try_recv() {
                Ok(result) => {
                    self.resume = None;
                    if let Err(error) = result {
                        self.play_pending = false;
                        self.state.error = error;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.resume = None;
                    self.play_pending = false;
                    self.state.error = "The iOS audio output closed".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        } else if let Some(output) = self.mixer.lifetime.get() {
            let (reply, result) = mpsc::sync_channel(1);
            if output
                .send(OutputCommand::Resume {
                    generation: self.audio_generation,
                    reply,
                })
                .is_ok()
            {
                self.resume = Some(result);
            } else {
                self.play_pending = false;
                self.state.error = "The iOS audio output closed".into();
            }
        }
        false
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.mixer
            .voices
            .clips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.id);
    }
}

impl MediaSession for Sound {
    fn command(&mut self, command: MediaCommand) {
        match command {
            MediaCommand::Play if self.state.status != MediaStatus::Failed => {
                self.state.error.clear();
                self.audio_generation = interruption_generation();
                self.play_pending = true;
            }
            MediaCommand::Stop => {
                self.play_pending = false;
                self.mixer
                    .voices
                    .clips
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&self.id);
            }
            _ => {}
        }
    }

    fn configure(&mut self, options: &MediaOptions) {
        self.loops = options.loops;
        let mut voices = self
            .mixer
            .voices
            .clips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(voice) = voices.get_mut(&self.id).filter(|voice| voice.playing()) {
            voice.loops_remaining = self.loops;
        }
    }

    fn set_volume(&mut self, volume: f64) {
        self.volume = volume as f32;
        if let Some(voice) = self
            .mixer
            .voices
            .clips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(&self.id)
        {
            voice.volume.set(self.volume);
        }
    }

    fn set_sound_spatial(&mut self, stereo_gains: Option<[f32; 2]>) {
        self.spatial = stereo_gains;
        if let Some(voice) = self
            .mixer
            .voices
            .clips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(&self.id)
        {
            voice.set_spatial(stereo_gains);
        }
    }

    fn set_sound_low_pass(&mut self, cutoff_hz: f64) {
        self.cutoff_hz = cutoff_hz;
        if let Some(voice) = self
            .mixer
            .voices
            .clips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(&self.id)
        {
            voice.low_pass.set_cutoff(cutoff_hz);
        }
    }

    fn sample(&mut self, _now: Instant) -> MediaState {
        if self.state.status == MediaStatus::Failed {
            return self.state.clone();
        }
        let generation = interruption_generation();
        if std::mem::replace(&mut self.audio_generation, generation) != generation {
            self.command(MediaCommand::Stop);
        }
        if let Some(preload) = &self.preload {
            self.samples = match preload.try_recv() {
                Ok(samples) => Some(samples),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("sound preload failed".into())),
            };
            if self.samples.is_some() {
                self.preload = None;
            }
        }
        #[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
        if self.play_pending
            && self.samples.as_ref().is_some_and(Result::is_ok)
            && self.mixer.ready.get().is_none()
            && let Err(error) = self.mixer.start()
        {
            let _ = self.mixer.ready.set(Err(error));
        }
        let device_ready = matches!(self.mixer.ready.get(), Some(Ok(())));
        #[cfg(target_os = "ios")]
        let device_ready = device_ready && self.prepare_output();
        let error = self
            .samples
            .as_ref()
            .and_then(|result| result.as_ref().err())
            .or_else(|| {
                self.mixer
                    .ready
                    .get()
                    .and_then(|result| result.as_ref().err())
            });
        if let Some(error) = error {
            self.state.error.clone_from(error);
            self.state.ready = false;
            self.state.playing = false;
            self.state.loops_remaining = 0;
            self.state.status = MediaStatus::Failed;
            self.play_pending = false;
        } else if let Some(Ok(samples)) = &self.samples
            && (cfg!(any(
                not(feature = "ffmpeg"),
                target_os = "android",
                target_os = "ios"
            )) || device_ready)
        {
            self.state.ready = true;
            let start = device_ready && std::mem::take(&mut self.play_pending);
            // Allocate the ring and start any decoder outside the mixer lock.
            let reader = if start {
                match samples.start() {
                    Ok(reader) => reader,
                    Err(error) => {
                        self.state.error = error;
                        self.state.ready = false;
                        self.state.playing = false;
                        self.state.loops_remaining = 0;
                        self.state.status = MediaStatus::Failed;
                        return self.state.clone();
                    }
                }
            } else {
                None
            };
            let mut voices = self
                .mixer
                .voices
                .clips
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if start {
                let old = voices.insert(
                    self.id,
                    Voice {
                        samples: samples.prefix.clone(),
                        reader,
                        cursor: 0,
                        audio_generation: self.audio_generation,
                        volume: VolumeRamp::new(self.volume),
                        loops_remaining: self.loops,
                        routing: self.spatial.map(|gains| StereoRouting::new(Some(gains))),
                        low_pass: LowPass::new(self.cutoff_hz),
                    },
                );
                drop(voices);
                drop(old);
                voices = self
                    .mixer
                    .voices
                    .clips
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            if let Some(error) = voices
                .get(&self.id)
                .and_then(|v| v.reader.as_ref())
                .and_then(wav::Reader::error)
            {
                let old = voices.remove(&self.id);
                drop(voices);
                drop(old);
                self.state.error = error;
                self.state.ready = false;
                self.state.playing = false;
                self.state.loops_remaining = 0;
                self.state.status = MediaStatus::Failed;
                return self.state.clone();
            }
            self.state.loops_remaining = voices
                .get(&self.id)
                .map_or(0, |voice| voice.loops_remaining);
            self.state.playing = self.state.loops_remaining != 0;
            if !self.state.playing {
                let old = voices.remove(&self.id);
                drop(voices);
                drop(old);
            }
            self.state.status = if self.state.playing {
                MediaStatus::Playing
            } else {
                MediaStatus::Ready
            };
        }
        self.state.clone()
    }

    fn active(&self) -> bool {
        // Keep polling until sample() has published the device and playback state.
        self.state.status == MediaStatus::Loading || self.play_pending || self.state.playing
    }
}

/// Decode an explicit effect file at the device rate. Samples are interleaved
/// left/right at 48 kHz. This API explicitly materializes the complete PCM buffer.
/// Use SoundEffect or MediaPlayer for streaming playback.
pub fn decode_effect(path: &Path) -> Result<Arc<[f32]>, String> {
    Ok(wav::load(path, Arc::new(AtomicBool::new(false)), true)?.prefix)
}

/// A replaceable stereo voice on the same UI-thread output as SoundEffect.
/// Rendering a new processor preset can preserve the current sample offset.
/// Dropping the owner immediately detaches just this voice.
pub struct StereoPreview {
    mixer: Rc<Mixer>,
    id: u64,
    generation: u32,
}
impl StereoPreview {
    pub fn start(samples: Vec<[f32; 2]>, gain: f32, repeat: bool) -> Result<Self, String> {
        let mixer = Mixer::current()?;
        let id = mixer.reserve_id()?;
        let preview = Self {
            mixer,
            id,
            generation: interruption_generation(),
        };
        preview.replace(samples, gain, repeat, false)?;
        preview.mixer.start()?;
        Ok(preview)
    }
    /// Audition a long immutable clip without duplicating it. The supplied
    /// prefix covers the beginning (up to one second). A worker reads the
    /// remaining stereo samples by absolute frame offset at 48 kHz.
    pub fn start_stream(
        prefix: Arc<[f32]>,
        frames: u64,
        gain: f32,
        read: impl FnMut(u64, &mut [f32]) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        Self::start_stream_at(prefix, frames, 0, gain, false, read)
    }

    /// Audition from an absolute frame. The first prepared block begins at
    /// start. A repeating producer receives frame zero after each full pass.
    pub fn start_stream_at(
        prefix: Arc<[f32]>,
        frames: u64,
        start: u64,
        gain: f32,
        repeat: bool,
        read: impl FnMut(u64, &mut [f32]) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        if !(0.0..=1.).contains(&gain) {
            return Err("Expected gain in 0..=1".into());
        }
        let mixer = Mixer::current()?;
        let id = mixer.reserve_id()?;
        let preview = Self {
            mixer,
            id,
            generation: interruption_generation(),
        };
        let reader = wav::Reader::preview(&prefix, frames, start, repeat, read)?;
        let voice = Voice {
            reader: Some(reader),
            samples: prefix,
            cursor: start * CHANNELS as u64,
            audio_generation: preview.generation,
            volume: VolumeRamp::new(gain),
            loops_remaining: if repeat { -1 } else { 1 },
            routing: None,
            low_pass: LowPass::new(0.),
        };
        preview
            .mixer
            .voices
            .clips
            .lock()
            .map_err(|_| "Sound mixer unavailable")?
            .insert(id, voice);
        preview.mixer.start()?;
        Ok(preview)
    }

    pub fn replace(
        &self,
        samples: Vec<[f32; 2]>,
        gain: f32,
        repeat: bool,
        preserve: bool,
    ) -> Result<(), String> {
        if samples.is_empty()
            || !(0.0..=1.).contains(&gain)
            || samples.as_flattened().iter().any(|x| !x.is_finite())
        {
            return Err("Expected nonempty finite stereo audio and a gain in 0..=1".into());
        }
        // Never allocate or release a large sample buffer while the output
        // callback could be waiting for the mixer lock.
        let samples: Arc<[f32]> = samples.into_flattened().into();
        let old = {
            let mut voices = self
                .mixer
                .voices
                .clips
                .lock()
                .map_err(|_| "Sound mixer unavailable")?;
            let cursor = voices
                .get(&self.id)
                .filter(|v| preserve && v.playing() && v.cursor < samples.len() as u64)
                .map_or(0, |v| v.cursor);
            voices.insert(
                self.id,
                Voice {
                    reader: None,
                    samples,
                    cursor,
                    audio_generation: self.generation,
                    volume: VolumeRamp::new(gain),
                    loops_remaining: if repeat { -1 } else { 1 },
                    routing: None,
                    low_pass: LowPass::new(0.),
                },
            )
        };
        drop(old);
        Ok(())
    }
    /// None when stopped, interrupted or complete. Pending device startup
    /// reports the initial cursor, so the caller can continue polling.
    pub fn frame(&self) -> Result<Option<usize>, String> {
        self.frame_index()?
            .map(usize::try_from)
            .transpose()
            .map_err(|e| e.to_string())
    }

    /// Absolute frame in the current pass, including streams whose full
    /// frame count exceeds the host address space.
    pub fn frame_index(&self) -> Result<Option<u64>, String> {
        if let Some(Err(message)) = self.mixer.ready.get() {
            return Err(message.clone());
        }
        if self.generation != interruption_generation() {
            return Ok(None);
        }
        let voices = self
            .mixer
            .voices
            .clips
            .lock()
            .map_err(|_| "Sound mixer unavailable")?;
        let voice = voices.get(&self.id);
        if let Some(error) = voice
            .and_then(|v| v.reader.as_ref())
            .and_then(wav::Reader::error)
        {
            return Err(error);
        }
        Ok(voice
            .filter(|v| v.playing())
            .map(|v| v.cursor / CHANNELS as u64))
    }
}
impl Drop for StereoPreview {
    fn drop(&mut self) {
        let removed = self
            .mixer
            .voices
            .clips
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.id);
        drop(removed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_buffers_preserve_the_cursor_and_release_only_their_voice() {
        let mixer = Rc::new(Mixer {
            voices: Arc::default(),
            next_id: Cell::new(2),
            ready: Arc::default(),
            lifetime: OnceCell::new(),
            #[cfg(target_os = "ios")]
            output_generation: Arc::default(),
        });
        let make = |id| StereoPreview {
            mixer: mixer.clone(),
            id,
            generation: interruption_generation(),
        };
        let a = make(0);
        let b = make(1);
        a.replace(vec![[1., 0.]; 4], 0.2, false, false).unwrap();
        b.replace(vec![[0., 1.]; 4], 0.1, true, false).unwrap();
        let mut output = [0.; 4];
        mixer
            .voices
            .clips
            .lock()
            .unwrap()
            .get_mut(&0)
            .unwrap()
            .mix(&mut output);
        assert_eq!(output, [0.2, 0., 0.2, 0.]);
        assert_eq!(a.frame(), Ok(Some(2)));
        assert!(a.replace(vec![[f32::NAN, 0.]], 1., false, true).is_err());
        a.replace(vec![[0.5, 0.]; 4], 0.5, false, true).unwrap();
        assert_eq!(a.frame(), Ok(Some(2)));
        let mut right = [0.; 4];
        mixer
            .voices
            .clips
            .lock()
            .unwrap()
            .get_mut(&0)
            .unwrap()
            .mix(&mut right);
        assert_eq!(right, [0.25, 0., 0.25, 0.]);
        assert_eq!(a.frame(), Ok(None));
        drop(a);
        assert_eq!(b.frame(), Ok(Some(0)));
        drop(b);
        assert!(mixer.voices.clips.lock().unwrap().is_empty());
    }

    #[test]
    fn preloads_mono_pcm_and_float_wav_formats() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("effect.wav");
        for (format, sample) in [
            (1u16, &[160u8][..]),
            (1, &8192i16.to_le_bytes()),
            (1, &[0, 0, 32]),
            (1, &536_870_912i32.to_le_bytes()),
            (3, &0.25f32.to_le_bytes()),
            (3, &0.25f64.to_le_bytes()),
        ] {
            let frames = 480;
            let sample_size = sample.len() as u16;
            let data_size = frames * u32::from(sample_size);
            let mut wav = b"RIFF".to_vec();
            wav.extend((36 + data_size).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend(format.to_le_bytes());
            wav.extend(1u16.to_le_bytes()); // Mono.
            wav.extend(RATE.to_le_bytes());
            wav.extend((RATE * u32::from(sample_size)).to_le_bytes());
            wav.extend(sample_size.to_le_bytes());
            wav.extend((sample_size * 8).to_le_bytes());
            wav.extend(b"data");
            wav.extend(data_size.to_le_bytes());
            wav.extend(sample.repeat(frames as usize));
            std::fs::write(&path, wav).unwrap();

            let samples = decode_effect(&path).unwrap_or_else(|error| {
                panic!("WAV format {format}, {sample_size} bytes: {error}")
            });
            assert_eq!(samples.len(), frames as usize * CHANNELS);
            assert!(samples.iter().all(|sample| *sample > 0.1 && *sample < 0.3));
        }
    }

    #[test]
    fn voices_mix_with_independent_gain_and_replay_from_the_start() {
        let mut confirmation = Voice {
            reader: None,
            samples: [0.5, 0.75, -0.5, 0.25].into(),
            cursor: 0,
            audio_generation: 0,
            volume: VolumeRamp::new(0.5),
            loops_remaining: 1,
            routing: None,
            low_pass: LowPass::new(0.0),
        };
        let mut notification = Voice {
            reader: None,
            samples: [-0.5, 0.5].into(),
            cursor: 0,
            audio_generation: 0,
            volume: VolumeRamp::new(0.25),
            loops_remaining: 1,
            routing: None,
            low_pass: LowPass::new(0.0),
        };
        let mut output = [0.0; 2];
        confirmation.mix(&mut output);
        notification.mix(&mut output);
        assert_eq!(output, [0.125, 0.5]);
        assert!(confirmation.playing());
        assert!(!notification.playing());
        output.fill(0.0);
        confirmation.mix(&mut output);
        assert_eq!(output, [-0.25, 0.125]);
        assert!(!confirmation.playing());
        confirmation.loops_remaining = 1;
        output.fill(0.0);
        confirmation.mix(&mut output);
        assert_eq!(output, [0.25, 0.375]);
    }

    #[test]
    fn spatial_routing_moves_playing_voices_without_restarting_audio() {
        let mut voice = Voice {
            reader: None,
            samples: (0..MIX_RAMP_FRAMES * 4)
                .flat_map(|_| [0.5, 0.25])
                .collect::<Vec<_>>()
                .into(),
            cursor: 0,
            audio_generation: 0,
            volume: VolumeRamp::new(1.0),
            loops_remaining: 2,
            routing: Some(StereoRouting::new(Some([1.0, 0.0]))),
            low_pass: LowPass::new(0.0),
        };
        let mut output = [0.0; 2];
        voice.mix(&mut output);
        assert_eq!(output, [0.375, 0.0]);
        voice.set_spatial(Some([0.0, 1.0]));
        assert_eq!(voice.cursor, 2);
        assert_eq!(voice.loops_remaining, 2);

        let mut ramp = [0.0; 2 * MIX_RAMP_FRAMES];
        voice.mix(&mut ramp);
        assert!(ramp[0] > 0.37 && ramp[1] > 0.0);
        assert_eq!(ramp[ramp.len() - 2..], [0.0, 0.375]);
        assert_eq!(voice.cursor, (2 + ramp.len()) as u64);
        voice.set_spatial(None);
        ramp.fill(0.0);
        voice.mix(&mut ramp);
        assert_eq!(ramp[ramp.len() - 2..], [0.5, 0.25]);
        assert!(voice.routing.is_none());
        assert_eq!(voice.loops_remaining, 2);
    }

    #[test]
    fn changing_the_volume_smoothly_updates_both_channels_without_restarting_the_voice() {
        let mut voice = Voice {
            reader: None,
            samples: vec![0.5; MIX_RAMP_FRAMES * CHANNELS * 3].into(),
            cursor: 0,
            audio_generation: 0,
            volume: VolumeRamp::new(1.0),
            loops_remaining: 2,
            routing: None,
            low_pass: LowPass::new(0.0),
        };
        let mut dry = [0.0; CHANNELS];
        voice.mix(&mut dry);
        assert_eq!(dry, [0.5; CHANNELS]);

        voice.volume.set(0.25);
        let mut ramp = [0.0; MIX_RAMP_FRAMES * CHANNELS];
        voice.mix(&mut ramp);
        assert!(ramp[0] < 0.5 && ramp[0] > 0.49);
        for frame in ramp.as_chunks::<CHANNELS>().0 {
            assert_eq!(frame[0], frame[1]);
        }
        assert_eq!(ramp[ramp.len() - CHANNELS..], [0.125; CHANNELS]);
        assert_eq!(voice.cursor, (CHANNELS + ramp.len()) as u64);
        assert_eq!(voice.loops_remaining, 2);
    }

    #[test]
    fn low_pass_filters_treble_and_ramps_back_to_the_dry_voice() {
        let mut voice = Voice {
            reader: None,
            samples: (0..4096)
                .flat_map(|frame| {
                    let time = f64::from(frame) / f64::from(RATE);
                    [250.0, 6000.0].map(|frequency| {
                        (0.5 * (std::f64::consts::TAU * frequency * time).sin()) as f32
                    })
                })
                .collect::<Vec<_>>()
                .into(),
            cursor: 0,
            audio_generation: 0,
            volume: VolumeRamp::new(1.0),
            loops_remaining: 2,
            routing: None,
            low_pass: LowPass::new(0.0),
        };
        let mut first = [0.0; 64];
        voice.mix(&mut first);
        assert_eq!(first, voice.samples[..64]);
        let before_filter = voice.cursor;
        voice.low_pass.set_cutoff(850.0);
        assert_eq!((voice.cursor, voice.loops_remaining), (before_filter, 2));

        let mut filtered = [0.0; 2048];
        voice.mix(&mut filtered);
        let skip = MIX_RAMP_FRAMES * CHANNELS;
        let dry = &voice.samples[before_filter as usize + skip..voice.cursor as usize];
        let energy = |frames: &[f32], channel: usize| {
            frames
                .as_chunks::<CHANNELS>()
                .0
                .iter()
                .map(|frame| frame[channel] * frame[channel])
                .sum::<f32>()
        };
        assert!(energy(&filtered[skip..], 0) / energy(dry, 0) > 0.8);
        assert!(energy(&filtered[skip..], 1) / energy(dry, 1) < 0.04);

        let before_bypass = voice.cursor;
        voice.low_pass.set_cutoff(0.0);
        assert_eq!((voice.cursor, voice.loops_remaining), (before_bypass, 2));
        let mut restored = [0.0; 2 * (MIX_RAMP_FRAMES + 32)];
        voice.mix(&mut restored);
        assert_eq!(
            restored[skip..],
            voice.samples[before_bypass as usize + skip..voice.cursor as usize]
        );
        assert!(!voice.low_pass.active());
    }

    #[test]
    fn loops_fill_the_same_audio_buffer_and_end_without_a_gap() {
        let mut voice = Voice {
            reader: None,
            samples: [0.25, -0.25, 0.5, -0.5].into(),
            cursor: 0,
            audio_generation: 0,
            volume: VolumeRamp::new(1.0),
            loops_remaining: 2,
            routing: None,
            low_pass: LowPass::new(0.0),
        };
        let mut first = [0.0; 6];
        voice.mix(&mut first);
        assert_eq!(first, [0.25, -0.25, 0.5, -0.5, 0.25, -0.25]);
        assert_eq!(voice.loops_remaining, 1);
        let mut last = [0.0; 4];
        voice.mix(&mut last);
        assert_eq!(last, [0.5, -0.5, 0.0, 0.0]);
        assert_eq!(voice.loops_remaining, 0);

        voice.loops_remaining = -1;
        first.fill(0.0);
        voice.mix(&mut first);
        assert_eq!(first, [0.25, -0.25, 0.5, -0.5, 0.25, -0.25]);
        assert_eq!(voice.loops_remaining, -1);
    }
}

#[test]
#[ignore = "Requires an audio output device"]
fn silent_preview_advances_on_the_device_and_stops() -> Result<(), String> {
    use std::time::{Duration, Instant};
    let player = StereoPreview::start(vec![[0.; 2]; 24_000], 0., true)?;
    let limit = Instant::now() + Duration::from_secs(10);
    let first = loop {
        if let Some(frame) = player.frame()?
            && frame > 1000
        {
            break frame;
        }
        if Instant::now() >= limit {
            return Err("Audio output did not consume any samples".into());
        }
        std::thread::sleep(Duration::from_millis(12));
    };
    player.replace(vec![[0.; 2]; 24_000], 0., false, true)?;
    while player.frame()?.is_some() {
        if Instant::now() >= limit {
            return Err("Audio preview did not finish".into());
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    println!("Silent 48 kHz stereo preview reached frame {first} and finished");
    Ok(())
}
