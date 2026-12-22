use super::*;
const GATE: &str = include_str!("../samples/gate.xr");

#[test]
fn gate_uses_the_same_signal_and_query_order_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let projection = studio::logic::source::Projection::parse(GATE)?;
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(&projection, &profile)?;
    let ast = xrack_compiler::parse_document(GATE, "gate.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "gate.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = gate_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::<String>::new()));
    let b = Rc::new(RefCell::new(Vec::<String>::new()));
    let count = Rc::new(Cell::new(1));
    let c = count.clone();
    native.on_body_count(move || c.get());
    native.on_overlaps_body(|id| id == 3);
    let log = a.clone();
    native.on_set_solid_enabled(move |enabled| log.borrow_mut().push(format!("solid {enabled}")));
    let log = a.clone();
    native.on_set_pose(move |x, y| log.borrow_mut().push(format!("set-pose {x} {y}")));
    let log = a.clone();
    native.on_orient(move |x, y| log.borrow_mut().push(format!("orient {x} {y}")));
    let c = count.clone();
    live.on_mut("body-count", move |_| Ok(Some(Value::Int(c.get()))))?;
    live.on_mut("overlaps-body", |args| {
        Ok(Some(Value::Bool(matches!(args, [Value::Int(3)]))))
    })?;
    let log = b.clone();
    live.on_mut("set-solid-enabled", move |args| {
        let [Value::Bool(enabled)] = args else {
            panic!("Expected solid state");
        };
        log.borrow_mut().push(format!("solid {enabled}"));
        Ok(None)
    })?;
    for name in ["set-pose", "orient"] {
        let log = b.clone();
        live.on_mut(name, move |args| {
            let [Value::Int(x), Value::Int(y)] = args else {
                panic!("Expected two integers");
            };
            log.borrow_mut().push(format!("{name} {x} {y}"));
            Ok(None)
        })?;
    }
    native.invoke_tick(0, 100);
    live.invoke("tick", &[Value::Int(0), Value::Int(100)])?;
    for id in [2, 3] {
        native.emit_body_entered(id);
        live.emit_signal("body-entered", &[Value::Int(id)])?;
    }
    for remaining in [1, 0] {
        count.set(remaining);
        native.emit_body_exited(3);
        live.emit_signal("body-exited", &[Value::Int(3)])?;
    }
    native.emit_body_crossed(3);
    live.emit_signal("body-crossed", &[Value::Int(3)])?;
    native.emit_ray_changed(0, 3);
    live.emit_signal("ray-changed", &[Value::Int(0), Value::Int(3)])?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        *a.borrow(),
        [
            "solid true",
            "solid false",
            "set-pose 90 75",
            "solid true",
            "set-pose 0 100",
            "orient 0 15",
            "orient 15 0"
        ]
    );
    Ok(())
}

