//! Simulation-owned playback cursors. The audio backend never advances ECS
//! state, so silent servers and devices with different callback sizes agree.
use std::{io, sync::Arc, time::Duration};
use xrack_ecs::{AssetRef, Component, Entity, Reflect};

/// Shared by the game player, the editor's WAV importer and the device stream.
pub const SAMPLE_RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
pub enum SoundBus {
    Music,
    Dialogue,
    #[default]
    Effects,
    Ambience,
}
impl SoundBus {
    pub fn index(self) -> usize {
        match self {
            Self::Music => 0,
            Self::Dialogue => 1,
            Self::Effects => 2,
            Self::Ambience => 3,
        }
    }
}

/// The project stores only the logical key. Immutable PCM is shared by all
/// sources and their instances. Nonpositional playback preserves stereo.
#[derive(Clone, Debug)]
pub struct SoundClip {
    pub(crate) stereo: Arc<[f32]>,
    pub(crate) mono: Arc<[f32]>,
}
impl SoundClip {
    pub fn from_stereo(mut samples: Arc<[f32]>) -> io::Result<Self> {
        if samples.is_empty()
            || !samples.len().is_multiple_of(2)
            || samples.iter().any(|x| !x.is_finite())
        {
            return Err(io::Error::other("Expected nonempty finite stereo PCM"));
        }
        // A resampler can overshoot on a hard transient.
        if samples.iter().any(|x| x.abs() > 1.) {
            for x in Arc::make_mut(&mut samples) {
                *x = x.clamp(-1., 1.);
            }
        }
        let mono = samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (pair[0] + pair[1]) * 0.5)
            .collect::<Vec<_>>()
            .into();
        Ok(Self {
            stereo: samples,
            mono,
        })
    }
    pub fn frames(&self) -> u64 {
        self.mono.len() as u64
    }
    pub fn bytes(&self) -> usize {
        (self.stereo.len() + self.mono.len()) * size_of::<f32>()
    }
    pub fn stereo(&self) -> Arc<[f32]> {
        self.stereo.clone()
    }
    pub fn mono(&self) -> Arc<[f32]> {
        self.mono.clone()
    }
}

/// Immutable scene audio can live in memory or supply a bounded window
/// on the simulation thread. No file work is performed by the output device.
/// The first clip identifies a source across windows and cloned handles.
pub trait SceneSound: Send + Sync {
    fn first(&self) -> &SoundClip;
    fn frames(&self) -> u64;
    /// Return a clip and starting frame covering the requested interval.
    /// A looping window may either cover the wrap or contain the whole clip.
    fn window(&self, start: u64, count: usize, looping: bool) -> io::Result<(SoundClip, usize)>;
}

impl SceneSound for SoundClip {
    fn first(&self) -> &SoundClip {
        self
    }
    fn frames(&self) -> u64 {
        self.frames()
    }
    fn window(&self, start: u64, _: usize, _: bool) -> io::Result<(SoundClip, usize)> {
        if start >= self.frames() {
            return Err(io::Error::other("Sound cursor outside the clip"));
        }
        Ok((self.clone(), start as usize))
    }
}

pub(super) fn loop_cursor(offset: u64, frames: u64, length: u64) -> u64 {
    ((u128::from(offset) + u128::from(frames)) % u128::from(length)) as u64
}

#[derive(Clone, Debug, PartialEq, Eq, Component, Reflect)]
pub struct SoundSource {
    pub clip: AssetRef,
    pub bus: SoundBus,
    /// Optional named mixer input. Empty uses the four standard categories.
    pub route: String,
    #[inspect(label = "Gain (%)", max = 200)]
    pub gain: u16,
    pub spatial: bool,
    #[inspect(label = "Range (cm)", min = 1, max = 1000000)]
    pub radius_cm: u32,
    #[inspect(label = "Obstruction (%)", max = 100)]
    pub obstruction: u8,
    pub looping: bool,
    pub playing: bool,
    #[inspect(label = "Frame at 48 kHz")]
    pub cursor: u64,
}
impl Default for SoundSource {
    fn default() -> Self {
        Self {
            clip: Default::default(),
            bus: SoundBus::Effects,
            route: String::new(),
            gain: 100,
            spatial: true,
            radius_cm: 2000,
            obstruction: 0,
            looping: false,
            playing: true,
            cursor: 0,
        }
    }
}
impl SoundSource {
    pub fn validate(&self) -> io::Result<()> {
        if self.route.len() > 64
            || self.route.chars().any(char::is_control)
            || self.gain > 200
            || self.obstruction > 100
            || !(1..=1_000_000).contains(&self.radius_cm)
        {
            return Err(io::Error::other("Invalid sound source settings"));
        }
        Ok(())
    }
    pub fn play(&mut self) {
        self.cursor = 0;
        self.playing = true;
    }
    pub fn stop(&mut self) {
        self.cursor = 0;
        self.playing = false;
    }
    /// Pausing keeps the cursor. Only a natural end produces a finish event.
    pub fn advance(&mut self, clip: &dyn SceneSound, frames: u64) -> bool {
        if !self.playing || frames == 0 {
            return false;
        }
        let length = clip.frames();
        if length == 0 {
            self.stop();
            return false;
        }
        let offset = self.cursor;
        if self.looping {
            self.cursor = loop_cursor(offset, frames, length);
        } else if offset.saturating_add(frames) >= length {
            self.cursor = clip.frames();
            self.playing = false;
            return offset < length;
        } else {
            self.cursor += frames;
        }
        false
    }
}

