//! The executable adapters project this same catalog into Clap and MCP.
use crate::Failure;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Project,
    Components,
    Component,
    Check,
    Symbols,
    Definition,
    References,
    Sessions,
    Session,
    Live,
    Studio,
    Tasks,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Access {
    pub control: bool,
    pub edit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Read,
    Control,
    Edit,
    Execute,
}

#[derive(Clone, Copy)]
enum Shape {
    Flag,
    Text,
    Input,
    Enum(&'static [&'static str]),
    Integer(u64, u64),
    Scalar,
    ModelRevision,
    Ids,
    Vector,
}
use Shape::*;

#[derive(Clone, Copy)]
pub struct Parameter {
    pub key: &'static str,
    pub flag: &'static str,
    pub required: bool,
    pub help: &'static str,
    shape: Shape,
}
const fn arg(
    key: &'static str,
    flag: &'static str,
    shape: Shape,
    required: bool,
    help: &'static str,
) -> Parameter {
    Parameter {
        key,
        flag,
        required,
        help,
        shape,
    }
}

fn valid_text(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 1024 && !s.contains(char::is_control)
}

impl Parameter {
    pub fn parse_cli(&self, value: &str) -> Result<Value, Failure> {
        let bad = || Failure::invalid(format!("Invalid --{}", self.flag));
        match self.shape {
            Flag => value.parse::<bool>().map(|v| json!(v)).map_err(|_| bad()),
            Text | Input | Enum(_) => Ok(json!(value)),
            Integer(..) => value.parse::<u64>().map(|v| json!(v)).map_err(|_| bad()),
            Scalar => Ok(serde_json::from_str(value).unwrap_or_else(|_| json!(value))),
            ModelRevision | Ids | Vector => {
                if value.starts_with('[') {
                    return serde_json::from_str(value).map_err(|_| bad());
                }
                if matches!(self.shape, ModelRevision) {
                    return Ok(json!(value.split(',').collect::<Vec<_>>()));
                }
                serde_json::from_str(&format!("[{value}]")).map_err(|_| bad())
            }
        }
    }
    pub fn signed_vector(&self) -> bool {
        matches!(self.shape, Vector)
    }
    fn schema(&self) -> Value {
        let mut rule = match self.shape {
            Flag => json!({"type":"boolean"}),
            Text => json!({"type":"string","minLength":1,"maxLength":1024}),
            Input => json!({"type":"string","maxLength":2048}),
            Enum(values) => json!({"type":"string","enum":values}),
            Integer(lo, hi) => json!({"type":"integer","minimum":lo,"maximum":hi}),
            Scalar => json!({"type":["string","number","boolean"]}),
            ModelRevision => {
                json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"string","maxLength":32}})
            }
            Ids => {
                json!({"type":"array","minItems":1,"maxItems":256,"uniqueItems":true,"items":{"type":"integer","minimum":1,"maximum":u32::MAX}})
            }
            Vector => json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}}),
        };
        rule["description"] = json!(self.help);
        rule
    }
    fn accepts(&self, v: &Value) -> bool {
        match self.shape {
            Flag => v.is_boolean(),
            Text => v.as_str().is_some_and(valid_text),
            Input => v.as_str().is_some_and(|s| s.len() <= 2048),
            Enum(values) => v.as_str().is_some_and(|s| values.contains(&s)),
            Integer(lo, hi) => v.as_u64().is_some_and(|n| (lo..=hi).contains(&n)),
            Scalar => {
                v.is_number() || v.is_boolean() || v.as_str().is_some_and(|s| s.len() <= 4096)
            }
            ModelRevision => v.as_array().is_some_and(|a| {
                a.len() == 2
                    && a.iter().all(|n| {
                        n.as_str()
                            .is_some_and(|s| s.len() <= 32 && s.parse::<u64>().is_ok())
                    })
            }),
            Ids => v.as_array().is_some_and(|a| {
                (1..=256).contains(&a.len())
                    && a.iter().enumerate().all(|(i, n)| {
                        n.as_u64().is_some_and(|n| n > 0 && n <= u32::MAX as u64)
                            && !a[..i].contains(n)
                    })
            }),
            Vector => v.as_array().is_some_and(|a| {
                a.len() == 3 && a.iter().all(|n| n.as_f64().is_some_and(f64::is_finite))
            }),
        }
    }
}

