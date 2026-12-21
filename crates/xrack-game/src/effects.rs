//! Authored particle layers. The GPU scene consumes the emitter parameters
//! and a clock. There is no per-particle ECS entity or CPU integration loop.
use xrack_ecs::{Component, Reflect};

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
pub struct ParticleEffect {
    #[inspect(label = "Emitter")]
    pub layers: Vec<Emitter>,
}

#[derive(Reflect, Clone, Debug, PartialEq, Eq)]
pub struct Emitter {
    #[inspect(label = "Enable")]
    pub enabled: bool,
    #[inspect(label = "Emission rate", min = 0, max = 500)]
    pub rate: i32,
    #[inspect(label = "Burst count", min = 0, max = 512)]
    pub burst: i32,
    #[inspect(label = "Delay ms", min = 0, max = 10000)]
    pub delay: i32,
    #[inspect(label = "Lifetime ms", min = 50, max = 8000)]
    pub lifetime: i32,
    #[inspect(label = "Start size cm", min = 1, max = 300)]
    pub size: i32,
    #[inspect(label = "End size cm", min = 0, max = 300)]
    pub end_size: i32,
    #[inspect(label="Upward speed cm/s",min=-2000,max=2000)]
    pub lift: i32,
    #[inspect(label = "Spread cm/s", min = 0, max = 1500)]
    pub spread: i32,
    #[inspect(label="Gravity cm/s²",min=-3000,max=3000)]
    pub gravity: i32,
    #[inspect(label = "Intensity %", min = 0, max = 800)]
    pub intensity: i32,
    #[inspect(label = "Trail segments", min = 0, max = 24)]
    pub trail: i32,
    #[inspect(label = "Random seed", min = 1, max = 65535)]
    pub seed: i32,
    #[inspect(label = "Color")]
    pub rgba: [u8; 4],
    #[inspect(label = "Offset cm")]
    pub offset: [i32; 3],
    #[inspect(label = "Emitter module")]
    pub modules: Vec<EmitterModule>,
}
impl Default for Emitter {
    fn default() -> Self {
        Self {
            enabled: true,
            rate: 84,
            burst: 0,
            delay: 0,
            lifetime: 1250,
            size: 13,
            end_size: 2,
            lift: 270,
            spread: 90,
            gravity: -340,
            intensity: 185,
            trail: 0,
            seed: 71,
            rgba: [255, 151, 65, 226],
            offset: [0, 0, 0],
            modules: Vec::new(),
        }
    }
}

impl ParticleEffect {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.layers.len() > 8 {
            return Err("Up to 8 emitters per object");
        }
        for layer in &self.layers {
            if layer.offset.iter().any(|v| v.unsigned_abs() > 100000) {
                return Err("Particle offset too large");
            }
            if layer.modules.len() > 12
                || layer
                    .modules
                    .iter()
                    .any(|m| !(-1000..=1000).contains(&m.amount))
            {
                return Err("Particle module count or value out of range");
            }
            if layer.resolved().capacity() > 4096 {
                return Err(
                    "Too many particles in this emitter, reduce the rate, burst count or lifetime",
                );
            }
        }
        Ok(())
    }
    pub fn budget(&self) -> (usize, usize) {
        self.layers
            .iter()
            .filter(|l| l.enabled)
            .fold((0, 0), |(layers, count), l| {
                (layers + 1, count + l.resolved().capacity())
            })
    }
}
impl Emitter {
    pub fn capacity(&self) -> usize {
        ((i64::from(self.rate.max(0)) * i64::from(self.lifetime.max(0)) + 999) / 1000
            + i64::from(self.burst.max(0)))
        .max(1) as usize
    }
    pub fn mist() -> Self {
        Self {
            rate: 36,
            lifetime: 2300,
            lift: 75,
            spread: 44,
            gravity: -18,
            size: 28,
            end_size: 88,
            intensity: 76,
            rgba: [105, 198, 246, 88],
            seed: 37,
            ..Default::default()
        }
    }
    pub fn comet() -> Self {
        Self {
            rate: 15,
            lifetime: 1400,
            lift: 315,
            spread: 125,
            gravity: -440,
            size: 8,
            end_size: 4,
            intensity: 230,
            rgba: [93, 243, 206, 225],
            seed: 211,
            trail: 12,
            ..Default::default()
        }
    }
    pub fn pulse() -> Self {
        Self {
            burst: 100,
            delay: 100,
            rate: 0,
            lifetime: 1350,
            lift: 96,
            spread: 215,
            gravity: -130,
            rgba: [196, 145, 255, 220],
            seed: 491,
            ..Default::default()
        }
    }
}

