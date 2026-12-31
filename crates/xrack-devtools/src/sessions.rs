use crate::{Failure, Workspace};
use serde_json::{Value, json};

#[cfg(unix)]
mod live {
    use super::*;
    use serde::Deserialize;
    use std::{
        fs,
        io::Read,
        os::unix::fs::{FileTypeExt, MetadataExt},
        path::PathBuf,
    };

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Descriptor {
        version: u32,
        pid: u32,
        component: String,
        source: Option<PathBuf>,
        socket: PathBuf,
        query_socket: Option<PathBuf>,
    }

    // A descriptor is a discovery hint, never authorization to send a command.
    fn read(entry: fs::DirEntry, workspace: &Workspace) -> Option<Value> {
        let name = entry.file_name().into_string().ok()?;
        let id = name.strip_suffix(".json")?;
        let (pid, stamp) = id.split_once('-')?;
        let pid = pid.parse::<i32>().ok()?;
        if pid <= 0
            || stamp.is_empty()
            || stamp.len() > 32
            || !stamp.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        // SAFETY: geteuid has no arguments. Signal zero only checks process existence.
        let uid = unsafe { libc::geteuid() };
        let file = entry.metadata().ok()?;
        if !file.is_file() || file.uid() != uid || file.mode() & 0o022 != 0 || file.len() > 8192 {
            return None;
        }
        let mut bytes = Vec::new();
        fs::File::open(entry.path())
            .ok()?
            .take(8193)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 8192 {
            return None;
        }
        let app: Descriptor = serde_json::from_slice(&bytes).ok()?;
        if app.version != 1
            || app.pid != pid as u32
            || !app.socket.is_absolute()
            || app.component.len() > 256
            || app.component.contains(char::is_control)
        {
            return None;
        }
        let parent = app.socket.parent()?;
        if app.socket != parent.join("s") || parent.file_name()?.to_str()? != format!("xra-{id}") {
            return None;
        }
        let meta = parent.symlink_metadata().ok()?;
        let socket = app.socket.symlink_metadata().ok()?;
        if !meta.is_dir()
            || meta.uid() != uid
            || meta.mode() & 0o077 != 0
            || !socket.file_type().is_socket()
            || socket.uid() != uid
            || unsafe { libc::kill(pid, 0) } != 0
        {
            return None;
        }
        let query = parent.join("q");
        let has_queries = app.query_socket.as_ref() == Some(&query)
            && query
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_socket() && m.uid() == uid);
        let mut info = json!({"sessionId":id,"epoch":stamp,"kind":"live.ui","pid":pid,"component":app.component,
            "protocol":"live-v1","modelQueries":has_queries,"discoveryOnly":true, "capabilities":[]});
        if parent == std::env::temp_dir().join(format!("xra-{id}"))
            && let Some(source) = app.source
            && let Ok(path) = workspace.relative(&source)
            && workspace
                .source(&workspace.root, &path)
                .is_ok_and(|p| p == source)
        {
            let mut ops: Vec<_> = super::bridge::inspect::QUERIES
                .iter()
                .copied()
                .filter(|op| !matches!(*op, "ui.model.read@1" | "ui.text@1") || has_queries)
                .collect();
            ops.extend(["profile.read@1", "profile.summary@1", "ui.recording@1"]);
            info["entry"] = json!(path);
            info["capabilities"] = json!(ops);
            info["discoveryOnly"] = json!(false);
        }
        Some(info)
    }

    pub(super) fn discover(workspace: &Workspace) -> Result<Vec<Value>, Failure> {
        let dir = workspace.root.join(".xrack-live");
        match dir.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(Failure::io(e)),
            Ok(meta) if !meta.is_dir() => return Err(Failure::denied()),
            _ => {}
        }
        let mut result = Vec::new();
        for (i, entry) in fs::read_dir(dir).map_err(Failure::io)?.enumerate() {
            if i >= 1024 || result.len() >= 128 {
                return Err(Failure::new(
                    "LIMIT_EXCEEDED",
                    "Too many Live descriptors",
                    3,
                ));
            }
            if let Some(value) = entry.ok().and_then(|e| read(e, workspace)) {
                result.push(value);
            }
        }
        result.sort_by(|a, b| a["sessionId"].as_str().cmp(&b["sessionId"].as_str()));
        Ok(result)
    }

    pub(super) fn request(
        ws: &Workspace,
        session: &Value,
        id: &str,
        op: &str,
        args: &Value,
        deadline: Option<std::time::Instant>,
    ) -> super::bridge::Reply {
        use super::bridge::{self, Fault};
        if !session["capabilities"]
            .as_array()
            .is_some_and(|ops| ops.iter().any(|s| s == op))
        {
            return Err(Fault::new(
                "CAPABILITY_MISSING",
                "This legacy session does not offer this operation",
            ));
        }
        let source = session["entry"]
            .as_str()
            .and_then(|s| ws.source(&ws.root, s).ok())
            .ok_or_else(|| Fault::new("SESSION_GONE", "Legacy session source changed"))?;
        bridge::read_legacy_until(&ws.root, &source, id, op, args, deadline)
    }
}