pub struct Descriptor {
    pub op: Operation,
    pub group: &'static str,
    pub verb: &'static str,
    pub tool: &'static str,
    pub description: &'static str,
    pub parameters: &'static [Parameter],
    pub permission: Permission,
}

impl Descriptor {
    pub fn id(&self) -> String {
        format!("{}.{}@1", self.group, self.verb.replace('-', "."))
    }
    /// The grant required for discovery can be stronger than the effect of
    /// a particular call. Reading one's own receipt never starts an edit.
    pub fn read_only(&self) -> bool {
        self.permission == Permission::Read
            || matches!(
                self.tool,
                "xrack_test_list"
                    | "xrack_job_status"
                    | "xrack_scene_plan_status"
                    | "xrack_transaction_status"
            )
    }
    pub fn allowed(&self, access: Access) -> bool {
        match self.permission {
            Permission::Read => true,
            Permission::Control => access.control,
            Permission::Edit => access.edit,
            Permission::Execute => false, // Requires an explicit trusted task registry.
        }
    }
    pub fn input_schema(&self) -> Value {
        let properties: serde_json::Map<_, _> = self
            .parameters
            .iter()
            .map(|p| (p.key.into(), p.schema()))
            .collect();
        let required: Vec<_> = self
            .parameters
            .iter()
            .filter(|p| p.required)
            .map(|p| p.key)
            .collect();
        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
    }
    /// Both success and execution errors have a structured envelope. A failed
    /// diagnostic check is a successful call with data.passed set to false.
    pub fn output_schema(&self) -> Value {
        let fields = match self.op {
            Operation::Project => json!({"name":{"type":"string"},"operations":{"type":"array"}}),
            Operation::Component => {
                json!({"component":{"type":"string"},"properties":{"type":"object"},"events":{"type":"array"},"methods":{"type":"array"}})
            }
            Operation::Components | Operation::Symbols | Operation::References => {
                json!({"items":{"type":"array"},"count":{"type":"integer"},"nextOffset":{"type":["integer","null"]}})
            }
            Operation::Check => {
                json!({"passed":{"type":"boolean"},"diagnostics":{"type":"array"},"summary":{"type":"object"},"truncated":{"type":"boolean"}})
            }
            Operation::Definition => json!({"definition":{"type":"object"}}),
            Operation::Sessions => {
                json!({"available":{"type":"boolean"},"sessions":{"type":"array"}})
            }
            Operation::Session => {
                json!({"sessionId":{"type":"string"},"epoch":{"type":"string"},"kind":{"type":"string"},
                    "capabilities":{"type":"array","items":{"type":"string"}}})
            }
            Operation::Live if self.tool == "xrack_ui_wait" => {
                json!({"generation":{"type":["integer","null"]},"matched":{"type":"boolean"},"timedOut":{"type":"boolean"}})
            }
            Operation::Live if self.tool == "xrack_ui_text" => json!({
                "generation":{"type":"integer"}, "snapshotId":{"type":"string"}, "nodeKey":{"type":"string"},
                "kind":{"type":"string"}, "documentRevision":{"type":"string"},
                "selection":{"type":["object","null"]}, "layout":{"type":"object"},
                "format":{"type":"object"}, "input":{"type":"object"},
                "unit":{"enum":["line","fragment"]}, "items":{"type":"array","maxItems":48},
                "offset":{"type":"integer"}, "count":{"type":"integer"}, "nextOffset":{"type":["integer","null"]}
            }),
            Operation::Live => json!({"generation":{"type":["integer","null"]}}),
            Operation::Studio => {
                json!({"documentId":{"type":"string"},"revision":{"type":"string"},"objects":{"type":"array"},
                    "editable":{"type":"boolean"},"transactionId":{"type":"string"}})
            }
            Operation::Tasks => {
                json!({"passed":{"type":"boolean"},"jobId":{"type":"string"},"state":{"type":"string"}})
            }
        };
        json!({
            "type":"object","additionalProperties":false,
            "required":["op","requestId","ok","source"],
            "properties":{
                "op":{"type":"string","const":self.id()},
                "requestId":{"type":"string"},"ok":{"type":"boolean"},
                "source":{"type":"object","required":["kind","workspaceId"]},
                "data":{"type":"object","properties":fields},
                "error":{"type":"object","required":["code","message","retry","details"]}
            },
            "oneOf":[
                {"properties":{"ok":{"const":true}},"required":["data"],"not":{"required":["error"]}},
                {"properties":{"ok":{"const":false}},"required":["error"],"not":{"required":["data"]}}
            ]
        })
    }
    pub(crate) fn validate(&self, input: &Value) -> Result<(), Failure> {
        let args = input
            .as_object()
            .ok_or_else(|| Failure::invalid("Expected an argument object"))?;
        if args
            .keys()
            .any(|key| !self.parameters.iter().any(|p| p.key == key))
        {
            return Err(Failure::invalid("Unexpected argument"));
        }
        for p in self.parameters {
            let Some(value) = args.get(p.key) else {
                if p.required {
                    return Err(Failure::invalid(format!("Missing {}", p.key)));
                }
                continue;
            };
            if !p.accepts(value) {
                if p.key == "source" && value.is_string() {
                    return Err(Failure::new(
                        "CAPABILITY_MISSING",
                        "Only saved disk sources are supported",
                        3,
                    ));
                }
                return Err(Failure::invalid(format!("Invalid {}", p.key)));
            }
        }
        Ok(())
    }
}

