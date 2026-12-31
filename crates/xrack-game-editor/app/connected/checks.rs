//! Exercise a separately compiled game process, including older clients,
//! failed negotiation, malformed projects and host termination.
use super::*;
use std::fs;
use xrack_game_editor as studio;
const DEMO: &str = "examples/ironwood/samples/linked-project";

fn exe() -> PathBuf {
    PathBuf::from(std::env::var_os("STUDIO_TEST_HOST").unwrap())
        .canonicalize()
        .unwrap()
}
fn fixture() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for file in ["game.json", "Duskridge.tmj"] {
        fs::copy(Path::new(DEMO).join(file), folder.path().join(file)).unwrap();
    }
    folder
}
fn until_idle(state: &mut Workspace, ui: &mut ConnectedPlayer) -> io::Result<()> {
    for _ in 0..10 {
        state.pump(ui)?;
        if state.pending.is_some() {
            state.receive(ui, true)?;
        }
        if !state.refresh
            && state.commands.is_empty()
            && state.events.is_empty()
            && state.single == 0
        {
            return Ok(());
        }
    }
    Err(invalid("Player did not settle"))
}
#[test]
fn unsupported_manifests_and_missing_capabilities_fail_before_editing() -> io::Result<()> {
    let temp = fixture();
    let path = temp.path().join("game.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    for (key, value) in [
        ("version", serde_json::json!(2)),
        ("min_reader", serde_json::json!(1)),
        ("executable", serde_json::json!("/never/run/me")),
    ] {
        let mut invalid = manifest.clone();
        invalid[key] = value;
        fs::write(&path, serde_json::to_vec(&invalid)?)?;
        assert!(Document::load(temp.path(), None).is_err());
    }
    manifest["requires"] = serde_json::json!(["unknown-capability"]);
    fs::write(&path, serde_json::to_vec(&manifest)?)?;
    let doc = Document::load(temp.path(), None)?;
    assert!(Client::connect(&doc, &exe(), Transport::Png).is_err());
    Ok(())
}

#[test]
fn mismatched_protocol_is_rejected_before_opening_a_world() -> io::Result<()> {
    let (mut child, mut rx, mut tx) = xrack_game_editor::ipc::frames::spawn(&exe(), None)?;
    let mut offer = wire::Hello::new("ironwood", "mismatched-client", false);
    offer.version = wire::VERSION - 1;
    wire::write(&mut tx, &Request::Hello { offer }, &[])?;
    drop(tx);
    let (reply, data) = wire::read::<Reply>(&mut rx)?;
    child.wait()?;
    assert!(matches!(reply,Reply::Error{message} if message.contains("IPC")));
    assert!(data.is_empty());
    Ok(())
}