/// Ordered authoring modules lower to an existing GPU emitter. All quantities
/// are bounded and cannot contain executable code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
pub enum EmitterOp {
    #[default]
    Rate,
    RateScale,
    Burst,
    Lift,
    Wind,
    Size,
    Glow,
    Gravity,
    Trail,
    Delay,
}
impl EmitterOp {
    pub const ALL: [Self; 10] = [
        Self::Rate,
        Self::RateScale,
        Self::Burst,
        Self::Lift,
        Self::Wind,
        Self::Size,
        Self::Glow,
        Self::Gravity,
        Self::Trail,
        Self::Delay,
    ];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
pub struct EmitterModule {
    pub enabled: bool,
    pub op: EmitterOp,
    #[inspect(min=-1000,max=1000)]
    pub amount: i32,
}
impl Default for EmitterModule {
    fn default() -> Self {
        Self {
            enabled: true,
            op: EmitterOp::Rate,
            amount: 25,
        }
    }
}
impl Emitter {
    pub fn resolved(&self) -> std::borrow::Cow<'_, Self> {
        if self.modules.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut e = self.clone();
        for m in std::mem::take(&mut e.modules)
            .into_iter()
            .filter(|m| m.enabled)
        {
            use EmitterOp::*;
            let n = m.amount.clamp(-1000, 1000);
            let scale = |v: i32, max: i32| {
                ((i64::from(v) * i64::from(n) / 100).clamp(0, i64::from(max))) as i32
            };
            match m.op {
                Rate => e.rate = e.rate.saturating_add(n).clamp(0, 500),
                RateScale => e.rate = scale(e.rate, 500),
                Burst => e.burst = e.burst.saturating_add(n).clamp(0, 512),
                Lift => e.lift = e.lift.saturating_add(n).clamp(-2000, 2000),
                Wind => e.spread = e.spread.saturating_add(n).clamp(0, 1500),
                Size => {
                    e.size = scale(e.size, 300).max(1);
                    e.end_size = scale(e.end_size, 300);
                }
                Glow => e.intensity = scale(e.intensity, 800),
                Gravity => e.gravity = e.gravity.saturating_add(n).clamp(-3000, 3000),
                Trail => e.trail = n.clamp(0, 24),
                Delay => e.delay = e.delay.saturating_add(n).clamp(0, 10000),
            }
        }
        std::borrow::Cow::Owned(e)
    }
}
#[test]
fn particle_modules_are_ordered_bounded_and_bypassable() {
    let mut e = Emitter::default();
    e.modules.push(EmitterModule::default());
    e.modules.push(EmitterModule {
        op: EmitterOp::RateScale,
        amount: 200,
        enabled: true,
    });
    assert_eq!(e.resolved().rate, 218);
    e.modules.swap(0, 1);
    assert_eq!(e.resolved().rate, 193);
    e.modules[0].enabled = false;
    assert_eq!(e.resolved().rate, 109);
    assert_eq!(e.rate, 84);
    let mut fx = ParticleEffect { layers: vec![e] };
    assert_eq!(fx.budget().1, fx.layers[0].resolved().capacity());
    fx.layers[0].modules.resize(13, EmitterModule::default());
    assert!(fx.validate().is_err());
}

