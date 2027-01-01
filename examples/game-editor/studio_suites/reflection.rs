use super::*;

#[test]
fn reflected_actor_sample_compiles_in_aot_and_runs_on_actual_ecs()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    use xrack_game::map::WorldMap;
    let source = include_str!("../samples/field-actor.xr");
    let yaw = Rc::new(Cell::new(10_i64));
    let mut native = field_actor_ui::ActorLogic::new();
    let input = yaw.clone();
    native.on_read_int(move |owner, path| {
        assert_eq!((owner.as_str(), path.as_str()), ("Appearance", "yaw"));
        input.get()
    });
    let out = yaw.clone();
    let _slot = native.write_int().connect(move |(owner, path, v)| {
        assert_eq!((owner.as_str(), path.as_str()), ("Appearance", "yaw"));
        out.set(*v);
    });
    let dir = std::env::temp_dir().join(format!("ecs-actor-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let file = dir.join("scene.xrscene");
    let mut map = WorldMap::new([32, 20], [32, 32])?;
    let id = map.place("camp", [300, 300])?;
    map.set_components(
        id,
        [("Appearance".into(), [("yaw".into(), "10".into())].into())].into(),
    )?;
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), id as f64, 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(source.into());
    app.invoke_action("xr-apply".into());
    assert!(app.get_xr_attached(), "{}", app.get_notice());
    app.invoke_action("xr-preview".into());
    assert!(
        app.get_xr_result().contains("Read  Appearance.yaw = 10"),
        "{} / {}",
        app.get_notice(),
        app.get_xr_result()
    );
    assert!(app.get_xr_result().contains("Write  Appearance.yaw ← 12"));
    for expected in [1, 2, 3, 1] {
        app.invoke_action("xr-step".into());
        assert_eq!(
            app.get_xr_cards()
                .iter()
                .filter(|c| c.current)
                .map(|c| c.key)
                .collect::<Vec<_>>(),
            [expected],
            "{}",
            app.get_xr_result()
        );
    }
    assert_eq!(app.get_points()[0].yaw, 10.);
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    for frame in 0..3 {
        native.invoke_tick(frame, 100);
        if frame != 0 {
            app.invoke_action("step".into());
        }
        assert_eq!(
            app.get_points()[0].yaw,
            yaw.get() as f64,
            "{}",
            app.get_notice()
        );
    }
    app.invoke_action("save-game".into());
    app.invoke_action("step".into());
    app.invoke_action("restore-game".into());
    assert_eq!(app.get_points()[0].yaw, 16., "{}", app.get_notice());
    app.invoke_action("stop".into());
    assert_eq!(app.get_points()[0].yaw, 10.);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn reflected_actor_palette_uses_plugin_metadata_and_readonly_rules()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Component, Reflect};
    #[derive(Clone, Default, Component, Reflect)]
    struct Supplies {
        #[inspect(label = "Ammo", min = 0, max = 8)]
        rounds: i32,
        active: bool,
        factor: f32,
        #[inspect(read_only)]
        generation: u32,
        #[ecs(skip)]
        private_seed: i32,
    }
    assert_eq!(Supplies::default().private_seed, 0);
    let file = std::env::temp_dir().join(format!("ecs-plugin-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open_with(&file, &[], |reg| reg.register::<Supplies>("Supplies"))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Supplies")?;
    ui.click("toggle-component");
    ui.click("xr-tab");
    ui.click("xr-new");
    ui.click("xr-show-fields");
    let list = ui.component().get_xr_fields();
    assert_eq!(list.len(), 4, "{}", ui.component().get_notice());
    assert_eq!(list[0].kind, "int");
    assert!(list[0].caption.contains("Ammo"));
    assert_eq!(list[1].kind, "bool");
    assert_eq!(list[2].kind, "float");
    assert!(!list[3].writable);
    assert!(!list.iter().any(|r| r.path == "private_seed"));
    ui.update(|app| app.invoke_send("xr-write".into(), 3., 0., 0., 0.));
    assert!(ui.component().get_failed());
    ui.click("xr-search");
    ui.fill_focused("Ammo");
    assert_eq!(ui.component().get_xr_field_count(), 1);
    field(&mut ui, 0, "xr-read-field");
    assert!(
        ui.component()
            .get_xr_source()
            .contains("let value1 = root.read-int(\"Supplies\", \"rounds\");"),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-show-fields");
    field(&mut ui, 0, "xr-write-field");
    ui.update(|app| {
        app.set_xr_left("value1 + 1".into());
        app.invoke_action("xr-set".into());
    });
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-run");
    assert!(
        ui.component()
            .get_xr_result()
            .contains("Supplies.rounds ← 1"),
        "{}",
        ui.component().get_xr_result()
    );
    let text = ui.component().get_xr_source();
    ui.click("undo");
    assert!(!ui.component().get_xr_source().contains("value1 + 1"));
    ui.click("redo");
    assert_eq!(ui.component().get_xr_source(), text);
    for bad in [
        text.replace("rounds", "generation"),
        text.replace("rounds", "private_seed"),
        text.replace("rounds", "factor"),
        text.replace("Supplies", "Unknown"),
    ] {
        ui.update(|app| {
            app.set_xr_buffer(bad);
            app.invoke_action("xr-apply".into());
        });
        assert!(
            ui.component().get_failed(),
            "{}",
            ui.component().get_notice()
        );
        assert_eq!(ui.component().get_xr_source(), text);
    }
    let combined = text
        .replace(
            "    public function tick",
            r#"    signal write-bool(owner: string, path: string, value: bool);
    callback read-bool(owner: string, path: string) -> bool;
    signal write-float(owner: string, path: string, value: float);
    callback read-float(owner: string, path: string) -> float;
    public function tick"#,
        )
        .replace(
            "let angle =",
            r#"root.write-bool.emit("Supplies", "active", true);
        let active = root.read-bool("Supplies", "active");
        root.write-float.emit("Supplies", "factor", 1.5);
        let factor = root.read-float("Supplies", "factor");
        if active {
            root.write-int.emit("Supplies", "rounds", 3);
        } else {}
        let angle ="#,
        );
    ui.update(|app| {
        app.set_xr_buffer(combined.clone());
        app.invoke_action("xr-apply".into());
    });
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-run");
    let trace = ui.component().get_xr_result();
    assert!(
        trace.contains("Read  Supplies.active = true")
            && trace.contains("Read  Supplies.factor = 1.5")
            && trace.contains("Supplies.rounds ← 3"),
        "{trace} {}",
        ui.component().get_notice()
    );
    ui.update(|app| {
        app.set_xr_query(String::new());
        app.invoke_action("play".into());
        assert!(app.get_playing(), "{}", app.get_notice());
        app.set_xr_palette(true);
        app.invoke_action("xr-search".into());
    });
    let fields = ui.component().get_xr_fields();
    assert_eq!(fields[0].value, "3");
    assert_eq!(fields[1].value, "true");
    assert_eq!(fields[2].value, "1.5");
    ui.update(|app| {
        app.invoke_action("stop".into());
        app.invoke_action("xr-open".into());
        app.set_xr_buffer(combined.replace("value1 + 1", "value1 + 9"));
        app.invoke_action("xr-apply".into());
        app.invoke_action("xr-preview".into());
    });
    assert!(ui.component().get_failed());
    ui.update(|app| app.invoke_action("play".into()));
    assert!(!ui.component().get_playing());
    Ok(())
}

#[test]
fn reflected_actor_writes_across_objects_are_atomic_and_snapshots_are_independent()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let file = std::env::temp_dir().join(format!("actor-batch-{}.xrscene", std::process::id()));
    let mut map = WorldMap::new([32, 20], [32, 32])?;
    // The second object reaches the reflected upper limit at tick zero.
    let source =
        include_str!("../samples/field-actor.xr").replace("(angle + 2) % 360", "angle + 1");
    for (x, yaw) in [(100, "1"), (300, "359")] {
        let id = map.place("camp", [x, 140])?;
        map.set_components(
            id,
            [
                ("Appearance".into(), [("yaw".into(), yaw.into())].into()),
                ("XRack".into(), [("source".into(), source.clone())].into()),
            ]
            .into(),
        )?;
    }
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    assert_eq!(
        app.get_points().iter().map(|p| p.yaw).collect::<Vec<_>>(),
        [2., 0.]
    );
    app.invoke_action("step".into());
    assert!(app.get_failed() && app.get_paused(), "{}", app.get_notice());
    assert_eq!(
        app.get_points().iter().map(|p| p.yaw).collect::<Vec<_>>(),
        [2., 0.]
    );
    // Viewport yaw wraps at 360. Check both underlying ECS values as well.
    for (object, expected) in map.objects.iter().zip(["2", "360"]) {
        app.invoke_send("select".into(), f64::from(object.id), 0., 0., 0.);
        app.invoke_action("xr-open".into());
        app.set_xr_palette(true);
        app.invoke_action("xr-search".into());
        let entries = app.get_xr_fields();
        let yaw = entries
            .iter()
            .find(|field| field.owner == "Appearance" && field.path == "yaw")
            .unwrap();
        assert_eq!(yaw.value, expected);
    }
    app.invoke_action("stop".into());
    assert_eq!(
        app.get_points().iter().map(|p| p.yaw).collect::<Vec<_>>(),
        [1., 359.]
    );
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn reflected_event_preview_and_world_route_match_native_rust_signals()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    let file = event_scene("delivery")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    let source = include_str!("../samples/events.xr");
    app.set_xr_buffer(source.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let cards = app.get_xr_cards();
    assert_eq!(
        cards.iter().map(|c| c.entry).collect::<Vec<_>>(),
        [true, false, true, false]
    );
    app.invoke_action("xr-preview".into());
    assert!(
        app.get_xr_result().contains("turn-by(1) = 11"),
        "{}",
        app.get_xr_result()
    );
    app.invoke_send("xr-select".into(), 2., 0., 0., 0.);
    assert_eq!(app.get_xr_trigger(), "second");
    app.set_xr_frame("2".into());
    app.invoke_action("xr-preview".into());
    assert!(
        app.get_xr_result().contains("resize(150)"),
        "{} / {}",
        app.get_notice(),
        app.get_xr_result()
    );
    assert_eq!(
        app.get_xr_cards()
            .iter()
            .map(|c| c.visited)
            .collect::<Vec<_>>(),
        [false, false, true, true]
    );
    assert_eq!(app.get_points()[0].yaw, 10.);
    assert_eq!(app.get_points()[0].size_factor, 1.);
    app.invoke_send("xr-bind".into(), 3., 0., 4., 0.);
    assert!(app.get_failed());
    assert_eq!(app.get_xr_source(), source);

    let mut native = events_ui::ActorLogic::new();
    let yaw = Rc::new(Cell::new(10));
    let scale = Rc::new(Cell::new(100));
    let v = yaw.clone();
    native.on_turn_by(move |d| {
        v.set(v.get() + d);
        v.get()
    });
    let v = scale.clone();
    native.on_resize(move |s| v.set(s));
    let events = Rc::new(Cell::new(0));
    let n = events.clone();
    let c = native.second().connect(move |seconds| n.set(*seconds));
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    for frame in 0..=100 {
        if frame > 0 {
            app.invoke_action("step".into());
        }
        native.invoke_tick(frame, 100);
        if frame > 0 && frame % 50 == 0 {
            native.emit_second(frame / 50);
        }
        assert_eq!(
            app.get_points()[0].yaw,
            yaw.get() as f64,
            "frame {frame} / {}",
            app.get_notice()
        );
        assert_eq!(
            app.get_points()[0].size_factor,
            scale.get() as f64 / 100.,
            "frame {frame} / {}",
            app.get_notice()
        );
    }
    assert_eq!(events.get(), 2);
    c.disconnect();
    native.emit_second(3);
    assert_eq!(events.get(), 2);
    assert_eq!(scale.get(), 100);
    app.invoke_action("save-game".into());
    app.invoke_action("restore-game".into());
    assert_eq!(app.get_points()[0].yaw, 111.);
    assert_eq!(app.get_points()[0].size_factor, 1.5);
    app.invoke_action("stop".into());
    assert_eq!(app.get_points()[0].yaw, 10.);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn reflected_event_palette_adds_calls_and_removes_subscriptions_transactionally()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("palette")?;
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    ui.click("xr-tab");
    ui.click("xr-new");
    ui.click("xr-show-fields");
    ui.click("xr-events-tab");
    assert_eq!(ui.component().get_xr_mode(), 2);
    let list = ui.component().get_xr_fields();
    let ready = list.iter().position(|r| r.path == "ready").unwrap();
    field(&mut ui, ready, "xr-add-event");
    assert_eq!(
        ui.component().get_xr_trigger(),
        "ready",
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_xr_source().contains("on root.ready(id)"));
    ui.click("xr-show-fields");
    ui.click("xr-methods-tab");
    let list = ui.component().get_xr_fields();
    let turn = list.iter().position(|r| r.path == "turn-by").unwrap();
    field(&mut ui, turn, "xr-add-call");
    let text = ui.component().get_xr_source();
    assert!(
        text.contains("let value1 = root.turn-by(1);"),
        "{} / {text}",
        ui.component().get_notice()
    );
    ui.click("xr-run");
    assert!(ui.component().get_xr_result().contains("turn-by(1) = 11"));
    ui.click("xr-show-fields");
    ui.click("xr-events-tab");
    field(&mut ui, ready, "xr-remove-event");
    assert!(!ui.component().get_xr_source().contains("on root.ready"));
    assert!(!ui.component().get_xr_source().contains("root.turn-by("));
    ui.click("undo");
    assert_eq!(ui.component().get_xr_source(), text);
    for invalid in [
        text.replace("degrees: int", "degrees: bool"),
        text.replace("turn-by", "unknown-method"),
        text.replace("ready", "not-registered"),
        text.replace("ready", "damaged"),
    ] {
        ui.update(|app| {
            app.set_xr_buffer(invalid);
            app.invoke_action("xr-apply".into())
        });
        assert!(
            ui.component().get_failed(),
            "{}",
            ui.component().get_notice()
        );
        assert_eq!(ui.component().get_xr_source(), text);
    }
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn reflected_event_and_method_changes_share_the_field_transaction_and_reload_boundary()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("reload")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    let source = r#"export component ActorLogic inherits Object {
        callback turn-by(degrees: int) -> int;
        callback resize(percent: int);
        callback read-int(owner: string, path: string) -> int;
        signal write-int(owner: string, path: string, value: int);
        signal pose(yaw: int, scale: int);
        signal tilt(pitch: int, roll: int);
        signal drive(vx: int, vz: int);
        public function tick(frame: int, hp: int) {
            let angle = root.turn-by(2);
            let current = root.read-int("Appearance", "yaw");
            root.write-int.emit("Appearance", "yaw", current + 1);
            if frame == 1 {
                root.resize(301);
            } else {}
        }
        signal ready(id: int);
        on root.ready(id) => {
            let start = root.turn-by(5);
        }
    }"#;
    app.set_xr_buffer(source.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("xr-preview".into());
    let log = app.get_xr_result();
    assert!(
        log.contains("turn-by(2) = 12")
            && log.contains("Read  Appearance.yaw = 12")
            && log.contains("Write  Appearance.yaw ← 13"),
        "{log}"
    );
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    assert_eq!(app.get_points()[0].yaw, 18., "{}", app.get_notice());
    app.invoke_action("step".into());
    assert!(app.get_failed() && app.get_paused(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 18.);
    for command in ["step", "pause", "reload-logic"] {
        app.invoke_action(command.into());
        assert!(
            app.get_failed() && app.get_paused(),
            "{command}: {}",
            app.get_notice()
        );
        assert_eq!(app.get_points()[0].yaw, 18.);
    }

    // Only a fresh session can accept a patch. Reload a repaired script at
    // the same boundary, then verify the next patch preserves live progress.
    app.invoke_action("restart".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 18.);
    let source = source.replace("root.resize(301)", "root.resize(100)");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let mut repaired = map.scene.components(1).unwrap().clone();
    repaired
        .get_mut("XRack")
        .unwrap()
        .insert("source".into(), source.clone());
    map.set_components(1, repaired)?;
    std::fs::write(&file, map.to_scene()?)?;
    app.invoke_action("reload-logic".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("step".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 21.);
    let mut fields = map.scene.components(1).unwrap().clone();
    fields.get_mut("XRack").unwrap().insert(
        "source".into(),
        source.replace("root.turn-by(2)", "root.turn-by(3)"),
    );
    map.set_components(1, fields)?;
    std::fs::write(&file, map.to_scene()?)?;
    app.invoke_action("reload-logic".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 21.);
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[0].yaw, 25.);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn rust_module_and_linked_actor_share_one_profile_across_worlds()
-> Result<(), Box<dyn std::error::Error>> {
    use rotor::RotorModule;
    use std::{collections::BTreeMap, time::Duration};
    let profile = studio::GameProfile::new()?.with::<RotorModule>()?;
    assert!(profile.clone().with::<RotorModule>().is_err());
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("project");
    projects::create(&dir, "empty")?;
    let path = dir.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut data = map.scene.components(1).cloned().unwrap_or_default();
    profile.attach_data(&mut data, "Rotor")?;
    profile.attach_data(&mut data, "XRack")?;
    map.set_components(1, data)?;
    std::fs::write(&path, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project_with_profile(&dir, false, profile.clone())?;
    let actor = rotor::SCRIPT;
    let name = rotor::NAME;
    std::fs::create_dir(dir.join("scripts"))?;
    std::fs::write(dir.join(name), actor)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_file(name.into());
    for cmd in ["xr-file-link", "save", "play", "pause", "step"] {
        app.invoke_action(cmd.into());
        assert!(!app.get_failed(), "{cmd} · {}", app.get_notice());
    }
    assert_eq!(app.get_points()[0].yaw, 7.);
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("scripts/Rotor.xr.fields.json"))?)?;
    assert!(
        meta["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field["owner"] == "Rotor"
                && field["path"] == "angle"
                && field["kind"] == "int"
                && field.get("value").is_none())
    );
    assert!(studio::check_project(&dir, 1).is_err());
    assert_eq!(
        studio::check_project_with_profile(&dir, 1, profile.clone())?,
        1
    );
    let source = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    let exported = tmp.path().join("exported");
    studio::build_project_with_profile(&dir, &exported, false, profile.clone())?;
    assert_eq!(
        std::fs::read_to_string(exported.join(rotor::NAME))?,
        rotor::SCRIPT
    );
    assert_eq!(
        studio::check_project_with_profile(&exported, 2, profile.clone())?,
        2
    );
    let mut sim = xrack_game_editor::Simulation::with_profile(
        source.clone(),
        Default::default(),
        false,
        BTreeMap::new(),
        profile,
    )?;
    sim.advance_to(Duration::from_millis(20))?;
    let angle = |sim: &xrack_game_editor::Simulation| {
        sim.session.inspect(1, "Rotor").unwrap().stored["angle"].clone()
    };
    assert_eq!(angle(&sim), "7");
    let mut replica = sim.session.fork(&source)?;
    assert_eq!(replica.profile().modules(), sim.session.profile().modules());
    let copy = replica.spawn(1)?;
    replica.step().map_err(std::io::Error::other)?;
    for id in [1, copy] {
        assert_eq!(replica.inspect(id, "Rotor").unwrap().stored["angle"], "14");
    }
    assert_eq!(replica.retire(copy)?, 1);
    assert_eq!(angle(&sim), "7");
    let mut restored = sim.restored(&sim.checkpoint()?)?;
    restored.advance_to(Duration::from_millis(40))?;
    assert_eq!(angle(&restored), "14");
    let mut changed = source;
    changed.place("guard", [800, 400])?;
    let mut next = restored.reconfigured(changed, Default::default(), Default::default())?;
    next.advance_to(Duration::from_millis(60))?;
    assert_eq!(angle(&next), "21");
    Ok(())
}
