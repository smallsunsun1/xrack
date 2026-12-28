//! Read the Studio-owned projection of an independent host. Never touch the
//! player's stdio, request a frame, or replace the user's inspector subscription.
use super::{ConnectedPlayer, Workspace};
use serde_json::json;
use std::{cell::RefCell, io, path::PathBuf, rc::Rc, sync::mpsc, time::Instant};
use xrack_devtools_bridge::{Call, Fault, Reply, Server};
use xrack_runtime::{ComponentLifetime, WeakComponent};

pub(super) struct Owner {
    lifetime: ComponentLifetime,
    state: Rc<RefCell<Workspace>>,
}

pub(super) fn listen(
    ui: &ConnectedPlayer,
    state: &Rc<RefCell<Workspace>>,
) -> io::Result<Option<(Server, Rc<Owner>)>> {
    let Some(root) = std::env::var_os("XRACK_DEVTOOLS_PROJECT") else {
        return Ok(None);
    };
    let root = PathBuf::from(root).canonicalize()?;
    if !state
        .borrow()
        .document
        .path
        .canonicalize()?
        .starts_with(&root)
    {
        return Ok(None);
    }
    let project = root.clone();
    let owner = Rc::new(Owner {
        lifetime: ComponentLifetime::default(),
        state: state.clone(),
    });
    let weak = WeakComponent::new(&owner, &owner.lifetime, std::convert::identity);
    let window = ui.as_weak();
    let ops = ["studio.selection@1", "scene.describe@1", "game.inspect@1"];
    let server = Server::start(
        &root,
        "studio.connected",
        &state.borrow().document.game,
        &ops,
        move |call| {
            let (tx, rx) = mpsc::sync_channel(1);
            let target = window.clone();
            let workspace = project.clone();
            let deadline = call.deadline;
            weak.upgrade_in_event_loop(move |owner| {
                let result = target
                    .upgrade()
                    .ok_or_else(|| Fault::new("SESSION_GONE", "Window closed"))
                    .and_then(|ui| inspect(owner.state.as_ref(), &ui, &workspace, &call));
                let _ = tx.send(result);
            })
            .map_err(|e| Fault::new("BUSY", e.to_string()))?;
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|_| {
                    Fault::new(
                        "DEADLINE_EXCEEDED",
                        "No response from the Studio owner thread",
                    )
                })?
        },
    )?;
    Ok(Some((server, owner)))
}

fn inspect(
    state: &RefCell<Workspace>,
    ui: &ConnectedPlayer,
    workspace: &std::path::Path,
    call: &Call,
) -> Reply {
    call.check_deadline()?;
    let state = state
        .try_borrow()
        .map_err(|_| Fault::new("BUSY", "Editor is busy"))?;
    if state.client.is_none()
        || state.reconnecting.is_some()
        || state.changing.is_some()
        || !state
            .document
            .path
            .canonicalize()
            .is_ok_and(|file| file.starts_with(workspace))
    {
        return Err(Fault::new(
            "SESSION_GONE",
            "Connection changed. Refresh the session.",
        ));
    }
    let tick = ui.get_tick().to_string();
    if call
        .args
        .get("expectedTick")
        .is_some_and(|expected| expected != &tick)
    {
        return Err(Fault::new("CURSOR_STALE", "The connected playhead moved"));
    }
    let mut data = state.outliner.devtools(call)?;
    data["tick"] = json!(tick);
    data["paused"] = json!(ui.get_paused());
    data["pending"] = json!(state.pending.is_some() || !state.commands.is_empty());
    data["level"] = json!(state.document.level);
    if call.op == "game.inspect@1"
        && let Some(page) = &state.panel.active
        && page.target.world == state.outliner.world
    {
        let fields: Vec<_> = page.fields.iter().map(|field| &field.path).collect();
        data["inspector"] = json!({
            "object": page.target.object.to_string(), "component": page.target.component,
            "version": page.target.version, "revision": page.revision.to_string(),
            "offset": page.offset, "total": page.total, "fields": fields,
        });
    }
    Ok(data)
}