#[test]
fn overlapping_players_open_a_solid_gate_once_and_only_the_last_exit_closes_it()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = studio::GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let player = map.place("spawn", [15 * 16, 12 * 16])?;
    let guest = map.place("actor", [21 * 16, 12 * 16])?;
    let gate = map.place("gate", [18 * 16, 12 * 16])?;
    let layers = CollisionLayers { layer: 2, mask: 1 };
    map.set_components(
        player,
        [
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "TopDownController".into(),
                Inspection::collect(&TopDownController::default()).stored,
            ),
            (
                "CollisionLayers".into(),
                Inspection::collect(&layers).stored,
            ),
        ]
        .into(),
    )?;
    map.set_components(
        guest,
        [
            (
                "Collider2D".into(),
                Inspection::collect(&Collider2D::default()).stored,
            ),
            (
                "CollisionLayers".into(),
                Inspection::collect(&layers).stored,
            ),
        ]
        .into(),
    )?;
    let gate_shape = Collider2D {
        enabled: true,
        footprint: Footprint {
            shape: Shape2D::Rectangle,
            width: 25,
            depth: 300,
            ..Default::default()
        },
    };
    let ray = RayCast2D {
        x: -400,
        ..Default::default()
    };
    let script = studio::logic::ActorSource {
        source: GATE.into(),
        ..Default::default()
    };
    map.set_components(
        gate,
        [
            ("XRack".into(), Inspection::collect(&script).stored),
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("Collider2D".into(), Inspection::collect(&gate_shape).stored),
            (
                "Area2D".into(),
                Inspection::collect(&Area2D::default()).stored,
            ),
            ("RayCast2D".into(), Inspection::collect(&ray).stored),
            (
                "CollisionLayers".into(),
                Inspection::collect(&CollisionLayers { layer: 1, mask: 2 }).stored,
            ),
        ]
        .into(),
    )?;
    let map = WorldMap::from_scene(&map.to_scene()?)?;
    let state = |session: &Session| {
        let actor = session.entity(gate).unwrap();
        let w = &session.runtime.app.world;
        (
            w.get::<Collider2D>(actor).unwrap().enabled,
            w.get::<Appearance>(actor).unwrap().yaw,
            w.get::<Area2D>(actor).unwrap().members().len(),
        )
    };
    let mut first = profile.start(&map, Default::default())?;
    assert_eq!(state(&first), (true, 0, 0));
    first.input_key("d", true);
    for _ in 0..22 {
        first.step()?;
    }
    assert_eq!(state(&first), (false, 90, 1));
    let gate_id = first.entity(gate).unwrap();
    assert_eq!(
        first
            .runtime
            .app
            .world
            .get::<Appearance>(gate_id)
            .unwrap()
            .pitch,
        15
    );
    let mut second = first.fork(&map)?;
    assert_eq!(state(&second), state(&first));
    second.pause(false);
    second.input_key("d", true);
    for session in [&mut first, &mut second] {
        session.step()?;
        assert!(
            session
                .runtime
                .app
                .world
                .current_events::<AreaEvent2D>()
                .is_empty()
        );
        let other = session.entity(guest).unwrap();
        session
            .runtime
            .app
            .world
            .get_mut::<xrack_game::transform::LocalTransform>(other)
            .unwrap()
            .set_position(1., 0., 0.);
        session.step()?;
        assert_eq!(state(session), (false, 90, 2));
        for _ in 0..30 {
            session.step()?;
        }
        assert!(session.position(player).unwrap()[0] > 2.);
        assert_eq!(state(session), (false, 90, 1));
        session
            .runtime
            .app
            .world
            .get_mut::<xrack_game::transform::LocalTransform>(other)
            .unwrap()
            .set_position(4., 0., 0.);
        session.step()?;
        assert_eq!(state(session), (true, 0, 0));
        assert_eq!(
            session.runtime.app.world.current_events::<AreaEvent2D>()[0].phase,
            AreaPhase::Exited
        );
    }
    assert_eq!(
        first.checkpoint(&map)?.encode()?,
        second.checkpoint(&map)?.encode()?
    );
    Ok(())
}

