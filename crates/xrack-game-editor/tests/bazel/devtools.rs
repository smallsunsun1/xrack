//! The same in-memory Studio draft is observed from another thread via the local IPC.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};
use xrack_devtools_bridge::{Reply, discover, request};
use xrack_game::{map::WorldMap, scene::SceneTransform};
use xrack_runtime::{EventLoopError, EventLoopRegistration};

type Events = mpsc::Receiver<Box<dyn FnOnce() + Send>>;

fn review_choice(node: &xrack_runtime::Node, labels: &[&str]) -> Option<Vec<usize>> {
    if !node.is_visible() {
        return None;
    }
    if node
        .text("accessible-name")
        .is_some_and(|text| labels.contains(&text))
    {
        return Some(Vec::new());
    }
    node.materialized_children().find_map(|(slot, child)| {
        let mut path = review_choice(child, labels)?;
        path.insert(0, slot);
        Some(path)
    })
}

fn on_client_thread<T: Send>(rx: &Events, run: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|threads| {
        let handle = threads.spawn(run);
        while !handle.is_finished() {
            if let Ok(job) = rx.recv_timeout(Duration::from_millis(10)) {
                job();
            }
        }
        match handle.join() {
            Ok(value) => value,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

// Each MCP call launches a new process so even the receipt lookup crosses a
// disconnect. Only the fixture user can answer the approval prompt.
fn adapter_roundtrip(
    rx: &Events,
    root: &Path,
    info: &xrack_devtools_bridge::Info,
    mut decide: impl FnMut(i64),
) -> Result<(), Box<dyn std::error::Error>> {
    let cli = PathBuf::from(std::env::var_os("XRACK_DEV_CLI").ok_or("missing CLI runfile")?)
        .canonicalize()?;
    let mcp = PathBuf::from(std::env::var_os("XRACK_DEV_MCP").ok_or("missing MCP runfile")?)
        .canonicalize()?;
    let private = tempfile::tempdir()?;
    let identity = private.path().join("client.json");
    let terminal = |args: &[&str]| {
        on_client_thread(rx, || -> std::io::Result<Value> {
            let out = Command::new(&cli)
                .arg("--workspace")
                .arg(root)
                .args(["--json", "--allow-edit"])
                .args(args)
                .output()?;
            assert!(
                out.status.success(),
                "CLI failed: {}",
                String::from_utf8_lossy(&out.stdout)
            );
            Ok(serde_json::from_slice::<Value>(&out.stdout)?["data"].clone())
        })
    };
    let tool = |name: &str, mut args: Value| {
        on_client_thread(rx, || -> std::io::Result<Value> {
            args["sessionId"] = json!(info.session_id);
            args["epoch"] = json!(info.epoch);
            let mut child = Command::new(&mcp)
                .arg("--workspace")
                .arg(root)
                .args(["--allow-edit", "--client-state"])
                .arg(&identity)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":format!("xrack_{name}"),"arguments":args,
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{}}}});
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| std::io::Error::other("missing MCP stdin"))?;
            writeln!(stdin, "{request}")?;
            drop(stdin);
            let out = child.wait_with_output()?;
            assert!(out.status.success());
            let reply: Value = serde_json::from_slice(&out.stdout)?;
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            Ok(reply["result"]["structuredContent"]["data"].clone())
        })
    };
    let selection = || terminal(&["studio", "selection", "--session", &info.session_id]);
    let first = selection()?;
    let text = |key: &str| {
        first[key]
            .as_str()
            .ok_or_else(|| format!("missing selection field {key}"))
    };
    let cli_plan = terminal(&[
        "scene",
        "translate-preview",
        "--session",
        &info.session_id,
        "--epoch",
        &info.epoch,
        "--document",
        text("documentId")?,
        "--revision",
        text("revision")?,
        "--selection",
        text("selectionToken")?,
        "--ids",
        "1",
        "--space",
        "world",
        "--delta",
        "0.25,0,0",
    ])?;
    decide(2);
    let preview = tool(
        "scene_translate_preview",
        json!({"ids":first["ids"],"selectionToken":first["selectionToken"],
        "documentId":first["documentId"],"expectedRevision":first["revision"],"delta":[0.25,0,0],"space":"world"}),
    )?;
    assert_eq!(preview["changes"], cli_plan["changes"]);
    assert_eq!(selection()?, first);
    decide(1);
    let pending = tool("scene_plan_status", json!({"planId":preview["planId"]}))?;
    assert_eq!(pending["approval"], "approved");
    let args = json!({"planId":preview["planId"],"operationKey":"apply-once","expectedRevision":first["revision"]});
    // Discard the first response, then recover the receipt in a fresh process.
    tool("scene_apply", args.clone())?;
    let receipt = tool("transaction_status", json!({"operationKey":"apply-once"}))?;
    assert_eq!(receipt, tool("scene_apply", args)?);
    assert_eq!(
        selection()?["objects"][0]["worldPosition"],
        cli_plan["changes"][0]["to"]
    );
    tool(
        "scene_undo",
        json!({"transactionId":receipt["transactionId"],"operationKey":"revert-once",
        "expectedRevision":receipt["revision"],"documentId":receipt["documentId"]}),
    )?;
    let after = selection()?;
    assert_eq!(after["objects"], first["objects"]);
    assert_eq!(after["dirty"], false);
    Ok(())
}

