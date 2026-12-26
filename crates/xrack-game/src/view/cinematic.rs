//! Scene-owned presentation tracks on a 30 Hz clock. Seeking is pure.
//! Event delivery is a separate operation over a forward time interval.
use super::{CameraCurve, CameraPose, OrbitRig};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldKey {
    pub value: String,
    pub curve: CameraCurve,
}

/// A stable lane targets one scalar property on one registered component.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldTrack {
    pub component: String,
    pub path: String,
    pub keys: BTreeMap<u32, FieldKey>,
}

impl FieldTrack {
    fn valid(&self, end: u32) -> bool {
        [&self.component, &self.path]
            .iter()
            .all(|s| !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            && !self.keys.is_empty()
            && self
                .keys
                .iter()
                .all(|(n, k)| *n <= end && k.value.len() <= 4096)
    }

    /// Inspect and validate a track against an authored component before play.
    pub fn validate_fields(
        &self,
        registry: &xrack_ecs::Registry,
        fields: &xrack_ecs::Fields,
    ) -> io::Result<()> {
        let inspection = registry
            .inspect_fields(&self.component, Some(fields), None)
            .map_err(io::Error::other)?;
        let property = inspection
            .iter()
            .find(|(name, _, _)| *name == self.path)
            .map(|(_, p, _)| *p)
            .ok_or_else(|| io::Error::other("Unknown reflected property"))?;
        for key in self.keys.values() {
            self.validate_key(&property, key)?;
            registry
                .inspect_fields(
                    &self.component,
                    Some(fields),
                    Some(xrack_ecs::FieldEdit::Set(&self.path, &key.value)),
                )
                .map_err(io::Error::other)?;
        }
        Ok(())
    }

    fn validate_key(&self, p: &xrack_ecs::Property, key: &FieldKey) -> io::Result<()> {
        use xrack_ecs::FieldKind;
        if p.read_only {
            return Err(io::Error::other("Cannot animate a read-only property"));
        }
        match p.kind {
            FieldKind::Number => {
                let n = key.value.parse::<f64>().map_err(io::Error::other)?;
                if !n.is_finite()
                    || (!matches!(p.ty, "f32" | "f64") && n.abs() > 9_007_199_254_740_991.)
                {
                    return Err(io::Error::other("Animated number outside exact range"));
                }
            }
            FieldKind::Toggle | FieldKind::Text if key.curve == CameraCurve::Cut => {}
            _ => {
                return Err(io::Error::other(
                    "Use a numeric field or a cut for a boolean or string",
                ));
            }
        }
        Ok(())
    }

    pub fn sample(&self, p: &xrack_ecs::Property, frame: f64) -> io::Result<Option<String>> {
        let Some((a, b, t)) = span(&self.keys, frame) else {
            return Ok(None);
        };
        self.validate_key(p, a)?;
        if t == 0. || a.curve == CameraCurve::Cut {
            return Ok(Some(a.value.clone()));
        }
        self.validate_key(p, b)?;
        let t = if a.curve == CameraCurve::Smooth {
            t * t * (3. - 2. * t)
        } else {
            t
        };
        let x = a.value.parse::<f64>().map_err(io::Error::other)?;
        let y = b.value.parse::<f64>().map_err(io::Error::other)?;
        let n = x * (1. - t) + y * t;
        Ok(Some(if matches!(p.ty, "f32" | "f64") {
            n.to_string()
        } else {
            (n.round() as i64).to_string()
        }))
    }
}

pub const FPS: u32 = 30;
pub const MAX_FRAME: u32 = 18000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shot {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    center_mm: [i64; 3],
    angles: [i64; 2],
    height_mm: i64,
    perspective: bool,
    free: bool,
    pub curve: CameraCurve,
}
impl Shot {
    pub fn capture(p: CameraPose, curve: CameraCurve) -> Self {
        Self {
            name: String::new(),
            center_mm: p.center.map(|v| (v * 1000.).round() as i64),
            angles: [p.yaw, p.pitch].map(|v| (v * 1e6).round() as i64),
            height_mm: (p.height * 1000.).round() as i64,
            perspective: p.perspective,
            free: p.free,
            curve,
        }
    }
    pub fn pose(&self) -> CameraPose {
        CameraPose {
            center: self.center_mm.map(|n| n as f64 / 1000.),
            yaw: self.angles[0] as f64 / 1e6,
            pitch: self.angles[1] as f64 / 1e6,
            height: self.height_mm as f64 / 1000.,
            perspective: self.perspective,
            free: self.free,
        }
    }
}
/// Numeric presentation channels. A missing key preserves the live value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    Yaw,
    Scale,
    LightPower,
    LightRadius,
    Red,
    Green,
    Blue,
    Alpha,
}
impl Property {
    pub const ALL: [Self; 8] = [
        Self::Yaw,
        Self::Scale,
        Self::LightPower,
        Self::LightRadius,
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Alpha,
    ];
    pub fn range(self) -> std::ops::RangeInclusive<i32> {
        match self {
            Self::Yaw => -3600..=3600,
            Self::Scale => 1..=10000,
            Self::LightPower => 0..=5000,
            Self::LightRadius => 1..=5000,
            _ => 0..=255,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Yaw => "Yaw (deg)",
            Self::Scale => "Scale (%)",
            Self::LightPower => "Light (%)",
            Self::LightRadius => "Radius (cm)",
            Self::Red => "Tint R",
            Self::Green => "Tint G",
            Self::Blue => "Tint B",
            Self::Alpha => "Alpha",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScalarKey {
    pub value: i32,
    pub curve: CameraCurve,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Channels {
    pub yaw: Option<f64>,
    pub scale: Option<f64>,
    pub power: Option<f64>,
    pub radius: Option<f64>,
    pub rgba: [Option<u8>; 4],
}
impl Channels {
    pub fn sample(track: Option<(&ActorTrack, f64)>) -> Self {
        let Some((t, at)) = track else {
            return Self::default();
        };
        let get = |key| t.property(key, at);
        Self {
            yaw: get(Property::Yaw),
            scale: get(Property::Scale).map(|v| v * 0.01),
            power: get(Property::LightPower).map(|v| v * 0.01),
            radius: get(Property::LightRadius).map(|v| v * 0.01),
            rgba: [
                Property::Red,
                Property::Green,
                Property::Blue,
                Property::Alpha,
            ]
            .map(|key| get(key).map(|v| v.round() as u8)),
        }
    }
    pub fn tint(&self, base: u32) -> u32 {
        let values = base.to_be_bytes();
        u32::from_be_bytes(std::array::from_fn(|i| self.rgba[i].unwrap_or(values[i])))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransformKey {
    pub mm: [i64; 3],
    pub yaw: i32,
    pub scale: i32,
    pub visible: bool,
    pub curve: CameraCurve,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacementSample {
    pub position: [f64; 3],
    pub yaw: f64,
    pub scale: f64,
    pub visible: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipKey {
    pub name: String,
    pub looping: bool,
    pub fade: u32,
    /// Trimmed source start in hundredths of a frame.
    #[serde(default)]
    pub offset: u32,
    /// Zero continues to the next section. Explicit spans are half-open.
    #[serde(default)]
    pub span: u32,
    #[serde(default = "normal_rate")]
    pub speed: i32,
}
fn normal_rate() -> i32 {
    100
}
impl ClipKey {
    fn source_time(&self, elapsed: f64) -> f64 {
        (f64::from(self.offset) + elapsed * f64::from(self.speed)).max(0.) / (100. * f64::from(FPS))
    }
    fn contains(&self, elapsed: f64) -> bool {
        elapsed >= 0. && (self.span == 0 || elapsed < f64::from(self.span))
    }
}
impl ActorTrack {
    /// Evaluate a copy for an editor viewport or a reflected UI model. No
    /// world mutation or event delivery occurs while scrubbing.
    pub fn preview<T: xrack_ecs::Reflect + Clone>(
        &self,
        name: &str,
        original: &T,
        frame: f64,
    ) -> io::Result<T> {
        let mut value = original.clone();
        if self.muted {
            return Ok(value);
        }
        let mut properties = None;
        for track in self.fields.values().filter(|t| t.component == name) {
            let inspection =
                properties.get_or_insert_with(|| xrack_ecs::Inspection::collect(original));
            let (_, p, _) = inspection
                .iter()
                .find(|(path, _, _)| *path == track.path)
                .ok_or_else(|| io::Error::other("Missing reflected preview property"))?;
            if let Some(sample) = track.sample(p, frame)? {
                value
                    .write_field(&track.path, &sample)
                    .map_err(io::Error::other)?;
            }
        }
        Ok(value)
    }

    /// Preserve sub-frame source time and keep the original outer boundaries.
    pub fn split_clip(&mut self, at: u32) -> io::Result<()> {
        let (&start, key) = self
            .clips
            .range(..=at)
            .next_back()
            .ok_or_else(|| io::Error::other("No section at the playhead"))?;
        let delta = at - start;
        if delta == 0
            || at > MAX_FRAME
            || !key.contains(f64::from(delta))
            || self.clips.len() + self.cues.len() + self.poses.len() >= 1024
        {
            return Err(io::Error::other("Split inside an animation section"));
        }
        if delta < key.fade && self.clips.range(..start).next_back().is_some() {
            return Err(io::Error::other("Split after the transition"));
        }
        let mut tail = key.clone();
        tail.offset =
            u32::try_from((i64::from(key.offset) + i64::from(delta) * i64::from(key.speed)).max(0))
                .map_err(|_| io::Error::other("Section offset overflow"))?;
        tail.span = key.span.saturating_sub(delta);
        tail.fade = 0;
        let mut head = key.clone();
        head.span = delta;
        self.clips.insert(start, head);
        self.clips.insert(at, tail);
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActorTrack {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<u32, FieldTrack>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<Property, BTreeMap<u32, ScalarKey>>,
    pub muted: bool,
    pub poses: BTreeMap<u32, TransformKey>,
    pub clips: BTreeMap<u32, ClipKey>,
    pub cues: BTreeMap<u32, i32>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cinematic {
    /// Inclusive last frame. A loop includes both frame zero and this frame.
    pub end: u32,
    pub autoplay: bool,
    pub repeat: bool,
    pub camera: BTreeMap<u32, Shot>,
    pub actors: BTreeMap<u32, ActorTrack>,
}
impl Default for Cinematic {
    fn default() -> Self {
        Self {
            end: 300,
            autoplay: false,
            repeat: false,
            camera: BTreeMap::new(),
            actors: BTreeMap::new(),
        }
    }
}
fn span<T>(keys: &BTreeMap<u32, T>, at: f64) -> Option<(&T, &T, f64)> {
    if !at.is_finite() || at < 0. {
        return None;
    }
    let (&from, a) = keys.range(..=at.floor() as u32).next_back()?;
    let Some((&to, b)) = keys
        .range((std::ops::Bound::Excluded(from), std::ops::Bound::Unbounded))
        .next()
    else {
        return Some((a, a, 0.));
    };
    Some((a, b, (at - f64::from(from)) / f64::from(to - from)))
}
impl ActorTrack {
    pub fn property(&self, key: Property, frame: f64) -> Option<f64> {
        if self.muted {
            return None;
        }
        let (a, b, t) = span(self.properties.get(&key)?, frame)?;
        let t = match a.curve {
            CameraCurve::Cut => 0.,
            CameraCurve::Linear => t,
            CameraCurve::Smooth => t * t * (3. - 2. * t),
        };
        Some(f64::from(a.value) * (1. - t) + f64::from(b.value) * t)
    }
    pub fn placement(&self, at: f64) -> Option<PlacementSample> {
        if self.muted {
            return None;
        }
        let (a, b, t) = span(&self.poses, at)?;
        let t = match a.curve {
            CameraCurve::Cut => 0.,
            CameraCurve::Linear => t,
            CameraCurve::Smooth => t * t * (3. - 2. * t),
        };
        let yaw = (f64::from(b.yaw) - f64::from(a.yaw) + 180.).rem_euclid(360.) - 180.;
        Some(PlacementSample {
            position: std::array::from_fn(|i| {
                (a.mm[i] as f64 * (1. - t) + b.mm[i] as f64 * t) / 1000.
            }),
            yaw: (f64::from(a.yaw) + yaw * t).rem_euclid(360.),
            scale: (f64::from(a.scale) * (1. - t) + f64::from(b.scale) * t) / 100.,
            visible: a.visible,
        })
    }
    pub fn animation(&self, at: f64) -> Option<crate::animation::ClipSample<'_>> {
        if self.muted || !at.is_finite() || at < 0. {
            return None;
        }
        let mut clips = self.clips.range(..=at.floor() as u32).rev();
        let (&start, key) = clips.next()?;
        let elapsed = at - f64::from(start);
        if !key.contains(elapsed) {
            return None;
        }
        if elapsed < f64::from(key.fade)
            && let Some((&old, prior)) = clips.next()
            && (prior.span == 0 || start - old <= prior.span)
        {
            let t = elapsed / f64::from(key.fade);
            return Some(crate::animation::ClipSample {
                source: &prior.name,
                source_time: prior.source_time(at - f64::from(old)),
                source_loop: prior.looping,
                target: &key.name,
                target_time: key.source_time(elapsed),
                target_loop: key.looping,
                blend: t * t * (3. - 2. * t),
            });
        }
        Some(crate::animation::ClipSample {
            source: &key.name,
            source_time: key.source_time(elapsed),
            source_loop: key.looping,
            target: "",
            target_time: 0.,
            target_loop: false,
            blend: 0.,
        })
    }
}
impl Cinematic {
    pub fn validate(&self, exists: impl Fn(u32) -> bool) -> io::Result<()> {
        let check = |n: u32| n <= self.end;
        if !(1..=MAX_FRAME).contains(&self.end)
            || self.camera.len() > 1024
            || self.actors.len() > 256
            || self.camera.iter().any(|(&n, k)| {
                !check(n)
                    || k.name.chars().count() > 64
                    || k.name.chars().any(char::is_control)
                    || !OrbitRig::default().restore(k.pose())
            })
            || self.actors.iter().any(|(&id, t)| {
                !exists(id)
                    || t.poses.len() + t.clips.len() + t.cues.len() > 1024
                    || t.poses.iter().any(|(&n, k)| {
                        !check(n)
                            || !(1..=10000).contains(&k.scale)
                            || k.mm.iter().any(|x| x.unsigned_abs() > 10_000_000_000)
                    })
                    || t.clips.iter().any(|(&n, k)| {
                        !check(n)
                            || k.name.is_empty()
                            || k.name.len() > 256
                            || k.fade > MAX_FRAME
                            || k.speed == 0
                            || k.speed.unsigned_abs() > 1600
                            || k.offset > MAX_FRAME * 1600
                            || k.span > 0 && k.span > self.end - n + 1
                    })
                    || t.cues.keys().any(|&n| !check(n))
                    || t.fields.len() > 64
                    || {
                        let mut seen = std::collections::BTreeSet::new();
                        t.fields.iter().any(|(id, track)| {
                            *id >= 64
                                || !track.valid(self.end)
                                || !seen.insert((&track.component, &track.path))
                        })
                    }
                    || t.properties.values().map(BTreeMap::len).sum::<usize>()
                        + t.fields
                            .values()
                            .map(|track| track.keys.len())
                            .sum::<usize>()
                        + t.poses.len()
                        + t.clips.len()
                        + t.cues.len()
                        > 1024
                    || t.properties.iter().any(|(prop, keys)| {
                        keys.iter()
                            .any(|(&at, k)| !check(at) || !prop.range().contains(&k.value))
                    })
            })
        {
            return Err(io::Error::other(
                "Invalid cinematic track, time range or object reference",
            ));
        }
        Ok(())
    }
    /// Evaluate all touched fields first, then commit one checked ECS patch.
    /// Rewinding an editor preview can sample fields without calling this.
    pub fn apply_fields(
        &self,
        registry: &xrack_ecs::Registry,
        world: &mut xrack_ecs::World,
        entity: impl FnMut(u32) -> Option<xrack_ecs::Entity>,
        frame: f64,
    ) -> io::Result<usize> {
        if !frame.is_finite() || frame < 0. || frame > f64::from(self.end) {
            return Err(io::Error::other("Invalid timeline frame"));
        }
        self.apply_at(registry, world, entity, |_, _| Some(frame))
    }
    pub(crate) fn apply_at(
        &self,
        registry: &xrack_ecs::Registry,
        world: &mut xrack_ecs::World,
        mut entity: impl FnMut(u32) -> Option<xrack_ecs::Entity>,
        mut time: impl FnMut(&xrack_ecs::World, xrack_ecs::Entity) -> Option<f64>,
    ) -> io::Result<usize> {
        let mut pending = Vec::new();
        for (&id, actor) in &self.actors {
            if actor.muted || actor.fields.is_empty() {
                continue;
            }
            let Some(e) = entity(id) else { continue };
            let Some(frame) = time(world, e) else {
                continue;
            };
            for track in actor.fields.values() {
                let inspection = registry
                    .inspect_live(world, e, &track.component)
                    .map_err(io::Error::other)?;
                let (_, property, before) = inspection
                    .iter()
                    .find(|(path, _, _)| *path == track.path)
                    .ok_or_else(|| io::Error::other("Missing reflected timeline field"))?;
                if let Some(value) = track.sample(property, frame)?
                    && value != before
                {
                    pending.push((e, track, value));
                }
            }
        }
        if !pending.is_empty() {
            registry
                .patch_batch(
                    world,
                    pending.iter().map(|(e, t, v)| {
                        (
                            *e,
                            t.component.as_str(),
                            xrack_ecs::FieldEdit::Set(&t.path, v),
                        )
                    }),
                )
                .map_err(io::Error::other)?;
        }
        Ok(pending.len())
    }
    pub fn camera_at(&self, at: f64) -> Option<CameraPose> {
        let (a, b, t) = span(&self.camera, at)?;
        a.pose().sample(b.pose(), t, a.curve)
    }
    /// Absolute simulation time makes pause, save and restore deterministic.
    pub fn frame_at(&self, ms: u64) -> Option<f64> {
        if !self.autoplay {
            return None;
        }
        let n = u128::from(ms) * u128::from(FPS);
        let period = (u128::from(self.end) + 1) * 1000;
        if !self.repeat && n >= period {
            return None;
        }
        Some(((n % period) as f64 / 1000.).min(f64::from(self.end)))
    }
    /// Deliver cues in (previous, now], using None to include frame zero.
    /// At most 32 complete loops can be visited by one call.
    pub fn cues_between(&self, previous: Option<u64>, now: u64) -> io::Result<Vec<(u32, i32)>> {
        if !self.autoplay {
            return Ok(vec![]);
        }
        let frame = |ms: u64| u128::from(ms) * u128::from(FPS) / 1000;
        let first = previous.map_or(0, |t| frame(t) + 1);
        let last = frame(now);
        let period = u128::from(self.end) + 1;
        if previous.is_some_and(|t| t > now) || last.saturating_sub(first) > period * 32 {
            return Err(io::Error::other("Invalid cinematic event range"));
        }
        if first > last {
            return Ok(vec![]);
        }
        let mut out = Vec::new();
        for cycle in first / period..=last / period {
            if !self.repeat && cycle != 0 {
                break;
            }
            let base = cycle * period;
            let lo = first.saturating_sub(base) as u32;
            let hi = (last - base).min(period - 1) as u32;
            for (&id, t) in &self.actors {
                if !t.muted {
                    for (&n, &code) in t.cues.range(lo..=hi) {
                        out.push((base + u128::from(n), id, code));
                    }
                }
            }
        }
        out.sort_unstable();
        Ok(out.into_iter().map(|(_, key, code)| (key, code)).collect())
    }
}

#[test]
fn cutscene_blends_turns_sections_and_orders_crossed_cues() {
    let mut scene = Cinematic {
        end: 5,
        autoplay: true,
        repeat: true,
        ..Default::default()
    };
    let t = scene.actors.entry(3).or_default();
    let a = TransformKey {
        mm: [0; 3],
        yaw: 350,
        scale: 100,
        visible: true,
        curve: CameraCurve::Linear,
    };
    t.poses.insert(1, a);
    t.poses.insert(
        5,
        TransformKey {
            mm: [4000, 0, 0],
            yaw: 10,
            ..a
        },
    );
    assert!(t.placement(0.).is_none());
    assert_eq!(t.placement(3.).unwrap().yaw, 0.);
    assert_eq!(t.placement(3.).unwrap().position[0], 2.);
    t.clips.insert(
        0,
        ClipKey {
            name: "Idle".into(),
            looping: true,
            fade: 0,
            speed: 100,
            offset: 0,
            span: 0,
        },
    );
    t.clips.insert(
        2,
        ClipKey {
            name: "Travel".into(),
            looping: true,
            fade: 2,
            speed: 100,
            offset: 0,
            span: 0,
        },
    );
    let s = t.animation(3.).unwrap();
    assert_eq!((s.source, s.target, s.blend), ("Idle", "Travel", 0.5));
    t.cues.insert(0, 1);
    t.cues.insert(5, 3);
    scene.actors.entry(1).or_default().cues.insert(2, 2);
    assert_eq!(
        scene.cues_between(None, 200).unwrap(),
        vec![(3, 1), (1, 2), (3, 3), (3, 1)]
    );
    assert!(scene.cues_between(Some(200), 220).unwrap().is_empty());
    assert!(scene.validate(|_| false).is_err());
    scene.repeat = false;
    assert_eq!(scene.frame_at(200), None);
    assert_eq!(scene.cues_between(Some(100), 200).unwrap(), vec![(3, 3)]);
}

/// Stable lane identities survive scrolling and reordering the actor list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane {
    Camera,
    Transform(u32),
    Animation(u32),
    Event(u32),
    Property(u32, Property),
    Field(u32, u32),
}
#[derive(Clone, Copy, Debug)]
pub enum RangeEdit {
    Move(i32),
    Copy(i32),
    Reverse,
    Delete,
    /// Map the selected span to a new inclusive end, keeping its first frame.
    Stretch(u32),
}
impl Cinematic {
    /// Stage every selected lane before publication. Destination collisions
    /// reject the entire edit, including collisions caused by rounding.
    pub fn edit_range(
        &mut self,
        lanes: &std::collections::BTreeSet<Lane>,
        range: [u32; 2],
        edit: RangeEdit,
    ) -> io::Result<usize> {
        let [first, last] = range;
        if first > last || last > self.end || lanes.is_empty() {
            return Err(io::Error::other("Select a valid frame range and track"));
        }
        let target = |at: u32| -> io::Result<Option<u32>> {
            let new = match edit {
                RangeEdit::Move(d) | RangeEdit::Copy(d) => at.checked_add_signed(d),
                RangeEdit::Delete => return Ok(None),
                RangeEdit::Reverse => last.checked_sub(at - first),
                RangeEdit::Stretch(end) if last > first && end >= first && end <= self.end => {
                    let width = u64::from(last - first);
                    Some(
                        first
                            + ((u64::from(at - first) * u64::from(end - first) + width / 2) / width)
                                as u32,
                    )
                }
                _ => None,
            };
            new.filter(|n| *n <= self.end)
                .map(Some)
                .ok_or_else(|| io::Error::other("Target keyframe is outside the timeline"))
        };
        fn retime<T: Clone>(
            track: &mut BTreeMap<u32, T>,
            range: [u32; 2],
            copy: bool,
            target: impl Fn(u32) -> io::Result<Option<u32>>,
        ) -> io::Result<usize> {
            let batch = track
                .range(range[0]..=range[1])
                .map(|(&key, v)| (key, v.clone()))
                .collect::<Vec<_>>();
            let count = batch.len();
            if !copy {
                for (key, _) in &batch {
                    track.remove(key);
                }
            }
            for (key, v) in batch {
                if let Some(dest) = target(key)?
                    && track.insert(dest, v).is_some()
                {
                    return Err(io::Error::other(
                        "Target keyframe already exists, no tracks changed",
                    ));
                }
            }
            Ok(count)
        }
        let mut next = self.clone();
        let mut n = 0;
        let copy = matches!(edit, RangeEdit::Copy(_));
        for lane in lanes {
            fn actor(film: &mut Cinematic, key: u32) -> io::Result<&mut ActorTrack> {
                film.actors
                    .get_mut(&key)
                    .ok_or_else(|| io::Error::other("Track removed"))
            }
            n += match *lane {
                Lane::Camera => retime(&mut next.camera, range, copy, target)?,
                Lane::Transform(id) => {
                    retime(&mut actor(&mut next, id)?.poses, range, copy, target)?
                }
                Lane::Animation(id) => {
                    retime(&mut actor(&mut next, id)?.clips, range, copy, target)?
                }
                Lane::Field(id, slot) => {
                    let fields = &mut actor(&mut next, id)?.fields;
                    let track = fields
                        .get_mut(&slot)
                        .ok_or_else(|| io::Error::other("Missing reflected property track"))?;
                    let count = retime(&mut track.keys, range, copy, target)?;
                    if track.keys.is_empty() {
                        fields.remove(&slot);
                    }
                    count
                }
                Lane::Property(id, property) => {
                    let track = actor(&mut next, id)?;
                    let values = track
                        .properties
                        .get_mut(&property)
                        .ok_or_else(|| io::Error::other("Missing property track"))?;
                    let count = retime(values, range, copy, target)?;
                    if values.is_empty() {
                        track.properties.remove(&property);
                    }
                    count
                }
                Lane::Event(id) => retime(&mut actor(&mut next, id)?.cues, range, copy, target)?,
            };
        }
        if n == 0 {
            return Err(io::Error::other("No keyframes in selection"));
        }
        next.validate(|_| true)?;
        *self = next;
        Ok(n)
    }
}

#[test]
fn range_edit_preserves_other_tracks_and_rolls_back_collisions() -> io::Result<()> {
    let mut film = Cinematic::default();
    for id in 1..=3 {
        film.actors
            .entry(id)
            .or_default()
            .cues
            .extend([(5, 1), (9, 2)]);
    }
    film.actors.get_mut(&2).unwrap().cues.insert(15, 8);
    let before = film.clone();
    let lanes = [Lane::Event(1), Lane::Event(2)].into_iter().collect();
    assert!(
        film.edit_range(&lanes, [5, 9], RangeEdit::Copy(10))
            .is_err()
    );
    assert!(
        film.edit_range(&lanes, [5, 9], RangeEdit::Stretch(5))
            .is_err()
    );
    assert_eq!(film, before);
    assert_eq!(film.edit_range(&lanes, [5, 9], RangeEdit::Move(4))?, 4);
    assert_eq!(film.actors[&1].cues[&9], 1);
    film.edit_range(&lanes, [9, 13], RangeEdit::Reverse)?;
    assert_eq!(film.actors[&2].cues[&9], 2);
    assert_eq!(film.actors[&3], before.actors[&3]);
    Ok(())
}

#[test]
fn split_preserves_trimmed_reverse_motion_and_empty_gaps() -> io::Result<()> {
    let mut track = ActorTrack::default();
    track.clips.insert(
        5,
        ClipKey {
            name: "Travel".into(),
            speed: -75,
            offset: 1250,
            span: 14,
            fade: 0,
            looping: false,
        },
    );
    let times = [5., 7.25, 10., 13.75, 18.9];
    let before = times.map(|t| track.animation(t).unwrap().source_time);
    track.split_clip(10)?;
    assert_eq!(track.clips[&10].offset, 875);
    for (t, expected) in times.into_iter().zip(before) {
        assert!((track.animation(t).unwrap().source_time - expected).abs() < 1e-12);
    }
    assert!(track.animation(19.).is_none());
    let old = track.clone();
    assert!(track.split_clip(10).is_err());
    assert!(track.split_clip(22).is_err());
    assert_eq!(track, old);
    Ok(())
}

#[test]
fn scalar_channels_sample_in_render_units_and_leave_simulation_untouched() -> io::Result<()> {
    let mut film = Cinematic::default();
    film.end = 60;
    let t = film.actors.entry(1).or_default();
    for (p, a, b) in [
        (Property::Yaw, -20, 40),
        (Property::Scale, 100, 200),
        (Property::LightPower, 50, 250),
        (Property::LightRadius, 100, 300),
        (Property::Red, 10, 20),
        (Property::Green, 80, 100),
        (Property::Blue, 90, 100),
        (Property::Alpha, 0, 200),
    ] {
        t.properties.insert(
            p,
            [
                (
                    0,
                    ScalarKey {
                        value: a,
                        curve: CameraCurve::Linear,
                    },
                ),
                (
                    20,
                    ScalarKey {
                        value: b,
                        curve: CameraCurve::Cut,
                    },
                ),
            ]
            .into(),
        );
    }
    let values = Channels::sample(Some((t, 10.)));
    assert_eq!(
        (values.yaw, values.scale, values.power, values.radius),
        (Some(10.), Some(1.5), Some(1.5), Some(2.))
    );
    assert_eq!(values.tint(0), u32::from_be_bytes([15, 90, 95, 100]));
    t.muted = true;
    assert_eq!(Channels::sample(Some((t, 3.))), Channels::default());
    t.muted = false;
    let mut restored: Cinematic = serde_json::from_slice(&serde_json::to_vec(&film)?)?;
    restored.validate(|id| id == 1)?;
    let t = restored.actors.get_mut(&1).unwrap();
    assert_eq!(Channels::sample(Some((t, 10.))), values);
    t.properties
        .get_mut(&Property::Alpha)
        .unwrap()
        .get_mut(&20)
        .unwrap()
        .value = 256;
    assert!(restored.validate(|_| true).is_err());
    Ok(())
}
