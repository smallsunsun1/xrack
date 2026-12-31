//! Opt-in local DevTools endpoint. Rendering and input stay on the UI thread.
use crate::{
    ReloadableInstance, live::EditorSources, live_inspect::snapshot, live_query::run_query,
};
use serde_json::json;
use std::{
    env, io,
    path::{Path, PathBuf},
    sync::mpsc,
};
use xrack_devtools_bridge::{Call, Fault, Reply, Server, inspect};
use xrack_runtime::WeakComponent;

fn request(
    root: &Path,
    call: Call,
    ui: &WeakComponent<ReloadableInstance>,
    editor: &EditorSources,
) -> Reply {
    let state = if inspect::UI_THREAD_QUERIES.contains(&call.op.as_str())
        || inspect::INPUTS.contains(&call.op.as_str())
    {
        let args = inspect::query(&call.op, &call.args)?;
        let query = serde_json::from_value(args)
            .map_err(|_| Fault::new("INVALID_ARGUMENT", "Invalid Live query"))?;
        call.check_deadline()?;
        run_query(query, ui, editor)
    } else {
        let (tx, rx) = mpsc::sync_channel(1);
        let sources = editor.clone();
        let until = call.deadline;
        let spatial = call.op == "ui.spatial@1";
        ui.upgrade_in_event_loop(move |ui| {
            if std::time::Instant::now() < until {
                let state = if spatial {
                    crate::live_inspect::spatial_snapshot(&ui)
                } else {
                    snapshot(&ui, sources.source_versions())
                };
                let _ = tx.send(state);
            }
        })
        .map_err(|e| Fault::new("BUSY", e.to_string()))?;
        let mut state = rx
            .recv_timeout(until.saturating_duration_since(std::time::Instant::now()))
            .map_err(|_| Fault::new("DEADLINE_EXCEEDED", "No reply from the UI thread"))?;
        if let Some(error) = editor.last_diagnostic() {
            state["reloadDiagnostic"] = json!(error.chars().take(4096).collect::<String>());
        }
        state
    };
    inspect::project(root, &call.op, &call.args, state)
}

pub(crate) fn open(
    name: &str,
    source: &Path,
    ui: WeakComponent<ReloadableInstance>,
    editor: EditorSources,
) -> io::Result<Option<Server>> {
    let Some(root) = env::var_os("XRACK_DEVTOOLS_PROJECT") else {
        return Ok(None);
    };
    let root = PathBuf::from(root).canonicalize()?;
    if !source.starts_with(&root) {
        return Err(io::Error::other(
            "Live source is outside XRACK_DEVTOOLS_PROJECT",
        ));
    }
    let enabled = |key| env::var_os(key).is_some_and(|v| v == "1");
    let mut ops = inspect::SNAPSHOT_QUERIES.to_vec();
    ops.extend_from_slice(inspect::UI_THREAD_QUERIES);
    if enabled("XRACK_CONTROL_UI") {
        ops.extend_from_slice(inspect::INPUTS);
    }
    if enabled("XRACK_PROFILE_UI") {
        ops.push("profile.read@1");
        ops.push("profile.summary@1");
    }
    if enabled("XRACK_RECORD_UI") {
        ops.push("ui.recording@1");
    }
    let project = root.clone();
    let server = Server::start(&root, "live.ui", name, &ops, move |call| {
        request(&project, call, &ui, &editor)
    })?;
    eprintln!("XRack DevTools Live session {}", server.info.session_id);
    Ok(Some(server))
}