#[test]
fn player_receives_mouse_and_keyboard_over_the_wire() -> io::Result<()> {
    let temp = fixture();
    let mut state = Workspace::new(Document::load(temp.path(), None)?, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    let initial = ui.get_selected();
    for phase in [0, 2] {
        state.event(Input::Pointer {
            phase,
            x: 196,
            y: 523,
        });
    }
    until_idle(&mut state, &mut ui)?;
    state.event(Input::Key {
        key: "w".into(),
        down: true,
        shift: false,
        control: false,
    });
    until_idle(&mut state, &mut ui)?;
    assert_ne!(ui.get_selected(), initial);
    state.command(&mut ui, "restart")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(ui.get_selected(), initial);
    Ok(())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn metal_presentation_reuses_one_tick_and_rejects_stale_requests() -> io::Result<()> {
    let temp = fixture();
    let mut state = Workspace::new(Document::load(temp.path(), None)?, &exe(), Transport::Metal);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    ui.set_paused(false);
    assert!(state.submit_frame(2, Some(0), None, Instant::now())?);
    state.receive(&mut ui, true)?;
    let tick = ui.get_tick();
    assert_eq!(tick, 2);
    let paused_at = state.deadline;
    let revision = ui.get_revision();
    let sample = state.sample_tick.unwrap();
    for phase in [12000, 27000, 49000] {
        assert!(state.submit_frame(0, Some(phase), Some(sample), Instant::now())?);
        state.receive(&mut ui, true)?;
        assert_eq!(ui.get_tick(), tick);
        assert_eq!(state.deadline, paused_at);
    }
    assert_eq!(ui.get_revision(), revision + 3);
    let seq = state.sequence;
    let client = state.client.as_mut().unwrap();
    for (at, phase) in [(sample + 1, 100), (sample, 50000)] {
        client.submit(Request::Present {
            raster: Default::default(),
            seq: seq + 1,
            slot: 1,
            tick: at,
            phase_micros: phase,
        })?;
        assert!(client.poll(true).is_err());
    }
    // Pausing with a sample in flight must not show the obsolete pose.
    assert!(state.submit_frame(0, Some(49999), Some(sample), Instant::now())?);
    state.command(&mut ui, "pause")?;
    state.receive(&mut ui, true)?;
    assert_eq!(ui.get_revision(), revision + 3);
    until_idle(&mut state, &mut ui)?;
    assert_eq!(ui.get_tick(), tick);
    assert!(state.sample_tick.is_none());
    state.command(&mut ui, "step")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(ui.get_tick(), tick + 1);
    Ok(())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn shared_frames_match_portable_output_and_recycle_after_gpu_completion() -> io::Result<()> {
    let temp = fixture();
    let mut gpu = pollster::block_on(xrack_renderer_wgpu::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(io::Error::other)?;
    let mut pictures = Vec::new();
    for transport in [Transport::Metal, Transport::Png] {
        let mut state = Workspace::new(Document::load(temp.path(), None)?, &exe(), transport);
        let mut ui = ConnectedPlayer::new();
        state.connect(&mut ui)?;
        ui.set_paused(true);
        assert_eq!(ui.get_shared(), transport == Transport::Metal);
        let _paint = Presenter::register(&state.display).map_err(io::Error::other)?;
        let weak = ui.as_weak();
        let mut scene = xrack_renderer_wgpu::preview::PreviewScene::new(Box::new(ui));
        scene.set_simulation_paused(true);
        let mut ui = weak.upgrade().unwrap();
        // Exercise the old and new row pitches and retain the exact
        // caller-selected size until each submitted frame has been sampled.
        for turn in 1..=7 {
            state.raster =
                wire::FrameSize::for_scale([1., 2., 1.4125, 3., 1., 1.5, 1.8][(turn - 1) as usize]);
            assert!(state.send_frame(3)?);
            state.receive(&mut ui, true)?;
            assert_eq!(ui.get_tick(), turn * 3);
            let pixels = scene
                .render_scaled(&mut gpu, if turn == 7 { 2. } else { 1. })
                .map_err(io::Error::other)?;
            assert!(state.display.borrow().problem.is_none());
            if transport == Transport::Png {
                assert_eq!(ui.get_frame().size(), state.raster.dimensions());
            }
            if turn == 7 {
                let image = xrack_assets::decode_png(pixels).map_err(io::Error::other)?;
                assert_eq!(image.size, [2912, 1720]);
                let mut viewport = Vec::new();
                for row in 340..1300 {
                    let start = 4 * (row * 2912 + 540);
                    viewport.extend_from_slice(&image.rgba[start..start + 1780 * 4]);
                }
                pictures.push(viewport);
            }
        }
        state.client.as_mut().unwrap().close()?;
    }
    let delta = pictures[0]
        .iter()
        .zip(&pictures[1])
        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
        .sum::<u64>() as f64
        / pictures[0].len() as f64;
    eprintln!("Metal / PNG average channel difference: {delta}");
    assert!(delta < 6.0, "viewport mismatch: {delta}");
    assert!(
        pictures[0]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 100 && p[0] > p[2].saturating_add(42))
            .count()
            > 1000
    );
    Ok(())
}

#[test]
fn portable_raster_follows_a_paused_viewport_without_advancing_the_game() -> io::Result<()> {
    let temp = fixture();
    let mut state = Workspace::new(Document::load(temp.path(), None)?, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    let mut gpu = pollster::block_on(xrack_renderer_wgpu::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(io::Error::other)?;
    let weak = ui.as_weak();
    let mut scene = xrack_renderer_wgpu::preview::PreviewScene::new(Box::new(ui));
    scene.set_simulation_paused(true);
    scene.advance(&mut gpu);
    let mut ui = weak.upgrade().unwrap();
    until_idle(&mut state, &mut ui)?;
    assert!(ui.get_paused());
    let tick = ui.get_tick();
    for (scale, expanded) in [(2., false), (2., true), (4., true), (1., false)] {
        ui.set_device_scale(scale);
        ui.set_expanded_view(expanded);
        let revision = ui.get_revision();
        until_idle(&mut state, &mut ui)?;
        let expected = wire::FrameSize::for_scale(ui.get_frame_scale()).dimensions();
        assert_eq!(ui.get_frame().size(), expected);
        assert_eq!(ui.get_raster_width(), i64::from(expected[0]));
        assert_eq!(ui.get_raster_height(), i64::from(expected[1]));
        if scale == 4. {
            assert_eq!(expected, [3840, 2160]);
        }
        assert_eq!(ui.get_revision(), revision + 1);
        assert_eq!(ui.get_tick(), tick);
        assert!(ui.get_paused());
    }
    state.client.as_mut().unwrap().close()
}

#[test]
fn an_unrecognized_level_extension_forces_read_only_even_on_modern_wire() -> io::Result<()> {
    let temp = fixture();
    let map = temp.path().join("Duskridge.tmj");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&map)?)?;
    data["future_component"] = serde_json::json!({"value":13});
    fs::write(&map, serde_json::to_vec(&data)?)?;
    let doc = Document::load(temp.path(), None)?;
    let (mut game, state) = Client::connect(&doc, &exe(), Transport::Png)?;
    assert!(matches!(state,Reply::Opened{view} if !view.can_export));
    game.submit(Request::Export)?;
    assert!(game.poll(true).is_err());
    game.close()
}

#[test]
fn editor_buttons_drive_an_isolated_player_and_save_a_reopenable_project() -> io::Result<()> {
    use xrack_testing::{Size, UiDriver};
    fn wait_for(ui: &mut UiDriver<ConnectedPlayer>, ready: impl Fn(&ConnectedPlayer) -> bool) {
        let until = Instant::now() + Duration::from_secs(25);
        while !ready(ui.component()) {
            assert!(
                Instant::now() < until && !ui.component().get_disconnected(),
                "{}",
                ui.component().get_notice()
            );
            ui.advance_frame(Duration::from_millis(20));
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    let temp = fixture();
    let mut state = Workspace::new(Document::load(temp.path(), None)?, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    bind(&mut ui, state);
    let mut driver = UiDriver::headless(ui, Size::new(1456., 860.));
    wait_for(&mut driver, |u| {
        u.get_revision() > 0 && !u.get_fields().is_empty()
    });
    assert!(driver.component().get_paused());
    let tick = driver.component().get_tick();
    driver.click("step-game");
    wait_for(&mut driver, |u| u.get_tick() > tick);
    assert_eq!(driver.component().get_tick(), tick + 1);
    driver.update(|ui| ui.invoke_edit("gold".to_owned(), "715".into()));
    wait_for(&mut driver, |u| {
        u.get_fields()
            .iter()
            .any(|f| f.key == "gold" && f.value == "715")
            && u.get_revision() > 1
    });
    assert_eq!(driver.component().get_tick(), 0);
    driver.click("copy-draft");
    wait_for(&mut driver, |u| !u.get_saved().is_empty());
    let copied = PathBuf::from(driver.component().get_saved());
    let reopened = Document::load(copied.parent().unwrap(), None)?;
    assert!(String::from_utf8_lossy(&reopened.bytes).contains("715"));
    assert_ne!(reopened.bytes, Document::load(temp.path(), None)?.bytes);
    Ok(())
}

#[test]
fn reflected_inspector_separates_live_debugging_from_the_acknowledged_draft() -> io::Result<()> {
    use wire::objects::{Edit, Value};
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let path = doc.path.clone();
    let original = doc.bytes.clone();
    let mut workspace = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    workspace.connect(&mut ui)?;
    ui.set_paused(true);
    until_idle(&mut workspace, &mut ui)?;
    assert!(ui.get_writable() && !ui.get_live());
    assert!(ui.get_object_count() > wire::objects::PAGE as i64);
    let draft = workspace.panel.active.clone().unwrap();
    assert_eq!(draft.values["gold"], Value::Int(500));
    assert!(ui.get_has_focus_object());
    workspace.command(&mut ui, "focus-object")?;
    until_idle(&mut workspace, &mut ui)?;
    assert!(ui.get_live());
    assert!(
        ui.get_tree()
            .iter()
            .any(|item| item.primary && item.title.contains("Warden"))
    );
    workspace.choose(&mut ui, "component", "Actor".into());
    until_idle(&mut workspace, &mut ui)?;
    assert!(ui.get_live() && ui.get_calls().iter().any(|c| c.name == "restore"));
    workspace.edit(&mut ui, "restore".into(), String::new(), true);
    until_idle(&mut workspace, &mut ui)?;
    assert!(
        ui.get_observation().contains("245"),
        "{}",
        ui.get_observation()
    );
    workspace.choose(&mut ui, "component", "Status".into());
    until_idle(&mut workspace, &mut ui)?;
    workspace.edit(&mut ui, "stun".into(), "50".into(), false);
    until_idle(&mut workspace, &mut ui)?;
    let old = workspace.panel.active.clone().unwrap();
    assert_eq!(old.values["stun"], Value::Uint(50));
    workspace.command(&mut ui, "step")?;
    until_idle(&mut workspace, &mut ui)?;
    let live = workspace.panel.active.as_ref().unwrap();
    assert_eq!(live.values["stun"], Value::Uint(49));
    assert!(live.revision > old.revision);
    workspace.commands.push_back(Request::Patch {
        target: old.target.clone(),
        revision: old.revision,
        edits: vec![Edit::Set {
            path: "stun".into(),
            value: Value::Uint(500),
        }],
    });
    until_idle(&mut workspace, &mut ui)?;
    assert!(ui.get_failed() && !ui.get_disconnected());
    assert_eq!(
        workspace.panel.active.as_ref().unwrap().values["stun"],
        Value::Uint(49)
    );
    assert_eq!(original, workspace.document.bytes);
    assert!(!ui.get_dirty());
    workspace.command(&mut ui, "draft-tab")?;
    until_idle(&mut workspace, &mut ui)?;
    workspace.edit(&mut ui, "gold".into(), "777".into(), false);
    until_idle(&mut workspace, &mut ui)?;
    let fresh = workspace.panel.active.as_ref().unwrap();
    assert_ne!(draft.target.world, fresh.target.world);
    assert_eq!(fresh.values["gold"], Value::Int(777));
    assert!(ui.get_dirty() && !ui.get_live());
    assert_eq!(ui.get_tick(), 0);
    workspace.command(&mut ui, "export")?;
    until_idle(&mut workspace, &mut ui)?;
    let copy = PathBuf::from(ui.get_saved());
    assert_eq!(
        Document::load(copy.parent().unwrap(), None)?.bytes,
        workspace.document.bytes
    );
    let client = workspace.client.as_mut().unwrap();
    client.submit(Request::Inspect {
        target: old.target,
        offset: 0,
    })?;
    assert_eq!(
        client.poll(true).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    client.close()?;
    assert_eq!(fs::read(path)?, original);
    Ok(())
}

#[test]
fn subscribed_keep_reports_training_between_frames_and_new_entity() -> io::Result<()> {
    {
        let temp = fixture();
        let mut w = Workspace::new(Document::load(temp.path(), None)?, &exe(), Transport::Png);
        let mut ui = ConnectedPlayer::new();
        ui.set_paused(true);
        w.connect(&mut ui)?;
        until_idle(&mut w, &mut ui)?;

        for phase in [0, 2] {
            w.event(Input::Pointer {
                phase,
                x: 196,
                y: 523,
            });
        }
        until_idle(&mut w, &mut ui)?;
        w.command(&mut ui, "focus-object")?;
        until_idle(&mut w, &mut ui)?;
        let count = ui.get_object_count();
        let keep = w.panel.active.as_ref().unwrap().target.clone();
        assert!(
            ui.get_calls()
                .iter()
                .any(|c| c.event && c.name == "recruited")
        );
        w.event(Input::Key {
            key: "w".into(),
            down: true,
            shift: false,
            control: false,
        });
        until_idle(&mut w, &mut ui)?;
        assert!(w.send_frame(100)?);
        w.receive(&mut ui, true)?;
        until_idle(&mut w, &mut ui)?;
        assert_eq!(ui.get_tick(), 100);
        assert!(
            ui.get_observation().contains("@80  recruited("),
            "{}",
            ui.get_observation()
        );
        assert!(ui.get_object_count() > count);
        assert_eq!(w.panel.active.as_ref().unwrap().target, keep);
        w.client.as_mut().unwrap().close()?;
    }
    Ok(())
}

#[test]
fn scene_history_survives_host_reconnect_and_rejects_invalid_branches() -> io::Result<()> {
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let path = doc.path.clone();
    let mut state = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    assert!(ui.get_paused() && !ui.get_can_undo());
    assert!(ui.get_tree().len() > 64);
    let before = (
        state.pending.is_some(),
        state.commands.len(),
        ui.get_tick(),
        ui.get_tree().len(),
    );
    let snapshot = state
        .outliner
        .devtools(&xrack_devtools_bridge::Call {
            op: "scene.describe@1".into(),
            caller: "test".into(),
            args: serde_json::json!({"limit":2}),
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(2),
        })
        .unwrap();
    assert_eq!(snapshot["editable"], false);
    assert_eq!(snapshot["objects"].as_array().unwrap().len(), 2);
    assert_eq!(snapshot["worldId"], state.outliner.world.to_string());
    assert_eq!(
        before,
        (
            state.pending.is_some(),
            state.commands.len(),
            ui.get_tick(),
            ui.get_tree().len()
        )
    );
    let pick = |s: &mut Workspace, u: &mut ConnectedPlayer, id, mode: &str| {
        s.pick(u, id, mode);
        until_idle(s, u)
    };
    let command = |s: &mut Workspace, u: &mut ConnectedPlayer, c: &str| {
        s.command(u, c)?;
        until_idle(s, u)
    };
    pick(&mut state, &mut ui, 3, "pick")?;
    pick(&mut state, &mut ui, 4, "toggle")?;
    assert_eq!(ui.get_selection_size(), 2);
    command(&mut state, &mut ui, "parent")?;
    assert!(ui.get_can_undo() && ui.get_dirty(), "{}", ui.get_notice());
    let parented = state.document.bytes.clone();
    assert_eq!(WorldMap::from_tiled(&parented)?.scene.parent_id(3), Some(4));
    pick(&mut state, &mut ui, 4, "fold")?;
    assert!(!ui.get_tree().iter().any(|r| r.key == 3));
    pick(&mut state, &mut ui, 4, "fold")?;
    pick(&mut state, &mut ui, 4, "pick")?;
    pick(&mut state, &mut ui, 3, "toggle")?;
    command(&mut state, &mut ui, "parent")?;
    assert!(ui.get_failed() && !ui.get_disconnected());
    assert_eq!(parented, state.document.bytes);
    let op = state.outliner.tool(&ui, 0, "1", "0", 0)?;
    state.enqueue(&mut ui, Ok(op));
    until_idle(&mut state, &mut ui)?;
    let after = WorldMap::from_tiled(&state.document.bytes)?;
    let before = WorldMap::from_tiled(&parented)?;
    for id in [3, 4] {
        let x = |m: &WorldMap| m.objects.iter().find(|r| r.id == id).unwrap().at[0];
        assert_eq!(x(&after), x(&before) + 1, "{}", ui.get_notice());
    }
    command(&mut state, &mut ui, "undo")?;
    assert_eq!(parented, state.document.bytes);
    command(&mut state, &mut ui, "undo")?;
    assert_eq!(original, state.document.bytes);
    assert!(ui.get_can_redo() && !ui.get_can_undo() && !ui.get_dirty());
    command(&mut state, &mut ui, "redo")?;
    assert_eq!(parented, state.document.bytes);
    pick(&mut state, &mut ui, 1, "pick")?;
    let op = state.outliner.tool(&ui, 0, "1", "0", 0)?;
    state.enqueue(&mut ui, Ok(op));
    until_idle(&mut state, &mut ui)?;
    assert!(ui.get_failed() && ui.get_can_redo());
    assert_eq!(parented, state.document.bytes);
    ui.set_rename_text("Main base".into());
    command(&mut state, &mut ui, "rename")?;
    assert!(!ui.get_can_redo());
    assert_eq!(
        WorldMap::from_tiled(&state.document.bytes)?.label(1),
        Some("Main base")
    );
    command(&mut state, &mut ui, "export")?;
    assert!(!ui.get_dirty());
    state.edit(&mut ui, "gold".into(), "723".into(), false);
    until_idle(&mut state, &mut ui)?;
    assert!(ui.get_dirty());
    state.client.as_mut().unwrap().terminate_for_test();
    let err = state.pump(&mut ui).unwrap_err();
    state.disconnect(&mut ui, err);
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    assert!(ui.get_can_undo());
    command(&mut state, &mut ui, "undo")?;
    assert!(!ui.get_dirty());
    assert_eq!(ui.get_fields()[0].value, "500");
    command(&mut state, &mut ui, "redo")?;
    assert_eq!(ui.get_fields()[0].value, "723");
    assert_eq!(fs::read(path)?, original);
    state.client.as_mut().unwrap().close()
}

#[test]
fn live_multiselect_mixed_values_undo_redo_and_step_invalidation() -> io::Result<()> {
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let mut state = Workspace::new(doc, &exe(), Transport::Auto);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    state.command(&mut ui, "live-tab")?;
    until_idle(&mut state, &mut ui)?;
    let ids: Vec<_> = ui
        .get_tree()
        .iter()
        .filter(|n| n.title.contains("Iron Guard"))
        .map(|n| n.key)
        .collect();
    assert!(ui.get_live() && ids.len() >= 2);
    state.pick(&mut ui, ids[0], "pick");
    until_idle(&mut state, &mut ui)?;
    state.choose(&mut ui, "component", "Status".into());
    until_idle(&mut state, &mut ui)?;
    state.edit(&mut ui, "stun".into(), "30".into(), false);
    until_idle(&mut state, &mut ui)?;
    state.pick(&mut ui, ids[1], "toggle");
    until_idle(&mut state, &mut ui)?;
    assert_eq!(ui.get_selection_size(), 2);
    let stun = |ui: &ConnectedPlayer| {
        ui.get_fields()
            .iter()
            .find(|f| f.key == "stun")
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(stun(&ui), "—");
    state.edit(&mut ui, "stun".into(), "50".into(), false);
    until_idle(&mut state, &mut ui)?;
    assert_eq!(stun(&ui), "50");
    assert!(ui.get_can_undo() && !ui.get_dirty());
    state.command(&mut ui, "undo")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(stun(&ui), "—");
    assert!(ui.get_can_redo());
    state.command(&mut ui, "redo")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(stun(&ui), "50");
    let level = |ui: &ConnectedPlayer| {
        ui.get_tree()
            .iter()
            .find(|r| r.key == ids[0])
            .unwrap()
            .level
    };
    state.command(&mut ui, "parent")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(level(&ui), 1, "{}", ui.get_notice());
    state.command(&mut ui, "undo")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(level(&ui), 0);
    assert_eq!(stun(&ui), "50");
    state.command(&mut ui, "redo")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(level(&ui), 1);
    state.command(&mut ui, "step")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(stun(&ui), "49");
    assert!(!ui.get_can_undo() && !ui.get_can_redo());
    assert_eq!(original, state.document.bytes);
    state.client.as_mut().unwrap().close()
}

#[test]
fn projected_picking_drag_terrain_and_history_share_one_world() -> io::Result<()> {
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let mut state = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    assert!(ui.get_viewport_tools());
    assert_eq!(ui.get_object_count(), 88);
    assert_eq!(ui.get_brushes().len(), 11);
    let gesture = |state: &mut Workspace,
                   ui: &mut ConnectedPlayer,
                   a: [u16; 2],
                   b: [u16; 2]|
     -> io::Result<()> {
        assert!(state.outliner.pointer(ui, 0, a, false).unwrap()?.is_none());
        let request = state.outliner.pointer(ui, 2, b, false).unwrap()?.unwrap();
        state.commands.push_back(request);
        until_idle(state, ui)
    };
    assert!(state.outliner.pointer(&ui, 0, [50, 700], false).is_none());
    assert!(
        state
            .outliner
            .pointer(&ui, 0, [82, 180], false)
            .unwrap()?
            .is_none()
    );
    assert!(
        state
            .outliner
            .pointer(&ui, 3, [82, 180], false)
            .unwrap()?
            .is_none()
    );
    state.pick(&mut ui, 3, "pick");
    until_idle(&mut state, &mut ui)?;
    state.command(&mut ui, "center")?;
    until_idle(&mut state, &mut ui)?;
    let marker = ui.get_marks().into_iter().find(|m| m.active).unwrap();
    let at = [marker.screen_x as u16, marker.screen_y as u16];
    state.command(&mut ui, "clear-selection")?;
    until_idle(&mut state, &mut ui)?;
    gesture(&mut state, &mut ui, at, at)?;
    assert!(
        ui.get_primary_name().ends_with("#3"),
        "{}",
        ui.get_primary_name()
    );
    assert!(!ui.get_dirty());
    gesture(&mut state, &mut ui, at, [at[0] + 6, at[1]])?;
    assert!(ui.get_dirty(), "{}", ui.get_notice());
    let before = WorldMap::from_tiled(&original)?;
    let drag = WorldMap::from_tiled(&state.document.bytes)?;
    assert!(drag.objects[2].at[0] > before.objects[2].at[0]);
    state.command(&mut ui, "undo")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(state.document.bytes, original);
    ui.set_viewport_mode(2);
    ui.set_brush_index(0);
    ui.set_brush_size("2".into());
    gesture(&mut state, &mut ui, [500, 240], [560, 260])?;
    assert!(ui.get_dirty(), "{}", ui.get_notice());
    let painted = WorldMap::from_tiled(&state.document.bytes)?;
    assert_ne!(painted.scene.terrain, before.scene.terrain);
    assert!(!ui.get_can_redo());
    state.command(&mut ui, "undo")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(state.document.bytes, original);
    state.client.as_mut().unwrap().close()
}

#[test]
fn scene_capability_is_observable_without_write_access_and_old_world_cannot_restore()
-> io::Result<()> {
    use wire::scene::Action;
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let mut state = Workspace::new(doc.clone(), &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    let old = state.outliner.world;
    state.command(&mut ui, "restart")?;
    until_idle(&mut state, &mut ui)?;
    let world = state.outliner.world;
    assert_ne!(old, world);
    let client = state.client.as_mut().unwrap();
    client.restore(
        Request::Restore {
            world: old,
            point: 9,
        },
        doc.bytes.clone(),
    )?;
    assert_eq!(
        client.poll(true).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    client.restore(
        Request::Restore { world, point: 9 },
        b"broken scene".to_vec(),
    )?;
    assert_eq!(
        client.poll(true).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    client.submit(Request::Outliner { world })?;
    assert!(matches!(client.poll(true)?, Some((Reply::Tree { .. }, _))));
    client.close()?;
    let mut readonly = doc;
    let mut data: serde_json::Value = serde_json::from_slice(&readonly.bytes)?;
    data["unknown_metadata"] = serde_json::json!({"key":42});
    readonly.bytes = serde_json::to_vec(&data)?;
    let mut s = Workspace::new(readonly, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    s.connect(&mut ui)?;
    until_idle(&mut s, &mut ui)?;
    assert!(!ui.get_writable() && !ui.get_tree().is_empty());
    let world = s.outliner.world;
    let client = s.client.as_mut().unwrap();
    for request in [
        Request::Author {
            world,
            ids: vec![2],
            action: Action::Delete,
        },
        Request::Relink {
            world,
            catalog: 1,
            ids: vec![2],
            parent: None,
        },
        Request::Travel {
            world,
            revision: 0,
            redo: false,
        },
    ] {
        client.submit(request)?;
        assert_eq!(
            client.poll(true).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    client.close()
}

#[test]
fn linked_studio_publishes_real_xr_and_preserves_private_history() -> io::Result<()> {
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let mut state = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    let command = |s: &mut Workspace, ui: &mut ConnectedPlayer, c: &str| -> io::Result<()> {
        s.command(ui, c)?;
        until_idle(s, ui)
    };
    assert!(ui.get_tools_enabled());
    command(&mut state, &mut ui, "workbench")?;
    assert!(ui.get_tools_open(), "{}", ui.get_notice());
    let mut studio = state.desk.as_ref().unwrap().child()?;
    studio.invoke_send("select".into(), 3., 0., 0., 0.);
    studio.invoke_action("xr-open".into());
    studio.invoke_action("xr-create".into());
    assert!(studio.get_xr_attached(), "{}", studio.get_notice());
    studio.invoke_action("xr-preview".into());
    assert!(
        studio.get_xr_cards().iter().any(|n| n.visited),
        "{}",
        studio.get_xr_result()
    );
    studio.invoke_action("xr-step".into());
    assert!(studio.get_xr_cards().iter().any(|n| n.current));
    studio.invoke_send("xr-select".into(), 1., 0., 0., 0.);
    studio.invoke_action("xr-break".into());
    assert!(studio.get_xr_marked(), "{}", studio.get_notice());
    let source = studio.get_xr_source();
    assert!(source.contains("ActorLogic"));
    let mut pending = source.clone();
    pending.push_str(" invalid");
    studio.set_xr_buffer(pending);
    command(&mut state, &mut ui, "publish-tools")?;
    assert!(ui.get_tools_open() && ui.get_failed());
    assert_eq!(state.document.bytes, original);
    studio.set_xr_buffer(source);
    drop(studio);
    command(&mut state, &mut ui, "publish-tools")?;
    assert!(
        !ui.get_tools_open() && !ui.get_failed(),
        "{}",
        ui.get_notice()
    );
    let bytes = state.document.bytes.clone();
    let map = xrack_game::map::WorldMap::from_tiled(&bytes)?;
    assert!(map.scene.components(3).unwrap().contains_key("XRack"));
    assert!(
        map.scene
            .components(1)
            .unwrap()
            .contains_key("IronwoodRules")
    );
    assert!(state.outliner.bundle_path().is_some());
    command(&mut state, &mut ui, "undo")?;
    assert_eq!(original, state.document.bytes);
    assert!(state.outliner.bundle_path().is_none());
    command(&mut state, &mut ui, "redo")?;
    assert_eq!(bytes, state.document.bytes);
    command(&mut state, &mut ui, "export")?;
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let exported = PathBuf::from(ui.get_saved());
    let reopened = Document::load(exported.parent().unwrap(), None)?;
    assert_eq!(reopened.bytes, bytes);
    assert!(
        reopened
            .workspace
            .as_ref()
            .unwrap()
            .join("scene.xrscene")
            .is_file()
    );
    assert_eq!(
        studio::check_project(reopened.workspace.as_ref().unwrap(), 2)?,
        2
    );
    assert!(
        reopened
            .workspace
            .as_ref()
            .unwrap()
            .join("debug.json")
            .is_file()
    );
    let mut again = Workspace::new(reopened, &exe(), Transport::Png);
    let mut loaded = ConnectedPlayer::new();
    again.connect(&mut loaded)?;
    until_idle(&mut again, &mut loaded)?;
    again.pick(&mut loaded, 3, "pick");
    until_idle(&mut again, &mut loaded)?;
    command(&mut again, &mut loaded, "workbench")?;
    let mut tools = again.desk.as_ref().unwrap().child()?;
    tools.invoke_action("xr-open".into());
    assert!(tools.get_xr_cards().iter().any(|n| n.marked));
    again.client.as_mut().unwrap().close()?;
    assert_eq!(Document::load(temp.path(), None)?.bytes, original);
    state.client.as_mut().unwrap().close()
}

#[test]
fn independent_network_seats_step_together_and_failure_preserves_main_player() -> io::Result<()> {
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let mut state = Workspace::new(doc, &exe(), Transport::Auto);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    let primary = state.client.as_ref().unwrap().pid();
    assert!(ui.get_pair_enabled());
    state.command(&mut ui, "pair")?;
    fn wait(
        s: &mut Workspace,
        ui: &mut ConnectedPlayer,
        ready: impl Fn(&ConnectedPlayer) -> bool,
    ) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(30);
        while !ready(ui) {
            if Instant::now() > until || ui.get_failed() {
                return Err(invalid(ui.get_pair_status()));
            }
            s.pump(ui)?;
            std::thread::sleep(Duration::from_millis(3));
        }
        Ok(())
    }
    wait(&mut state, &mut ui, |u| u.get_pair_revision() > 0)?;
    assert!(ui.get_pair_ready() && ui.get_paused());
    for phase in [0, 2] {
        state.pair.input(
            false,
            Input::Pointer {
                phase,
                x: 196,
                y: 523,
            },
        );
    }
    state.pair.input(
        true,
        Input::Key {
            key: "F1".into(),
            down: true,
            control: false,
            shift: false,
        },
    );
    state.command(&mut ui, "pair-step")?;
    wait(&mut state, &mut ui, |u| u.get_pair_revision() > 1)?;
    assert_ne!(ui.get_west_name(), ui.get_east_name());
    assert_eq!(ui.get_west_stats().inputs, 2);
    assert_eq!(ui.get_east_stats().inputs, 1);
    assert_eq!(ui.get_east_stats().metrics.len(), 4);
    assert_eq!(ui.get_west_stats().samples.len(), 2);
    assert_eq!(state.pair.players.as_ref().unwrap().tick, 1);
    state.command(&mut ui, "pair-pause")?;
    wait(&mut state, &mut ui, |u| u.get_pair_revision() >= 6)?;
    assert!(state.pair.players.as_ref().unwrap().tick >= 5);
    state.pair.players.as_mut().unwrap().kill_east();
    wait(&mut state, &mut ui, |u| u.get_failed())?;
    assert!(!ui.get_disconnected() && !ui.get_pair_ready());
    state.command(&mut ui, "pair-stop")?;
    until_idle(&mut state, &mut ui)?;
    assert_eq!(state.client.as_ref().unwrap().pid(), primary);
    assert_eq!(state.document.bytes, original);
    assert_eq!(ui.get_tick(), 0);
    state.client.as_mut().unwrap().close()
}

#[test]
fn workspace_assets_materials_animation_joint_and_nested_prefabs_round_trip() -> io::Result<()> {
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let mut state = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    state.pick(&mut ui, 4, "pick");
    until_idle(&mut state, &mut ui)?;
    state.pick(&mut ui, 3, "toggle");
    until_idle(&mut state, &mut ui)?;
    let command = |s: &mut Workspace, ui: &mut ConnectedPlayer, c: &str| -> io::Result<()> {
        s.command(ui, c)?;
        until_idle(s, ui)
    };
    command(&mut state, &mut ui, "parent")?;
    command(&mut state, &mut ui, "workbench")?;
    assert!(ui.get_tools_open(), "{}", ui.get_notice());
    let mut studio = state.desk.as_ref().unwrap().child()?;
    let imports = temp.path().join("imports");
    fs::create_dir(&imports)?;
    fs::write(
        imports.join("prop.obj"),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )?;
    studio.invoke_import_folder(imports.to_string_lossy().into_owned());
    let until = Instant::now() + Duration::from_secs(15);
    while studio.get_import_busy() {
        assert!(Instant::now() < until, "{}", studio.get_notice());
        studio.invoke_action("import-poll".into());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!studio.get_failed(), "{}", studio.get_notice());
    let select = |s: &mut studio::Studio, id: f64| s.invoke_send("select".into(), id, 0., 0., 0.);
    let run = |s: &mut studio::Studio, action: &str| {
        s.invoke_action(action.into());
        assert!(!s.get_failed(), "{action} · {}", s.get_notice());
    };
    select(&mut studio, 2.);
    run(&mut studio, "graph-material");
    run(&mut studio, "graph-example");
    run(&mut studio, "close-panel");
    select(&mut studio, 5.);
    run(&mut studio, "animation-view");
    run(&mut studio, "graph-open");
    run(&mut studio, "graph-enable");
    assert!(studio.get_graph_attached());
    run(&mut studio, "close-panel");
    for id in [6., 7.] {
        select(&mut studio, id);
        studio.invoke_open_workbench();
        studio.invoke_send("wb-tab".into(), 6., 0., 0., 0.);
        if id == 7. {
            studio.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
            studio.invoke_send("wb-gravity".into(), 0., 0., 0., 0.);
        }
        studio.invoke_send("wb-apply".into(), 0., 0., 0., 0.);
        assert!(!studio.get_failed(), "{}", studio.get_notice());
        studio.invoke_send("wb-close".into(), 0., 0., 0., 0.);
    }
    for id in [4., 3.] {
        select(&mut studio, id);
        run(&mut studio, "prefab");
    }
    run(&mut studio, "review-prefab");
    assert!(
        studio.get_review_summary().contains("Nested 1"),
        "{}",
        studio.get_review_summary()
    );
    run(&mut studio, "review-close");
    drop(studio);
    command(&mut state, &mut ui, "publish-tools")?;
    assert!(
        !ui.get_failed() && !ui.get_tools_open(),
        "{}",
        ui.get_notice()
    );
    let map = WorldMap::from_tiled(&state.document.bytes)?;
    assert!(
        map.scene
            .components(2)
            .unwrap()
            .contains_key("MaterialGraph")
    );
    assert!(map.scene.components(5).unwrap().contains_key("MotionGraph"));
    assert!(map.scene.components(6).unwrap().contains_key("Collider"));
    assert_eq!(map.scene.components(7).unwrap()["JointLink"]["target"], "6");
    assert_eq!(map.scene.prefabs().len(), 2);
    assert_eq!(map.scene.prefabs()[1].nested_count(), 1);
    fs::remove_dir_all(imports)?;
    state.pick(&mut ui, 2, "pick");
    until_idle(&mut state, &mut ui)?;
    ui.set_rename_text("Watchtower".into());
    command(&mut state, &mut ui, "rename")?;
    command(&mut state, &mut ui, "export")?;
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let path = PathBuf::from(ui.get_saved());
    let reopened = Document::load(path.parent().unwrap(), None)?;
    let project = reopened.workspace.unwrap();
    assert!(fs::read_to_string(project.join("assets.json"))?.contains("prop.obj"));
    assert_eq!(
        WorldMap::from_scene(&fs::read(project.join("scene.xrscene"))?)?.label(2),
        Some("Watchtower")
    );
    assert_eq!(studio::check_project(&project, 4)?, 4);
    command(&mut state, &mut ui, "workbench")?;
    assert!(ui.get_tools_open(), "{}", ui.get_notice());
    command(&mut state, &mut ui, "discard-tools")?;
    assert!(ui.get_confirm_discard());
    command(&mut state, &mut ui, "discard-tools")?;
    assert!(!ui.get_tools_open());
    state.client.as_mut().unwrap().close()
}

#[test]
fn mounted_studio_draws_and_dispatches_blueprint_clicks() -> io::Result<()> {
    use xrack_testing::{Size, UiDriver};
    let temp = fixture();
    let mut s = Workspace::new(Document::load(temp.path(), None)?, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    s.connect(&mut ui)?;
    until_idle(&mut s, &mut ui)?;
    s.command(&mut ui, "workbench")?;
    until_idle(&mut s, &mut ui)?;
    assert!(ui.get_tools_open(), "{}", ui.get_notice());
    let mut driver = UiDriver::headless(ui, Size::new(1456., 860.));
    assert!(driver.can_hit("xr-tab"));
    let folder = temp.path().join("models");
    fs::create_dir(&folder)?;
    fs::write(
        folder.join("cube.obj"),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )?;
    let mut child = s.desk.as_ref().unwrap().child()?;
    driver.update(|_| child.invoke_import_folder(folder.to_string_lossy().into_owned()));
    let until = Instant::now() + Duration::from_secs(5);
    while child.get_import_busy() && Instant::now() < until {
        driver.advance_frame(Duration::from_millis(70));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !child.get_import_busy() && !child.get_failed(),
        "{}",
        child.get_notice()
    );
    driver.click("xr-tab");
    let studio = s.desk.as_ref().unwrap().child()?;
    assert_eq!(studio.get_panel(), 10);
    assert!(driver.can_hit("xr-new"));
    driver.click("xr-new");
    assert!(studio.get_xr_attached(), "{}", studio.get_notice());
    assert!(!driver.can_hit("open-pair"));
    assert!(driver.can_hit("publish-tools"));
    s.client.as_mut().unwrap().close()
}

#[test]
fn rejected_workbench_publish_keeps_both_the_draft_and_the_editor_open() -> io::Result<()> {
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let mut s = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    s.connect(&mut ui)?;
    until_idle(&mut s, &mut ui)?;
    let world = s.outliner.world;
    s.command(&mut ui, "workbench")?;
    until_idle(&mut s, &mut ui)?;
    let mut child = s.desk.as_ref().unwrap().child()?;
    child.invoke_send("select".into(), 1., 0., 0., 0.);
    child.invoke_action("delete".into());
    assert!(!child.get_failed(), "{}", child.get_notice());
    s.command(&mut ui, "publish-tools")?;
    assert!(ui.get_applying(), "{}", ui.get_notice());
    until_idle(&mut s, &mut ui)?;
    assert!(
        ui.get_failed() && ui.get_tools_open() && !ui.get_disconnected(),
        "{}",
        ui.get_notice()
    );
    assert_eq!(s.document.bytes, original);
    assert_eq!(s.outliner.world, world);
    child.invoke_action("undo".into());
    drop(child);
    s.command(&mut ui, "publish-tools")?;
    until_idle(&mut s, &mut ui)?;
    assert!(
        !ui.get_tools_open() && !ui.get_failed(),
        "{}",
        ui.get_notice()
    );
    s.client.as_mut().unwrap().close()
}

#[test]
fn live_draft_hits_a_real_actor_breakpoint_and_reloads_without_restarting() -> io::Result<()> {
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let mut state = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    let baseline = state.outliner.world;
    let command = |s: &mut Workspace, u: &mut ConnectedPlayer, cmd: &str| -> io::Result<()> {
        s.command(u, cmd)?;
        until_idle(s, u)
    };
    command(&mut state, &mut ui, "step")?;
    assert_eq!(ui.get_tick(), 1);
    command(&mut state, &mut ui, "workbench")?;
    assert!(ui.get_tools_enabled());
    let mut tools = state.desk.as_ref().unwrap().child()?;
    tools.invoke_send("select".into(), 3., 0., 0., 0.);
    tools.invoke_action("xr-open".into());
    tools.invoke_action("xr-create".into());
    assert!(tools.get_xr_attached(), "{}", tools.get_notice());
    let source = tools
        .get_xr_source()
        .replace("angle, 100", "angle, 150")
        .replace("angle, 125", "angle, 150");
    tools.invoke_send("xr-select".into(), 1., 0., 0., 0.);
    tools.invoke_action("xr-break".into());
    assert!(tools.get_xr_marked(), "{}", tools.get_notice());
    tools.set_xr_buffer(source.clone());
    let slot = ui.dynamic_container("workbench-slot").unwrap();
    assert_eq!(slot.render().len(), 1);
    command(&mut state, &mut ui, "run-trial")?;
    assert!(slot.render().is_empty());
    assert!(
        ui.get_trial() && ui.get_paused() && ui.get_breakpoint_hit(),
        "{} {}",
        ui.get_notice(),
        ui.get_location_text()
    );
    let report = state.report.as_ref().unwrap();
    assert_eq!(report.stopped.as_ref().unwrap().actor, 3);
    assert_eq!(report.sample.as_ref().unwrap().scale, Some(1.5));
    command(&mut state, &mut ui, "step")?;
    let tick = ui.get_simulation_tick();
    assert!(tick > 0);
    let trial = state.trial_world;
    command(&mut state, &mut ui, "edit-trial")?;
    assert!(ui.get_tools_open());
    assert_eq!(slot.render().len(), 1);
    assert_eq!(
        state.desk.as_ref().unwrap().child()?.get_xr_buffer(),
        source
    );
    tools.set_xr_buffer(format!("{source} invalid"));
    command(&mut state, &mut ui, "publish-tools")?;
    assert!(ui.get_failed() && ui.get_tools_open() && ui.get_trial());
    assert_eq!(ui.get_simulation_tick(), tick);
    assert_eq!(state.trial_world, trial);
    tools.set_xr_buffer(source.replace("angle, 150", "angle, 175"));
    command(&mut state, &mut ui, "publish-tools")?;
    assert!(
        ui.get_trial() && !ui.get_tools_open(),
        "{}",
        ui.get_notice()
    );
    assert_eq!(state.trial_world, trial);
    assert_eq!(ui.get_simulation_tick(), tick);
    command(&mut state, &mut ui, "step")?;
    assert_eq!(
        state
            .report
            .as_ref()
            .unwrap()
            .sample
            .as_ref()
            .unwrap()
            .scale,
        Some(1.75)
    );
    command(&mut state, &mut ui, "stop-trial")?;
    assert!(ui.get_tools_open() && !ui.get_trial());
    assert_eq!(state.outliner.world, baseline);
    assert_eq!(ui.get_tick(), 1);
    assert_eq!(state.document.bytes, original);
    assert!(!ui.get_dirty());
    command(&mut state, &mut ui, "publish-tools")?;
    assert!(
        !ui.get_failed() && !ui.get_tools_open(),
        "{}",
        ui.get_notice()
    );
    command(&mut state, &mut ui, "step")?;
    assert_eq!(state.report.as_ref().unwrap().tick, 2);
    assert_eq!(
        state
            .report
            .as_ref()
            .unwrap()
            .sample
            .as_ref()
            .unwrap()
            .scale,
        Some(1.75)
    );
    assert_eq!(Document::load(temp.path(), None)?.bytes, original);
    state.client.as_mut().unwrap().close()
}

#[test]
fn authored_assets_and_simulation_change_real_player_pixels() -> io::Result<()> {
    use std::collections::BTreeMap;
    use xrack_game::map::WorldMap;
    let folder = fixture();
    let mut doc = Document::load(folder.path(), None)?;
    let mut map = WorldMap::from_tiled(&doc.bytes)?;
    let root = folder.path().join("Studio");
    fs::create_dir_all(root.join("assets"))?;
    fs::write(
        root.join("assets/triangle.obj"),
        b"v -1 0 0\nv 1 0 0\nv 0 3 0\nf 1 2 3\nf 3 2 1\n",
    )?;
    let mut db = xrack_assets::AssetDatabase::default();
    db.register(
        "triangle.obj",
        "assets/triangle.obj".into(),
        Default::default(),
    )?;
    fs::write(root.join("assets.json"), db.manifest()?)?;
    doc.workspace = Some(root);
    let capture = |doc: &Document| -> io::Result<_> {
        let (mut player, _) = Client::connect(doc, &exe(), Transport::Png)?;
        player.submit(Request::Step {
            raster: Default::default(),
            phase_micros: None,
            seq: 1,
            slot: 0,
            steps: 2,
            events: vec![],
        })?;
        let Some((Reply::Rendered { view, .. }, bytes)) = player.poll(true)? else {
            panic!("Missing authored frame");
        };
        player.close()?;
        let image = xrack_assets::decode_png(&bytes).map_err(io::Error::other)?;
        Ok((view.simulation, image.rgba))
    };
    let (plain, before) = capture(&doc)?;
    assert!(plain.is_none());
    map.set_components(
        8,
        BTreeMap::from([
            (
                "Visual".to_owned(),
                BTreeMap::from([("model".into(), "triangle.obj".into())]),
            ),
            ("Animator".to_owned(), Default::default()),
            ("MotionGraph".to_owned(), Default::default()),
            (
                "Collider".to_owned(),
                [("$version".into(), "2".into())].into(),
            ),
            ("MaterialGraph".to_owned(), Default::default()),
        ]),
    )?;
    doc.bytes = map.to_tiled()?;
    let (authored, after) = capture(&doc)?;
    let state = authored.unwrap();
    assert_eq!(state.tick, 5);
    let pose = state.sample.unwrap();
    assert_eq!(pose.id, 8);
    assert!(pose.model && pose.material && pose.collider, "{pose:?}");
    assert!(!pose.clip.is_empty());
    let changed = (160..480)
        .flat_map(|y| (580..830).map(move |x| 4 * (1280 * y + x)))
        .filter(|&i| before[i..i + 3] != after[i..i + 3])
        .count();
    assert!(changed > 40, "Only {changed} changed pixels near the hero");
    Ok(())
}

#[test]
fn editing_a_running_scene_records_branches_and_keeps_only_the_chosen_pose() -> io::Result<()> {
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let original = doc.bytes.clone();
    let mut s = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    s.connect(&mut ui)?;
    until_idle(&mut s, &mut ui)?;
    let cmd = |s: &mut Workspace, u: &mut ConnectedPlayer, cmd: &str| -> io::Result<()> {
        s.command(u, cmd)?;
        until_idle(s, u)?;
        assert!(!u.get_failed(), "{cmd}: {}", u.get_notice());
        Ok(())
    };
    cmd(&mut s, &mut ui, "workbench")?;
    let mut child = s.desk.as_ref().unwrap().child()?;
    child.invoke_send("select".into(), 3., 0., 0., 0.);
    cmd(&mut s, &mut ui, "run-trial")?;
    ui.set_paused(true);
    let world = s.trial_world.unwrap();
    let base = s.trial_draft.as_ref().unwrap().bundle.path.clone();
    assert!(s.report.as_ref().unwrap().controls.is_some());
    cmd(&mut s, &mut ui, "step")?;
    let tick = ui.get_tick();
    let clock = ui.get_simulation_tick();
    cmd(&mut s, &mut ui, "edit-trial")?;
    child.invoke_action("xr-open".into());
    child.invoke_action("xr-create".into());
    assert!(child.get_xr_attached());
    cmd(&mut s, &mut ui, "publish-tools")?;
    assert_eq!(s.trial_world, Some(world));
    assert_eq!(base, s.trial_draft.as_ref().unwrap().bundle.path);
    assert_eq!(ui.get_tick(), tick);
    assert_eq!(ui.get_simulation_tick(), clock);
    assert_eq!(ui.get_moments().len(), 1);
    cmd(&mut s, &mut ui, "trial-record")?;
    assert!(ui.get_recording());
    cmd(&mut s, &mut ui, "step")?;
    let pose = s.report.as_ref().unwrap().sample.clone().unwrap();
    assert_eq!(pose.id, 3);
    cmd(&mut s, &mut ui, "step")?;
    assert_eq!(ui.get_moments().len(), 3);
    let end = s.report.as_ref().unwrap().sample.clone();
    cmd(&mut s, &mut ui, "earlier")?;
    assert_eq!(ui.get_tick(), tick + 1);
    assert_eq!(s.report.as_ref().unwrap().sample.as_ref(), Some(&pose));
    assert!(ui.get_has_later());
    cmd(&mut s, &mut ui, "later")?;
    assert_eq!(s.report.as_ref().unwrap().sample, end);
    cmd(&mut s, &mut ui, "earlier")?;
    let discarded = ui.get_moments()[2].clone();
    cmd(&mut s, &mut ui, "step")?;
    assert_ne!(ui.get_moments()[2], discarded);
    assert!(!ui.get_has_later());
    cmd(&mut s, &mut ui, "trial-record")?;
    cmd(&mut s, &mut ui, "trial-snapshot")?;
    cmd(&mut s, &mut ui, "keep-look")?;
    assert!(ui.get_tools_open());
    assert_eq!(s.document.bytes, original);
    let stored = s.desk.as_ref().unwrap().stage(false, None)?;
    let map = WorldMap::from_tiled(&stored.bytes)?;
    let appearance = &map.scene.components(3).unwrap()["Appearance"];
    assert_eq!(appearance["scale"], "100");
    assert_eq!(
        appearance["yaw"],
        s.report
            .as_ref()
            .unwrap()
            .sample
            .as_ref()
            .unwrap()
            .yaw
            .unwrap()
            .to_string()
    );
    child.invoke_action("undo".into());
    let restored = s.desk.as_ref().unwrap().stage(false, None)?;
    let map = WorldMap::from_tiled(&restored.bytes)?;
    assert!(!map.scene.components(3).unwrap().contains_key("Appearance"));
    cmd(&mut s, &mut ui, "discard-tools")?;
    cmd(&mut s, &mut ui, "stop-trial")?;
    assert_eq!(original, s.document.bytes);
    assert_eq!(ui.get_tick(), 0);
    s.client.as_mut().unwrap().close()
}

#[test]
fn both_seats_run_authored_motion_on_the_same_clock() -> io::Result<()> {
    use std::collections::BTreeMap;
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let mut doc = Document::load(temp.path(), None)?;
    let mut map = WorldMap::from_tiled(&doc.bytes)?;
    map.set_components(
        3,
        BTreeMap::from([(
            "Motion".to_owned(),
            BTreeMap::from([("speed".into(), "1".into())]),
        )]),
    )?;
    doc.bytes = map.to_tiled()?;
    let mut peers = pair::Players::connect(&doc, &exe(), Transport::Png)?;
    let screens = Default::default();
    let mut ui = ConnectedPlayer::new();
    for step in [1, 3, 16] {
        assert!(peers.submit(step, &screens)?);
        assert!(peers.receive(&mut ui, &screens, true)?);
        assert!(
            ui.get_pair_status()
                .contains(&format!("ECS #{}", peers.tick * 5 / 2)),
            "{}",
            ui.get_pair_status()
        );
    }
    assert_eq!(peers.tick, 20);
    Ok(())
}

#[test]
fn trial_rejects_stale_updates_and_position_writeback_does_not_publish() -> io::Result<()> {
    use std::collections::BTreeMap;
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let mut doc = Document::load(temp.path(), None)?;
    let mut map = WorldMap::from_tiled(&doc.bytes)?;
    map.set_components(
        3,
        BTreeMap::from([(
            "Motion".to_owned(),
            BTreeMap::from([("speed".into(), "1".into())]),
        )]),
    )?;
    let original = map.objects[2].at;
    doc.bytes = map.to_tiled()?;
    let mut s = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    s.connect(&mut ui)?;
    until_idle(&mut s, &mut ui)?;
    let command = |s: &mut Workspace, ui: &mut ConnectedPlayer, c: &str| -> io::Result<()> {
        s.command(ui, c)?;
        until_idle(s, ui)
    };
    command(&mut s, &mut ui, "workbench")?;
    command(&mut s, &mut ui, "run-trial")?;
    ui.set_paused(true);
    command(&mut s, &mut ui, "step")?;
    let world = s.trial_world.unwrap();
    let control = s.report.as_ref().unwrap().controls.clone().unwrap();
    command(&mut s, &mut ui, "trial-snapshot")?;
    let count = ui.get_moments().len();
    s.commands.push_back(Request::Control {
        world,
        revision: control.revision,
        action: wire::objects::Control::Seek {
            point: control.moments[0].id,
        },
    });
    until_idle(&mut s, &mut ui)?;
    assert!(ui.get_failed() && !ui.get_disconnected());
    assert_eq!(count, ui.get_moments().len());
    let label = ui
        .get_trial_actors()
        .iter()
        .find(|n| n.ends_with("#3"))
        .unwrap()
        .clone();
    s.choose(&mut ui, "trial-actor", label);
    until_idle(&mut s, &mut ui)?;
    command(&mut s, &mut ui, "keep-at")?;
    assert!(
        ui.get_tools_open() && !ui.get_failed(),
        "{}",
        ui.get_notice()
    );
    let edit = s.desk.as_ref().unwrap().stage(false, None)?;
    let changed = WorldMap::from_tiled(&edit.bytes)?;
    assert_ne!(changed.objects[2].at, original);
    assert_eq!(
        WorldMap::from_tiled(&s.document.bytes)?.objects[2].at,
        original
    );
    assert!(!ui.get_dirty());
    s.client.as_mut().unwrap().close()
}

#[test]
fn reconfigure_assets_roster_and_history_are_transactional() -> io::Result<()> {
    use std::collections::BTreeMap;
    use wire::objects::{Control, View};
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let (mut client, Reply::Opened { view }) = Client::connect(&doc, &exe(), Transport::Png)?
    else {
        panic!()
    };
    let origin = view.world;
    client.submit(Request::Checkout {
        world: origin,
        copy: false,
    })?;
    let Some((Reply::Workspace { .. }, bytes)) = client.poll(true)? else {
        panic!()
    };
    let base = WorldMap::from_tiled(&bytes)?;
    client.transfer(Request::Trial { world: origin }, bytes, None)?;
    let Some((Reply::TrialStarted { mut view }, _)) = client.poll(true)? else {
        panic!()
    };
    let world = view.world;
    fn revision(view: &View) -> u64 {
        view.simulation
            .as_ref()
            .unwrap()
            .controls
            .as_ref()
            .unwrap()
            .revision
    }
    fn frame(client: &mut Client, seq: u64, steps: u32) -> io::Result<(View, Vec<u8>)> {
        client.submit(Request::Step {
            raster: Default::default(),
            phase_micros: None,
            seq,
            steps,
            slot: 0,
            events: vec![],
        })?;
        let Some((Reply::Rendered { view, .. }, data)) = client.poll(true)? else {
            panic!()
        };
        Ok((view, data))
    }
    let command = |client: &mut Client, view: &View, action: Control| -> io::Result<View> {
        client.submit(Request::Control {
            world,
            revision: revision(view),
            action,
        })?;
        let Some((Reply::Controlled { view, .. }, _)) = client.poll(true)? else {
            panic!()
        };
        Ok(view)
    };
    let change = |client: &mut Client,
                  view: &View,
                  map: &WorldMap,
                  root: Option<&Path>|
     -> io::Result<View> {
        let bytes = map.to_tiled()?;
        let req = Request::Reconfigure {
            world,
            revision: revision(view),
            reuse: root.is_none(),
            scene_len: bytes.len() as u32,
        };
        client.transfer(req, bytes, root)?;
        let Some((Reply::TrialReloaded { view }, _)) = client.poll(true)? else {
            panic!()
        };
        Ok(view)
    };
    view = command(&mut client, &view, Control::Record { enabled: true })?;
    assert!(
        view.simulation
            .as_ref()
            .unwrap()
            .controls
            .as_ref()
            .unwrap()
            .recording
    );
    let (view, plain) = frame(&mut client, 1, 55)?;
    let c = view.simulation.as_ref().unwrap().controls.as_ref().unwrap();
    assert_eq!(c.moments.len(), 48);
    assert_eq!(c.moments.first().unwrap().tick, 8);
    assert_eq!(c.moments.last().unwrap().tick, 55);
    assert!(command(&mut client, &view, Control::Seek { point: 1 }).is_err());
    let mut draft = base.clone();
    let id = draft.place("actor", [1930, 1740])?;
    draft.set_components(
        id,
        BTreeMap::from([
            (
                "Visual".to_owned(),
                BTreeMap::from([("model".to_owned(), "test.obj".to_owned())]),
            ),
            ("MaterialGraph".to_owned(), Default::default()),
            (
                "Collider".to_owned(),
                [("$version".into(), "2".into())].into(),
            ),
            ("Animator".to_owned(), Default::default()),
            ("MotionGraph".to_owned(), Default::default()),
        ]),
    )?;
    assert!(change(&mut client, &view, &draft, None).is_err());
    let (unchanged, _) = frame(&mut client, 2, 0)?;
    assert_eq!(unchanged.simulation, view.simulation);
    let dir = temp.path().join("bundle");
    fs::create_dir_all(dir.join("assets"))?;
    let file = dir.join("assets/test.obj");
    fs::write(&file, b"v -1 0 0\nv 1 0 0\nv 0 3 0\nf 1 2 3\nf 3 2 1\n")?;
    let mut db = xrack_assets::AssetDatabase::default();
    db.register("test.obj", "assets/test.obj".into(), Default::default())?;
    fs::write(dir.join("assets.json"), db.manifest()?)?;
    let view = change(&mut client, &view, &draft, Some(&dir))?;
    assert_eq!(view.tick, 55);
    assert_eq!(view.world, world);
    let r = view.simulation.as_ref().unwrap();
    assert_eq!(r.tick, 137);
    assert_eq!(r.controls.as_ref().unwrap().moments.len(), 1);
    let sample = r.sample.as_ref().unwrap();
    assert_eq!(sample.id, id);
    assert!(sample.model && sample.material && sample.collider && !sample.clip.is_empty());
    let (_, drawn) = frame(&mut client, 3, 0)?;
    assert!(plain != drawn, "The new actor must render");
    fs::write(&file, b"v -1 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nf 3 2 1\n")?;
    let view = change(&mut client, &view, &draft, Some(&dir))?;
    let (_, redrawn) = frame(&mut client, 4, 0)?;
    assert!(
        drawn != redrawn,
        "Replacing the mesh must update the rendered actor"
    );
    let view = change(&mut client, &view, &base, None)?;
    assert!(view.simulation.as_ref().unwrap().sample.is_none());
    let (_, after) = frame(&mut client, 5, 0)?;
    assert_eq!(
        plain.len(),
        after.len(),
        "Removed actors must not leave a rendered model"
    );
    assert!(plain == after);
    client.submit(Request::EndTrial { world })?;
    let Some((Reply::TrialEnded { view }, _)) = client.poll(true)? else {
        panic!()
    };
    assert_eq!((view.world, view.tick), (origin, 0));
    client.close()
}

#[test]
fn file_backed_actor_reaches_an_isolated_trial_and_undo_stays_pinned() -> io::Result<()> {
    use xrack_game::map::WorldMap;
    let temp = fixture();
    let project = temp.path().join("Studio");
    studio::create_project(&project, "empty")?;
    let (mut editor, _scope) = studio::open_project(&project, false)?;
    editor.invoke_action("xr-open".into());
    editor.invoke_action("xr-create".into());
    editor.set_xr_file("scripts/Hero.xr".into());
    editor.invoke_action("xr-file-link".into());
    editor.invoke_action("save".into());
    assert!(!editor.get_failed(), "{}", editor.get_notice());
    let sample = WorldMap::from_scene(&fs::read(project.join("scene.xrscene"))?)?;
    let original = Document::load(temp.path(), None)?;
    let mut map = WorldMap::from_tiled(&original.bytes)?;
    // Transfer the actor and its dependencies, retaining the host's map
    // position. The sample's spatial spawn has a different origin.
    let before = map.objects.clone();
    let mut components = map.scene.components(3).cloned().unwrap_or_default();
    components.extend(
        sample
            .scene
            .components(1)
            .unwrap()
            .iter()
            .filter(|(name, _)| name.as_str() != xrack_game::scene::TRANSFORM)
            .map(|(name, data)| (name.clone(), data.clone())),
    );
    map.set_components(3, components)?;
    assert_eq!(map.objects, before);
    let disk = map.to_tiled()?;
    fs::write(&original.path, &disk)?;
    let manifest = temp.path().join("game.json");
    let mut game: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    game["workspace"] = 1.into();
    fs::write(manifest, serde_json::to_vec(&game)?)?;
    let script = project.join("scripts/Hero.xr");
    let update = |scale| {
        editor
            .get_xr_source()
            .replace("angle, 100", &format!("angle, {scale}"))
            .replace("angle, 125", &format!("angle, {scale}"))
    };
    fs::write(&script, update(135))?;
    let doc = Document::load(temp.path(), None)?;
    let baseline = doc.bytes.clone();
    assert_eq!(
        WorldMap::from_tiled(&baseline)?
            .scene
            .components(3)
            .unwrap()["XRack"]["source"],
        update(135)
    );
    let mut state = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    let command = |s: &mut Workspace, u: &mut ConnectedPlayer, c: &str| -> io::Result<()> {
        s.command(u, c)?;
        until_idle(s, u)
    };
    command(&mut state, &mut ui, "workbench")?;
    let mut child = state.desk.as_ref().unwrap().child()?;
    child.invoke_send("select".into(), 3., 0., 0., 0.);
    child.invoke_action("xr-open".into());
    assert_eq!(child.get_xr_source(), update(135));
    fs::write(&script, update(150))?;
    command(&mut state, &mut ui, "run-trial")?;
    assert!(ui.get_trial(), "{}", ui.get_notice());
    assert_eq!(
        state
            .report
            .as_ref()
            .unwrap()
            .sample
            .as_ref()
            .unwrap()
            .scale,
        Some(1.5)
    );
    let world = state.trial_world;
    command(&mut state, &mut ui, "edit-trial")?;
    fs::write(&script, update(175))?;
    command(&mut state, &mut ui, "publish-tools")?;
    assert_eq!(state.trial_world, world);
    command(&mut state, &mut ui, "step")?;
    assert_eq!(
        state
            .report
            .as_ref()
            .unwrap()
            .sample
            .as_ref()
            .unwrap()
            .scale,
        Some(1.75)
    );
    command(&mut state, &mut ui, "stop-trial")?;
    command(&mut state, &mut ui, "publish-tools")?;
    assert_ne!(state.document.bytes, baseline);
    command(&mut state, &mut ui, "undo")?;
    assert_eq!(state.document.bytes, baseline);
    assert_eq!(fs::read(original.path)?, disk);
    assert_eq!(fs::read_to_string(script)?, update(175));
    state.client.as_mut().unwrap().close()
}

#[test]
fn host_rebuild_waits_for_idle_and_keeps_the_previous_player_on_failure() -> io::Result<()> {
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let mut s = Workspace::new(doc, &exe(), Transport::Png);
    let mut ui = ConnectedPlayer::new();
    s.connect(&mut ui)?;
    until_idle(&mut s, &mut ui)?;
    s.pick(&mut ui, 3, "pick");
    until_idle(&mut s, &mut ui)?;
    ui.set_rename_text("Beacon".into());
    s.command(&mut ui, "rename")?;
    until_idle(&mut s, &mut ui)?;
    let draft = s.document.bytes.clone();
    let first = s.client.as_ref().unwrap().pid();
    let watch = HostWatch::new(&s.exe)?;
    let mut stamps = HostWatch::new(&s.exe)?;
    let invalid = temp.path().join("incomplete");
    fs::write(&invalid, "unfinished build")?;
    let at = Instant::now();
    assert!(!stamps.changed(&invalid, at));
    assert!(!stamps.changed(&invalid, at));
    assert!(stamps.changed(&invalid, at + Duration::from_secs(1)));
    s.watch = Some(watch);
    let reload = |s: &mut Workspace, u: &mut ConnectedPlayer| -> io::Result<()> {
        let mut w = HostWatch::new(&s.exe)?;
        w.candidate = w.seen.take();
        s.watch = Some(w);
        s.poll_host(u)?;
        assert!(s.watch.as_ref().unwrap().pending.is_some());
        let until = Instant::now() + Duration::from_secs(15);
        while s.watch.as_ref().unwrap().pending.is_some() {
            s.pump(u)?;
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        until_idle(s, u)
    };
    s.exe = invalid;
    reload(&mut s, &mut ui)?;
    assert!(ui.get_failed() && !ui.get_disconnected());
    assert_eq!(first, s.client.as_ref().unwrap().pid());
    s.exe = exe();
    reload(&mut s, &mut ui)?;
    assert_ne!(
        first,
        s.client.as_ref().unwrap().pid(),
        "{}",
        ui.get_notice()
    );
    assert!(ui.get_can_undo() && ui.get_dirty());
    assert_eq!(draft, s.document.bytes);
    ui.set_paused(false);
    let mut w = HostWatch::new(&s.exe)?;
    w.candidate = w.seen.take();
    s.watch = Some(w);
    s.poll_host(&mut ui)?;
    assert!(s.watch.as_ref().unwrap().pending.is_none());
    s.client.as_mut().unwrap().close()
}

#[test]
fn single_batch_trial_rewind_does_not_accumulate_a_future_view() -> io::Result<()> {
    let project = fixture();
    let host = exe();
    // With no intermediate draws, the camera, lights and posed models at
    // the final tick match the last pre-seek frame. Their history must not.
    let proof = studio::preflight_with_frames(
        project.path(),
        studio::GameProfile::new()?,
        studio::Preflight {
            target: "desktop",
            ticks: 12,
            host: Some(&host),
            output: None,
            patch: None,
        },
        check_release,
        None,
        Some((check_trial, None)),
    );
    assert!(proof.ready(), "{}", proof.json()?);
    let details: serde_json::Value = serde_json::from_str(&proof.json()?)?;
    assert_eq!(details["trial_batches"], 1);
    assert_eq!(details["trial_events"], 0);
    Ok(())
}

#[test]
fn preflight_checks_real_relocated_game_host_frames() -> io::Result<()> {
    let tmp = fixture();
    let dest = tempfile::tempdir()?;
    let out = dest.path().join("verified");
    let root = tmp.path();
    let host = exe();
    let request = |host| studio::Preflight {
        target: "desktop",
        ticks: 12,
        host,
        output: Some(&out),
        patch: None,
    };
    let refused = studio::preflight_project(
        root,
        studio::GameProfile::new()?,
        request(None),
        |_, _, _| panic!("must not run a host from project data"),
    );
    assert!(!refused.ready());
    assert!(!out.exists());
    // The moving route uses translucent guide dots. Replaying after a
    // seek must produce the same pixels even with a warm opacity atlas.
    let inputs = dest.path().join("trial.json");
    fs::write(
        &inputs,
        r#"[
        {"steps":4,"events":[{"type":"order","x":585,"y":320,"queued":false}]},
        {"steps":4,"events":[{"type":"order","x":740,"y":410,"queued":true}]},
        {"steps":4,"events":[]}
    ]"#,
    )?;
    let report = studio::preflight_with_frames(
        root,
        studio::GameProfile::new()?,
        request(Some(&host)),
        check_release,
        None,
        Some((check_trial, Some(&inputs))),
    );
    assert!(report.ready(), "{}", report.json()?);
    let proof: serde_json::Value = serde_json::from_str(&report.json()?)?;
    assert_eq!(proof["trial_batches"], 3);
    assert_eq!(proof["trial_events"], 2);
    assert!(out.join("content.xrgame/Duskridge.tmj").is_file());
    Ok(())
}

#[test]
fn capture_real_trial_inputs_and_replay_across_a_packet_boundary() -> io::Result<()> {
    use super::recording::Capture;
    let temp = fixture();
    let doc = Document::load(temp.path(), None)?;
    let path = temp.path().join("accepted.json");
    let capture = Rc::new(RefCell::new(Capture::new(path.clone())?));
    let mut state = Workspace::new(doc.clone(), &exe(), Transport::Png);
    state.capture = Some(capture.clone());
    let mut ui = ConnectedPlayer::new();
    state.connect(&mut ui)?;
    until_idle(&mut state, &mut ui)?;
    state.command(&mut ui, "workbench")?;
    until_idle(&mut state, &mut ui)?;
    state.command(&mut ui, "run-trial")?;
    ui.set_paused(true);
    drain(&mut state, &mut ui)?;
    ui.set_paused(true);
    let start = ui.get_tick();
    for (steps, command) in [(0, true), (120, false), (3, true)] {
        if command {
            state.events.push(Input::Order {
                x: 585,
                y: 320,
                queued: steps > 0,
            });
        }
        assert!(state.send_frame(steps)?);
        state.receive(&mut ui, true)?;
    }
    assert_eq!(ui.get_tick(), start + 123);
    state.command(&mut ui, "stop-trial")?;
    until_idle(&mut state, &mut ui)?;
    state.client.as_mut().unwrap().close()?;
    assert!(path.is_file());
    assert!(Capture::new(path.clone()).is_err());
    let batches = studio::TrialBatch::read(Some(&path), (start + 123) as u32)?;
    assert_eq!(batches.iter().map(|b| b.events.len()).sum::<usize>(), 2);
    assert!(batches.iter().any(|b| b.steps == 0 && !b.events.is_empty()));
    check_trial(&doc, &exe(), &batches)?;
    let rejected = temp.path().join("truncated.json");
    let mut capture = Capture::new(rejected.clone())?;
    capture.start(0);
    capture.accept(
        studio::TrialBatch {
            steps: 2,
            events: vec![],
        },
        1,
    );
    assert!(capture.finish().is_err());
    assert!(!rejected.exists());
    Ok(())
}