/// Resource numbers belong to the game. Zero disables that output.
#[derive(Clone, Copy, Debug, Default, Reflect, PartialEq, Eq)]
pub enum Trigger {
    #[default]
    Step,
    Cast,
    ActionMarker,
    CastStart,
    Interrupt,
    Impact,
    Defeat,
}
#[derive(Clone, Copy, Debug, Default, Reflect)]
pub struct Cue {
    pub trigger: Trigger,
    pub sound: u32,
    pub particles: u32,
}
/// A fixed-step marker relative to the active pose. A zero period fires once
/// per state entry. Node zero matches every animation graph node of this pose.
#[derive(Clone, Copy, Debug, Default, Reflect)]
pub struct MotionCue {
    pub pose: crate::animation::Pose,
    pub node: u32,
    pub frame: u32,
    pub period: u32,
    pub sound: u32,
    pub particles: u32,
}
#[derive(Component, Clone, Debug, Default, Reflect)]
pub struct CueTrack {
    pub markers: Vec<MotionCue>,
}
impl CueTrack {
    pub fn valid(&self) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        self.markers.len() <= 256
            && self.markers.iter().all(|m| {
                (m.sound != 0 || m.particles != 0)
                    && seen.insert((
                        m.pose as u8,
                        m.node,
                        m.frame,
                        m.period,
                        m.sound,
                        m.particles,
                    ))
            })
    }
}
#[derive(Component, Clone, Default, Debug, Reflect)]
pub struct Feedback {
    pub cues: Vec<Cue>,
}
#[derive(Clone, Copy, Debug)]
pub struct FeedbackEvent {
    pub entity: xrack_ecs::Entity,
    pub tick: u64,
    pub position: [f64; 3],
    pub cue: Cue,
}
/// Route post-physics animation markers and combat events once per fixed tick.
/// Audio and GPU consumers can share the same event without consuming it.
pub struct FeedbackPlugin;
impl crate::Plugin for FeedbackPlugin {
    fn build(self, _: &mut xrack_ecs::World, s: &mut xrack_ecs::Schedule) {
        use crate::{
            animation::AnimationEvent,
            combat::{CombatEvent, SkillKind},
            transform::GlobalTransform,
        };
        use xrack_ecs::{Stage, System};
        s.system(
            "feedback.extract",
            &[],
            System::write(|world, out| {
                let Some(time) = world.resource::<crate::FixedTime>() else {
                    return;
                };
                for (entity, track) in world.ordered::<CueTrack>() {
                    let Some(player) = world.get::<crate::animation::Player>(entity) else {
                        continue;
                    };
                    let Some(t) = world.get::<GlobalTransform>(entity) else {
                        continue;
                    };
                    let p = t.current.origin();
                    for m in track.markers.iter().take(256) {
                        if m.pose != player.state
                            || (m.node != 0 && m.node != player.node)
                            || (m.sound == 0 && m.particles == 0)
                        {
                            continue;
                        }
                        let Some(elapsed) = player.ticks.checked_sub(m.frame) else {
                            continue;
                        };
                        if elapsed != 0 && (m.period == 0 || !elapsed.is_multiple_of(m.period)) {
                            continue;
                        }
                        out.send(FeedbackEvent {
                            entity,
                            tick: time.tick,
                            position: [p.x, p.y, p.z],
                            cue: Cue {
                                trigger: Trigger::ActionMarker,
                                sound: m.sound,
                                particles: m.particles,
                            },
                        });
                    }
                }
                let mut publish = |entity, trigger| {
                    let Some(config) = world.get::<Feedback>(entity) else {
                        return;
                    };
                    let Some(t) = world.get::<GlobalTransform>(entity) else {
                        return;
                    };
                    let p = t.current.origin();
                    for &cue in &config.cues {
                        if cue.trigger == trigger && (cue.sound != 0 || cue.particles != 0) {
                            out.send(FeedbackEvent {
                                entity,
                                tick: time.tick,
                                position: [p.x, p.y, p.z],
                                cue,
                            });
                        }
                    }
                };
                for event in world.current_events::<AnimationEvent>() {
                    match *event {
                        AnimationEvent::Step(id) => publish(id, Trigger::Step),
                        AnimationEvent::Cue { entity, .. } => {
                            publish(entity, Trigger::ActionMarker)
                        }
                        _ => {}
                    }
                }
                for event in world.current_events::<CombatEvent>() {
                    match *event {
                        CombatEvent::Cast {
                            target,
                            kind,
                            amount,
                            ..
                        } => {
                            if kind == SkillKind::Damage && amount > 0 {
                                publish(target, Trigger::Impact);
                            }
                        }
                        CombatEvent::Defeated { target, .. } => publish(target, Trigger::Defeat),
                        _ => {}
                    }
                }
                for event in world.current_events::<crate::brain::CastStarted>() {
                    publish(event.0, Trigger::CastStart);
                }
                for event in world.current_events::<crate::brain::CastInterrupted>() {
                    publish(event.0, Trigger::Interrupt);
                }
                for event in world.current_events::<crate::combat::SkillActivation>() {
                    publish(event.source, Trigger::Cast);
                }
            })
            .in_stage(Stage::Extract),
        );
    }
}