const N: u64 = 9_007_199_254_740_991;
const SESSION: Parameter = arg("sessionId", "session", Text, true, "ID from session list");
const EPOCH: Parameter = arg(
    "epoch",
    "epoch",
    Text,
    true,
    "Exact host epoch from session describe",
);
const GENERATION: Parameter = arg(
    "generation",
    "generation",
    Integer(0, N),
    false,
    "Reject stale source generations",
);
const REQUIRE_GEN: Parameter = Parameter {
    required: true,
    ..GENERATION
};
const NODE: Parameter = arg(
    "nodeKey",
    "node",
    Text,
    true,
    "Stable node key from ui tree",
);
const ID: Parameter = arg("id", "id", Text, true, "Unique named UI target");
const OFFSET: Parameter = arg(
    "offset",
    "offset",
    Integer(0, u32::MAX as u64),
    false,
    "First row, zero-based",
);
const LIMIT: Parameter = arg("limit", "limit", Integer(1, 48), false, "Maximum results");
const PROP: Parameter = arg("property", "property", Text, true, "Exact property name");
const FRAME: Parameter = arg(
    "frame",
    "frame",
    Integer(1, N),
    true,
    "Retained call frame ID",
);
const DOC: Parameter = arg(
    "documentId",
    "document",
    Text,
    true,
    "ID of the current document",
);
const REV: Parameter = arg(
    "expectedRevision",
    "revision",
    Text,
    true,
    "Expected draft revision",
);
const KEY: Parameter = arg(
    "operationKey",
    "operation-key",
    Text,
    true,
    "Unique key for a single logical operation",
);

macro_rules! operation {
    ($op:ident,$permission:ident,$group:literal,$verb:literal,$tool:literal,$help:literal,[$($arg:expr),* $(,)?])=>{
        Descriptor{op:Operation::$op,permission:Permission::$permission,group:$group,verb:$verb,
            tool:concat!("xrack_",$tool),description:$help,parameters:&[$($arg),*]}
    }
}

pub(crate) const CHECK: Descriptor = operation!(
    Check,
    Read,
    "language",
    "check",
    "language_check",
    "Check saved .xr source and local .xr imports for syntax and semantic errors. No build or execution.",
    [
        arg(
            "entry",
            "entry",
            Text,
            true,
            "Workspace-relative .xr entry path"
        ),
        arg(
            "source",
            "source",
            Enum(&["disk"]),
            false,
            "Source kind (disk only)"
        )
    ]
);

