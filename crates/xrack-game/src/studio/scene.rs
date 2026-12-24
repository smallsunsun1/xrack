//! Authored object IDs survive a draft reload. Live handles are world-local.
use crate::studio::{invalid, objects::Object};
use serde::{Deserialize, Serialize};
use std::io;

pub const MAX_SELECTION: usize = 256;
pub const MAX_ROWS: usize = 8192;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: u32,
    pub parent: Option<u32>,
    pub label: String,
    pub kind: String,
    pub at: [u32; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local: Option<crate::scene::SceneTransform>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    pub object: Option<Object>,
    pub prefab: bool,
    pub overridden: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Live {
    pub object: Object,
    pub parent: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tree {
    pub world: u64,
    pub catalog: u64,
    pub extent: [u32; 2],
    pub palette: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefabs: Vec<(String, bool)>,
    pub nodes: Vec<Node>,
    pub live: Vec<Live>,
    pub focus: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
}
impl Tree {
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > crate::studio::MAX_SCENE || self.nodes.len() + self.live.len() > MAX_ROWS {
            return Err(invalid("Scene tree exceeds protocol budget"));
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8], world: u64) -> io::Result<Self> {
        if bytes.len() > crate::studio::MAX_SCENE {
            return Err(invalid("Scene tree exceeds protocol budget"));
        }
        let tree: Self = serde_json::from_slice(bytes)?;
        if tree.world != world || tree.nodes.len() + tree.live.len() > MAX_ROWS {
            return Err(invalid("Invalid scene tree"));
        }
        for node in &tree.nodes {
            if node.position.is_some() != node.local.is_some()
                || node
                    .position
                    .is_some_and(|p| p.iter().any(|n| !n.is_finite()))
            {
                return Err(invalid("Inconsistent spatial node"));
            }
            if let Some(local) = node.local {
                local.validate()?;
            }
        }
        Ok(tree)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    EditLayer {
        index: usize,
        clip: String,
        start: u32,
        duration: u32,
        fade_in: u32,
        fade_out: u32,
        weight: u32,
        remove: bool,
    },
    EditDetector {
        shape: u8,
        width: u16,
        depth: u16,
        x: i16,
        z: i16,
        yaw: i16,
    },
    ResolveOverride {
        member: u32,
        index: usize,
        promote: bool,
    },
    CapturePrefab {
        name: String,
    },
    PlacePrefab {
        index: usize,
        at: [u32; 2],
    },
    PlaceSpatialPrefab {
        index: usize,
        position: [f64; 3],
    },
    Attach {
        component: String,
    },
    Detach {
        component: String,
    },
    Rename {
        label: String,
    },
    Create {
        kind: String,
        at: [u32; 2],
        parent: Option<u32>,
    },
    CreateSpatial {
        kind: String,
        local: crate::scene::SceneTransform,
        parent: Option<u32>,
    },
    SetLocal {
        local: crate::scene::SceneTransform,
    },
    TranslateSpatial {
        delta: [f64; 3],
    },
    DuplicateSpatial {
        delta: [f64; 3],
    },
    Duplicate {
        delta: [i32; 2],
    },
    Delete,
    Parent {
        parent: Option<u32>,
    },
    Translate {
        delta: [i32; 2],
    },
    Position {
        axis: usize,
        value: u32,
    },
    Align {
        axis: usize,
    },
    Distribute {
        axis: usize,
    },
    Rotate {
        clockwise: bool,
    },
    Scale {
        percent: u32,
    },
    Snap {
        step: u32,
    },
    ResetPrefab,
    ApplyPrefab,
    DetachPrefab,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Timeline {
    pub revision: u64,
    pub undo: bool,
    pub redo: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Viewport {
    /// Inclusive editable rectangle, in player logical coordinates.
    pub bounds: [u16; 4],
    pub brushes: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Tool {
    Pick,
    Place { kind: String },
    Paint { brush: u16, radius: u8 },
}

/// A selection carries the shared schema once. Repeating a long component
/// name for every member would quickly exhaust the bounded control header.
pub(crate) mod selection {
    use super::*;
    use crate::studio::objects::Target;
    #[derive(Serialize, Deserialize)]
    struct Group {
        world: u64,
        component: String,
        version: u32,
        objects: Vec<u64>,
    }
    pub fn serialize<S: serde::Serializer>(
        targets: &[Target],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        let first = targets
            .first()
            .ok_or_else(|| S::Error::custom("Empty selection"))?;
        if !(2..=MAX_SELECTION).contains(&targets.len())
            || first.component.len() > crate::studio::objects::MAX_PATH
            || targets.iter().any(|t| {
                t.world != first.world
                    || t.component != first.component
                    || t.version != first.version
            })
        {
            return Err(S::Error::custom("Incompatible remote selection"));
        }
        Group {
            world: first.world,
            component: first.component.clone(),
            version: first.version,
            objects: targets.iter().map(|t| t.object).collect(),
        }
        .serialize(serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Target>, D::Error> {
        let group = Group::deserialize(deserializer)?;
        if !(2..=MAX_SELECTION).contains(&group.objects.len())
            || group.component.len() > crate::studio::objects::MAX_PATH
        {
            return Err(serde::de::Error::custom("Invalid remote selection"));
        }
        Ok(group
            .objects
            .into_iter()
            .map(|object| Target {
                world: group.world,
                object,
                version: group.version,
                component: group.component.clone(),
            })
            .collect())
    }
}
