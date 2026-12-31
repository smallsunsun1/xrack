//! Rendering metadata and bounded, deterministic scene light envelopes.
//! A contact lights the scene on its game tick without reading particle
//! buffers back from the device or deriving gameplay from asynchronous data.
use super::*;
use crate::art2d::{Clip, Lamp};

#[derive(
    Clone, Copy, Debug, PartialOrd, Ord, PartialEq, Eq, Default, Hash, Serialize, Deserialize,
)]
#[serde(default, deny_unknown_fields)]
pub struct CanvasSlot {
    pub plane: i32,
    pub order: i32,
    pub clip: Clip,
}
impl CanvasSlot {
    pub fn ordinary(&self) -> bool {
        *self == Self::default()
    }
    pub fn validate(&self) -> Result<(), String> {
        check(
            !matches!(self.clip, Clip::Write(_)),
            "Particle layers can read an art mask but cannot own its geometry",
        )
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightAnchor {
    /// Fixed to the emitter position between its start and end ticks.
    Emitter,
    #[default]
    Contact,
    /// Follow the deterministic launch velocity and gravity of the impact.
    Ballistic,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmitterLight {
    pub anchor: LightAnchor,
    pub range: f32,
    pub color: V3,
    pub gain: f32,
    pub offset: V3,
    pub seconds: f32,
    pub softness: f32,
    pub shadows: bool,
    pub mask: u32,
    pub limit: u16,
}
impl Default for EmitterLight {
    fn default() -> Self {
        Self {
            anchor: LightAnchor::Contact,
            range: 100.,
            color: [1., 0.5, 0.1],
            gain: 1.,
            offset: [0.; 3],
            seconds: 0.32,
            softness: 0.,
            shadows: false,
            mask: u32::MAX,
            limit: 8,
        }
    }
}
impl EmitterLight {
    pub fn validate(self) -> Result<(), String> {
        check(
            (0.0001..=1e6).contains(&self.range)
                && (0.0..=self.range).contains(&self.softness)
                && (0.001..=120.).contains(&self.seconds)
                && (0.0..1e6).contains(&self.gain)
                && self.color.iter().all(|n| (0.0..=65504.).contains(n))
                && self.offset.into_iter().all(finite)
                && self.mask != 0
                && (1..=128).contains(&self.limit),
            "Invalid effect light range, color, lifetime or limit",
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneLamp {
    pub emitter: usize,
    pub at: V3,
    pub spec: EmitterLight,
}
impl SceneLamp {
    pub fn planar(self) -> Lamp {
        let mut l = Lamp::point([self.at[0], self.at[1]], self.spec.range, self.spec.color);
        l.shadows = self.spec.shadows;
        l.softness = self.spec.softness;
        l.mask = self.spec.mask;
        if self.at[2] != 0. {
            l.elevation = self.at[2].abs();
        }
        l.intensity = self.spec.gain;
        l
    }
    pub fn transformed(mut self, origin: V3, scale: f32) -> Result<Self, String> {
        check(
            scale > 0. && finite(scale) && origin.into_iter().all(finite),
            "Invalid effect light transform",
        )?;
        self.at = std::array::from_fn(|i| origin[i] + scale * self.at[i]);
        self.spec.range *= scale;
        self.spec.softness *= scale;
        self.spec.validate()?;
        check(
            self.at.into_iter().all(finite),
            "Invalid effect light position",
        )?;
        Ok(self)
    }
}
#[derive(Clone)]
struct LightEmitter {
    id: usize,
    start: u32,
    duration: Option<u32>,
    lamp: EmitterLight,
    origin: V3,
    velocity: V3,
    gravity: V3,
    links: Vec<(u32, f32, f32)>,
}
#[derive(Clone, Copy)]
struct Impulse {
    mask: u32,
    point: V3,
    speed: V3,
    normal: V3,
}

#[derive(Clone)]
pub struct LightTrack {
    sources: Vec<LightEmitter>,
    hz: u32,
    span: u64,
    ticks: BTreeMap<u64, Vec<Impulse>>,
}
impl LightTrack {
    pub fn new(p: &Compiled) -> Self {
        let mut sources = vec![];
        let mut span = 0;
        for (id, e) in p.emitters.iter().enumerate() {
            if e.count == 0 {
                continue;
            }
            let Some(lamp) = e.layer.illumination else {
                continue;
            };
            let links = e
                .links
                .iter()
                .filter(|r| r.from.is_none())
                .map(|r| (r.mask, r.velocity, r.normal_speed))
                .collect();
            sources.push(LightEmitter {
                id,
                start: e.layer.delay,
                duration: e.layer.duration,
                lamp,
                origin: e.layer.position,
                velocity: e.layer.velocity,
                gravity: e.layer.gravity,
                links,
            });
            span = span.max((lamp.seconds * p.frequency as f32).ceil() as u64);
        }
        Self {
            hz: p.frequency,
            span,
            sources,
            ticks: BTreeMap::new(),
        }
    }
    pub fn record(&mut self, at: u64, e: &Event) {
        let mask = e.signals();
        if !self.sources.iter().any(|s| {
            s.lamp.anchor != LightAnchor::Emitter && s.links.iter().any(|v| v.0 & mask != 0)
        }) {
            return;
        }
        let bucket = self.ticks.entry(at).or_default();
        if bucket.len() < MAX_EVENTS as usize {
            bucket.push(Impulse {
                mask,
                point: e.particle.position(),
                speed: xyz(e.particle.data[VEL]),
                normal: xyz(e.particle.data[HIT]),
            });
        }
    }
    pub fn rewind(&mut self, at: u64) {
        self.ticks.retain(|tick, _| *tick < at);
    }
    pub fn clear(&mut self) {
        self.ticks.clear();
    }
    pub fn compact(&mut self, tick: u64) {
        let first = tick.saturating_sub(self.span);
        while self
            .ticks
            .first_key_value()
            .is_some_and(|(&k, _)| k < first)
        {
            self.ticks.pop_first();
        }
    }
    pub fn first_tick(&self, at: u64) -> u64 {
        at.saturating_sub(self.span)
    }
    pub fn sample(&self, at: u64, budget: usize) -> Vec<SceneLamp> {
        let mut lamps = Vec::new();
        let cap = budget.min(128);
        for s in &self.sources {
            if lamps.len() >= cap {
                break;
            }
            let mut spec = s.lamp;
            let begin = u64::from(s.start);
            let end = s.duration.map_or(u64::MAX, |d| begin + u64::from(d));
            if at <= begin || spec.gain == 0. {
                continue;
            }
            if spec.anchor == LightAnchor::Emitter {
                if at <= end {
                    lamps.push(SceneLamp {
                        emitter: s.id,
                        at: add(s.origin, spec.offset),
                        spec,
                    });
                }
                continue;
            }
            let stop = cap.min(lamps.len() + spec.limit as usize);
            let first = begin.max(self.first_tick(at));
            let until = end.min(at);
            if first >= until {
                continue;
            }
            'tick: for (&k, events) in self.ticks.range(first..until).rev() {
                let seconds = (at - k - 1) as f32 / self.hz as f32;
                let t = seconds / spec.seconds;
                if t >= 1. {
                    break;
                }
                for ev in events.iter().rev() {
                    let Some(&(_, velocity, normal)) = s.links.iter().find(|v| v.0 & ev.mask != 0)
                    else {
                        continue;
                    };
                    let mut pos = add(add(ev.point, s.origin), spec.offset);
                    if spec.anchor == LightAnchor::Ballistic {
                        let speed = add(
                            add(s.velocity, scale(ev.speed, velocity)),
                            scale(ev.normal, normal),
                        );
                        pos = add(
                            pos,
                            add(
                                scale(speed, seconds),
                                scale(s.gravity, 0.5 * seconds * seconds),
                            ),
                        );
                    }
                    if !pos.into_iter().all(finite) {
                        continue;
                    }
                    spec.gain = s.lamp.gain * (1. - t) * (1. - t);
                    lamps.push(SceneLamp {
                        emitter: s.id,
                        at: pos,
                        spec,
                    });
                    if lamps.len() == stop {
                        break 'tick;
                    }
                }
            }
        }
        lamps
    }
}