#[test]
fn collision_panel_drags_edit_one_record_and_round_trip_the_highest_layer()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::Studio;
    use xrack_testing::{Size, UiDriver};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("collision");
    super::projects::create(&root, "arena")?;
    let (app, guard) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let edit = |ui: &mut UiDriver<Studio>, verb: &str, k: i64| {
        ui.update(|w| w.invoke_data_action(format!("collision-{verb}"), k, String::new()));
        assert!(
            !ui.component().get_failed(),
            "{verb} · {}",
            ui.component().get_notice()
        );
    };
    ui.click("open-data");
    ui.click("data-collision");
    assert!(
        ui.component().get_collision_open(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("collision-next");
    assert_eq!(ui.component().get_collision_form().actor, 2);
    ui.click("collision-prev");
    assert_eq!(ui.component().get_collision_form().actor, 1);
    assert!(!ui.component().get_collision_form().attached);
    ui.click("collision-area");
    ui.click("collision-attach");
    assert!(ui.component().get_collision_form().zone);
    assert_eq!(ui.node("collision-kind").text("text"), Some("Area2D"));
    ui.click("collision-capsule");
    edit(&mut ui, "depth", 160);
    edit(&mut ui, "yaw", 45);
    let before = ui.component().get_collision_form();
    assert!(!before.range.is_empty());
    assert_eq!(before.kind, 2);
    let rect = ui.bounds("collision-drag");
    let center = [rect.x + rect.width / 2., rect.y + rect.height / 2.];
    super::drag(&mut ui, center, [center[0] + 42., center[1] - 42.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let after = ui.component().get_collision_form();
    assert_eq!((after.dx, after.dz), (before.grid, -before.grid));
    assert_ne!(after.range, before.range);
    ui.click("collision-undo");
    assert_eq!(ui.component().get_collision_form().range, before.range);
    ui.click("collision-redo");
    assert_eq!(ui.component().get_collision_form().range, after.range);
    ui.update(|w| w.invoke_data_action("collision-width".into(), 0, String::new()));
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_collision_form().span, before.span);
    ui.click("collision-areas");
    assert!(!ui.component().get_collision_form().areas);
    ui.click("collision-zoom-in");
    let zoom = ui.component().get_collision_form().grid;
    assert!(zoom < after.grid);
    ui.click("collision-fit");
    ui.click("collision-solid");
    ui.click("collision-attach");
    ui.click("collision-box");
    edit(&mut ui, "width", 75);
    ui.click("collision-ray");
    ui.click("collision-attach");
    edit(&mut ui, "radius", 35);
    assert!(!ui.component().get_collision_form().beam.is_empty());
    assert!(ui.component().get_collision_form().ignore_parent);
    assert_eq!(ui.component().get_collision_form().ignore_id, 2);
    ui.click("ray-exception");
    assert_eq!(ui.component().get_collision_form().ignore_count, 1);
    ui.click("ray-exception");
    assert_eq!(ui.component().get_collision_form().ignore_count, 0);
    ui.click("collision-undo");
    assert!(ui.component().get_collision_form().ignored);
    ui.click("collision-redo");
    assert!(!ui.component().get_collision_form().ignored);
    ui.update(|s| s.invoke_data_action("collision-ignore-object".into(), 1, String::new()));
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_collision_form().ignore_count, 0);
    ui.click("collision-layers");
    ui.click("collision-attach");
    edit(&mut ui, "layer", 31);
    edit(&mut ui, "mask", -2);
    edit(&mut ui, "mask", 31);
    let bits = ui.component().get_collision_form().bits.snapshot();
    assert!(bits[31].watched && bits[31].member && bits[0].member && !bits[0].watched);
    ui.click("collision-back");
    assert!(!ui.component().get_collision_open());
    ui.click("data-close");
    ui.click("flat");
    ui.click("ground-bounds");
    assert!(!ui.component().get_preview());
    let lines = ui.component().get_collision_lines();
    assert!(!lines.areas.is_empty() && !lines.rays.is_empty() && !lines.solids.is_empty());
    ui.click("ground-bounds");
    assert!(ui.component().get_collision_lines().solids.is_empty());
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, guard));
    let saved = WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let area = studio::play::read::<Area2D>(&saved, 1, "Area2D").unwrap();
    assert_eq!(area.footprint.yaw, 45);
    assert_eq!(area.footprint.shape, Shape2D::Capsule);
    assert_eq!(area.footprint.x, before.grid as i16);
    assert_eq!(
        studio::play::read::<CollisionLayers>(&saved, 1, "CollisionLayers").unwrap(),
        CollisionLayers {
            layer: 1 | (1 << 31),
            mask: 1 << 31
        }
    );
    assert_eq!(
        studio::play::read::<RayCast2D>(&saved, 1, "RayCast2D")
            .unwrap()
            .radius,
        35
    );
    let (mut app, _guard) = studio::open_project(&root, false)?;
    app.invoke_data_action("open".into(), 0, String::new());
    app.invoke_data_action("collision".into(), 1, String::new());
    assert_eq!(app.get_collision_form().range, after.range);
    Ok(())
}

