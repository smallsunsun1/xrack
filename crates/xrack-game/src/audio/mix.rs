//! A fixed-rate software submix for the game host or offline delivery.
//! Voice clocks advance even when a bus is muted or a voice is virtualized.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};
fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
use std::sync::Arc;
#[derive(Clone, Copy, Debug)]
pub struct Bus {
    pub gain: f32,
    pub muted: bool,
    pub send: f32,
}
impl Default for Bus {
    fn default() -> Self {
        Self {
            gain: 1.,
            muted: false,
            send: 0.,
        }
    }
}
#[derive(Clone)]
pub struct Voice {
    pub mono: Arc<[f32]>,
    pub position: [f32; 3],
    pub gain: f32,
    pub radius: f32,
    pub obstruction: f32,
    pub bus: usize,
    pub repeat: bool,
}
/// Non-positional sources preserve stereo separation all the way to the
/// bus processors. The immutable interleaved data can be shared by voices.
#[derive(Clone)]
pub struct StereoTrack {
    pub samples: Arc<[f32]>,
    pub bus: usize,
    pub gain: f32,
    pub repeat: bool,
}
enum Source {
    Spatial(Voice),
    Stereo(StereoTrack),
}
impl Source {
    fn frames(&self) -> usize {
        match self {
            Self::Spatial(s) => s.mono.len(),
            Self::Stereo(s) => s.samples.len() / 2,
        }
    }
    fn repeat(&self) -> bool {
        match self {
            Self::Spatial(s) => s.repeat,
            Self::Stereo(s) => s.repeat,
        }
    }
    fn bus(&self) -> usize {
        match self {
            Self::Spatial(s) => s.bus,
            Self::Stereo(s) => s.bus,
        }
    }
}
struct Playing {
    voice: Source,
    sample: usize,
    start: u64,
    filter: f32,
    // Keep the filter continuous even when the next interval is on a
    // different PCM page. A seek or a replaced asset resets it.
    continuation: Option<(Arc<[f32]>, u64)>,
}
/// Linked stereo compression. The detector reads pre-effect bus levels,
/// so a dialogue bus can attenuate music without feeding back into itself.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BusEffects {
    pub detector: Option<usize>,
    pub threshold: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// Zero bypasses the one-pole low-pass filter.
    pub low_pass_hz: f32,
}
impl Default for BusEffects {
    fn default() -> Self {
        Self {
            detector: None,
            threshold: 1.,
            ratio: 1.,
            attack_ms: 10.,
            release_ms: 120.,
            low_pass_hz: 0.,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BusMeter {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    /// Maximum linear gain reduction over the last output block.
    pub reduction: f32,
}
#[derive(Clone, Copy)]
struct Processor {
    fx: BusEffects,
    reduction: f32,
    attack: f32,
    release: f32,
    alpha: f32,
    low: [f32; 2],
    meter: BusMeter,
}
impl Processor {
    fn new(fx: BusEffects, rate: u32) -> Self {
        let coeff = |ms: f32| {
            if ms == 0. {
                1.
            } else {
                -(-1000. / (rate as f32 * ms)).exp_m1()
            }
        };
        Self {
            fx,
            attack: coeff(fx.attack_ms),
            release: coeff(fx.release_ms),
            alpha: if fx.low_pass_hz == 0. {
                1.
            } else {
                -(-std::f32::consts::TAU * fx.low_pass_hz / rate as f32).exp_m1()
            },
            reduction: 0.,
            low: [0.; 2],
            meter: Default::default(),
        }
    }
    fn process(&mut self, signal: [f32; 2], side: [f32; 2]) -> [f32; 2] {
        let level = side[0].abs().max(side[1].abs());
        let gain = if level > self.fx.threshold && self.fx.ratio > 1. {
            (self.fx.threshold / level).powf(1. - 1. / self.fx.ratio)
        } else {
            1.
        };
        let cut = 1. - gain;
        self.reduction += (cut - self.reduction)
            * if cut > self.reduction {
                self.attack
            } else {
                self.release
            };
        self.meter.reduction = self.meter.reduction.max(self.reduction);
        std::array::from_fn(|c| {
            self.low[c] = if self.alpha == 1. {
                signal[c]
            } else {
                self.low[c] + self.alpha * (signal[c] - self.low[c])
            };
            let y = self.low[c] * (1. - self.reduction);
            self.meter.peak[c] = self.meter.peak[c].max(y.abs());
            self.meter.rms[c] += y * y;
            y
        })
    }
}

const BLOCK: usize = 128;
struct InsertProcessor {
    gain: f32,
    processor: Processor,
}
pub struct Mixer {
    order: Vec<usize>,
    paths: Vec<Vec<(usize, f32)>>,
    direct: Vec<f32>,
    inserts: Vec<Vec<InsertProcessor>>,
    processors: Vec<Processor>,
    blocks: Vec<[[f32; 2]; BLOCK]>,
    candidates: Vec<(f32, u64, [f32; 2])>,
    rate: u32,
    cursor: u64,
    paused: bool,
    capacity: usize,
    voices: BTreeMap<u64, Playing>,
    buses: Vec<Bus>,
    delay: Vec<[f32; 2]>,
    tap: usize,
}
impl Mixer {
    pub fn new(sample_rate: u32, buses: usize, capacity: usize) -> io::Result<Self> {
        if !(8000..=192000).contains(&sample_rate)
            || !(1..=64).contains(&buses)
            || !(1..=256).contains(&capacity)
        {
            return Err(bad("invalid mixer configuration"));
        }
        Ok(Self {
            rate: sample_rate,
            cursor: 0,
            paused: false,
            capacity,
            voices: Default::default(),
            order: (0..buses).collect(),
            paths: vec![Vec::new(); buses],
            direct: vec![1.; buses],
            inserts: (0..buses).map(|_| Vec::new()).collect(),
            buses: vec![Bus::default(); buses],
            processors: vec![Processor::new(BusEffects::default(), sample_rate); buses],
            blocks: vec![[[0.; 2]; BLOCK]; buses],
            candidates: Vec::with_capacity(4096),
            delay: vec![[0.; 2]; (sample_rate * 67 / 1000) as usize],
            tap: 0,
        })
    }
    pub(super) fn install_routes(&mut self, plan: super::routing::Routing) -> io::Result<()> {
        if plan.order.len() != self.buses.len() {
            return Err(bad("Mixer topology changed"));
        }
        let mut inserts = Vec::new();
        for chain in plan.inserts {
            let mut effects = Vec::new();
            for b in chain {
                if b.cutoff > self.rate / 2 {
                    return Err(bad("Invalid insert cutoff"));
                }
                let fx = BusEffects {
                    detector: b.detector.checked_sub(1).map(|v| v as usize),
                    threshold: b.threshold as f32 * 0.01,
                    ratio: b.ratio as f32,
                    attack_ms: b.attack as f32,
                    release_ms: b.release as f32,
                    low_pass_hz: b.cutoff as f32,
                };
                effects.push(InsertProcessor {
                    gain: if b.muted { 0. } else { b.gain as f32 * 0.01 },
                    processor: Processor::new(fx, self.rate),
                });
            }
            inserts.push(effects);
        }
        self.inserts = inserts;
        self.order = plan.order;
        self.paths = plan.paths;
        self.direct = plan.direct;
        Ok(())
    }
    pub fn bus(&mut self, bus: usize, params: Bus) -> io::Result<()> {
        if !(0.0..=8.).contains(&params.gain) || !(0.0..=1.).contains(&params.send) {
            return Err(bad("invalid gain or send"));
        }
        *self.buses.get_mut(bus).ok_or_else(|| bad("missing bus"))? = params;
        Ok(())
    }
    pub fn configure_effects(&mut self, bus: usize, fx: BusEffects) -> io::Result<()> {
        if fx.detector.is_some_and(|d| d >= self.buses.len())
            || !(0.0001..=8.).contains(&fx.threshold)
            || !(1.0..=100.).contains(&fx.ratio)
            || !(0.0..=5000.).contains(&fx.attack_ms)
            || !(0.0..=10000.).contains(&fx.release_ms)
            || !(0.0..=self.rate as f32 * 0.5).contains(&fx.low_pass_hz)
        {
            return Err(bad("Invalid bus processor"));
        }
        let prior = self
            .processors
            .get_mut(bus)
            .ok_or_else(|| bad("Unknown bus"))?;
        if prior.fx != fx {
            *prior = Processor::new(fx, self.rate);
        }
        Ok(())
    }
    pub fn meter(&self, bus: usize) -> Option<BusMeter> {
        self.processors.get(bus).map(|p| p.meter)
    }
    pub fn enqueue(&mut self, id: u64, start: u64, v: Voice) -> io::Result<()> {
        if !(0.0..=1.).contains(&v.obstruction)
            || !(0.0001..=1e7).contains(&v.radius)
            || v.position.iter().any(|x| !x.is_finite())
        {
            return Err(bad("invalid positional voice"));
        }
        self.start_voice(id, start, Source::Spatial(v))
    }
    pub fn enqueue_stereo(&mut self, id: u64, start: u64, track: StereoTrack) -> io::Result<()> {
        if !track.samples.len().is_multiple_of(2) {
            return Err(bad("expected interleaved stereo samples"));
        }
        self.start_voice(id, start, Source::Stereo(track))
    }
    fn start_voice(&mut self, id: u64, start: u64, voice: Source) -> io::Result<()> {
        let (samples, gain) = match &voice {
            Source::Spatial(v) => (&v.mono, v.gain),
            Source::Stereo(v) => (&v.samples, v.gain),
        };
        if samples.is_empty()
            || samples.iter().any(|x| !(-1.0..=1.).contains(x))
            || voice.bus() >= self.buses.len()
            || !(0.0..=8.).contains(&gain)
            || start < self.cursor
            || self.voices.contains_key(&id)
            || self.voices.len() >= 4096
        {
            return Err(bad("invalid or duplicate voice"));
        }
        self.voices.insert(
            id,
            Playing {
                voice,
                sample: 0,
                start,
                filter: 0.,
                continuation: None,
            },
        );
        Ok(())
    }
    pub fn stop(&mut self, id: u64) -> bool {
        self.voices.remove(&id).is_some()
    }
    /// Keep output buffers silent while the game clock is suspended.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }
    /// Drop voices and delay tails when a checkpoint restores the clock.
    pub fn rewind(&mut self, tick: u64, step: std::time::Duration) -> io::Result<()> {
        self.cursor = self.sample_at(tick, step)?;
        self.voices.clear();
        self.delay.fill([0.; 2]);
        for p in &mut self.processors {
            *p = Processor::new(p.fx, self.rate);
        }
        self.tap = 0;
        Ok(())
    }
    fn sample_at(&self, tick: u64, step: std::time::Duration) -> io::Result<u64> {
        if step.is_zero() {
            return Err(bad("Invalid audio timestep"));
        }
        step.as_nanos()
            .checked_mul(u128::from(tick))
            .and_then(|ns| ns.checked_mul(u128::from(self.rate)))
            .and_then(|n| u64::try_from(n / 1_000_000_000).ok())
            .ok_or_else(|| bad("Audio cue time overflow"))
    }
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    pub fn cursor(&self) -> u64 {
        self.cursor
    }
    /// Per-block voice selection. Listener right must be a unit vector.
    pub fn render(
        &mut self,
        listener: [f32; 3],
        right: [f32; 3],
        out: &mut [[f32; 2]],
    ) -> io::Result<()> {
        if !listener.iter().chain(&right).all(|v| v.is_finite())
            || (right.into_iter().map(|x| x * x).sum::<f32>() - 1.).abs() > 0.001
        {
            return Err(bad("invalid listener"));
        }
        for p in &mut self.processors {
            p.meter = BusMeter::default();
        }
        if self.paused {
            out.fill([0.; 2]);
            return Ok(());
        }
        let end = self
            .cursor
            .checked_add(out.len() as u64)
            .ok_or_else(|| bad("audio cursor overflow"))?;
        let voices = &mut self.candidates;
        voices.clear();
        for (&id, p) in &self.voices {
            if p.start >= end {
                continue;
            }
            let b = self.buses[p.voice.bus()];
            let v = match &p.voice {
                Source::Stereo(t) => {
                    let gain = b.gain * t.gain;
                    if !b.muted && gain > 0. {
                        voices.push((gain, id, [1.; 2]));
                    }
                    continue;
                }
                Source::Spatial(v) => v,
            };
            let relative: [f32; 3] = std::array::from_fn(|i| v.position[i] - listener[i]);
            let distance = relative[0].hypot(relative[1]).hypot(relative[2]);
            let gain = v.gain
                * b.gain
                * (1. - distance / v.radius).max(0.).powi(2)
                * (1. - 0.8 * v.obstruction);
            if gain <= 0. || b.muted {
                continue;
            }
            let pan = (relative
                .into_iter()
                .zip(right)
                .map(|(a, b)| a * b)
                .sum::<f32>()
                / distance.max(1e-6))
            .clamp(-1., 1.);
            voices.push((
                gain,
                id,
                [(0.5 - 0.5 * pan).sqrt(), (0.5 + 0.5 * pan).sqrt()],
            ));
        }
        voices.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        // Scratch is fixed at creation. Split output of any length without
        // changing the envelope at callback boundaries or reallocating.
        for (block_id, chunk) in out.chunks_mut(BLOCK).enumerate() {
            for row in &mut self.blocks {
                row[..chunk.len()].fill([0.; 2]);
            }
            let origin = block_id * BLOCK;
            for &(gain, id, stereo) in voices.iter().take(self.capacity) {
                let Some(p) = self.voices.get_mut(&id) else {
                    continue;
                };
                let v = &p.voice;
                let start = p.start.saturating_sub(self.cursor) as usize;
                let offset = start.saturating_sub(origin).min(chunk.len());
                let base = p.sample + origin.saturating_sub(start);
                let target = &mut self.blocks[v.bus()][offset..chunk.len()];
                let v = match v {
                    Source::Stereo(track) => {
                        let frames = track.samples.as_chunks::<2>().0;
                        for (i, frame) in target.iter_mut().enumerate() {
                            let pos = base + i;
                            if !track.repeat && pos >= frames.len() {
                                break;
                            }
                            let sample = frames[pos % frames.len()];
                            for j in 0..2 {
                                frame[j] += sample[j] * gain;
                            }
                        }
                        continue;
                    }
                    Source::Spatial(v) => v,
                };
                for (i, frame) in target.iter_mut().enumerate() {
                    let pos = base + i;
                    if !v.repeat && pos >= v.mono.len() {
                        break;
                    }
                    let sample = v.mono[pos % v.mono.len()];
                    p.filter += (sample - p.filter) * (1. - 0.94 * v.obstruction);
                    for j in 0..2 {
                        frame[j] += p.filter * gain * stereo[j];
                    }
                }
            }
            for (i, frame) in chunk.iter_mut().enumerate() {
                let mut dry = [0.; 2];
                let mut send = [0.; 2];
                for &bus in &self.order {
                    let p = &mut self.processors[bus];
                    let params = self.buses[bus];
                    if params.muted || params.gain == 0. {
                        p.low = [0.; 2];
                        continue;
                    }
                    let detector = p.fx.detector.unwrap_or(bus);
                    let mut y = p.process(self.blocks[bus][i], self.blocks[detector][i]);
                    for insert in &mut self.inserts[bus] {
                        let input = y.map(|v| v * insert.gain);
                        let side = insert
                            .processor
                            .fx
                            .detector
                            .map_or(input, |detector| self.blocks[detector][i]);
                        y = insert.processor.process(input, side);
                    }
                    for &(to, weight) in &self.paths[bus] {
                        let gain = weight * self.buses[to].gain;
                        if !self.buses[to].muted {
                            for (v, source) in self.blocks[to][i].iter_mut().zip(y) {
                                *v += gain * source;
                            }
                        }
                    }
                    for c in 0..2 {
                        dry[c] += y[c] * self.direct[bus];
                        send[c] += y[c] * params.send;
                    }
                }
                let tap = &mut self.delay[self.tap];
                let prior = *tap;
                for c in 0..2 {
                    frame[c] = (dry[c] + prior[c]).clamp(-1., 1.);
                    tap[c] = send[c] + prior[1 - c] * 0.35;
                }
                self.tap = (self.tap + 1) % self.delay.len();
            }
        }
        for p in &mut self.processors {
            p.meter.rms = p.meter.rms.map(|v| (v / out.len().max(1) as f32).sqrt());
        }
        self.voices.retain(|_, p| {
            let remaining = end.saturating_sub(p.start.max(self.cursor));
            let n = p.voice.frames();
            let pos = p.sample.saturating_add(remaining as usize);
            p.sample = pos % n;
            p.continuation.is_some() || p.voice.repeat() || pos < n
        });
        self.cursor = end;
        Ok(())
    }
    /// Export interleaved stereo PCM for the existing SoundEffect player.
    pub fn wave(&self, samples: &[[f32; 2]]) -> io::Result<Vec<u8>> {
        let mut writer = crate::audio::StereoWaveWriter::new(Vec::new(), self.rate, samples.len())?;
        writer.append(samples)?;
        writer.finish()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_voices_keep_time_and_cues_are_sample_accurate() -> io::Result<()> {
        let mut mix = Mixer::new(48000, 2, 1)?;
        let v = Voice {
            mono: Arc::from([1., 0., 0.5, -1.]),
            position: [1., 0., 0.],
            gain: 1.,
            radius: 10.,
            obstruction: 0.,
            bus: 0,
            repeat: false,
        };
        mix.enqueue(1, 1, v.clone())?;
        mix.enqueue(
            2,
            1,
            Voice {
                gain: 0.5,
                bus: 1,
                ..v
            },
        )?;
        let mut out = [[0.; 2]; 3];
        let dir = [1., 0., 0.];
        mix.render([0.; 3], dir, &mut out)?;
        assert_eq!(out[0], [0.; 2]);
        assert_eq!(out[1][0], 0.);
        assert!(out[1][1] > 0.7);
        mix.bus(
            0,
            Bus {
                muted: true,
                ..Default::default()
            },
        )?;
        mix.render([0.; 3], dir, &mut out)?;
        assert!(out[0][1] > 0.1 && out[1][1] < 0. && out[2] == [0.; 2]);
        assert_eq!(mix.wave(&out)?.len(), 56);
        Ok(())
    }
}

impl Mixer {
    /// Start a positional voice on the first sample of the event tick. The
    /// caller supplies the voice ID and resolves its own sound asset number.
    pub fn enqueue_feedback(
        &mut self,
        id: u64,
        event: &crate::effects::FeedbackEvent,
        step: std::time::Duration,
        mut voice: Voice,
    ) -> io::Result<()> {
        if event.cue.sound == 0 || step.is_zero() || event.tick == 0 {
            return Err(bad("Expected a sound cue with a positive tick and step"));
        }
        let start = self.sample_at(event.tick - 1, step)?;
        voice.position = event.position.map(|v| v as f32);
        self.enqueue(id, start.max(self.cursor), voice)
    }
    pub fn move_voice(&mut self, id: u64, position: [f32; 3], obstruction: f32) -> io::Result<()> {
        if !position.into_iter().all(f32::is_finite) || !(0.0..=1.).contains(&obstruction) {
            return Err(bad("Invalid positional voice update"));
        }
        let voice = &mut self
            .voices
            .get_mut(&id)
            .ok_or_else(|| bad("Unknown audio voice"))?
            .voice;
        let Source::Spatial(voice) = voice else {
            return Err(bad("Stereo tracks have no world position"));
        };
        voice.position = position;
        voice.obstruction = obstruction;
        Ok(())
    }
}

#[test]
fn sidechain_and_low_pass_are_stable_across_callback_sizes() -> io::Result<()> {
    let build = || -> io::Result<Mixer> {
        let mut m = Mixer::new(48000, 2, 8)?;
        m.configure_effects(
            0,
            BusEffects {
                detector: Some(1),
                ratio: 10.,
                threshold: 0.04,
                attack_ms: 0.,
                release_ms: 5.,
                low_pass_hz: 1000.,
            },
        )?;
        for bus in 0..2 {
            m.enqueue(
                bus as u64,
                if bus == 0 { 0 } else { 130 },
                Voice {
                    mono: Arc::from(vec![0.75; 160]),
                    gain: 1.,
                    position: [0.; 3],
                    radius: 1.,
                    obstruction: 0.,
                    bus,
                    repeat: bus == 0,
                },
            )?;
        }
        Ok(m)
    };
    let mut full = build()?;
    let mut split = build()?;
    assert!(
        full.configure_effects(
            0,
            BusEffects {
                detector: Some(2),
                ..Default::default()
            }
        )
        .is_err()
    );
    let render = |m: &mut Mixer, out: &mut [[f32; 2]]| m.render([0.; 3], [1., 0., 0.], out);
    let mut a = [[0.; 2]; 513];
    let mut b = a;
    render(&mut full, &mut a)?;
    for chunk in b.chunks_mut(101) {
        render(&mut split, chunk)?;
    }
    assert_eq!(a, b);
    let meter = full.meter(0).unwrap();
    assert!(meter.reduction > 0.8 && meter.rms[0] < meter.peak[0]);
    assert!(a[0][0] < a[129][0] && a[290][0] < a[512][0]);
    full.rewind(0, std::time::Duration::from_millis(20))?;
    render(&mut full, &mut a)?;
    assert_eq!(a, [[0.; 2]; 513]);
    assert_eq!(full.meter(0), Some(BusMeter::default()));
    Ok(())
}

#[test]
fn stereo_tracks_keep_channel_order_start_offsets_and_loop_phase() -> io::Result<()> {
    let mut mix = Mixer::new(48000, 2, 4)?;
    let track = StereoTrack {
        samples: Arc::from([1., 0., 0., -1.]),
        bus: 1,
        gain: 0.5,
        repeat: true,
    };
    mix.enqueue_stereo(7, 1, track.clone())?;
    assert!(mix.move_voice(7, [0.; 3], 0.).is_err());
    assert!(
        mix.enqueue_stereo(
            9,
            0,
            StereoTrack {
                samples: Arc::from([1.]),
                ..track.clone()
            }
        )
        .is_err()
    );
    let mut data = [[0.; 2]; 4];
    let mut render = |m: &mut Mixer| -> io::Result<[[f32; 2]; 4]> {
        m.render([10.; 3], [0., 0., 1.], &mut data)?;
        Ok(data)
    };
    let first = render(&mut mix)?;
    assert_eq!(first[0], [0.; 2]);
    assert!(first[1][0] > 0.3 && first[1][1] == 0.);
    assert!(first[2][1] < -0.3 && first[2][0] == 0.);
    assert_eq!(first[1], first[3]);
    assert_eq!(render(&mut mix)?[0], first[2]);
    assert!(mix.stop(7));
    mix.enqueue_stereo(
        9,
        mix.cursor(),
        StereoTrack {
            repeat: false,
            ..track
        },
    )?;
    assert_eq!(render(&mut mix)?[2], [0.; 2]);
    assert!(!mix.stop(9));
    Ok(())
}

/// A receiver-relative snapshot for one simulation interval. The driver
/// retains filters between intervals while the ECS owns playback position.
pub struct SceneVoice<'a> {
    pub id: u64,
    pub settings: &'a crate::audio::SoundSource,
    pub clip: &'a dyn crate::audio::SceneSound,
    pub position: [f32; 3],
}

pub struct SceneMixer {
    settings: super::AudioMix,
    mixer: Mixer,
    staged: Vec<(u64, Playing)>,
}
impl SceneMixer {
    pub fn new(settings: &crate::audio::AudioMix, voice_limit: usize) -> io::Result<Self> {
        Ok(Self {
            settings: settings.clone(),
            staged: Vec::new(),
            mixer: settings.mixer(crate::audio::SAMPLE_RATE, voice_limit)?,
        })
    }
    pub fn named_meter(&self, name: &str) -> Option<BusMeter> {
        self.mixer.meter(self.settings.index(name)?)
    }
    pub fn meter(&self, bus: crate::audio::SoundBus) -> Option<BusMeter> {
        self.mixer.meter(bus.index())
    }
    /// Provide all active emitters each interval, including inaudible ones.
    /// A missing or paused emitter stops contributing immediately. Recreate
    /// the stage on a time discontinuity to discard delay and filter history.
    pub fn render<'a>(
        &mut self,
        settings: &crate::audio::AudioMix,
        sources: impl IntoIterator<Item = SceneVoice<'a>>,
        listener: [f32; 3],
        right: [f32; 3],
        output: &mut [[f32; 2]],
    ) -> io::Result<()> {
        if output.is_empty() {
            return Ok(());
        }
        if settings != &self.settings {
            if settings.extra != self.settings.extra
                || settings.sends != self.settings.sends
                || settings.inserts != self.settings.inserts
            {
                let mut next = settings.mixer(self.mixer.rate, self.mixer.capacity)?;
                next.cursor = self.mixer.cursor;
                self.mixer = next;
            } else {
                settings.apply(&mut self.mixer)?;
            }
            self.settings = settings.clone();
        }
        let cursor = self.mixer.cursor;
        let voices = &mut self.mixer.voices;
        self.staged.clear();
        for SceneVoice {
            id,
            settings: s,
            clip,
            position,
        } in sources
        {
            if !s.playing {
                continue;
            }
            s.validate()?;
            let length = clip.frames();
            if length == 0 {
                return Err(bad("Empty scene audio"));
            }
            if !s.looping && s.cursor >= length {
                continue;
            }
            if self.staged.len() >= 4096 || !position.into_iter().all(f32::is_finite) {
                return Err(bad("Invalid scene audio emitter"));
            }
            let offset = s.cursor % length;
            let (page, sample) = clip.window(offset, output.len(), s.looping)?;
            let whole = page.frames() == length && sample as u64 == offset;
            let need = if s.looping {
                output.len() as u64
            } else {
                (output.len() as u64).min(length - offset)
            };
            if !whole && (sample as u64 >= page.frames() || need > page.frames() - sample as u64) {
                return Err(bad("Incomplete scene audio window"));
            }
            let next = if s.looping {
                super::source::loop_cursor(offset, output.len() as u64, length)
            } else {
                offset.saturating_add(output.len() as u64)
            };
            let gain = f32::from(s.gain) * 0.01;
            let bus = settings.input_bus(s).map_err(bad)?;
            let old = voices.get(&id);
            let mut filter = 0.;
            let voice = if s.spatial {
                if let Some(p) = old
                    && let Some((old_clip, expected)) = &p.continuation
                    && *expected == offset
                    && Arc::ptr_eq(old_clip, &clip.first().mono)
                {
                    filter = p.filter;
                }
                Source::Spatial(Voice {
                    mono: page.mono(),
                    position,
                    gain,
                    radius: s.radius_cm as f32 * 0.01,
                    obstruction: f32::from(s.obstruction) * 0.01,
                    bus,
                    repeat: s.looping && whole,
                })
            } else {
                Source::Stereo(StereoTrack {
                    samples: page.stereo(),
                    bus,
                    gain,
                    repeat: s.looping && whole,
                })
            };
            self.staged.push((
                id,
                Playing {
                    voice,
                    sample,
                    start: cursor,
                    filter,
                    continuation: (s.spatial && (s.looping || next < length))
                        .then(|| (clip.first().mono(), next)),
                },
            ));
        }
        self.staged.sort_unstable_by_key(|row| row.0);
        if self.staged.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err(bad("Repeated scene audio emitter"));
        }
        for (id, voice) in self.staged.drain(..) {
            voices.insert(id, voice);
        }
        voices.retain(|_, p| p.start == cursor);
        self.mixer.render(listener, right, output)
    }
}

#[test]
fn scene_mix_respects_seek_mute_and_emitter_lifetime() -> io::Result<()> {
    use crate::audio::{AudioMix, SoundBus, SoundClip, SoundSource};
    let clip = SoundClip::from_stereo(vec![1., 0., 0., 0.25, 0.5, 0.75].into())?;
    let mut buses = AudioMix::default();
    let mut mixer = SceneMixer::new(&buses, 6)?;
    let mut source = SoundSource {
        spatial: false,
        cursor: 1,
        looping: true,
        ..Default::default()
    };
    fn voice<'a>(clip: &'a SoundClip, s: &'a SoundSource) -> SceneVoice<'a> {
        SceneVoice {
            id: 1,
            clip,
            settings: s,
            position: [1., 0., 0.],
        }
    }
    let mut buf = [[-1.; 2]; 3];
    let right = [1., 0., 0.];
    let origin = [0.; 3];
    mixer.render(&buses, [voice(&clip, &source)], origin, right, &mut buf)?;
    assert_eq!(buf, [[0., 0.25], [0.5, 0.75], [1., 0.]]);
    assert_eq!(mixer.meter(SoundBus::Effects).unwrap().peak, [1., 0.75]);
    buses.buses[2].muted = true;
    mixer.render(&buses, [voice(&clip, &source)], origin, right, &mut buf)?;
    assert_eq!(buf, [[0.; 2]; 3]);
    buses.buses[2].muted = false;
    source.spatial = true;
    source.obstruction = 60;
    assert!(
        mixer
            .render(
                &buses,
                [voice(&clip, &source), voice(&clip, &source)],
                origin,
                right,
                &mut buf
            )
            .is_err()
    );
    mixer.render(&buses, [voice(&clip, &source)], origin, right, &mut buf)?;
    assert!(buf.iter().all(|[l, r]| *l == 0. && *r > 0.));
    mixer.render(&buses, [], origin, right, &mut buf)?;
    assert_eq!(buf, [[0.; 2]; 3]);
    Ok(())
}