const ENTRY: Parameter = arg("entry", "entry", Text, true, "Workspace-relative .xr entry");
const FILE: Parameter = arg(
    "file",
    "file",
    Text,
    false,
    "File within the entry's import graph, defaults to the entry",
);
const LINE: Parameter = arg(
    "line",
    "line",
    Integer(0, u32::MAX as u64),
    true,
    "Zero-based source line",
);
const CHARACTER: Parameter = arg(
    "character",
    "character",
    Integer(0, u32::MAX as u64),
    true,
    "Zero-based UTF-16 column",
);
const SNAPSHOT: Parameter = arg(
    "snapshotId",
    "snapshot",
    Text,
    false,
    "Reject results from different saved inputs",
);
const TREE_SNAPSHOT: Parameter = Parameter {
    help: "Snapshot ID of the previous page. Rejects layout or hierarchy changes",
    ..SNAPSHOT
};
const CASE: Parameter = arg(
    "caseId",
    "case",
    Text,
    true,
    "Case ID registered by the host, never an executable or path",
);
const ASYNC: Parameter = arg(
    "background",
    "background",
    Flag,
    false,
    "Return a job ID to this MCP process, default false",
);
const JOB: Parameter = arg(
    "jobId",
    "job",
    Text,
    true,
    "ID returned by this MCP process",
);
const STEPS: Parameter = arg(
    "steps",
    "steps",
    Integer(1, 160),
    true,
    "Fixed steps from a clean starting world",
);
const TICKS: Parameter = arg(
    "ticks",
    "ticks",
    Integer(0, 3600),
    false,
    "Number of fixed steps before capture",
);

