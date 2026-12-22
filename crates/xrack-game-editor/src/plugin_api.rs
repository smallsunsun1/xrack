//! Standalone plugin SDK. A request contains the current authoring selection.
//! No renderer, Studio UI or Rust ABI linkage is required.
use serde::{Deserialize, Serialize};
use std::io::{self, Read};

pub const VERSION: u32 = 4;
/// Translation in scene units, pitch/yaw/roll in degrees and per-axis scale.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub translation: [f64; 3],
    pub rotation: [f64; 3],
    pub scale: [f64; 3],
}
pub const MAX_BYTES: u64 = 1024 * 1024;

/// The host only exposes writable numbers and booleans, using the same
/// canonical text as Studio. This preserves large integers without rounding.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scalar {
    pub component: String,
    pub path: String,
    pub ty: String,
    pub value: String,
    pub min: Option<String>,
    pub max: Option<String>,
    pub step: i32,
}
impl Selection {
    pub fn read<T: std::str::FromStr>(&self, component: &str, path: &str) -> io::Result<T> {
        let field = self
            .scalar(component, path)
            .ok_or_else(|| io::Error::other("Selected field is not readable"))?;
        field
            .value
            .parse()
            .map_err(|_| io::Error::other("Selected value does not match the requested type"))
    }
    /// Default values and component requirements are resolved by the host.
    pub fn attach(
        &self,
        component: &str,
        initial: std::collections::BTreeMap<String, String>,
    ) -> io::Result<Change> {
        if self.components.contains_key(component) {
            return Err(io::Error::other("Component is already attached"));
        }
        Ok(Change::Attach {
            id: self.id,
            component: component.to_owned(),
            initial,
        })
    }
    pub fn detach(&self, component: &str) -> io::Result<Change> {
        let version = *self
            .components
            .get(component)
            .ok_or_else(|| io::Error::other("Component is not attached"))?;
        Ok(Change::Detach {
            id: self.id,
            component: component.to_owned(),
            version,
        })
    }
    pub fn scalar(&self, component: &str, path: &str) -> Option<&Scalar> {
        self.fields
            .iter()
            .find(|f| f.component == component && f.path == path)
    }
    pub fn set(&self, component: &str, path: &str, value: impl ToString) -> io::Result<Change> {
        let f = self
            .scalar(component, path)
            .ok_or_else(|| io::Error::other("Selected field is not editable"))?;
        Ok(Change::SetField {
            id: self.id,
            component: f.component.clone(),
            path: f.path.clone(),
            expected: f.value.clone(),
            value: value.to_string(),
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub components: std::collections::BTreeMap<String, usize>,
    pub id: u32,
    pub label: String,
    pub kind: String,
    pub parent: Option<u32>,
    pub position: [f64; 3],
    pub local: Option<Transform>,
    pub fields: Vec<Scalar>,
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
    Attach {
        id: u32,
        component: String,
        initial: std::collections::BTreeMap<String, String>,
    },
    Detach {
        id: u32,
        component: String,
        version: usize,
    },
    /// Reflected edits are checked against the selection snapshot on the host.
    SetField {
        id: u32,
        component: String,
        path: String,
        expected: String,
        value: String,
    },
    /// Both child and optional new parent must belong to the selection.
    Reparent {
        id: u32,
        parent: Option<u32>,
    },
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
    serve_io(io::stdin().lock(), io::stdout().lock(), handler)
}
/// Test a plugin against a recorded request without starting another process.
pub fn serve_io(
    reader: impl Read,
    mut writer: impl io::Write,
    handler: impl FnOnce(&[Selection]) -> io::Result<Vec<Change>>,
) -> io::Result<()> {
    let mut input = Vec::new();
    reader.take(MAX_BYTES + 1).read_to_end(&mut input)?;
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
    if reply.changes.len() > 256 {
        return Err(io::Error::other("Too many changes in plugin reply"));
    }
    let output = serde_json::to_vec(&reply)?;
    if output.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("Plugin response too large"));
    }
    writer.write_all(&output)?;
    Ok(())
}