#[test]
fn review_is_one_undo_step_and_never_writes_the_scene() -> Result<(), Box<dyn std::error::Error>> {
    const CHILD: &str = "XRACK_DEVTOOLS_STUDIO_FIXTURE";
    let Some(path) = std::env::var_os(CHILD) else {
        let temp = tempfile::tempdir()?;
        let mut source = WorldMap::new([32, 20], [32, 32])?;
        let id = source.place("spawn", [150, 160])?;
        source.place("goal", [400, 450])?;
        source.set_transform3d(
            id,
            SceneTransform {
                x: 150.,
                z: 160.,
                ..Default::default()
            },
        )?;
        fs::write(temp.path().join("room.tmj"), source.to_tiled()?)?;
        let status = Command::new(std::env::current_exe()?)
            .env(CHILD, temp.path())
            .env("XRACK_DEVTOOLS_PROJECT", temp.path())
            .env("XRACK_DEVTOOLS_EDIT", "1")
            .env_remove("XRACK_LIVE_PROJECT")
            .env_remove("XRACK_CONTROL_UI")
            .arg("--nocapture")
            .status()?;
        assert!(status.success());
        return Ok(());
    };
    let root = PathBuf::from(path);
    let file = root.join("room.tmj");
    let original = fs::read(&file)?;
    let (tx, rx) = mpsc::channel();
    let _registration = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let (mut ui, scope) = xrack_game_editor::open(&file, &[])?;
    let info = discover(&root)?
        .into_iter()
        .find(|s| s.kind == "studio.local")
        .ok_or("Studio was not registered")?;
    let query = |caller: &str, op: &str, args: Value| -> Reply {
        on_client_thread(&rx, || {
            request(&root, &info.session_id, Some(&info.epoch), caller, op, args)
        })
    };
    let get = || query("owner", "studio.selection@1", json!({})).unwrap();
    let preview = |s: &Value, delta: f64| {
        query(
            "owner",
            "scene.translate.preview@1",
            json!({
                "documentId":s["documentId"],"expectedRevision":s["revision"],
                "selectionToken":s["selectionToken"],"ids":s["ids"],
                "space":"world","delta":[delta,0.,0.]
            }),
        )
        .unwrap()
    };
    let first = get();
    assert_eq!(first["ids"], json!([1]));
    assert_eq!(first["dirty"], false);
    let x = first["objects"][0]["worldPosition"][0].as_f64().unwrap();
    let no_op = preview(&first, 0.);
    assert_eq!(no_op["historyStepsOnApply"], 0);
    assert_eq!(first, get());
    let plan = preview(&first, 0.25);
    let status = |caller: &str, p: &Value| {
        query(caller, "scene.plan.status@1", json!({"planId":p["planId"]}))
    };
    assert_eq!(status("owner", &plan).unwrap()["approval"], "pending");
    assert_eq!(status("other", &plan).unwrap_err().code, "DENIED");
    assert_eq!(query("other", "scene.translate.preview@1", json!({
        "documentId":first["documentId"],"expectedRevision":first["revision"],
        "selectionToken":first["selectionToken"],"ids":first["ids"],"space":"world","delta":[99.,0.,0.]
    })).unwrap_err().code, "EDITOR_BUSY");
    let args = json!({"planId":plan["planId"],"expectedRevision":first["revision"],"operationKey":"move-1"});
    assert_eq!(plan["changes"][0]["to"][0], x + 0.25);
    assert!(!ui.get_devtools_review().is_empty());
    assert_eq!(
        query("owner", "scene.apply@1", args.clone())
            .unwrap_err()
            .code,
        "APPROVAL_REQUIRED"
    );
    assert_eq!(first, get());
    ui.emit_devtools_decision(1);
    assert!(ui.get_devtools_review().is_empty());
    assert_eq!(status("owner", &plan).unwrap()["approval"], "approved");
    assert_eq!(
        query("other", "scene.apply@1", args.clone())
            .unwrap_err()
            .code,
        "DENIED"
    );
    // Two requests for the same key may be queued before either gets its answer.
    let applied = std::thread::scope(|threads| {
        let apply = || {
            request(
                &root,
                &info.session_id,
                Some(&info.epoch),
                "owner",
                "scene.apply@1",
                args.clone(),
            )
        };
        let one = threads.spawn(apply);
        let two = threads.spawn(apply);
        while !one.is_finished() || !two.is_finished() {
            if let Ok(job) = rx.recv_timeout(Duration::from_millis(10)) {
                job();
            }
        }
        let result = one.join().unwrap().unwrap();
        assert_eq!(result, two.join().unwrap().unwrap());
        result
    });
    assert_eq!(status("owner", &plan).unwrap_err().code, "PLAN_EXPIRED");
    assert_eq!(
        applied,
        query("owner", "scene.apply@1", args.clone()).unwrap()
    );
    assert_eq!(
        applied,
        query(
            "owner",
            "transaction.status@1",
            json!({"operationKey":"move-1"})
        )
        .unwrap()
    );
    let mut changed = args.clone();
    changed["planId"] = json!("no-other-plan");
    assert_eq!(
        query("owner", "scene.apply@1", changed).unwrap_err().code,
        "KEY_REUSED"
    );
    let edited = get();
    assert_eq!(edited["objects"][0]["worldPosition"][0], x + 0.25);
    assert_eq!(edited["dirty"], true);
    let page = query("owner", "scene.describe@1", json!({"limit":1})).unwrap();
    assert_eq!(page["nextOffset"], 1);
    assert_eq!(page["revision"], edited["revision"]);
    assert_eq!(
        query(
            "owner",
            "scene.describe@1",
            json!({"offset":1,"documentId":"old-document","expectedRevision":page["revision"]})
        )
        .unwrap_err()
        .code,
        "REVISION_CONFLICT"
    );
    let undo = json!({"transactionId":applied["transactionId"],"expectedRevision":edited["revision"],
        "documentId":first["documentId"],"operationKey":"undo-1"});
    query("owner", "scene.undo@1", undo.clone()).unwrap();
    let restored = get();
    assert_eq!(restored["objects"][0]["worldPosition"][0], x);
    assert_eq!(restored["dirty"], false);
    assert_ne!(restored["revision"], first["revision"]);
    if std::env::var_os("TEST_SRCDIR").is_some() || std::env::var_os("XRACK_DEV_CLI").is_some() {
        adapter_roundtrip(&rx, &root, &info, |choice| {
            ui.emit_devtools_decision(choice)
        })?;
        assert_eq!(fs::read(&file)?, original);
    }
    let restored = get();
    let refused = preview(&restored, 0.5);
    ui.emit_devtools_decision(2);
    assert_eq!(status("owner", &refused).unwrap()["approval"], "rejected");
    let apply = json!({"planId":refused["planId"],"expectedRevision":restored["revision"],"operationKey":"move-2"});
    assert_eq!(
        query("owner", "scene.apply@1", apply).unwrap_err().code,
        "APPROVAL_DENIED"
    );
    let different = preview(&restored, 0.5);
    ui.invoke_send("select".into(), 2., 0., 0., 0.);
    assert_eq!(get()["ids"], json!([2]));
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    assert_eq!(
        status("owner", &different).unwrap_err().code,
        "REVISION_CONFLICT"
    );
    assert!(ui.get_devtools_review().is_empty());
    let stale = preview(&get(), 0.5);
    ui.emit_devtools_decision(1);
    ui.invoke_action("model".into());
    ui.invoke_edit_transform(1, "x".into(), "222".into());
    let current = get();
    assert_eq!(current["objects"][0]["worldPosition"][0], 222.);
    let stale_apply = json!({"planId":stale["planId"],"expectedRevision":restored["revision"],"operationKey":"move-3"});
    assert_eq!(
        query("owner", "scene.apply@1", stale_apply)
            .unwrap_err()
            .code,
        "REVISION_CONFLICT"
    );
    let mut foreign_undo = undo;
    foreign_undo["operationKey"] = json!("undo-2");
    foreign_undo["expectedRevision"] = current["revision"].clone();
    assert_eq!(
        query("owner", "scene.undo@1", foreign_undo)
            .unwrap_err()
            .code,
        "HISTORY_DIVERGED"
    );
    assert_eq!(current, get());
    assert_eq!(fs::read(&file)?, original);
    assert_eq!(
        query("owner", "game.inspect@1", json!({}))
            .unwrap_err()
            .code,
        "NOT_CAPTURED"
    );
    ui.invoke_action("play".into());
    let world = query("owner", "game.inspect@1", json!({"limit":1})).unwrap();
    assert_eq!(world["objects"][0]["alive"], true);
    assert_eq!(world["sampleKind"], "placementEntities");
    assert_eq!(get()["editable"], false);
    let pin = json!({"offset":1,"worldId":world["worldId"],"expectedTick":world["tick"]});
    assert_eq!(
        query("owner", "game.inspect@1", pin.clone()).unwrap()["offset"],
        1
    );
    ui.invoke_action("stop".into());
    ui.invoke_action("play".into());
    assert_eq!(
        query("owner", "game.inspect@1", pin).unwrap_err().code,
        "CURSOR_STALE"
    );
    ui.invoke_action("stop".into());
    assert_eq!(fs::read(&file)?, original);
    // The prompt's real accessible controls must be visible and hit-testable.
    // They deliberately have no named input target for a Live control client.
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    let selection = get();
    let prompt = preview(&selection, 0.5);
    let mut driver = xrack_testing::UiDriver::headless(ui, xrack_testing::Size::new(1200., 740.));
    let reject =
        review_choice(driver.scene(), &["Reject", "拒绝"]).ok_or("Reject button missing")?;
    let approve = review_choice(driver.scene(), &["Allow once", "允许一次"])
        .ok_or("Approval button missing on first preview")?;
    assert_ne!(approve, reject);
    driver.click_at_path(&reject);
    assert_eq!(status("owner", &prompt).unwrap()["approval"], "rejected");
    assert!(driver.component().get_devtools_review().is_empty());
    assert_eq!(get(), selection);
    // Publish the externally queued owner-thread change before hit testing.
    // Advancing time alone does not prepare a new scene when no timer is due.
    let approved = driver.batch(|batch| batch.update(|_| preview(&selection, 0.5)));
    assert!(!driver.component().get_devtools_review().is_empty());
    let allow = review_choice(driver.scene(), &["Allow once", "允许一次"])
        .ok_or("Approval button missing on second preview")?;
    driver.click_at_path(&allow);
    assert_eq!(status("owner", &approved).unwrap()["approval"], "approved");
    assert_eq!(get(), selection);
    assert_eq!(fs::read(&file)?, original);
    drop(scope);
    assert!(
        !discover(&root)?
            .iter()
            .any(|s| s.session_id == info.session_id)
    );
    Ok(())
}