#[test]
fn collision_tools_bind_and_send_the_same_edits_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::{CollisionForm, Studio};
    use xrack_runtime::{Component, LocaleContext, RecordValue};
    use xrack_testing::{Size, UiDriver};
    let path = "crates/xrack-game-editor/ui/studio.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../../../crates/xrack-game-editor/ui/studio.xr"),
        path,
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let live = program.create("Studio")?;
    let mut native = Studio::new();
    let locale = LocaleContext::default();
    native.set_locale_context(locale.clone());
    live.set_locale_context(locale.clone());
    native.set_tuning_open(true);
    native.set_collision_open(true);
    live.set("tuning-open", Value::Bool(true))?;
    live.set("collision-open", Value::Bool(true))?;
    let Value::Record(record) = live.get("collision-form")? else {
        panic!("Missing form")
    };
    let mut fields = record
        .fields()
        .map(|(key, v)| (key.to_owned(), v.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    for (name, n) in [
        ("actor", 8),
        ("tab", 1),
        ("grid", 50),
        ("span", 100),
        ("depth", 150),
    ] {
        fields.insert(name.into(), Value::Int(n));
    }
    fields.insert("attached".into(), Value::Bool(true));
    live.set(
        "collision-form",
        Value::Record(RecordValue::new("CollisionForm", fields.clone())),
    )?;
    native.set_collision_form(CollisionForm {
        actor: 8,
        tab: 1,
        grid: 50,
        span: 100,
        depth: 150,
        attached: true,
        ..Default::default()
    });
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let log = a.clone();
    let _a = native
        .tune()
        .connect(move |args| log.borrow_mut().push(args.clone()));
    let log = b.clone();
    let _b = live.connect("tune", move |args| {
        if let [Value::String(verb), Value::Int(n), Value::String(value)] = args {
            log.borrow_mut().push((verb.clone(), *n, value.clone()));
        }
    })?;
    let size = Size::new(1200., 740.);
    let mut ui = UiDriver::headless(native, size);
    let mut run = UiDriver::headless(live, size);
    for tag in ["en-US", "zh-CN"] {
        locale.set_locale(tag)?;
        ui.update(|_| {});
        run.update(|_| {});
        let terms = std::fs::read_to_string(format!("crates/xrack-game-editor/ui/i18n/{tag}.ftl"))?;
        let title = terms
            .lines()
            .find_map(|s| s.strip_prefix("collision-capsule = "))
            .unwrap();
        assert_eq!(ui.node("collision-capsule").text("text"), Some(title));
        assert_eq!(run.node("collision-capsule").text("text"), Some(title));
        for id in [
            "collision-capsule",
            "collision-center",
            "collision-bodies",
            "collision-monitorable",
            "collision-zoom-in",
        ] {
            ui.click(id);
            run.click(id);
        }
        let bounds = ui.bounds("collision-drag");
        let center = [bounds.x + 228., bounds.y + 171.];
        let next = [center[0] + 84., center[1] - 42.];
        super::drag(&mut ui, center, next)?;
        super::drag(&mut run, center, next)?;
        assert_eq!(*a.borrow(), *b.borrow());
        assert_eq!(
            a.borrow().last(),
            Some(&("collision-place".into(), 100, "-50".into()))
        );
    }
    assert_eq!(a.borrow().len(), 12);
    fields.insert("spatial".into(), Value::Bool(true));
    run.component().set(
        "collision-form",
        Value::Record(RecordValue::new("CollisionForm", fields.clone())),
    )?;
    ui.update(|w| {
        w.set_collision_form(CollisionForm {
            spatial: true,
            ..w.get_collision_form()
        })
    });
    for tag in ["en-US", "zh-CN"] {
        locale.set_locale(tag)?;
        ui.update(|_| {});
        run.update(|_| {});
        let messages =
            std::fs::read_to_string(format!("crates/xrack-game-editor/ui/i18n/{tag}.ftl"))?;
        let label = messages
            .lines()
            .find_map(|s| s.strip_prefix("volume-cylinder = "))
            .unwrap();
        assert_eq!(ui.node("volume-cylinder").text("text"), Some(label));
        assert_eq!(run.node("volume-cylinder").text("text"), Some(label));
        for (control, verb, value) in [
            ("volume-cylinder", "kind", 3),
            ("volume-rotate", "rotate", 0),
            ("volume-monitorable", "monitorable", 0),
            ("camera-left", "orbit", -1),
            ("sensor-in", "zoom", -1),
            ("collision-dimension", "switch", 0),
        ] {
            ui.click(control);
            run.click(control);
            assert_eq!(
                a.borrow().last(),
                Some(&(format!("collision-{verb}"), value, String::new()))
            );
            assert_eq!(*a.borrow(), *b.borrow());
        }
    }
    assert_eq!(a.borrow().len(), 24);
    fields.insert("tab".into(), Value::Int(2));
    fields.insert("ignore-count".into(), Value::Int(1));
    fields.insert("ignore-id".into(), Value::Int(3));
    fields.insert("ignored".into(), Value::Bool(true));
    for spatial in [true, false] {
        fields.insert("spatial".into(), Value::Bool(spatial));
        run.component().set(
            "collision-form",
            Value::Record(RecordValue::new("CollisionForm", fields.clone())),
        )?;
        run.update(|_| {});
        ui.update(|w| {
            w.set_collision_form(CollisionForm {
                spatial,
                tab: 2,
                ignore_id: 3,
                ignore_count: 1,
                ignored: true,
                ..w.get_collision_form()
            })
        });
        for (button, verb, n) in [
            ("ray-parent", "ignore-parent", 0),
            ("ray-previous", "ignore-select", -1),
            ("ray-next", "ignore-select", 1),
            ("ray-exception", "ignore-object", 3),
            ("ray-clear", "ignore-reset", 0),
        ] {
            ui.click(button);
            run.click(button);
            assert_eq!(*a.borrow(), *b.borrow());
            assert_eq!(
                a.borrow().last(),
                Some(&(format!("collision-{verb}"), n, String::new()))
            );
        }
    }
    assert_eq!(a.borrow().len(), 34);
    ui.click("ray-find");
    run.click("ray-find");
    ui.fill_focused("#18");
    run.fill_focused("#18");
    ui.click("ray-exception");
    run.click("ray-exception");
    assert_eq!(
        a.borrow().last(),
        Some(&("collision-ignore-find".into(), 0, "#18".into()))
    );
    assert_eq!(*a.borrow(), *b.borrow());
    ui.click("ray-exception");
    run.click("ray-exception");
    assert_eq!(
        a.borrow().last(),
        Some(&("collision-ignore-object".into(), 3, String::new()))
    );
    assert_eq!(*a.borrow(), *b.borrow());
    Ok(())
}

#[test]
fn recorded_trials_reject_unmapped_controls_and_notice_unowned_sensor_changes()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("trial");
    super::projects::create(&root, "empty")?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let player = map.place("spawn", [17 * 16, 12 * 16])?;
    let zone = map.place("sensor", [18 * 16, 12 * 16])?;
    map.set_components(
        player,
        [
            (
                "TopDownController".into(),
                Inspection::collect(&TopDownController::default()).stored,
            ),
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
        ]
        .into(),
    )?;
    map.set_components(
        zone,
        [(
            "Area2D".into(),
            Inspection::collect(&Area2D::default()).stored,
        )]
        .into(),
    )?;
    let path = root.join("scene.xrscene");
    std::fs::write(&path, map.to_scene()?)?;
    let input = tmp.path().join("controls.json");
    let recording = tmp.path().join("trial.xrreplay");
    let profile = studio::GameProfile::new()?;
    let record = || studio::record_input_replay(&root, &recording, &input, 6, None, &profile);
    let events = r#"[
        {"steps":3,"events":[{"type":"key","key":"d","down":true,"control":false,"shift":false}]},
        {"steps":3,"events":[{"type":"key","key":"d","down":false,"control":false,"shift":false},{"type":"order","x":640,"y":360,"queued":false}]}
    ]"#;
    std::fs::write(&input, events.replace("\"d\"", "\"NoSuchKey\""))?;
    assert!(record().is_err() && !recording.exists());
    std::fs::write(&input, events)?;
    record()?;
    assert_eq!(studio::verify_replay(&root, &recording)?, 6);
    assert!(record().is_err());
    let mut a = Area2D::default();
    a.monitoring = false;
    map.set_components(
        zone,
        [("Area2D".into(), Inspection::collect(&a).stored)].into(),
    )?;
    std::fs::write(&path, map.to_scene()?)?;
    let error = studio::verify_replay(&root, &recording).unwrap_err();
    assert!(error.to_string().contains("frame 1"), "{error}");
    Ok(())
}
