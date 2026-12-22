//! Deterministic masked layers, sampled from the same clock as the base pose.
use super::{Player, Pose};
use crate::FixedTime;
use xrack_ecs::{Component, Reflect};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Reflect)]
pub enum LayerMode {
    #[default]
    Additive,
    Override,
    Blend,
}
impl LayerMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Additive => "additive",
            Self::Override => "override",
            Self::Blend => "blend",
        }
    }
}
#[derive(Clone, Debug, Reflect)]
pub struct LayerTrack {
    pub clip: String,
    /// An empty selector affects the complete skeleton.
    pub root: String,
    pub mode: LayerMode,
    /// A pose trigger restarts the track on entry. None uses the game clock.
    pub pose: Option<Pose>,
    pub start: u32,
    /// Zero keeps the layer active until the trigger is released.
    pub duration: u32,
    pub fade_in: u32,
    pub fade_out: u32,
    #[inspect(min = 0, max = 100)]
    pub weight: u32,
    #[inspect(min = 1, max = 800)]
    pub speed_percent: u32,
    pub looping: bool,
}
impl Default for LayerTrack {
    fn default() -> Self {
        Self {
            clip: "Idle".into(),
            root: String::new(),
            mode: Default::default(),
            pose: None,
            start: 0,
            duration: 0,
            fade_in: 0,
            fade_out: 0,
            weight: 100,
            speed_percent: 100,
            looping: true,
        }
    }
}
#[derive(Component, Default, Clone, Debug, Reflect)]
pub struct AnimationLayers {
    pub tracks: Vec<LayerTrack>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct LayerSample {
    pub clip: String,
    pub root: String,
    pub mode: LayerMode,
    pub time: f64,
    pub weight: f64,
    pub looping: bool,
}
impl AnimationLayers {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.tracks.len() > 16
            || self.tracks.iter().any(|t| {
                t.clip.trim().is_empty()
                    || t.weight > 100
                    || !(1..=800).contains(&t.speed_percent)
                    || (t.duration == 0 && t.fade_out > 0)
                    || (t.duration > 0 && t.fade_in.saturating_add(t.fade_out) > t.duration)
            })
        {
            return Err("Invalid layer clip, weight, speed or fade interval");
        }
        Ok(())
    }
    pub fn sample(&self, player: &Player, clock: FixedTime) -> Vec<LayerSample> {
        self.sample_at(player, clock, 1.)
    }
    pub fn sample_at(&self, player: &Player, clock: FixedTime, alpha: f64) -> Vec<LayerSample> {
        let lag = if alpha.is_finite() {
            1. - alpha.clamp(0., 1.)
        } else {
            0.
        };
        self.tracks
            .iter()
            .take(16)
            .filter_map(|t| {
                let frame = match t.pose {
                    Some(p) if p == player.state => u64::from(player.ticks),
                    Some(_) => return None,
                    None => clock.tick,
                };
                let elapsed = frame.checked_sub(u64::from(t.start))?;
                if frame > 0 && elapsed == 0 && lag > 0. {
                    return None;
                }
                let local = (elapsed as f64 - lag).max(0.);
                if t.duration != 0 && local >= f64::from(t.duration) {
                    return None;
                }
                let mut gain = f64::from(t.weight.min(100)) * 0.01;
                if t.fade_in != 0 {
                    gain *= (local / f64::from(t.fade_in)).min(1.);
                }
                if t.fade_out != 0 && t.duration != 0 {
                    gain *= ((f64::from(t.duration) - local) / f64::from(t.fade_out)).min(1.);
                }
                if gain <= 0. || t.clip.is_empty() {
                    return None;
                }
                Some(LayerSample {
                    clip: t.clip.clone(),
                    root: t.root.clone(),
                    time: local * clock.delta.as_secs_f64() * f64::from(t.speed_percent) * 0.01,
                    weight: gain,
                    mode: t.mode,
                    looping: t.looping,
                })
            })
            .collect()
    }
}

#[test]
fn pose_track_restarts_fades_and_exits_independently() {
    let mut tracks = AnimationLayers {
        tracks: vec![LayerTrack {
            clip: "Reload".into(),
            root: "Spine".into(),
            pose: Some(Pose::Cast),
            start: 1,
            duration: 6,
            fade_in: 2,
            fade_out: 2,
            weight: 80,
            speed_percent: 200,
            ..Default::default()
        }],
    };
    assert!(tracks.validate().is_ok());
    let time = FixedTime {
        tick: 90,
        delta: std::time::Duration::from_millis(20),
    };
    let mut player = Player::default();
    assert!(tracks.sample(&player, time).is_empty());
    player.state = Pose::Cast;
    for (frame, expected) in [(1, 0.), (2, 0.4), (3, 0.8), (6, 0.4), (7, 0.)] {
        player.ticks = frame;
        let layers = tracks.sample(&player, time);
        if expected == 0. {
            assert!(layers.is_empty());
        } else {
            assert!((layers[0].weight - expected).abs() < 1e-6);
            assert!((layers[0].time - f64::from(frame - 1) * 0.04).abs() < 1e-6);
        }
    }
    tracks.tracks[0].fade_out = 6;
    assert!(tracks.validate().is_err());
}
