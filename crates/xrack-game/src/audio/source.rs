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
            || samples.len() > 20 * SAMPLE_RATE as usize
            || samples.iter().any(|x| !x.is_finite())
        {
            return Err(io::Error::other(
                "Expected at most ten seconds of finite stereo audio",
            ));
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
    pub fn frames(&self) -> u32 {
        self.mono.len() as u32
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
    #[inspect(label = "Frame at 48 kHz", max = 480000)]
    pub cursor: u32,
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
            || self.cursor > 10 * SAMPLE_RATE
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
    pub fn advance(&mut self, clip: &SoundClip, frames: u64) -> bool {
        if !self.playing || frames == 0 {
            return false;
        }
        let length = u64::from(clip.frames());
        let offset = u64::from(self.cursor);
        if self.looping {
            self.cursor = ((offset + frames % length) % length) as u32;
        } else if offset.saturating_add(frames) >= length {
            self.cursor = clip.frames();
            self.playing = false;
            return offset < length;
        } else {
            self.cursor += frames as u32;
        }
        false
    }
}

/// Frames covered by the one-based tick. Difference of rounded endpoints
/// avoids clock drift at rates that do not divide the device rate.
pub fn sound_frames(tick: u64, step: Duration) -> io::Result<u32> {
    if tick == 0 || step.is_zero() || step > Duration::from_secs(1) {
        return Err(io::Error::other("Invalid audio step"));
    }
    let time = |t| (u128::from(t) * step.as_nanos() * u128::from(SAMPLE_RATE)) / 1_000_000_000;
    Ok((time(tick) - time(tick - 1)) as u32)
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