use crate::{Descriptor, Operation};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use xrack_devtools_bridge as bridge;

// A Studio or Live host can accept several clients with different grants.
// Project only the available session operations. Actual calls still pass
// through both workspace authorization and the host's own checks.
fn restrict_sessions<'a>(ws: &Workspace, entries: impl IntoIterator<Item = &'a mut Value>) {
    let allowed: BTreeSet<_> = ws
        .operations()
        .filter(|d| {
            matches!(
                d.op,
                Operation::Session | Operation::Live | Operation::Studio
            )
        })
        .map(Descriptor::id)
        .collect();
    for session in entries {
        if let Some(list) = session
            .get_mut("capabilities")
            .and_then(Value::as_array_mut)
        {
            list.retain(|op| op.as_str().is_some_and(|name| allowed.contains(name)));
        }
    }
}

pub fn list(workspace: &Workspace) -> Result<Value, Failure> {
    let entries = bridge::discover(&workspace.root).map_err(Failure::io)?;
    let mut sessions: Vec<_> = entries.into_iter().map(|item| json!(item)).collect();
    #[cfg(unix)]
    sessions.extend(live::discover(workspace)?);
    if sessions.len() > 128 {
        return Err(Failure::new(
            "LIMIT_EXCEEDED",
            "Too many development sessions",
            3,
        ));
    }
    restrict_sessions(workspace, &mut sessions);
    Ok(json!({"available":true,"sessions":sessions}))
}

pub fn describe(workspace: &Workspace, id: &str) -> Result<Value, Failure> {
    let mut session = lookup(workspace, id, None)?;
    restrict_sessions(workspace, std::iter::once(&mut session));
    Ok(session)
}

fn lookup(workspace: &Workspace, id: &str, deadline: Option<Instant>) -> Result<Value, Failure> {
    #[cfg(unix)]
    if id.contains('-') {
        return live::discover(workspace)?
            .into_iter()
            .find(|s| s["sessionId"] == id)
            .ok_or_else(|| {
                Failure::new(
                    "SESSION_GONE",
                    "No matching Live session in this workspace",
                    3,
                )
            });
    }
    let description = bridge::request_until(
        &workspace.root,
        id,
        None,
        &workspace.caller,
        "session.describe@1",
        json!({}),
        deadline,
    )
    .map_err(Failure::from)?;
    if description["sessionId"] != id
        || description["workspaceId"] != workspace.id()
        || !description["capabilities"].is_array()
        || !description["epoch"].is_string()
    {
        return Err(Failure::new(
            "PROTOCOL_MISMATCH",
            "Inconsistent local session description",
            7,
        ));
    }
    Ok(description)
}

fn unconfirmed() -> Failure {
    Failure::new(
        "OUTCOME_UNKNOWN",
        "The host did not acknowledge the action. Check its state before retrying.",
        6,
    )
}

// A successful transport response is not sufficient evidence that the
// requested action was applied. Check its receipt against this request.
fn valid_reply(op: &str, args: &Value, result: &Value) -> bool {
    match op {
        "ui.wait@1" => result["matched"].is_boolean(),
        "ui.text@1" => {
            result["nodeKey"] == args["nodeKey"]
                && result["generation"].as_u64().is_some()
                && result["snapshotId"].as_str().is_some_and(|s| !s.is_empty())
                && result["offset"].as_u64() == Some(args["offset"].as_u64().unwrap_or(0))
                && result["items"]
                    .as_array()
                    .is_some_and(|rows| rows.len() as u64 <= args["limit"].as_u64().unwrap_or(12))
                && result["layout"].is_object()
                && result["input"].is_object()
                && result["format"].is_object()
        }
        "ui.click@1" | "ui.fill@1" => {
            result["applied"] == true && result["generation"] == args["generation"]
        }
        "scene.apply@1" | "scene.undo@1" | "transaction.status@1" => {
            result["operationKey"] == args["operationKey"]
                && result["transactionId"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty())
        }
        _ => result.is_object(),
    }
}