/// Frames between two simulation boundaries, excluding the starting
/// boundary and including the ending tick. Subtract absolute sample times
/// so fractional steps do not accumulate rounding error on long exports.
pub fn sound_frame_count(start: u64, end: u64, step: Duration) -> io::Result<u64> {
    if end < start || step.is_zero() || step > Duration::from_secs(1) {
        return Err(io::Error::other("Invalid audio step"));
    }
    let time = |t| (u128::from(t) * step.as_nanos() * u128::from(SAMPLE_RATE)) / 1_000_000_000;
    u64::try_from(time(end) - time(start)).map_err(io::Error::other)
}

/// Frames covered by the one-based tick.
pub fn sound_frames(tick: u64, step: Duration) -> io::Result<u32> {
    let start = tick
        .checked_sub(1)
        .ok_or_else(|| io::Error::other("Invalid audio step"))?;
    Ok(sound_frame_count(start, tick, step)? as u32)
}

#[test]
fn long_sound_tracks_use_absolute_sample_boundaries() -> io::Result<()> {
    let step = Duration::from_nanos(16_666_667);
    let first = u64::from(u32::MAX) + 2;
    let count = sound_frame_count(first, first + 777, step)?;
    let mut check = 0u64;
    for tick in first + 1..=first + 777 {
        check += u64::from(sound_frames(tick, step)?);
    }
    assert_eq!(count, check);
    assert_eq!(
        sound_frame_count(0, 27 * 3600 * 50, Duration::from_millis(20))?,
        4_665_600_000
    );
    assert_eq!(sound_frame_count(first, first, step)?, 0);
    assert!(sound_frame_count(first, 0, step).is_err());
    assert!(sound_frame_count(0, u64::MAX, step).is_err());
    assert!(sound_frame_count(0, 1, Duration::ZERO).is_err());
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundFinished {
    pub actor: Entity,
}

#[cfg(test)]
#[test]
fn sound_clock_handles_silent_end_replay_and_fractional_ticks() -> io::Result<()> {
    let clip = SoundClip::from_stereo(vec![1.5, -1.4, 0.4, 0.2, -0.9, 0.9].into())?;
    assert_eq!(&clip.stereo()[..2], &[1., -1.]);
    assert_eq!(&*clip.mono(), &[0., 0.3, 0.]);
    assert!(SoundClip::from_stereo(vec![f32::NAN, 0.].into()).is_err());
    assert!(SoundClip::from_stereo(vec![1.].into()).is_err());
    let mut source = SoundSource::default();
    assert!(!source.advance(&clip, 2));
    source.playing = false;
    assert!(!source.advance(&clip, 1));
    assert_eq!(source.cursor, 2);
    source.playing = true;
    assert!(source.advance(&clip, u64::MAX));
    assert!(!source.advance(&clip, 1));
    source.play();
    source.looping = true;
    assert!(!source.advance(&clip, 14));
    assert_eq!(source.cursor, 2);
    source.stop();
    assert_eq!(source.cursor, 0);
    let step = Duration::from_nanos(16_666_667);
    assert_eq!(
        (1..=600)
            .map(|t| sound_frames(t, step).unwrap())
            .sum::<u32>(),
        480_000
    );
    assert!(sound_frames(0, step).is_err());
    Ok(())
}

#[test]
fn a_dialogue_cursor_past_ten_seconds_survives_pause_and_completion() -> io::Result<()> {
    let clip = SoundClip::from_stereo(vec![0.; 2 * 11 * SAMPLE_RATE as usize].into())?;
    let mut source = SoundSource {
        cursor: 10 * u64::from(SAMPLE_RATE) + 1,
        playing: false,
        ..Default::default()
    };
    source.validate()?;
    assert!(!source.advance(&clip, 1));
    source.playing = true;
    assert!(source.advance(&clip, u64::from(SAMPLE_RATE)));
    assert_eq!(source.cursor, 11 * u64::from(SAMPLE_RATE));
    source.validate()
}

#[test]
fn multiday_cursors_do_not_depend_on_the_size_of_a_resident_page() -> io::Result<()> {
    struct LongClip(SoundClip);
    impl SceneSound for LongClip {
        fn first(&self) -> &SoundClip {
            &self.0
        }
        fn frames(&self) -> u64 {
            48 * 3600 * u64::from(SAMPLE_RATE)
        }
        fn window(&self, _: u64, _: usize, _: bool) -> io::Result<(SoundClip, usize)> {
            panic!("silent simulation must not load a page")
        }
    }
    let clip = LongClip(SoundClip::from_stereo([1., 0.].into())?);
    let mut source = SoundSource {
        cursor: u64::from(u32::MAX),
        ..Default::default()
    };
    assert!(!source.advance(&clip, 960));
    assert_eq!(source.cursor, u64::from(u32::MAX) + 960);
    source.validate()?;
    assert!(source.advance(&clip, u64::MAX));
    assert!(!source.advance(&clip, 1));
    source.play();
    source.looping = true;
    source.cursor = clip.frames() - 1;
    assert!(!source.advance(&clip, 2));
    assert_eq!(source.cursor, 1);
    Ok(())
}

/// Resolve enabled listeners by priority, then stable placement ID.
#[derive(Clone, Copy, Debug, Component, Reflect, PartialEq, Eq)]
pub struct SoundListener {
    pub enabled: bool,
    pub priority: i16,
}
impl Default for SoundListener {
    fn default() -> Self {
        Self {
            enabled: true,
            priority: 0,
        }
    }
}
