//! Addressing and reflected values are independent of Rust layouts.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PAGE: usize = 12;
pub const MAX_EDITS: usize = 32;
pub const MAX_SIGNALS: usize = 16;
pub const MAX_TEXT: usize = xrack_ecs::Scalar::MAX_TEXT;
pub const MAX_PATH: usize = 256;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Document,
    Live,
}

/// Local to a single connection and world lifetime. Never a raw ECS slot.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Target {
    pub world: u64,
    pub object: u64,
    pub component: String,
    pub version: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Object {
    pub id: u64,
    pub scope: Scope,
    pub label: String,
    pub components: BTreeMap<String, u32>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Int,
    Uint,
    Float,
    #[serde(rename = "vector3d")]
    Vector3D,
    Bool,
    Text,
    Choice,
    Asset,
    Entity,
    Optional,
    Length,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Value {
    Int(i64),
    Uint(u64),
    Float(f64),
    #[serde(rename = "vector3d")]
    Vector3D([f64; 3]),
    Bool(bool),
    Text(String),
    Choice(String),
    Asset(String),
    Entity(u32),
    Optional(bool),
    Length(u32),
}
impl Value {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Int(_) => Kind::Int,
            Self::Uint(_) => Kind::Uint,
            Self::Float(_) => Kind::Float,
            Self::Vector3D(_) => Kind::Vector3D,
            Self::Bool(_) => Kind::Bool,
            Self::Text(_) => Kind::Text,
            Self::Choice(_) => Kind::Choice,
            Self::Asset(_) => Kind::Asset,
            Self::Entity(_) => Kind::Entity,
            Self::Optional(_) => Kind::Optional,
            Self::Length(_) => Kind::Length,
        }
    }
    pub fn text(&self) -> String {
        match self {
            Self::Int(n) => n.to_string(),
            Self::Uint(n) => n.to_string(),
            Self::Float(n) => n.to_string(),
            Self::Vector3D([x, y, z]) => format!("{x}, {y}, {z}"),
            Self::Bool(v) | Self::Optional(v) => v.to_string(),
            Self::Text(s) | Self::Choice(s) | Self::Asset(s) => s.clone(),
            Self::Entity(id) | Self::Length(id) => id.to_string(),
        }
    }
    fn coordinates<'a>(parts: &mut impl Iterator<Item = &'a str>) -> Option<Self> {
        let mut next = || {
            let value = parts.next()?.trim();
            if value.len() > MAX_TEXT {
                return None;
            }
            value.parse::<f64>().ok().filter(|v| v.is_finite())
        };
        Some(Self::Vector3D([next()?, next()?, next()?]))
    }

    pub fn parse(kind: Kind, text: &str) -> Option<Self> {
        if text.len() > MAX_TEXT {
            return None;
        }
        Some(match kind {
            Kind::Int => Self::Int(text.parse().ok()?),
            Kind::Uint => Self::Uint(text.parse().ok()?),
            Kind::Float => Self::Float(text.parse::<f64>().ok().filter(|v| v.is_finite())?),
            Kind::Bool => Self::Bool(text.parse().ok()?),
            Kind::Vector3D => {
                let mut parts = text.split(',');
                let xyz = Self::coordinates(&mut parts)?;
                if parts.next().is_some() {
                    return None;
                }
                xyz
            }
            Kind::Text => Self::Text(text.to_owned()),
            Kind::Choice => Self::Choice(text.to_owned()),
            Kind::Asset => Self::Asset(text.to_owned()),
            Kind::Entity => Self::Entity(text.parse().ok()?),
            Kind::Optional => Self::Optional(text.parse().ok()?),
            Kind::Length => Self::Length(text.parse().ok()?),
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Choice {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Field {
    pub path: String,
    pub label: String,
    pub kind: Kind,
    pub ty: String,
    pub read_only: bool,
    pub min: Option<String>,
    pub max: Option<String>,
    pub step: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub signal: bool,
    pub args: Vec<(String, Kind)>,
    pub result: Option<Kind>,
}

/// Use JSON quoting for commas, escaped quotes and significant spaces.
pub(crate) fn text_argument(s: &str) -> Option<String> {
    let value = if s.starts_with('"') {
        serde_json::from_str::<String>(s).ok()?
    } else {
        s.into()
    };
    xrack_ecs::Scalar::valid_text(&value).then_some(value)
}
impl Signature {
    /// A vector occupies three coordinates but one wire argument. Quoted
    /// text follows JSON string syntax and is parsed before splitting.
    pub fn parse_arguments(&self, text: &str) -> Option<Vec<Value>> {
        let mut rest = text.trim();
        let mut values = Vec::with_capacity(self.args.len());
        for (index, (_, kind)) in self.args.iter().enumerate() {
            if index > 0 {
                rest = rest.strip_prefix(',')?.trim_start();
            }
            if rest.is_empty() {
                return None;
            }
            if *kind == Kind::Text && rest.starts_with('"') {
                let mut reader = serde_json::Deserializer::from_str(rest).into_iter::<String>();
                let value = reader.next()?.ok()?;
                if !xrack_ecs::Scalar::valid_text(&value) {
                    return None;
                }
                rest = rest[reader.byte_offset()..].trim_start();
                values.push(Value::Text(value));
            } else {
                let mut end = 0;
                for column in 0..if *kind == Kind::Vector3D { 3 } else { 1 } {
                    if column > 0 {
                        if rest.as_bytes().get(end) != Some(&b',') {
                            return None;
                        }
                        end += 1;
                    }
                    end += rest[end..].find(',').unwrap_or(rest.len() - end);
                }
                let part = rest[..end].trim();
                if part.is_empty() {
                    return None;
                }
                values.push(if *kind == Kind::Text {
                    Value::Text(text_argument(part)?)
                } else {
                    Value::parse(*kind, part)?
                });
                rest = rest[end..].trim_start();
            }
        }
        rest.is_empty().then_some(values)
    }
}

#[test]
fn quoted_text_uses_one_wire_slot_and_obeys_host_limits() {
    let sig = Signature {
        name: "cue".into(),
        signal: false,
        args: vec![("tag".into(), Kind::Text), ("point".into(), Kind::Vector3D)],
        result: None,
    };
    assert_eq!(
        sig.parse_arguments(r#""Left, up", 2, 4, 1"#),
        Some(vec![
            Value::Text("Left, up".into()),
            Value::Vector3D([2., 4., 1.])
        ])
    );
    assert_eq!(
        sig.parse_arguments("Idle,0,1,-2").unwrap()[0],
        Value::Text("Idle".into())
    );
    for bad in ["Idle,1,2", "Idle,1,2,3,", "\"bad,1,2,3", "a\0,1,2,3"] {
        assert!(sig.parse_arguments(bad).is_none());
    }
    assert!(
        sig.parse_arguments(&format!("{},1,2,3", "a".repeat(MAX_TEXT + 1)))
            .is_none()
    );
}
#[test]
fn remote_arguments_follow_the_typed_signature() {
    let mut sig = Signature {
        name: "move".into(),
        signal: false,
        args: vec![
            ("velocity".into(), Kind::Vector3D),
            ("snap".into(), Kind::Bool),
        ],
        result: None,
    };
    let values = sig.parse_arguments("1, 2.5, -3, true").unwrap();
    assert_eq!(values, [Value::Vector3D([1., 2.5, -3.]), Value::Bool(true)]);
    assert_eq!(
        Value::parse(Kind::Vector3D, &values[0].text()),
        Some(values[0].clone())
    );
    for text in ["", "0, 1, true", "1, 2, NaN, false", "1, 2, 3, true,"] {
        assert!(sig.parse_arguments(text).is_none());
    }
    sig.args.clear();
    assert_eq!(sig.parse_arguments(" "), Some(vec![]));
    assert!(sig.parse_arguments("1").is_none());
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Inspector {
    pub target: Target,
    pub revision: u64,
    pub offset: u32,
    pub total: u32,
    pub fields: Vec<Field>,
    pub values: BTreeMap<String, Value>,
    pub calls: Vec<Signature>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mixed: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    Set { path: String, value: Value },
    Insert { path: String, index: u32 },
    Remove { path: String, index: u32 },
    Move { path: String, from: u32, to: u32 },
}
impl Edit {
    pub fn path(&self) -> &str {
        match self {
            Self::Set { path, .. }
            | Self::Insert { path, .. }
            | Self::Remove { path, .. }
            | Self::Move { path, .. } => path,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Values {
        target: Target,
        base: u64,
        revision: u64,
        changed: BTreeMap<String, Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mixed: Vec<String>,
    },
    Refresh {
        target: Target,
    },
    Removed {
        target: Target,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Signal {
    pub tick: u64,
    pub name: String,
    pub args: Vec<Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct SimulationReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<TrialControls>,
    pub tick: u64,
    pub actors: u32,
    pub trial: bool,
    pub stopped: Option<Breakpoint>,
    pub sample: Option<PoseSample>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct PoseSample {
    pub id: u32,
    pub yaw: Option<f64>,
    pub scale: Option<f64>,
    pub offset: [f64; 3],
    pub model: bool,
    pub material: bool,
    pub clip: String,
    pub collider: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Breakpoint {
    pub actor: u32,
    pub node: u32,
    pub line: u32,
    pub column: u32,
    pub frame: String,
    pub locals: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct View {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulation: Option<SimulationReport>,
    pub world: u64,
    pub catalog: u64,
    pub tick: u64,
    pub visible: u32,
    pub selected: String,
    /// Current selection as a stable object handle in this world.
    pub focus: Option<u64>,
    pub can_export: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<Vec<[u32; 3]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<crate::ipc::scene::Timeline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signals: Vec<Signal>,
    pub dropped: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrialControls {
    pub selected: Option<u32>,
    pub revision: u64,
    pub recording: bool,
    pub cursor: Option<u64>,
    pub moments: Vec<Moment>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Moment {
    pub id: u64,
    pub tick: u64,
    pub simulation_tick: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Control {
    Record { enabled: bool },
    Snapshot,
    Seek { point: u64 },
    Observe { id: u32 },
    KeepPosition { id: u32 },
    KeepAppearance { id: u32 },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Captured {
    Position {
        id: u32,
        at: [u32; 2],
    },
    Appearance {
        id: u32,
        angles: Option<[i32; 3]>,
        scale: Option<i32>,
    },
}
