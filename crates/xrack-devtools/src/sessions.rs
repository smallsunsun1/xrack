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
                .filter(|op| *op != "ui.model.read@1" || has_queries)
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
        bridge::read_legacy(&ws.root, &source, id, op, args)
    }
}

use crate::Descriptor;
use std::time::{Duration, Instant};
use xrack_devtools_bridge as bridge;

pub fn list(workspace: &Workspace) -> Result<Value, Failure> {
    let entries = bridge::discover(&workspace.root).map_err(Failure::io)?;
    let sessions: Vec<_> = entries.into_iter().map(|item| json!(item)).collect();
    #[cfg(unix)]
    let sessions: Vec<_> = sessions
        .into_iter()
        .chain(live::discover(workspace)?)
        .collect();
    if sessions.len() > 128 {
        return Err(Failure::new(
            "LIMIT_EXCEEDED",
            "Too many development sessions",
            3,
        ));
    }
    Ok(json!({"available":true,"sessions":sessions}))
}

pub fn describe(workspace: &Workspace, id: &str) -> Result<Value, Failure> {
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
    bridge::request(
        &workspace.root,
        id,
        None,
        &workspace.caller,
        "session.describe@1",
        json!({}),
    )
    .map_err(Into::into)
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
    let session = describe(ws, id)?;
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
    source["sessionId"] = json!(id);
    source["epoch"] = json!(epoch);
    source["kind"] = session["kind"].clone();
    let op = d.id();
    let mut input = args.clone();
    if let Some(object) = input.as_object_mut() {
        object.remove("sessionId");
        object.remove("epoch");
    }
    let deadline =
        Instant::now() + Duration::from_millis(args["timeoutMs"].as_u64().unwrap_or(2000));
    loop {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Failure::new("CANCELLED", "Request cancelled", 6));
        }
        let request = || bridge::request(&ws.root, id, Some(epoch), &ws.caller, &op, input.clone());
        #[cfg(unix)]
        let reply = if session["protocol"] == "live-v1" {
            live::request(ws, &session, id, &op, &input)
        } else {
            request()
        };
        #[cfg(not(unix))]
        let reply = request();
        let result = match reply {
            Ok(value) => value,
            Err(e)
                if !d.read_only()
                    && matches!(e.code.as_str(), "SESSION_GONE" | "DEADLINE_EXCEEDED") =>
            {
                return Err(Failure::new(
                    "OUTCOME_UNKNOWN",
                    "The host did not acknowledge the action. Check its state before retrying.",
                    6,
                ));
            }
            Err(e) => return Err(e.into()),
        };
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
        if op != "ui.wait@1" || result["matched"] == true || Instant::now() >= deadline {
            return Ok(result);
        }
        std::thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(80)),
        );
    }
}
