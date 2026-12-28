//! Portable, reflected settings shared by scene components and the mixer.
pub mod mix;
mod routing;
pub use routing::{Insert, NamedBus, SendRoute};
mod source;
mod wave;
pub use source::{
    SAMPLE_RATE, SceneSound, SoundBus, SoundClip, SoundFinished, SoundListener, SoundSource,
    sound_frame_count, sound_frames,
};
pub use wave::StereoWaveWriter;
use xrack_ecs::{Component, Reflect};

#[derive(Clone, Debug, Reflect, PartialEq, Eq)]
pub struct MixBus {
    #[inspect(label = "Gain (%)", max = 200)]
    pub gain: u32,
    pub muted: bool,
    #[inspect(label = "Delay send (%)", max = 100)]
    pub send: u32,
    #[inspect(label = "Low-pass (Hz, 0 bypass)", max = 20000)]
    pub cutoff: u32,
    /// Zero uses this bus. Other values select a one-based detector.
    #[inspect(label = "Detector (0 self, 1 to 4 bus)", max = 4)]
    pub detector: u32,
    #[inspect(label = "Threshold (%)", min = 1, max = 100)]
    pub threshold: u32,
    #[inspect(label = "Ratio", min = 1, max = 100)]
    pub ratio: u32,
    #[inspect(label = "Attack (ms)", max = 5000)]
    pub attack: u32,
    #[inspect(label = "Release (ms)", max = 10000)]
    pub release: u32,
}
impl Default for MixBus {
    fn default() -> Self {
        Self {
            gain: 100,
            muted: false,
            send: 0,
            cutoff: 0,
            detector: 0,
            threshold: 25,
            ratio: 1,
            attack: 12,
            release: 250,
        }
    }
}
#[derive(Clone, Debug, Reflect, Component, Default, PartialEq, Eq)]
pub struct AudioMix {
    /// Music, dialogue, effects and ambience in stable routing order.
    pub buses: [MixBus; 4],
    pub extra: Vec<NamedBus>,
    pub sends: Vec<SendRoute>,
    pub inserts: Vec<Insert>,
}
impl AudioMix {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.plan()?;
        if self
            .buses
            .iter()
            .chain(self.extra.iter().map(|n| &n.settings))
            .chain(self.inserts.iter().map(|i| &i.settings))
            .any(|b| {
                b.gain > 200
                    || b.send > 100
                    || b.cutoff > 20000
                    || b.detector > 4
                    || !(1..=100).contains(&b.threshold)
                    || !(1..=100).contains(&b.ratio)
                    || b.attack > 5000
                    || b.release > 10000
            })
        {
            return Err("Invalid audio bus settings");
        }
        Ok(())
    }
    pub fn mixer(&self, rate: u32, voices: usize) -> std::io::Result<mix::Mixer> {
        self.validate().map_err(std::io::Error::other)?;
        let mut mix = mix::Mixer::new(rate, self.buses.len() + self.extra.len(), voices)?;
        self.apply(&mut mix)?;
        Ok(mix)
    }
    pub(crate) fn apply(&self, mix: &mut mix::Mixer) -> std::io::Result<()> {
        use mix::{Bus, BusEffects};
        self.validate().map_err(std::io::Error::other)?;
        mix.install_routes(self.plan().map_err(std::io::Error::other)?)?;
        for (i, b) in self
            .buses
            .iter()
            .chain(self.extra.iter().map(|n| &n.settings))
            .enumerate()
        {
            mix.bus(
                i,
                Bus {
                    gain: b.gain as f32 * 0.01,
                    send: b.send as f32 * 0.01,
                    muted: b.muted,
                },
            )?;
            mix.configure_effects(
                i,
                BusEffects {
                    detector: b.detector.checked_sub(1).map(|d| d as usize),
                    threshold: b.threshold as f32 * 0.01,
                    ratio: b.ratio as f32,
                    attack_ms: b.attack as f32,
                    release_ms: b.release as f32,
                    low_pass_hz: b.cutoff as f32,
                },
            )?;
        }
        Ok(())
    }
}
