//! Authored 2D sequences. Only domain data lives here. An external reader
//! resolves dependencies for a file system, an asset pack or a browser.
use crate::art2d::{Point, Result, Transform};
use crate::vfx;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
mod animation;
pub use animation::*;
mod montage;
pub use montage::*;
mod inputs;
mod neighborhood;
pub use neighborhood::{Measure, Nearby, Neighborhood};
mod streaming;
pub use streaming::{StageView, Streaming};
mod plan;
mod playback;
mod take;
pub use inputs::*;
pub use plan::*;
pub use playback::*;
pub use take::Take;
#[cfg(test)]
mod tests;

pub const HZ: u32 = 60;
pub fn millis(tick: u32) -> u64 {
    u64::from(tick) * 1000 / u64::from(HZ)
}
pub fn asset(parent: &str, name: &str) -> Result<String> {
    if name.is_empty()
        || name.len() > 1024
        || name.contains([':', '\\', '\0'])
        || name
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!("Expected a relative asset path, got '{name}'"));
    }
    Ok(parent
        .rsplit_once('/')
        .map_or_else(|| name.into(), |(base, _)| format!("{base}/{name}")))
}
fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    if bytes.len() > 8 << 20 {
        return Err("Stage document exceeds 8 MiB".into());
    }
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}
fn text<T: Serialize>(doc: &T) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?;
    if bytes.len() > 8 << 20 {
        return Err("Stage document exceeds 8 MiB".into());
    }
    Ok(bytes)
}
fn name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 256
}
fn point(p: Point) -> bool {
    p.into_iter().all(|v| v.is_finite() && v.abs() <= 1e7)
}
fn yes(value: bool, msg: &str) -> Result<()> {
    if value { Ok(()) } else { Err(msg.into()) }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Actor {
    pub id: String,
    pub atlas: String,
    pub sequence: String,
    /// A standalone atlas frame instead of an animation exposure.
    pub sprite: Option<String>,
    pub at: Point,
    pub scale: Point,
    pub angle: f32,
    pub plane: i32,
    pub order: i32,
    pub tint: [f32; 4],
    pub outfit: Option<String>,
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<crate::art2d::MotionInputs>,
    pub mask: u32,
    pub cast: u32,
    pub occlusion: crate::art2d::Clip,
    pub path: Vec<Waypoint>,
}
impl Default for Actor {
    fn default() -> Self {
        Self {
            id: "Actor".into(),
            atlas: String::new(),
            sequence: "default".into(),
            sprite: None,
            at: [0.; 2],
            scale: [1.; 2],
            angle: 0.,
            plane: 20,
            order: 0,
            tint: [1.; 4],
            outfit: None,
            clip: None,
            controller: None,
            mask: u32::MAX,
            cast: 0,
            occlusion: Default::default(),
            path: vec![],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waypoint {
    pub tick: u32,
    pub at: Point,
}
impl Actor {
    pub fn world(&self, tick: u32) -> Transform {
        let position = streaming::position(&self.path, self.at, tick);
        Transform::trs(position, self.angle, self.scale)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cast {
    pub id: String,
    /// A reusable .xrskill or a single .xrvfx for direct placement.
    pub skill: String,
    /// Entry point for a direct graph or the next marker added to a shared skill.
    pub event: Option<String>,
    /// Explicit gameplay layer, independent of the draw stack.
    pub collision_layer: Option<i32>,
    pub start: u32,
    pub actor: Option<String>,
    pub socket: Option<String>,
    pub offset: Point,
    pub critical: bool,
    /// Local particles follow the current socket. World-space particles
    /// stay where they were emitted when the actor moves.
    pub local: bool,
    /// Overrides affect only this instance.
    pub parameters: BTreeMap<String, vfx::Datum>,
    pub tint: Option<vfx::V4>,
    pub target: Option<Point>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Water {
    pub file: String,
    pub level: f32,
    pub left: f32,
    pub width: f32,
    pub plane: i32,
    pub reflect: f32,
    pub contact: String,
    pub rest: f32,
}
impl Default for Water {
    fn default() -> Self {
        Self {
            file: "water.xrwater".into(),
            level: 420.,
            left: 0.,
            width: 1280.,
            plane: 80,
            reflect: 0.3,
            contact: "splash".into(),
            rest: 0.68,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshPage {
    pub file: String,
    pub interface: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scene {
    pub duration: u32,
    pub view: Point,
    pub camera: Point,
    pub camera_path: Vec<Waypoint>,
    pub streaming: Streaming,
    pub background: Option<String>,
    pub map: Option<String>,
    pub water: Option<Water>,
    pub actors: Vec<Actor>,
    pub casts: Vec<Cast>,
    pub ambient: vfx::V3,
    pub gravity: f32,
    pub pixels_per_meter: f32,
    /// Content-addressed native mesh pages generated during export.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub geometry: BTreeMap<String, MeshPage>,
}
impl Default for Scene {
    fn default() -> Self {
        Self {
            duration: 240,
            view: [1280., 720.],
            camera: [640., 360.],
            camera_path: vec![],
            streaming: Streaming::default(),
            map: None,
            water: None,
            actors: vec![],
            casts: vec![],
            ambient: [0.55; 3],
            background: None,
            gravity: 980.,
            pixels_per_meter: 100.,
            geometry: Default::default(),
        }
    }
}
impl Scene {
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        text(self)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let s: Self = parse(bytes)?;
        s.validate()?;
        Ok(s)
    }
    pub fn files(&self) -> BTreeSet<&str> {
        self.actors
            .iter()
            .map(|a| a.atlas.as_str())
            .chain(self.casts.iter().map(|v| v.skill.as_str()))
            .chain(self.map.as_deref())
            .chain(self.geometry.values().map(|p| p.file.as_str()))
            .chain(self.background.as_deref())
            .chain(self.water.as_ref().map(|w| w.file.as_str()))
            .collect()
    }
    pub fn validate(&self) -> Result<()> {
        yes(
            (1..=36000).contains(&self.duration)
                && point(self.camera)
                && self.view.iter().all(|v| (1.0..=16384.).contains(v))
                && self.ambient.iter().all(|v| (0.0..=128.).contains(v))
                && (0.0..=1e5).contains(&self.gravity)
                && (0.01..=10000.).contains(&self.pixels_per_meter)
                && self.actors.len() <= 1024
                && self.casts.len() <= 1024,
            "Invalid stage dimensions, duration or scale",
        )?;
        self.check_views()?;
        for (source, m) in &self.geometry {
            asset("", source)?;
            yes(
                m.file
                    .strip_suffix(".xra")
                    .is_some_and(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit())),
                "Invalid native mesh page",
            )?;
        }
        for file in self.files() {
            asset("", file)?;
        }
        if let Some(w) = &self.water {
            yes(
                point([w.left, w.level])
                    && (0.01..=1e7).contains(&w.width)
                    && (0.0..=1.).contains(&w.reflect)
                    && w.rest.is_finite(),
                "Invalid water extent or reflection",
            )?;
        }
        let mut ids = BTreeSet::new();
        for a in &self.actors {
            if let Some(keys) = &a.controller {
                keys.validate()?;
                yes(
                    keys.changes.keys().all(|t| *t <= u64::from(self.duration)),
                    "Controller input outside the stage",
                )?;
            }
            yes(
                name(&a.id)
                    && ids.insert(a.id.as_str())
                    && a.atlas.ends_with(".xratlas")
                    && point(a.at)
                    && point(a.scale)
                    && a.scale.iter().all(|v| v.abs() >= 1e-5)
                    && a.angle.is_finite()
                    && a.tint.iter().all(|v| (0.0..=128.).contains(v))
                    && a.tint[3] <= 1.
                    && a.path.len() <= 4096
                    && a.path
                        .iter()
                        .all(|p| point(p.at) && p.tick <= self.duration)
                    && a.path.windows(2).all(|p| p[0].tick < p[1].tick),
                &format!(
                    "Actor '{}' has an invalid transform, duplicate ID or movement track",
                    a.id
                ),
            )?;
        }
        for c in &self.casts {
            yes(
                name(&c.id)
                    && ids.insert(c.id.as_str())
                    && c.start < self.duration
                    && c.event.as_ref().is_none_or(|s| name(s))
                    && point(c.offset)
                    && c.target.is_none_or(point)
                    && (c.skill.ends_with(".xrskill") || c.skill.ends_with(".xrvfx"))
                    && c.tint
                        .is_none_or(|t| t.iter().all(|v| (0.0..=128.).contains(v)) && t[3] <= 1.)
                    && c.actor
                        .as_ref()
                        .is_none_or(|k| self.actors.iter().any(|a| a.id == *k))
                    && (c.actor.is_some() || c.socket.is_none()),
                &format!("Check the ID, timing or attachment of '{}'", c.id),
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Skill {
    pub graph: String,
    pub class: Option<String>,
    pub parameters: BTreeMap<String, vfx::Datum>,
    /// Bindings are re-evaluated before the stage executes events.
    pub bindings: BTreeMap<String, Binding>,
    pub cues: Vec<Marker>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub tick: u32,
    pub action: Action,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Montage(Montage),
    StopSlot {
        slot: String,
        fade_ticks: u32,
    },
    Animate(Animation),
    Resume {
        fade_ms: u32,
    },
    Sound {
        file: String,
    },
    Emit(Emission),
    Camera {
        offset: Point,
        duration: u32,
    },
    Projectile {
        duration: u32,
        channel: String,
        interval: u32,
    },
    Fracture {
        actor: String,
        pieces: u32,
        speed: f32,
    },
    BreakTile {
        layer: i32,
        cell: [i32; 2],
    },
    Splash {
        strength: f32,
    },
    Set {
        parameter: String,
        value: vfx::Datum,
    },
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Emission {
    pub channel: String,
    pub from_target: bool,
    pub velocity: vfx::V3,
    pub normal: vfx::V3,
    pub impact: f32,
    pub fields: BTreeMap<String, Binding>,
}
impl Skill {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let s: Self = parse(bytes)?;
        s.validate()?;
        Ok(s)
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        text(self)
    }
    pub fn files(&self) -> BTreeSet<&str> {
        std::iter::once(self.graph.as_str())
            .chain(self.class.as_deref())
            .chain(self.cues.iter().filter_map(|m| match &m.action {
                Action::Sound { file } => Some(file.as_str()),
                _ => None,
            }))
            .collect()
    }
    pub fn validate(&self) -> Result<()> {
        yes(
            self.graph.ends_with(".xrvfx")
                && self.cues.len() <= 4096
                && self.cues.windows(2).all(|p| p[0].tick <= p[1].tick),
            "Use an external effect and ordered skill markers",
        )?;
        for path in self.files() {
            asset("", path)?;
        }
        for cue in &self.cues {
            let valid = match &cue.action {
                Action::Animate(clip) => clip.valid(),
                Action::Montage(m) => m.valid(),
                Action::StopSlot { slot, fade_ticks } => name(slot) && *fade_ticks <= 3600,
                Action::Resume { fade_ms } => *fade_ms <= 60000,
                Action::Sound { file } => name(file),
                Action::Emit(e) => {
                    name(&e.channel)
                        && e.velocity
                            .into_iter()
                            .chain(e.normal)
                            .chain([e.impact])
                            .all(|v| v.is_finite() && v.abs() <= 1e7)
                }
                Action::Camera { offset, duration } => point(*offset) && *duration > 0,
                Action::Projectile {
                    duration,
                    channel,
                    interval,
                } => name(channel) && *duration > 0 && *interval > 0,
                Action::Fracture {
                    actor,
                    pieces,
                    speed,
                } => name(actor) && (2..=128).contains(pieces) && (0.0..1e5).contains(speed),
                Action::BreakTile { .. } => true,
                Action::Splash { strength } => (0.0..=100.).contains(strength),
                Action::Set { parameter, .. } => name(parameter),
            };
            yes(valid && cue.tick <= 36000, "Invalid skill marker")?;
        }
        Ok(())
    }
}
