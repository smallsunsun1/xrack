//! Effect assets shared by the game, preview and headless baker. One read-only
//! program can drive any number of independent instances in either dimension.
mod archive;
mod budget;
mod channels;
pub use archive::{Archive, Drive};
pub use budget::*;
pub use channels::*;
mod compile;
mod data;
pub use data::*;
mod events;
mod field;
mod kernel;
mod library;
mod presentation;
mod regions;
mod wgsl;
pub use library::{Interface, Library, Module};
pub use presentation::*;
pub use regions::*;
mod medium;
mod transport;
pub use kernel::*;
pub use transport::{Advection, Transport};
mod presets;
mod procedural;
pub use procedural::{EffectRecipe, Pattern};
mod simulation;
mod spatial;
pub use spatial::{Bounds, Delivery, DeliveryStatus, Message, Spatial, TraceDelivery};
mod surfaces;
pub use surfaces::{Detail, SceneSelection};
#[cfg(test)]
mod tests;
pub use compile::{Compiled, CompiledEmitter, Instruction, Limits, Operand, Plan, Quality, Route};
pub use events::{Bus, EffectInput, EffectOutput, EffectPlugin, Event, EventFilter, Source};
pub use field::{Collider, Collision, Field, Grid, Scene, VectorField};
pub use medium::*;
pub use presets::{hearth, showcase};
pub use simulation::{
    Inspect, Instance, Particle, Snapshot, Statistics, Tick, Trace, TrailPoint, curl, random,
    scramble,
};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type V3 = [f32; 3];
pub type V4 = [f32; 4];
pub const CUSTOM: usize = 8;
pub const POS: usize = 0;
pub const VEL: usize = 1;
pub const COLOR: usize = 2;
pub const STYLE: usize = 3;
pub const HIT: usize = 4;
pub const PREVIOUS: usize = 5;
pub const CONTACT: usize = 6;
pub const EXTRA: usize = 7;
pub const LANES: usize = EXTRA + CUSTOM;
pub const SPAWN: u32 = 1;
pub const IMPACT: u32 = 2;
pub const EXPIRE: u32 = 4;
pub const FIRST_USER: u32 = 3;
pub const MAX_DEPTH: u32 = 8;
pub const MAX_CHANNELS: usize = 29;
pub const MAX_PARTICLES: u32 = 1_048_576;
pub const MAX_EVENTS: u32 = 65_536;
pub const MAX_LAYERS: usize = 128;
pub const MAX_NODES: usize = 128;
/// Calls are expanded once per invocation. Numeric extensions use the same pin budget.
pub const MAX_ARGUMENTS: usize = 16;
pub const MAX_OUTPUTS: usize = 16;
pub const MAX_STEPS_PER_FRAME: u32 = 32;
pub const MAX_TRAIL: usize = 64;
pub const MAX_TRAIL_POINTS: usize = 2_097_152;
pub const EVENT_WORDS: usize = LANES * 4 + 8;
pub const HEADER_WORDS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Space {
    /// World units in the XY plane. Positive Y points down, as in Sprite2D.
    Canvas,
    #[default]
    World,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EffectGraph {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub types: BTreeMap<String, FieldType>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub kernels: BTreeMap<String, Kernel>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tables: BTreeMap<String, Table>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub imports: BTreeMap<String, String>,

    pub space: Space,
    pub frequency: u32,
    pub seed: u32,
    pub event_capacity: u32,
    pub attributes: Vec<String>,
    pub parameters: BTreeMap<String, V4>,
    pub channels: Vec<String>,
    pub payloads: BTreeMap<String, Channel>,
    pub fields: BTreeMap<String, VectorField>,
    pub colliders: Vec<Collider>,
    pub medium: Option<Medium>,
    pub subgraphs: BTreeMap<String, Graph>,
    pub emitters: Vec<Layer>,
    pub links: Vec<Link>,
}
impl Default for EffectGraph {
    fn default() -> Self {
        Self {
            space: Space::World,
            frequency: 120,
            types: Default::default(),
            kernels: Default::default(),
            tables: Default::default(),
            imports: Default::default(),
            seed: 1,
            event_capacity: 1024,
            attributes: Vec::new(),
            parameters: BTreeMap::new(),
            channels: Vec::new(),
            payloads: BTreeMap::new(),
            fields: BTreeMap::new(),
            colliders: Vec::new(),
            medium: None,
            subgraphs: BTreeMap::new(),
            emitters: Vec::new(),
            links: Vec::new(),
        }
    }
}
impl EffectGraph {
    pub fn decode(data: &[u8]) -> Result<Self, String> {
        if data.len() > 32 * 1024 * 1024 {
            return Err("Effect resource exceeds 32 MiB".into());
        }
        let graph: Self = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        graph.validate()?;
        Ok(graph)
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("Effect resource exceeds 32 MiB".into());
        }
        Ok(bytes)
    }
    pub fn validate(&self) -> Result<(), String> {
        self.compile(Limits::default()).map(drop)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layer {
    /// Independent of the additive sprite halo, which remains a draw output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub illumination: Option<EmitterLight>,
    #[serde(skip_serializing_if = "CanvasSlot::ordinary")]
    pub canvas: CanvasSlot,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shading: Vec<Paint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub soft_depth: Option<f32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<SimulationPass>,
    pub name: String,
    pub enabled: bool,
    pub capacity: u32,
    /// Emission is counted in integer ticks. Delay and duration use the graph clock.
    pub rate: u32,
    pub burst: u32,
    pub delay: u32,
    pub duration: Option<u32>,
    pub priority: i32,
    pub minimum_quality: Quality,
    pub near: f32,
    pub far: f32,
    pub position: V3,
    pub velocity: V3,
    pub spread: V3,
    pub gravity: V3,
    pub lifetime: f32,
    pub color: V4,
    pub size: f32,
    pub collision: Option<Collision>,
    pub spawn: Graph,
    pub update: Graph,
    pub impact: Graph,
    pub death: Graph,
    pub outputs: Vec<Output>,
}
impl Default for Layer {
    fn default() -> Self {
        Self {
            name: "source".into(),
            illumination: None,
            canvas: Default::default(),
            passes: vec![],
            shading: vec![],
            soft_depth: None,
            enabled: true,
            capacity: 256,
            rate: 30,
            burst: 0,
            delay: 0,
            duration: None,
            priority: 0,
            minimum_quality: Quality::Low,
            near: 0.,
            far: 0.,
            position: [0.; 3],
            velocity: [0.; 3],
            spread: [0.; 3],
            gravity: [0.; 3],
            lifetime: 1.,
            color: [1.; 4],
            size: 0.1,
            collision: None,
            spawn: Graph::default(),
            update: Graph::default(),
            impact: Graph::default(),
            death: Graph::default(),
            outputs: vec![Output::Sprite {
                sheet: None,
                additive: false,
            }],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    pub image: String,
    pub columns: u32,
    pub rows: u32,
    pub fps: f32,
}
impl Sheet {
    /// A decoded image may be shared by outputs with different grids.
    pub fn check_size(&self, size: [u32; 2]) -> Result<(), String> {
        check(
            self.columns > 0
                && self.rows > 0
                && !size.contains(&0)
                && size[0].is_multiple_of(self.columns)
                && size[1].is_multiple_of(self.rows),
            &format!(
                "Sheet '{}' ({} x {}) cannot be split into {} columns and {} rows",
                self.image, size[0], size[1], self.columns, self.rows
            ),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Output {
    Sprite {
        sheet: Option<Sheet>,
        additive: bool,
    },
    Mesh {
        asset: String,
    },
    Ribbon {
        samples: u32,
        width: f32,
        taper: f32,
    },
    Beam {
        target: String,
        steps: u32,
        branches: u32,
        jitter: f32,
    },
    Light {
        range: f32,
        intensity: f32,
    },
    Volume {
        density: f32,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Spawn,
    Update,
    Impact,
    Death,
}
impl Layer {
    pub fn stage(&self, stage: Stage) -> &Graph {
        match stage {
            Stage::Spawn => &self.spawn,
            Stage::Update => &self.update,
            Stage::Impact => &self.impact,
            Stage::Death => &self.death,
        }
    }
    pub fn stage_mut(&mut self, stage: Stage) -> &mut Graph {
        match stage {
            Stage::Spawn => &mut self.spawn,
            Stage::Update => &mut self.update,
            Stage::Impact => &mut self.impact,
            Stage::Death => &mut self.death,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Signal {
    Birth,
    Collision,
    Death,
    Channel(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// None subscribes to game input. Internal links use stable emitter names.
    pub source: Option<String>,
    pub signal: Signal,
    pub target: String,
    pub count: u32,
    pub velocity: f32,
    pub normal_speed: f32,
    pub tint: bool,
    pub inherit: Vec<String>,
}
impl Link {
    pub fn new(source: Option<&str>, signal: Signal, target: &str, count: u32) -> Self {
        Self {
            source: source.map(str::to_owned),
            signal,
            target: target.into(),
            count,
            velocity: 0.,
            normal_speed: 0.,
            tint: false,
            inherit: vec![],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub nodes: Vec<Node>,
    /// Named value sockets on a reusable expression.
    pub arguments: Vec<String>,
    pub result: Option<u32>,
    /// Other named results of the same pure invocation. A consumer can
    /// address any of them without evaluating the graph twice.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, u32>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: u32,
    pub kind: Operation,
    pub inputs: Vec<Input>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    /// Pass index, iteration count and normalized phase.
    Iteration,
    Value(V4),
    Parameter(String),
    Attribute(Attribute),
    Socket(u32),
    Output {
        call: u32,
        port: String,
    },
    Argument(String),
    Time,
    Random(u32),
}
impl Input {
    pub fn source(&self) -> Option<u32> {
        match self {
            Self::Socket(k) | Self::Output { call: k, .. } => Some(*k),
            _ => None,
        }
    }
    pub fn source_mut(&mut self) -> Option<&mut u32> {
        match self {
            Self::Socket(k) | Self::Output { call: k, .. } => Some(k),
            _ => None,
        }
    }

    pub fn scalar(n: f32) -> Self {
        Self::Value([n; 4])
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Attribute {
    /// W is age in seconds for position and lifetime for velocity.
    Position,
    Velocity,
    Color,
    /// Diameter, rotation in radians and two application-defined values.
    Style,
    /// Normal and incoming normal speed at a collision.
    Hit,
    Previous,
    Contact,
    Custom(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub time: f32,
    pub value: V4,
    /// Per-second slopes. Empty handles interpolate the adjacent segment linearly.
    pub incoming: Option<V4>,
    pub outgoing: Option<V4>,
    pub hold: bool,
}
impl Key {
    pub fn linear(time: f32, value: V4) -> Self {
        Self {
            time,
            value,
            incoming: None,
            outgoing: None,
            hold: false,
        }
    }
    pub fn coefficients(self, end: Self) -> [V4; 4] {
        let span = end.time - self.time;
        let delta: V4 = std::array::from_fn(|i| end.value[i] - self.value[i]);
        let m = self.outgoing.map_or(delta, |s| s.map(|v| v * span));
        let n = end.incoming.map_or(delta, |s| s.map(|v| v * span));
        [
            self.value,
            m,
            std::array::from_fn(|i| 3. * delta[i] - 2. * m[i] - n[i]),
            std::array::from_fn(|i| m[i] + n[i] - 2. * delta[i]),
        ]
    }
    pub fn between(self, end: Self, time: f32) -> V4 {
        if time >= end.time {
            return end.value;
        }
        if self.hold || time <= self.time {
            return self.value;
        }
        let t = (time - self.time) / (end.time - self.time);
        let [a, b, c, d] = self.coefficients(end);
        std::array::from_fn(|i| a[i] + t * (b[i] + t * (c[i] + t * d[i])))
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Operation {
    Kernel {
        function: String,
        sockets: u8,
    },
    Lookup(String),
    Pass,
    Add,
    Subtract,
    Multiply,
    Min,
    Max,
    Dot,
    Cross,
    Normalize,
    Sin,
    Cos,
    Abs,
    Saturate,
    Mix,
    Greater,
    Select,
    /// Input X selects the key time. Cubic handles and stepped keys clamp to endpoints.
    Curve(Vec<Key>),
    /// Sample a grid in local effect coordinates.
    Field(String),
    /// Sample a divergence-free field. Input is XYZ position and W phase.
    Curl,
    Swizzle([u8; 4]),
    Store(Attribute),
    /// Emits on a rising edge, once per particle and channel per tick.
    Signal(String),
    Kill,
    /// Inlines a reusable group of operations. Reads and writes are local to this particle.
    Include(String),
    /// Inline a pure subgraph and return its declared value.
    Call {
        group: String,
        sockets: u8,
    },
}
impl Operation {
    pub fn arity(&self) -> usize {
        match self {
            Self::Include(_) => 0,
            Self::Call { sockets, .. } | Self::Kernel { sockets, .. } => usize::from(*sockets),
            Self::Add
            | Self::Subtract
            | Self::Multiply
            | Self::Min
            | Self::Max
            | Self::Dot
            | Self::Cross
            | Self::Greater => 2,
            Self::Mix | Self::Select => 3,
            _ => 1,
        }
    }
    pub fn writes(&self) -> bool {
        matches!(
            self,
            Self::Store(_) | Self::Signal(_) | Self::Kill | Self::Include(_)
        )
    }
}
impl Graph {
    pub fn push(&mut self, kind: Operation, inputs: impl Into<Vec<Input>>) -> u32 {
        let id = self
            .nodes
            .iter()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        self.nodes.push(Node {
            id,
            kind,
            inputs: inputs.into(),
        });
        id
    }
}

pub(crate) fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub(crate) fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(crate) fn scale(a: V3, w: f32) -> V3 {
    a.map(|v| v * w)
}
pub(crate) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn unit(a: V3) -> V3 {
    let s = dot(a, a);
    if s > 1e-12 {
        scale(a, 1. / s.sqrt())
    } else {
        [0.; 3]
    }
}
pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(crate) fn xyz(a: V4) -> V3 {
    [a[0], a[1], a[2]]
}
pub(crate) fn v4(a: V3, w: f32) -> V4 {
    [a[0], a[1], a[2], w]
}
pub(crate) fn finite(value: f32) -> bool {
    value.is_finite() && value.abs() <= 1e7
}
pub(crate) fn check(test: bool, reason: &str) -> Result<(), String> {
    if test { Ok(()) } else { Err(reason.into()) }
}

/// Ordered fragment operations. Scroll and warp are evaluated within the
/// current animation cell. The style Z/W lanes control erosion and phase.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Paint {
    Tint(V4),
    Scroll([f32; 2]),
    Warp {
        amplitude: f32,
        frequency: f32,
        speed: f32,
    },
    Dissolve {
        threshold: f32,
        age: f32,
        frequency: f32,
        feather: f32,
        edge: V3,
    },
    Rim {
        width: f32,
        color: V4,
    },
    Life {
        start: V4,
        end: V4,
    },
    Fade {
        attack: f32,
        release: f32,
    },
}
impl Paint {
    pub fn encode(self) -> [V4; 3] {
        let zero = [0.; 4];
        match self {
            Self::Tint(t) => [[1., 0., 0., 0.], t, zero],
            Self::Scroll([x, y]) => [[2., x, y, 0.], zero, zero],
            Self::Warp {
                amplitude: a,
                frequency: f,
                speed: s,
            } => [[3., a, f, s], zero, zero],
            Self::Dissolve {
                threshold,
                age,
                frequency,
                feather,
                edge,
            } => [[4., threshold, age, frequency], v4(edge, feather), zero],
            Self::Rim { width, color } => [[5., width, 0., 0.], color, zero],
            Self::Life { start, end } => [[6., 0., 0., 0.], start, end],
            Self::Fade { attack, release } => [[7., attack, release, 0.], zero, zero],
        }
    }
    pub fn validate(self) -> Result<(), String> {
        check(
            self.encode().into_iter().flatten().all(finite)
                && match self {
                    Self::Fade { attack, release } => {
                        attack >= 0. && release >= 0. && attack + release <= 1.
                    }
                    Self::Rim { width, .. } => (0.0001..=2.).contains(&width),
                    Self::Warp {
                        amplitude,
                        frequency,
                        ..
                    } => amplitude.abs() <= 2. && frequency.abs() <= 1000.,
                    Self::Dissolve {
                        feather, frequency, ..
                    } => feather >= 0.0001 && frequency > 0.,
                    _ => true,
                },
            "Invalid particle material operation",
        )
    }
}