pub const OPERATIONS: &[Descriptor] = &[
    operation!(
        Project,
        Read,
        "project",
        "describe",
        "project_describe",
        "Identify the workspace and enabled operations.",
        []
    ),
    operation!(
        Components,
        Read,
        "language",
        "components",
        "language_components",
        "Find built-in XRack component names by case-insensitive substring. Use language_component for details.",
        [
            arg(
                "query",
                "query",
                Text,
                false,
                "Substring of the built-in name"
            ),
            OFFSET,
            LIMIT
        ]
    ),
    operation!(
        Component,
        Read,
        "language",
        "component",
        "language_component",
        "Inspect a built-in XRack component's public properties, events and methods.",
        [
            arg(
                "component",
                "component",
                Text,
                true,
                "Built-in type, such as SceneView3D"
            ),
            arg(
                "member",
                "member",
                Text,
                false,
                "Exact property, event or method name"
            )
        ]
    ),
    CHECK,
    operation!(
        Symbols,
        Read,
        "language",
        "symbols",
        "language_symbols",
        "Find component and record declarations in the saved import graph.",
        [
            ENTRY,
            OFFSET,
            LIMIT,
            SNAPSHOT,
            arg(
                "query",
                "query",
                Text,
                false,
                "Case-insensitive name fragment"
            )
        ]
    ),
    operation!(
        Definition,
        Read,
        "language",
        "definition",
        "language_definition",
        "Resolve the declaration of a compiler-resolved identifier at a source position.",
        [ENTRY, FILE, LINE, CHARACTER, SNAPSHOT]
    ),
    operation!(
        References,
        Read,
        "language",
        "references",
        "language_references",
        "Find resolved uses of a declaration in the saved import graph.",
        [ENTRY, FILE, LINE, CHARACTER, OFFSET, LIMIT, SNAPSHOT]
    ),
    operation!(
        Sessions,
        Read,
        "session",
        "list",
        "session_list",
        "List verified local development sessions in this workspace.",
        []
    ),
    operation!(
        Session,
        Read,
        "session",
        "describe",
        "session_describe",
        "Get session identity and capabilities available to this client on this host.",
        [SESSION]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "tree",
        "ui_tree",
        "Read the running component tree with source locations.",
        [
            SESSION,
            GENERATION,
            TREE_SNAPSHOT,
            OFFSET,
            Parameter {
                shape: Integer(1, 128),
                ..LIMIT
            }
        ]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "spatial",
        "ui_spatial",
        "List visible SceneView3D viewports or page through one viewport's hierarchy without changing its selection.",
        [
            SESSION,
            GENERATION,
            TREE_SNAPSHOT,
            OFFSET,
            LIMIT,
            arg(
                "viewport",
                "viewport",
                Text,
                false,
                "Exact viewport key returned by this tool"
            )
        ]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "node",
        "ui_node",
        "Read node properties and component state.",
        [SESSION, NODE, GENERATION]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "text",
        "ui_text",
        "Inspect editor selection, IME, styles and logical window coordinates without returning text. Page lines or StyledText fragments with generation and snapshotId.",
        [SESSION, NODE, GENERATION, TREE_SNAPSHOT, OFFSET, LIMIT]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "diagnostics",
        "ui_diagnostics",
        "Read the last Live reload and render diagnostics.",
        [SESSION]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "model-read",
        "ui_model_read",
        "Read a bounded model page. Pass the previous generation and revision for subsequent pages.",
        [
            SESSION,
            NODE,
            PROP,
            GENERATION,
            OFFSET,
            Parameter {
                shape: Integer(1, 24),
                ..LIMIT
            },
            arg(
                "modelRevision",
                "model-revision",
                ModelRevision,
                false,
                "Two decimal strings returned by the previous page"
            )
        ]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "calls",
        "ui_calls",
        "List recent XR handlers, newest first.",
        [SESSION, GENERATION, LIMIT]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "stack",
        "ui_stack",
        "Read a retained call and its parent chain.",
        [SESSION, GENERATION, FRAME]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "wait",
        "ui_wait",
        "Wait for a property value or row count. On timeout, returns matched=false and timedOut=true.",
        [
            SESSION,
            Parameter {
                required: false,
                ..NODE
            },
            PROP,
            GENERATION,
            arg(
                "field",
                "field",
                Enum(&["value", "count"]),
                false,
                "Compare value or count"
            ),
            arg(
                "equals",
                "equals",
                Scalar,
                true,
                "Expected scalar JSON value"
            ),
            arg(
                "timeoutMs",
                "timeout-ms",
                Integer(1, 10000),
                false,
                "Timeout in milliseconds, default 2000"
            )
        ]
    ),
    operation!(
        Live,
        Read,
        "ui",
        "recording",
        "ui_recording",
        "Read the opt-in recording of named UI actions.",
        [SESSION]
    ),
    operation!(
        Live,
        Read,
        "profile",
        "summary",
        "profile_summary",
        "Summarize the current generation's retained CPU samples, GPU timing and matched presentation feedback.",
        [SESSION, GENERATION]
    ),
    operation!(
        Live,
        Read,
        "profile",
        "read",
        "profile_read",
        "Read existing update decisions, submitted frames and actual presentation feedback. No capture is started.",
        [
            SESSION,
            LIMIT,
            Parameter {
                required: false,
                shape: Integer(0, N),
                ..FRAME
            },
            arg("element", "element", Text, false, "Filter by element"),
            arg("component", "component", Text, false, "Filter by component"),
            arg(
                "inputProperty",
                "input-property",
                Text,
                false,
                "Filter by exact render input"
            )
        ]
    ),
    operation!(
        Live,
        Control,
        "ui",
        "click",
        "ui_click",
        "Click one unique named button in an explicitly controlled Live session.",
        [SESSION, EPOCH, REQUIRE_GEN, ID]
    ),
    operation!(
        Live,
        Control,
        "ui",
        "fill",
        "ui_fill",
        "Fill a named input in an explicitly controlled Live session.",
        [
            SESSION,
            EPOCH,
            REQUIRE_GEN,
            ID,
            arg("text", "text", Input, true, "Text up to 2048 UTF-8 bytes")
        ]
    ),
    operation!(
        Studio,
        Read,
        "game",
        "inspect",
        "game_inspect",
        "Read runtime objects at an observed tick. Pin worldId and expectedTick to detect stale pages.",
        [
            SESSION,
            OFFSET,
            LIMIT,
            arg(
                "worldId",
                "world",
                Text,
                false,
                "World from the previous page"
            ),
            arg(
                "expectedTick",
                "tick",
                Text,
                false,
                "Tick from the previous page"
            )
        ]
    ),
    operation!(
        Studio,
        Read,
        "studio",
        "selection",
        "studio_selection",
        "Read the current selection, document and revision without changing editor focus.",
        [SESSION]
    ),
    operation!(
        Studio,
        Read,
        "scene",
        "describe",
        "scene_describe",
        "Inspect the current Studio draft, including unsaved changes.",
        [
            SESSION,
            OFFSET,
            LIMIT,
            Parameter {
                required: false,
                ..DOC
            },
            Parameter {
                required: false,
                ..REV
            }
        ]
    ),
    operation!(
        Studio,
        Edit,
        "scene",
        "translate-preview",
        "scene_translate_preview",
        "Preview a world-space translation of the exact current 3D selection. Requires Studio approval before apply.",
        [
            SESSION,
            EPOCH,
            DOC,
            REV,
            arg(
                "selectionToken",
                "selection",
                Text,
                true,
                "Token for the current selection"
            ),
            arg(
                "ids",
                "ids",
                Ids,
                true,
                "Ordered selected IDs, comma-separated on CLI"
            ),
            arg(
                "space",
                "space",
                Enum(&["world"]),
                true,
                "Use world coordinates"
            ),
            arg(
                "delta",
                "delta",
                Vector,
                true,
                "Displacement in scene units as X,Y,Z"
            )
        ]
    ),
    operation!(
        Studio,
        Edit,
        "scene",
        "plan-status",
        "scene_plan_status",
        "Check approval of your current translation preview without applying it.",
        [
            SESSION,
            EPOCH,
            arg("planId", "plan", Text, true, "Immutable plan ID")
        ]
    ),
    operation!(
        Studio,
        Edit,
        "scene",
        "apply",
        "scene_apply",
        "Commit a previously approved translation to the draft as one undo step. Does not save.",
        [
            SESSION,
            EPOCH,
            REV,
            KEY,
            arg("planId", "plan", Text, true, "Immutable plan ID")
        ]
    ),
    operation!(
        Studio,
        Edit,
        "scene",
        "undo",
        "scene_undo",
        "Undo only the caller's own latest transaction at the top of the scene history.",
        [
            SESSION,
            EPOCH,
            DOC,
            REV,
            KEY,
            arg(
                "transactionId",
                "transaction",
                Text,
                true,
                "Committed transaction ID"
            )
        ]
    ),
    operation!(
        Studio,
        Edit,
        "transaction",
        "status",
        "transaction_status",
        "Check the outcome of a previous edit without resending it.",
        [SESSION, EPOCH, KEY]
    ),
    operation!(
        Tasks,
        Execute,
        "test",
        "list",
        "test_list",
        "List the case IDs explicitly registered for this workspace.",
        []
    ),
    operation!(
        Tasks,
        Execute,
        "test",
        "run",
        "test_run",
        "Run a registered .xrtest with xrackc in a temporary working directory.",
        [CASE, ASYNC]
    ),
    operation!(
        Tasks,
        Execute,
        "game",
        "step",
        "game_step",
        "Advance a clean Studio trial from its starting state and verify a replay. Does not control the user's game.",
        [CASE, STEPS, ASYNC]
    ),
    operation!(
        Tasks,
        Execute,
        "game",
        "replay",
        "game_replay",
        "Run registered input batches and verify the saved trial against a fresh world.",
        [CASE, STEPS, ASYNC]
    ),
    operation!(
        Tasks,
        Execute,
        "assets",
        "validate",
        "assets_validate",
        "Check an approved XR entry with the compiler or stream-decode a registered WAV directory. No audio output.",
        [CASE, ASYNC]
    ),
    operation!(
        Tasks,
        Execute,
        "release",
        "verify",
        "release_verify",
        "Check the installed data against a registered Cook index and optionally compare the previous index.",
        [CASE, ASYNC]
    ),
    operation!(
        Tasks,
        Execute,
        "project",
        "preflight",
        "project_preflight",
        "Validate a registered Studio project in temporary staging without publishing.",
        [CASE, STEPS, ASYNC]
    ),
    operation!(
        Tasks,
        Execute,
        "scene",
        "snapshot",
        "scene_snapshot",
        "Render an isolated Studio project view to a bounded PNG.",
        [
            CASE,
            TICKS,
            ASYNC,
            arg(
                "view",
                "view",
                Enum(&["play", "scene", "flat", "dialogue", "content"]),
                false,
                "View to render"
            )
        ]
    ),
    operation!(
        Tasks,
        Execute,
        "job",
        "status",
        "job_status",
        "Read a queued or completed job from this MCP process.",
        [JOB]
    ),
    operation!(
        Tasks,
        Execute,
        "job",
        "cancel",
        "job_cancel",
        "Cancel a job owned by this MCP process.",
        [JOB]
    ),
];
