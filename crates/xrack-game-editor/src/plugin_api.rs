//! Standalone plugin SDK. A request contains the current authoring selection.
//! No renderer, Studio UI or Rust ABI linkage is required.
use serde::{Deserialize, Serialize};
use std::io::{self, Read};

pub const VERSION: u32 = 2;
/// Translation in scene units, pitch/yaw/roll in degrees and per-axis scale.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub translation: [f64; 3],
    pub rotation: [f64; 3],
    pub scale: [f64; 3],
}
pub const MAX_BYTES: u64 = 1024 * 1024;
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub id: u32,
    pub label: String,
    pub kind: String,
    pub parent: Option<u32>,
    pub position: [f64; 3],
    pub local: Option<Transform>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub selection: Vec<Selection>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Rename {
        id: u32,
        label: String,
    },
    Translate {
        ids: Vec<u32>,
        delta: [f64; 3],
    },
    SetLocal {
        id: u32,
        pose: Transform,
    },
    TransformAbout {
        ids: Vec<u32>,
        pivot: [f64; 3],
        change: Transform,
    },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub version: u32,
    pub changes: Vec<Change>,
}
pub fn serve(handler: impl FnOnce(&[Selection]) -> io::Result<Vec<Change>>) -> io::Result<()> {
    let mut input = Vec::new();
    io::stdin().take(MAX_BYTES + 1).read_to_end(&mut input)?;
    if input.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("Plugin request too large"));
    }
    let request: Request = serde_json::from_slice(&input)?;
    if request.version != VERSION || request.selection.len() > 256 {
        return Err(io::Error::other("Unsupported plugin request"));
    }
    let reply = Reply {
        version: VERSION,
        changes: handler(&request.selection)?,
    };
    serde_json::to_writer(io::stdout(), &reply)?;
    Ok(())
}
