use super::*;

#[test]
fn actor_source_has_identical_signal_delivery() -> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    let source = studio::logic::source::EXAMPLE;
    let doc = xrack_compiler::parse_document(source, "actor.xr", None)?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "actor.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut a = actor_ui::ActorLogic::new();
    let x = Rc::new(RefCell::new(Vec::new()));
    let y = x.clone();
    let _a = a.pose().connect(move |args| y.borrow_mut().push(*args));
    let b = Rc::new(RefCell::new(Vec::new()));
    let z = b.clone();
    let _b = live.connect("pose", move |args| {
        if let [Value::Int(yaw), Value::Int(scale)] = args {
            z.borrow_mut().push((*yaw, *scale))
        }
    })?;
    for (frame, hp) in [(12, 100), (180, 49), (364, 50)] {
        a.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    assert_eq!(*x.borrow(), [(24, 100), (0, 125), (8, 100)]);
    assert_eq!(*b.borrow(), *x.borrow());
    Ok(())
}

#[test]
fn mutable_actor_branches_preserve_local_values_and_signal_delivery()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    let source = include_str!("../samples/countdown.xr");
    use studio::logic::source::Projection;
    let plan = Projection::parse(source)?;
    assert_eq!(plan.nodes[3].assignment.as_deref(), Some("angle"));
    assert!(Projection::parse(&source.replace("let mut", "let")).is_err());
    assert!(
        Projection::parse(&plan.assignment_after(1)?)?.nodes[2]
            .assignment
            .is_some()
    );
    assert!(plan.assignment_after(0).is_err());
    let expanded = source.replace("angle += 45;", &"angle += 1;".repeat(82));
    assert!(Projection::parse(&expanded)?.nodes.len() > 80);
    assert!(
        Projection::parse(&source.replace("angle += 45;", &"angle += 1;".repeat(130))).is_err()
    );
    let doc = xrack_compiler::parse_document(source, "actor.xr", None)?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "actor.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut a = countdown_ui::ActorLogic::new();
    let x = Rc::new(RefCell::new(Vec::new()));
    let y = x.clone();
    let _a = a.pose().connect(move |args| y.borrow_mut().push(*args));
    let b = Rc::new(RefCell::new(Vec::new()));
    let z = b.clone();
    let _b = live.connect("pose", move |args| {
        if let [Value::Int(yaw), Value::Int(scale)] = args {
            z.borrow_mut().push((*yaw, *scale))
        }
    })?;
    for (frame, hp) in [(12, 100), (180, 49), (364, 50)] {
        a.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    assert_eq!(*x.borrow(), [(0, 100), (225, 100), (0, 100)]);
    assert_eq!(*b.borrow(), *x.borrow());
    Ok(())
}

