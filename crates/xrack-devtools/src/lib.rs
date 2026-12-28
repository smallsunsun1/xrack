//! Workspace-scoped XRack operations. The transport cannot choose a new workspace.
#![deny(clippy::unwrap_used, clippy::expect_used)]

mod language;
mod reference;
mod sessions;
mod tasks;
mod workspace;
pub use workspace::Workspace;

use serde_json::{Value, json};

mod catalog;
use catalog::CHECK;
pub use catalog::{Access, Descriptor, OPERATIONS, Operation, Parameter, Permission};
use xrack_devtools_bridge::Fault;

impl From<Fault> for Failure {
    fn from(f: Fault) -> Self {
        let exit = match f.code.as_str() {
            "INVALID_ARGUMENT" => 2,
            "NOT_FOUND" | "SESSION_GONE" | "CAPABILITY_MISSING" | "NOT_CAPTURED"
            | "AMBIGUOUS_TARGET" | "LIMIT_EXCEEDED" => 3,
            "DENIED" | "APPROVAL_REQUIRED" | "APPROVAL_DENIED" => 4,
            "REVISION_CONFLICT" | "HISTORY_DIVERGED" | "CURSOR_STALE" | "PLAN_EXPIRED"
            | "KEY_REUSED" | "EDITOR_BUSY" | "BUSY" => 5,
            "DEADLINE_EXCEEDED" | "CANCELLED" | "OUTCOME_UNKNOWN" => 6,
            _ => 7,
        };
        Self {
            code: f.code,
            message: f.message,
            details: f.details,
            exit,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub code: String,
    pub details: Value,
    pub message: String,
    pub exit: u8,
}

impl Failure {
    fn new(code: &'static str, message: impl Into<String>, exit: u8) -> Self {
        Self {
            code: code.into(),
            details: json!({}),
            message: message.into(),
            exit,
        }
    }
    fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_ARGUMENT", message, 2)
    }
    fn denied() -> Self {
        Self::new(
            "DENIED",
            "Source is outside the workspace or is not a regular local XR file",
            4,
        )
    }
    fn io(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => {
                Self::new("NOT_FOUND", "Workspace or source not found", 3)
            }
            std::io::ErrorKind::PermissionDenied => Self::denied(),
            _ => Self::new("READ_FAILED", err.to_string(), 7),
        }
    }
}

pub struct Outcome {
    pub value: Value,
    pub exit: u8,
}

impl Workspace {
    /// Studio checks the saved entry only. It never substitutes a draft or starts a host.
    pub fn check_source(&self, entry: &str, request_id: &str) -> Outcome {
        self.execute(&CHECK, &json!({"entry":entry,"source":"disk"}), request_id)
    }

    pub fn execute(&self, descriptor: &Descriptor, args: &Value, request_id: &str) -> Outcome {
        self.execute_cancellable(
            descriptor,
            args,
            request_id,
            &std::sync::atomic::AtomicBool::new(false),
        )
    }

    pub fn execute_cancellable(
        &self,
        descriptor: &Descriptor,
        args: &Value,
        request_id: &str,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Outcome {
        let op = descriptor.op;
        let kind = match op {
            Operation::Component | Operation::Components => "builtin",
            Operation::Session | Operation::Sessions => "live.discovery",
            Operation::Live => "live.ui",
            Operation::Studio => "studio",
            Operation::Tasks => "task",
            _ => "disk",
        };
        let mut source = json!({"kind":kind,"workspaceId":self.id()});
        let string = |key: &str| {
            args[key]
                .as_str()
                .ok_or_else(|| Failure::invalid(format!("Missing {key}")))
        };
        let result = descriptor.validate(args).and_then(|()| {
            if !self.enabled(descriptor) {
                return Err(Failure::new(
                    "DENIED",
                    "Operation is disabled for this client",
                    4,
                ));
            }
            match op {
                Operation::Project => Ok(self.describe()),
                Operation::Components => Ok(language::components(args)),
                Operation::Component => {
                    language::component(string("component")?, args["member"].as_str())
                }
                Operation::Check
                | Operation::Symbols
                | Operation::Definition
                | Operation::References => {
                    language::analyze(self, op, args, string("entry")?, &mut source)
                }
                Operation::Sessions => sessions::list(self),
                Operation::Session => sessions::describe(self, string("sessionId")?),
                Operation::Tasks => self
                    .tasks
                    .as_ref()
                    .ok_or_else(|| Failure::new("DENIED", "No task registry is configured", 4))?
                    .call(self, descriptor, args, cancelled),
                Operation::Live | Operation::Studio => {
                    sessions::invoke(self, descriptor, args, &mut source, cancelled)
                }
            }
        });
        let mut value = json!({"op":descriptor.id(),"requestId":request_id,"source":source,"ok":result.is_ok()});
        let exit = match result {
            Ok(data) => {
                let failed = data.get("passed") == Some(&Value::Bool(false));
                value["data"] = data;
                u8::from(failed)
            }
            Err(e) => {
                let retry = match (e.code.as_str(), e.exit) {
                    ("APPROVAL_REQUIRED", _) => "approve_in_studio",
                    ("HISTORY_DIVERGED" | "KEY_REUSED" | "LIMIT_EXCEEDED", _) => "never",
                    ("DEADLINE_EXCEEDED", _) if descriptor.read_only() => "refresh",
                    (_, 3) => "refresh",
                    (_, 5) => "refresh_and_preview",
                    (_, 6) => "check_status",
                    _ => "never",
                };
                value["error"] =
                    json!({"code":e.code,"message":e.message,"retry":retry,"details":e.details});
                e.exit
            }
        };
        Outcome { value, exit }
    }
}

#[cfg(test)]
mod tests;
