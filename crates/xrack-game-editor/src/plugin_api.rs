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

/// Capabilities of a separately installed process. The host asks for these
/// only when explicitly launched with --editor-extension.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extension {
    pub version: u32,
    pub title: String,
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub inspectors: Vec<Inspector>,
    #[serde(default)]
    pub check_export: bool,
    #[serde(default)]
    pub analyze_trace: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inspector {
    pub component: String,
    pub path: String,
    pub title: String,
    pub widget: Widget,
    #[serde(default)]
    pub guide: Option<Guide>,
}
/// A visual aid for the active Details field. Only the editor renders these
/// shapes. A tool never receives a graphics handle or a per-frame callback.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Guide {
    Heading { length: f64 },
    Radius { units: f64 },
    Height { units: f64 },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Widget {
    Slider { min: i32, max: i32, step: i32 },
    Meter { min: i32, max: i32 },
    Text,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportSummary {
    pub version: u32,
    pub objects: usize,
    pub kinds: std::collections::BTreeMap<String, usize>,
    pub components: std::collections::BTreeMap<String, usize>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportDecision {
    pub version: u32,
    pub error: Option<String>,
}

/// Read-only projection of committed actor observations. The source text,
/// interpreter locals and file paths stay inside Studio.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorSamples {
    pub version: u32,
    pub scene: String,
    pub actor: u32,
    pub fields: Vec<String>,
    pub samples: Vec<Observation>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub tick: u64,
    pub event: String,
    pub watched: Vec<String>,
    pub drive: Option<[i32; 2]>,
    pub pose: Option<(i32, i32)>,
    pub tilt: Option<(i32, i32)>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostics {
    pub version: u32,
    pub notes: Vec<TraceNote>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceNote {
    pub tick: u64,
    pub message: String,
    pub warning: bool,
}

/// A fresh process is used for each action. Conversion writes a standalone
/// GLB at the supplied staging destination. Returning Err aborts publication.
pub trait ExtensionHost {
    fn describe(&self) -> Extension;
    fn command(&self, selection: &[Selection]) -> io::Result<Vec<Change>>;
    fn convert(&self, _input: &std::path::Path, _output: &std::path::Path) -> io::Result<()> {
        Err(io::Error::other("No importer registered"))
    }
    fn check_export(&self, _summary: &ExportSummary) -> io::Result<()> {
        Ok(())
    }
    fn analyze(&self, _trace: &ActorSamples) -> io::Result<Vec<TraceNote>> {
        Err(io::Error::other("No actor trace analyzer registered"))
    }
}

pub fn serve_extension(host: &impl ExtensionHost) -> io::Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [] => serve(|rows| host.command(rows)),
        [flag] if flag == "--xrack-describe" => {
            serde_json::to_writer(io::stdout().lock(), &host.describe())?;
            Ok(())
        }
        [flag, source, out] if flag == "--xrack-import" => {
            host.convert(source.as_ref(), out.as_ref())
        }
        [flag] if flag == "--xrack-analyze" => {
            let mut input = vec![];
            io::stdin()
                .lock()
                .take(MAX_BYTES + 1)
                .read_to_end(&mut input)?;
            if input.len() as u64 > MAX_BYTES {
                return Err(io::Error::other(
                    "Trace exceeds the extension message budget",
                ));
            }
            let data: ActorSamples = serde_json::from_slice(&input)?;
            if data.version != VERSION || data.samples.len() > 4096 || data.fields.len() > 3 {
                return Err(io::Error::other("Incompatible actor trace"));
            }
            let reply = Diagnostics {
                version: VERSION,
                notes: host.analyze(&data)?,
            };
            serde_json::to_writer(io::stdout().lock(), &reply)?;
            Ok(())
        }
        [flag] if flag == "--xrack-check-export" => {
            let mut input = vec![];
            io::stdin()
                .lock()
                .take(MAX_BYTES + 1)
                .read_to_end(&mut input)?;
            if input.len() as u64 > MAX_BYTES {
                return Err(io::Error::other("Export summary too large"));
            }
            let data: ExportSummary = serde_json::from_slice(&input)?;
            if data.version != VERSION {
                return Err(io::Error::other("Incompatible export summary"));
            }
            let reply = ExportDecision {
                version: VERSION,
                error: host.check_export(&data).err().map(|e| e.to_string()),
            };
            serde_json::to_writer(io::stdout().lock(), &reply)?;
            Ok(())
        }
        _ => Err(io::Error::other("Unsupported editor extension command")),
    }
}