#[test]
fn actor_graph_is_source_backed_transactional_and_playable()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-nodes-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let map = dir.join("blueprint.xrscene");
    let path = dir.join("demo.xr");
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    assert_eq!(app.get_panel(), 10);
    assert_eq!(
        app.get_xr_cards().len(),
        5,
        "{} / {}",
        app.get_notice(),
        app.get_xr_result()
    );
    assert!(!app.get_xr_attached());
    app.invoke_action("xr-create".into());
    assert!(app.get_xr_attached(), "{}", app.get_notice());
    let template = app.get_xr_source();
    assert_eq!(template, studio::logic::source::EXAMPLE);
    app.invoke_action("xr-preview".into());
    assert!(
        app.get_xr_result().contains("125%"),
        "{} / {}",
        app.get_notice(),
        app.get_xr_result()
    );
    assert_eq!(
        app.get_xr_cards()
            .iter()
            .map(|n| n.visited)
            .collect::<Vec<_>>(),
        [true, true, true, true, false],
        "{}",
        app.get_xr_result()
    );
    app.invoke_action("xr-step".into());
    assert!(app.get_xr_cards().iter().any(|n| n.current));
    app.set_xr_hp("50".into());
    app.invoke_action("xr-preview".into());
    assert!(app.get_xr_cards()[4].visited && !app.get_xr_cards()[3].visited);
    app.invoke_send("xr-bind".into(), 2., 0., 4., 0.);
    assert!(app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_xr_source(), template);
    app.invoke_send("xr-connect".into(), 2., 0., 12., 0.);
    assert!(app.get_failed());
    app.invoke_send("xr-select".into(), 1., 0., 10., 50.);
    app.invoke_action("xr-delete".into());
    assert!(app.get_failed(), "removing a used local must fail");
    assert_eq!(app.get_xr_source(), template);
    app.invoke_send("xr-pin".into(), 2., 2., 0., 0.);
    app.invoke_action("xr-tilt".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(
        app.get_xr_source()
            .contains("100);\n            root.tilt.emit(15, 0);")
    );
    app.invoke_send("xr-data".into(), 0., 0., 0., 0.);
    app.invoke_send("xr-bind".into(), 5., 1., -1., 0.);
    assert!(
        app.get_xr_source().contains("tilt.emit(15, frame);"),
        "{}",
        app.get_notice()
    );
    app.invoke_send("xr-connect".into(), 5., 0., 0., 0.);
    assert!(
        app.get_xr_source().find("tilt.emit").unwrap()
            < app.get_xr_source().find("let angle").unwrap(),
        "{}",
        app.get_notice()
    );
    app.invoke_action("undo".into());
    app.invoke_action("undo".into());
    app.invoke_action("undo".into());
    assert_eq!(app.get_xr_source(), template);
    app.invoke_action("redo".into());
    assert!(app.get_xr_source().contains("tilt.emit"));
    app.invoke_action("undo".into());
    let edited = template
        .replace("let angle", "// Scene comment { ; }\n        let angle")
        .replace("100);", "110);");
    app.set_xr_buffer(edited.clone());
    app.invoke_action("xr-apply".into());
    assert_eq!(app.get_xr_source(), edited, "{}", app.get_notice());
    app.invoke_send("xr-select".into(), 1., 0., 0., 0.);
    app.set_xr_left("(frame + 3) * 2".into());
    app.invoke_action("xr-set".into());
    let changed = edited.replace("frame * 2 % 360", "(frame + 3) * 2");
    assert_eq!(app.get_xr_source(), changed, "{}", app.get_notice());
    app.set_xr_file(path.to_string_lossy().into_owned());
    app.invoke_action("xr-export".into());
    assert_eq!(std::fs::read_to_string(&path)?, changed);
    app.invoke_action("xr-export".into());
    assert!(app.get_failed());
    std::fs::write(&path, "import \"other.xr\";")?;
    app.invoke_action("xr-import".into());
    assert!(app.get_failed());
    assert_eq!(app.get_xr_source(), changed);
    std::fs::write(&path, &changed)?;
    app.invoke_action("xr-detach".into());
    assert!(!app.get_xr_attached());
    app.invoke_action("xr-import".into());
    app.invoke_action("save".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    std::fs::remove_file(&path)?;
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    assert_eq!(app.get_xr_source(), changed);
    app.invoke_action("play".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[0].yaw, 8.);
    assert_eq!(app.get_points()[0].size_factor, 1.1);
    app.invoke_action("xr-delete".into());
    assert!(app.get_failed());
    app.invoke_action("stop".into());
    assert_eq!(app.get_points()[0].yaw, 0.);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn actor_blueprint_pin_gestures_and_source_commit() -> Result<(), Box<dyn std::error::Error>> {
    let map = std::env::temp_dir().join(format!("actor-pins-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&map, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("xr-tab");
    assert_eq!(
        ui.component().get_panel(),
        10,
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-new");
    assert!(
        ui.component().get_xr_attached(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-run");
    assert!(!ui.component().get_xr_hot().is_empty());
    // Connect tick.frame to the scale input on the true branch via pointer drag.
    drag_payload(&mut ui, [190., 326.], [714., 354.]);
    assert!(
        ui.component().get_xr_source().contains("angle, frame);"),
        "{} / {}",
        ui.component().get_notice(),
        ui.component().get_xr_source()
    );
    ui.click("undo");
    assert_eq!(
        ui.component().get_xr_source(),
        studio::logic::source::EXAMPLE
    );
    drag_payload(&mut ui, [638., 326.], [714., 476.]);
    assert!(
        ui.component()
            .get_xr_source()
            .contains("125);\n            root.pose.emit(angle, 100);"),
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    drag(&mut ui, [530., 265.], [538., 293.])?;
    assert_eq!(ui.component().get_xr_cards()[2].y, 102);
    ui.click("xr-arrange");
    assert_eq!(ui.component().get_xr_cards()[2].y, 74);
    ui.click("xr-text-tab");
    ui.update(|a| a.set_xr_buffer("export component Broken".into()));
    ui.click("xr-commit");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_xr_buffer(), "export component Broken");
    assert_eq!(
        ui.component().get_xr_source(),
        studio::logic::source::EXAMPLE
    );
    ui.click("xr-reset");
    ui.click("xr-graph-tab");
    ui.click("xr-back");
    assert_eq!(ui.component().get_panel(), 0);
    Ok(())
}

#[test]
fn actor_drive_is_a_fixed_step_rust_slot_and_stops_when_not_emitted()
-> Result<(), Box<dyn std::error::Error>> {
    let map = std::env::temp_dir().join(format!("actor-motion-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("model".into());
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-drive".into());
    assert!(
        app.get_xr_source().contains("root.drive.emit(2, 0)"),
        "{}",
        app.get_notice()
    );
    app.set_xr_buffer(app.get_xr_source().replace(
        "root.drive.emit(2, 0);",
        "if frame < 2 { root.drive.emit(2, 0); } else {}",
    ));
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("play".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let start = app.get_points()[0].x;
    for _ in 0..4 {
        app.invoke_action("step".into());
    }
    assert!(
        (app.get_points()[0].x - start - 0.08).abs() < 1e-6,
        "{} → {} / {}",
        start,
        app.get_points()[0].x,
        app.get_notice()
    );
    app.invoke_action("stop".into());
    assert!((app.get_points()[0].x - start).abs() < 1e-6);
    Ok(())
}

#[test]
fn actor_trace_separates_statements_on_one_line_and_rejects_external_code()
-> Result<(), Box<dyn std::error::Error>> {
    let map = std::env::temp_dir().join(format!("actor-trace-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    let text = studio::logic::source::EXAMPLE.replace('\n', " ");
    app.set_xr_buffer(text.clone());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("xr-preview".into());
    assert_eq!(
        app.get_xr_cards()
            .iter()
            .map(|n| n.visited)
            .collect::<Vec<_>>(),
        [true, true, true, true, false],
        "{}",
        app.get_xr_result()
    );
    for expected in [1, 2, 3] {
        app.invoke_action("xr-step".into());
        assert_eq!(
            app.get_xr_cards()
                .iter()
                .filter(|n| n.current)
                .map(|n| n.key)
                .collect::<Vec<_>>(),
            [expected],
            "{}",
            app.get_xr_result()
        );
    }
    assert!(
        app.get_xr_result().contains("angle = 48"),
        "{}",
        app.get_xr_result()
    );
    for broken in [
        text.replace("frame * 2 % 360", "root.tick(frame, hp)"),
        text.replace("root.pose.emit(angle, 125);", "root.tick(1, 1);"),
        text.replace("frame * 2 % 360", "missing-local"),
        text.replace("frame * 2 % 360", "@text-file(\"no-file.txt\")"),
        text.replace("frame * 2 % 360", "true"),
        " ".repeat(8193),
    ] {
        app.set_xr_buffer(broken);
        app.invoke_action("xr-apply".into());
        assert!(app.get_failed(), "{}", app.get_notice());
        assert_eq!(app.get_xr_source(), text);
    }
    app.invoke_action("play".into());
    assert!(!app.get_playing());
    app.invoke_action("close-panel".into());
    assert_eq!(app.get_panel(), 10);
    Ok(())
}

#[test]
fn actor_reload_rejects_invalid_source_without_disturbing_live_tick()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("actor-reload-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let file = dir.join("reload.xrscene");
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    for name in [
        "xr-open",
        "xr-create",
        "close-panel",
        "save",
        "play",
        "step",
    ] {
        app.invoke_action(name.into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    assert_eq!(app.get_points()[0].yaw, 2.);
    let replace = |value: &str| -> Result<(), Box<dyn std::error::Error>> {
        let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
        let mut fields = map.scene.components(1).unwrap().clone();
        fields
            .get_mut("XRack")
            .unwrap()
            .insert("source".to_owned(), value.into());
        map.set_components(1, fields)?;
        std::fs::write(&file, map.to_scene()?)?;
        Ok(())
    };
    replace(&studio::logic::source::EXAMPLE.replace("frame * 2", "frame * 5"))?;
    app.invoke_action("reload-logic".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 5.);
    replace("export component Bad")?;
    app.invoke_action("reload-logic".into());
    assert!(app.get_failed());
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[0].yaw, 10.);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn functions_expand_as_typed_nodes_and_survive_without_the_library()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("mf-tools-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.invoke_action("save".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("function-library");
    ui.update(|a| a.set_function_name("Two-tone checks".into()));
    ui.click("fn-store");
    assert!(!ui.component().get_dirty());
    assert_eq!(
        ui.component().get_function_list().len(),
        1,
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_send("graph-node".into(), 3., 0., 0., 0.);
    app.set_function_open(true);
    app.invoke_send("mf-select".into(), 0., 0., 0., 0.);
    assert_eq!(app.get_function_name(), "Two-tone checks");
    let before = app.get_program_text();
    app.invoke_action("mf-wrap".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_graph_nodes().len(), 6);
    let code = app.get_program_text();
    assert_ne!(code, before);
    app.invoke_action("undo".into());
    assert_eq!(app.get_program_text(), before);
    app.invoke_action("redo".into());
    app.invoke_action("mf-remove".into());
    app.invoke_action("save".into());
    let (mut again, _scope) = studio::open_project(&dir, false)?;
    again.invoke_send("select".into(), 1., 0., 0., 0.);
    again.invoke_action("graph-material".into());
    assert_eq!(again.get_program_text(), code);
    studio::check_project(&dir, 4)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn input_scripts_accept_named_actions_and_vectors_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::Vector3D;
    let source = include_str!("../samples/actions.xr");
    let projection = studio::logic::source::Projection::parse(source)?;
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(&projection, &profile)?;
    let ast = xrack_compiler::parse_document(source, "actions.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "actions.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = actions_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let sample = Vector3D::new(-0.6, 0., 0.8);
    native.on_input_movement(move || sample);
    let trace = a.clone();
    native.on_set_velocity(move |v| trace.borrow_mut().push(Value::Vector3D(v)));
    let trace = a.clone();
    native.on_turn_by(move |n| {
        trace.borrow_mut().push(Value::Int(n));
        n
    });
    live.on_mut("input-movement", move |_| Ok(Some(Value::Vector3D(sample))))?;
    let trace = b.clone();
    live.on_mut("set-velocity", move |args| {
        trace.borrow_mut().push(args[0].clone());
        Ok(None)
    })?;
    let trace = b.clone();
    live.on_mut("turn-by", move |args| {
        trace.borrow_mut().push(args[0].clone());
        Ok(Some(args[0].clone()))
    })?;
    for hp in [100, 0] {
        native.invoke_tick(1, hp);
        live.invoke("tick", &[Value::Int(1), Value::Int(hp)])?;
    }
    for (name, down) in [("left", true), ("interact", false), ("interact", true)] {
        native.emit_action_changed(name.into(), down);
        live.emit_signal(
            "action-changed",
            &[Value::String(name.into()), Value::Bool(down)],
        )?;
    }
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        a.borrow().as_slice(),
        &[
            Value::Vector3D(sample),
            Value::Vector3D(Vector3D::default()),
            Value::Int(90)
        ]
    );
    Ok(())
}

#[test]
fn stored_actor_scalars_and_bounded_loops_match_aot_and_play()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    use studio::logic::{
        ActorSource,
        host::{ActorDefault, ActorInputs, live::Plan},
        source::Projection,
    };
    use xrack_ecs::Inspection;
    let text = include_str!("../samples/stateful.xr");
    let doc = Projection::for_editor(text)?;
    assert!(doc.source_only.is_some());
    assert_eq!(doc.text, text);
    assert!(doc.nodes.iter().any(|n| n.span.line == 11));
    let document = xrack_compiler::parse_document(text, "stateful.xr", None)?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&document, "stateful.xr", Some(&[]))?;
    let program = xrack_interpreter::Program::from_module(&module)?;
    let instance = program.create("ActorLogic")?;
    assert!(instance.get("visits").is_err());
    assert!(instance.set("visits", Value::Int(9)).is_err());
    let mut native = stateful_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(vec![]));
    let output = a.clone();
    let _a = native.pose().connect(move |v| output.borrow_mut().push(*v));
    let b = Rc::new(RefCell::new(vec![]));
    let output = b.clone();
    let _b = instance.connect("pose", move |args| {
        if let [Value::Int(a), Value::Int(b)] = args {
            output.borrow_mut().push((*a, *b));
        }
    })?;
    let profile = studio::GameProfile::new()?;
    let mut map = xrack_game::map::WorldMap::new([36, 24], [100, 100])?;
    let mut ids = vec![];
    for n in 1..=2 {
        let id = map.place("actor", [n * 500, 100])?;
        let actor = ActorSource {
            source: text.into(),
            ..Default::default()
        };
        let inputs = ActorInputs {
            values: vec![ActorDefault {
                name: "stride".into(),
                value: n.to_string(),
            }],
        };
        map.set_components(
            id,
            [
                ("ActorInputs".into(), Inspection::collect(&inputs).stored),
                ("XRack".into(), Inspection::collect(&actor).stored),
                (
                    "Appearance".into(),
                    Inspection::collect(&studio::play::Appearance::default()).stored,
                ),
            ]
            .into(),
        )?;
        ids.push(id);
    }
    let mut session = profile.start(&map, Plan::new(None, Some(ids[0])))?;
    assert_eq!(session.actors.preparation.sources, 1);
    for frame in 0..=3 {
        native.invoke_tick(frame, 100);
        instance.invoke("tick", &[Value::Int(frame), Value::Int(100)])?;
        if frame > 0 {
            session.step()?;
        }
        let pair = session.actors.get(ids[0]).unwrap().pose.unwrap();
        assert_eq!((pair.0 as i64, pair.1 as i64), *a.borrow().last().unwrap());
        assert_eq!(
            session.actors.get(ids[1]).unwrap().pose,
            Some((pair.0, 100 + 2 * (frame as i32 + 1)))
        );
    }
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(a.borrow()[3], (12, 104));
    let mut restored = session.fork(&map)?;
    assert_eq!(restored.actors.get(ids[1]).unwrap().pose, Some((12, 108)));
    let mut next = map.clone();
    for &id in &ids {
        let mut data = next.scene.components(id).unwrap().clone();
        data.get_mut("XRack").unwrap().insert(
            "source".into(),
            text.replace("100 + root.total", "110 + root.total"),
        );
        next.set_components(id, data)?;
    }
    session.reload_logic(&map, &next)?;
    session.step()?;
    restored.step()?;
    assert_eq!(restored.actors.get(ids[0]).unwrap().pose, Some((15, 105)));
    assert_eq!(session.actors.get(ids[0]).unwrap().pose, Some((15, 115)));
    let copy = restored.spawn(ids[0])?;
    restored.step()?;
    assert_eq!(restored.actors.get(copy).unwrap().pose, Some((3, 101)));
    restored.retire(copy)?;
    let next = restored.spawn(ids[0])?;
    restored.step()?;
    assert_eq!(restored.actors.get(next).unwrap().pose, Some((3, 101)));
    Ok(())
}

#[test]
fn mlir_report_reads_only_the_actor_draft() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-pass-report-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let (mut app, _scope) = studio::open(&dir.join("report.xrscene"), &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    let source = app.get_xr_source();
    let draft = format!(
        "// 中文\n{}",
        source.replace("frame * 2", "frame * (1 + 1)")
    );
    app.set_xr_code(true);
    app.set_xr_buffer(draft.clone());
    app.invoke_action("xr-optimizations".into());
    assert!(app.get_xr_report_open(), "{}", app.get_notice());
    assert!(app.get_xr_pass_summary().contains("MLIR"));
    assert!(app.get_xr_pass_sites().iter().any(|site| {
        site.label.contains("xr-fold-constants")
            && draft
                .get(site.slot as usize..site.key as usize)
                .is_some_and(|s| s.contains("1 + 1"))
    }));
    assert_eq!(app.get_xr_source(), source);
    assert_eq!(app.get_xr_buffer(), draft);
    app.set_xr_buffer("export component Invalid".into());
    app.invoke_action("xr-optimizations".into());
    assert!(!app.get_xr_report_open());
    assert_eq!(app.get_xr_source(), source);
    Ok(())
}

#[test]
fn actor_variables_edit_xrack_source_validate_instances_and_show_live_values()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("variables")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    let mut ui = UiDriver::headless(app, Size::new(1320., 860.));
    ui.click("xr-show-fields");
    ui.click("xr-variables-tab");
    assert_eq!(ui.component().get_xr_mode(), 6);
    ui.update(|u| {
        u.set_xr_variable_name("hits".into());
        u.set_xr_variable_value("3".into());
    });
    ui.click("xr-var-save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let before = ui.component().get_xr_source();
    assert!(
        before.contains("private property <int> hits: 3;"),
        "{before}"
    );
    ui.click("xr-var-new");
    field(&mut ui, 0, "xr-var-edit");
    assert_eq!(ui.component().get_xr_variable_value(), "3");
    ui.update(|u| u.set_xr_variable_value("\"wrong type\"".into()));
    ui.click("xr-var-save");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_xr_source(), before);
    ui.update(|u| u.set_xr_variable_value("5".into()));
    ui.click("xr-var-save");
    assert!(ui.component().get_xr_source().contains("hits: 5;"));
    field(&mut ui, 0, "xr-var-store");
    assert!(
        ui.component().get_xr_source().contains("root.hits = 5;"),
        "{}",
        ui.component().get_notice()
    );
    ui.update(|u| u.set_xr_left("root.hits + 2".into()));
    ui.click("xr-set");
    let update = ui.component().get_xr_source();
    assert!(update.contains("root.hits = root.hits + 2;"), "{update}");
    ui.click("xr-show-fields");
    field(&mut ui, 0, "xr-var-delete");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_xr_source(), update);
    field(&mut ui, 0, "xr-var-load");
    assert!(ui.component().get_xr_source().contains(" = root.hits;"));
    ui.click("undo");
    assert_eq!(ui.component().get_xr_source(), update);
    ui.update(|u| u.invoke_action("save".into()));
    let (mut reopened, _scope) = studio::open(&file, &[])?;
    reopened.invoke_action("xr-open".into());
    assert_eq!(reopened.get_xr_source(), update);
    reopened.invoke_action("play".into());
    reopened.set_xr_mode(6);
    reopened.set_xr_palette(true);
    reopened.invoke_action("xr-search".into());
    assert_eq!(reopened.get_xr_fields()[0].value, "7");
    reopened.invoke_action("tick".into());
    assert_eq!(reopened.get_xr_fields()[0].value, "9");
    assert_eq!(reopened.get_xr_source(), update);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}