pub fn invoke(
    ws: &Workspace,
    d: &Descriptor,
    args: &Value,
    source: &mut Value,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Value, Failure> {
    let id = args["sessionId"]
        .as_str()
        .ok_or_else(|| Failure::invalid("Missing sessionId"))?;
    let op = d.id();
    let deadline = (op == "ui.wait@1").then(|| {
        Instant::now() + Duration::from_millis(args["timeoutMs"].as_u64().unwrap_or(2000))
    });
    let expired = || deadline.is_some_and(|until| Instant::now() >= until);
    let timed_out = || json!({"matched":false, "timedOut":true});
    source["sessionId"] = json!(id);
    let session = match lookup(ws, id, deadline) {
        Err(e) if e.code == "DEADLINE_EXCEEDED" && expired() => return Ok(timed_out()),
        result => result?,
    };
    if session["discoveryOnly"] == true {
        return Err(Failure::new(
            "CAPABILITY_MISSING",
            "Use the legacy Live MCP or start this host with XRACK_DEVTOOLS_PROJECT",
            3,
        ));
    }
    let epoch = session["epoch"]
        .as_str()
        .ok_or_else(|| Failure::invalid("Missing host epoch"))?;
    if args.get("epoch").is_some_and(|v| v != epoch) {
        return Err(Failure::new(
            "SESSION_GONE",
            "Session generation changed",
            3,
        ));
    }
    source["epoch"] = json!(epoch);
    source["kind"] = session["kind"].clone();
    let mut input = args.clone();
    if let Some(object) = input.as_object_mut() {
        object.remove("sessionId");
        object.remove("epoch");
    }
    loop {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Failure::new("CANCELLED", "Request cancelled", 6));
        }
        if expired() {
            return Ok(timed_out());
        }
        let request = || {
            bridge::request_until(
                &ws.root,
                id,
                Some(epoch),
                &ws.caller,
                &op,
                input.clone(),
                deadline,
            )
        };
        #[cfg(unix)]
        let reply = if session["protocol"] == "live-v1" {
            live::request(ws, &session, id, &op, &input, deadline)
        } else {
            request()
        };
        #[cfg(not(unix))]
        let reply = request();
        let mut result = match reply {
            Ok(_) if expired() => return Ok(timed_out()),
            Ok(value) if !valid_reply(&op, &input, &value) => {
                if !d.read_only() {
                    return Err(unconfirmed());
                }
                return Err(Failure::new(
                    "PROTOCOL_MISMATCH",
                    "Invalid local session reply",
                    7,
                ));
            }
            Ok(value) => value,
            Err(e) if e.code == "DEADLINE_EXCEEDED" && expired() => return Ok(timed_out()),
            Err(e)
                if !d.read_only()
                    && matches!(e.code.as_str(), "SESSION_GONE" | "DEADLINE_EXCEEDED") =>
            {
                return Err(unconfirmed());
            }
            Err(e) => return Err(e.into()),
        };
        if d.op == Operation::Studio && result["editable"] == true {
            result["editable"] = json!(
                ws.access.edit
                    && session["capabilities"].as_array().is_some_and(|ops| [
                        "scene.translate.preview@1",
                        "scene.apply@1"
                    ]
                    .iter()
                    .all(|name| ops.iter().any(|op| op == *name)))
            );
        }
        for field in [
            "generation",
            "snapshotId",
            "documentId",
            "revision",
            "worldId",
            "tick",
        ] {
            if let Some(v) = result.get(field) {
                source[field] = v.clone();
            }
        }
        let Some(deadline) = deadline else {
            return Ok(result);
        };
        if result["matched"] == true {
            result["timedOut"] = json!(false);
            return Ok(result);
        }
        std::thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(80)),
        );
        if expired() {
            result["timedOut"] = json!(true);
            return Ok(result);
        }
    }
}
