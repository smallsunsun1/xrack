use studio_ui::{InspectorField, Studio};
use xrack_runtime::{Component, Value};
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

fn field<C: Component>(ui: &mut UiDriver<C>, slot: usize, id: &str) {
    fn visit(
        node: &xrack_runtime::Node,
        id: &str,
        path: &mut Vec<usize>,
        paths: &mut Vec<Vec<usize>>,
    ) {
        if node.element_id() == Some(id) {
            paths.push(path.clone());
        }
        for (index, child) in node.children.iter().enumerate() {
            path.push(index);
            visit(child, id, path, paths);
            path.pop();
        }
    }
    let mut paths = vec![];
    visit(ui.scene(), id, &mut vec![], &mut paths);
    ui.click_at_path(&paths[slot]);
}
fn drag<C: Component>(ui: &mut UiDriver<C>, start: [f32; 2], end: [f32; 2]) -> Result<(), String> {
    for (phase, at) in [
        (ContactPhase::Down, start),
        (ContactPhase::Move, end),
        (ContactPhase::Up, end),
    ] {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button: ContactButton::Primary,
            phase,
            at,
        })?;
    }
    Ok(())
}
#[test]
fn imports_and_subtree_moves_survive_save() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let root = std::env::temp_dir().join(format!("xrack-editor-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let file = root.join("world.tmj");
    let mesh = root.join("peak.obj");
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("attach");
    drag(&mut ui, [65., 178.], [65., 178.])?;
    assert!(
        ui.component().get_failed(),
        "{} / {} / {}",
        ui.component().get_focus_id(),
        ui.component().get_notice(),
        ui.component().get_inspector()
    );
    ui.click("cancel");
    ui.click("prefab");
    assert!(!ui.component().get_failed());
    assert!(
        ui.component()
            .get_library()
            .iter()
            .any(|row| row.label.contains("预制体"))
    );
    drag(&mut ui, [1030., 335.], [632., 345.])?;
    assert_eq!(ui.component().get_points().len(), 14);
    ui.click("save");
    let captured = WorldMap::from_tiled(&std::fs::read(&file)?)?;
    let copies = captured.scene.instances()[1].members();
    assert_eq!(captured.scene.parent_id(copies[1]), Some(copies[0]));
    assert_eq!(captured.scene.parent_id(copies[2]), Some(copies[0]));
    ui.click("undo");
    drag(&mut ui, [65., 146.], [65., 146.])?;

    ui.click("right");
    drag(&mut ui, [1040., 144.], [590., 325.])?;
    assert_eq!(ui.component().get_command(), "drop");
    assert!(ui.component().get_points().iter().any(|p| p.file));
    ui.click("undo");
    assert!(!ui.component().get_points().iter().any(|p| p.file));
    ui.click("redo");
    ui.click("save");
    assert!(!ui.component().get_dirty());
    let map = WorldMap::from_tiled(&std::fs::read(&file)?)?;
    assert_eq!(map.objects[0].at, [293, 270]);
    assert_eq!(map.objects[1].at, [357, 242]);
    assert_eq!(map.scene.parent_id(2), Some(1));
    assert_eq!(map.objects.last().unwrap().kind, "peak.obj");
    let (reopened, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    assert_eq!(reopened.get_points().len(), map.objects.len());
    std::fs::remove_file(mesh)?;
    std::fs::remove_file(file)?;
    std::fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn interpreted_and_generated_editor_commands_agree() -> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("studio.xr"),
        "examples/game-editor/studio.xr",
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        "examples/game-editor/studio.xr",
        None,
    )?;
    let live = program.create("Studio")?;
    let mut a = UiDriver::headless(Studio::new(), Size::new(1200., 740.));
    let mut b = UiDriver::headless(live.clone(), Size::new(1200., 740.));
    for (id, cmd) in [
        ("districts-tool", "districts"),
        ("road-tool", "road"),
        ("project-tab", "panel"),
        ("logic-tab", "panel"),
        ("debug-tab", "panel"),
        ("undo", "undo"),
        ("model", "model"),
        ("inspect", "properties"),
        ("play", "play"),
        ("export-project", "export"),
        ("right", "move"),
        ("attach", "attach"),
        ("save", "save"),
        ("all-save", "save-all"),
        ("snap", "snap"),
        ("cell-focus", "cell-focus"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    for (id, property) in [
        ("files", "hub"),
        ("hub-close", "hub"),
        ("content-drawer", "drawer"),
        ("close-drawer", "drawer"),
        ("layouts", "layout-menu"),
        ("close-layout", "layout-menu"),
    ] {
        a.click(id);
        b.click(id);
        let expected = if property == "layout-menu" {
            a.component().get_layout_menu()
        } else if property == "hub" {
            a.component().get_hub()
        } else {
            a.component().get_drawer()
        };
        assert_eq!(
            expected,
            matches!(id, "files" | "content-drawer" | "layouts")
        );
        assert_eq!(live.get(property)?, Value::Bool(expected));
    }
    a.update(|ui| ui.set_preview(true));
    b.update(|ui| ui.set("preview", Value::Bool(true)).unwrap());
    for expected in [true, false] {
        a.click("quad-layout");
        b.click("quad-layout");
        assert_eq!(a.component().get_quad(), expected);
        assert_eq!(live.get("quad")?, Value::Bool(expected));
        assert_eq!(live.get("command")?, Value::String("quad".into()));
    }
    a.update(|ui| ui.set_preview(false));
    b.update(|ui| ui.set("preview", Value::Bool(false)).unwrap());
    a.update(|ui| ui.set_panel(3));
    b.update(|ui| ui.set("panel", Value::Int(3)).unwrap());
    a.click("render-graph");
    b.click("render-graph");
    assert_eq!(a.component().get_command(), "render-graph");
    assert_eq!(live.get("command")?, Value::String("render-graph".into()));
    a.update(|ui| ui.set_panel(0));
    b.update(|ui| ui.set("panel", Value::Int(0)).unwrap());
    a.update(|ui| {
        ui.set_online(true);
        ui.set_conflict(true);
    });
    b.update(|ui| {
        ui.set("online", Value::Bool(true)).unwrap();
        ui.set("conflict", Value::Bool(true)).unwrap();
    });
    a.click("accept-remote");
    b.click("accept-remote");
    assert_eq!(a.component().get_command(), "accept-remote");
    assert_eq!(live.get("command")?, Value::String("accept-remote".into()));
    let native = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let events = native.clone();
    let _on_native = a.component().issue().connect(move |(cmd, x, y, hover, _)| {
        if cmd == "sync-tick" {
            events.borrow_mut().push([*x, *y, *hover]);
        }
    });
    let events = observed.clone();
    let _on_live = live.connect("issue", move |args| {
        if let [
            Value::String(cmd),
            Value::Float(x),
            Value::Float(y),
            Value::Float(hover),
            _,
        ] = args
            && cmd == "sync-tick"
        {
            events.borrow_mut().push([*x, *y, *hover]);
        }
    })?;
    let step = |phase| PointerStep {
        contact: 1,
        device: PointerDevice::Mouse,
        phase,
        at: [600., 370.],
        button: ContactButton::Primary,
    };
    a.dispatch_pointer_event(step(ContactPhase::Down))?;
    b.dispatch_pointer_event(step(ContactPhase::Down))?;
    assert!(a.advance_tick() && b.advance_tick());
    assert_eq!(*native.borrow(), *observed.borrow());
    assert_eq!(native.borrow().last(), Some(&[360., 240., 1.]));
    a.dispatch_pointer_event(step(ContactPhase::Up))?;
    b.dispatch_pointer_event(step(ContactPhase::Up))?;
    a.update(|ui| ui.set_online(false));
    b.update(|ui| ui.set("online", Value::Bool(false)).unwrap());
    drag(&mut a, [400., 350.], [480., 320.])?;
    drag(&mut b, [400., 350.], [480., 320.])?;
    assert_eq!(a.component().get_command(), "canvas");
    assert_eq!(live.get("command")?, Value::String("canvas".into()));
    assert_eq!(live.take_error(), None);
    a.update(|app| app.set_panel(1));
    b.update(|app| app.set("panel", Value::Int(1)).unwrap());
    let native_imports = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let live_imports = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let listener = native_imports.clone();
    let _native_import = a
        .component()
        .import_models()
        .connect(move |paths| listener.borrow_mut().push(Value::StringList(paths.clone())));
    let listener = live_imports.clone();
    let _live_import = live.connect("import-models", move |args| {
        listener.borrow_mut().extend_from_slice(args)
    })?;
    let obj = std::env::temp_dir().join(format!("drop-parity-{}.obj", std::process::id()));
    std::fs::write(&obj, "# parity")?;
    drop_model(&mut a, &obj)?;
    drop_model(&mut b, &obj)?;
    assert_eq!(native_imports.borrow().len(), 1);
    assert_eq!(*native_imports.borrow(), *live_imports.borrow());
    std::fs::remove_file(obj)?;
    for (id, cmd) in [
        ("new-level", "new-scene"),
        ("clone-level", "duplicate-scene"),
        ("start-level", "start-scene"),
        ("bundle", "bundle"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    for (number, ids) in [
        (
            2,
            vec![
                ("open-graph", "graph-open"),
                ("chain-edit", "tune"),
                ("sheet-edit", "tune"),
            ],
        ),
        (5, vec![("enable-graph", "graph-enable")]),
    ] {
        a.update(|ui| ui.set_panel(number));
        b.update(|ui| ui.set("panel", Value::Int(number)).unwrap());
        for (id, expected) in ids {
            a.click(id);
            b.click(id);
            assert_eq!(a.component().get_command(), expected);
            assert_eq!(live.get("command")?, Value::String(expected.into()));
        }
    }
    a.update(|ui| {
        ui.set_graph_attached(true);
        ui.set_panel(5);
    });
    b.update(|ui| {
        ui.set("graph-attached", Value::Bool(true)).unwrap();
        ui.set("panel", Value::Int(5)).unwrap();
    });
    for (id, expected) in [
        ("graph-select", "graph-new"),
        ("graph-action", "graph-new"),
        ("next-wire", "graph-wire"),
        ("unlink-wire", "graph-unlink"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), expected);
        assert_eq!(live.get("command")?, Value::String(expected.into()));
    }
    let mut generated = Studio::new();
    generated.set_properties(true);
    generated.set_playing(true);
    generated.set_paused(true);
    generated.set_many_scenes(true);
    generated.set_has_skill(true);
    generated.set_fields(vec![InspectorField {
        label: "速度".into(),
        object: 1,
        component_name: "Motion".into(),
        key: "speed".into(),
        number: true,
        value: "0".into(),
        ..Default::default()
    }]);
    let live = program.create("Studio")?;
    live.set(
        "fields",
        Value::RecordList(xrack_runtime::RecordList::new(
            "InspectorField",
            vec![xrack_runtime::RecordValue::new(
                "InspectorField",
                [
                    ("label", Value::String("速度".into())),
                    ("choice", Value::String(String::new())),
                    ("modified", Value::Bool(false)),
                    ("key", Value::String("speed".into())),
                    ("component-name", Value::String("Motion".into())),
                    ("value", Value::String("0".into())),
                    ("number", Value::Bool(true)),
                    ("toggle", Value::Bool(false)),
                    ("locked", Value::Bool(false)),
                    ("slot", Value::Int(0)),
                    ("index", Value::Int(0)),
                    ("object", Value::Int(1)),
                ]
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
            )],
        )),
    )?;
    for name in [
        "properties",
        "playing",
        "paused",
        "many-scenes",
        "has-skill",
    ] {
        live.set(name, Value::Bool(true))?;
    }
    let mut a = UiDriver::headless(generated, Size::new(1200., 740.));
    let mut b = UiDriver::headless(live.clone(), Size::new(1200., 740.));
    field(&mut a, 0, "field-more");
    field(&mut b, 0, "field-more");
    assert_eq!(a.component().get_command(), "adjust");
    assert_eq!(live.get("command")?, Value::String("adjust".into()));
    for (id, cmd) in [
        ("prior-component", "component"),
        ("next-component", "component"),
        ("play", "pause"),
        ("step-one", "step"),
        ("catalog", "catalog"),
        ("live-edit", "live"),
        ("reload-logic", "reload-logic"),
        ("spawn-instance", "spawn"),
        ("retire-instance", "retire"),
        ("save-game", "save-game"),
        ("restore-game", "restore-game"),
        ("stop", "stop"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    for (key, action) in [
        ("F5", "save-game"),
        ("F9", "restore-game"),
        ("F6", "scene-change"),
        ("q", "cast"),
    ] {
        let event = xrack_runtime::KeyEvent {
            key: key.into(),
            ..Default::default()
        };
        a.dispatch_focus_key(&event, true);
        b.dispatch_focus_key(&event, true);
        assert_eq!(a.component().get_command(), action);
        assert_eq!(live.get("command")?, Value::String(action.into()));
    }
    // Verify actual blur delivery from a repeated LineEdit in both backends.
    let generated_commits = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let interpreted_commits = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = generated_commits.clone();
    let _native = a
        .component()
        .commit_field()
        .connect(move |(id, component, key, text)| {
            observed.borrow_mut().push(vec![
                Value::Int(*id),
                Value::String(component.clone()),
                Value::String(key.clone()),
                Value::String(text.clone()),
            ]);
        });
    let observed = interpreted_commits.clone();
    let _live = live.connect("commit-field", move |args| {
        observed.borrow_mut().push(args.to_vec())
    })?;
    a.update(|ui| ui.set_playing(false));
    b.update(|ui| ui.set("playing", Value::Bool(false)).unwrap());
    field(&mut a, 0, "value-input");
    field(&mut b, 0, "value-input");
    a.fill_focused("7");
    b.fill_focused("7");
    a.tab();
    b.tab();
    assert_eq!(
        *generated_commits.borrow(),
        vec![vec![
            Value::Int(1),
            Value::String("Motion".into()),
            Value::String("speed".into()),
            Value::String("7".into())
        ]]
    );
    assert_eq!(*interpreted_commits.borrow(), *generated_commits.borrow());
    assert_eq!(live.take_error(), None);
    Ok(())
}
#[test]
fn play_edits_are_isolated_and_project_reopens_without_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-export-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("game.tmj");
    let obj = dir.join("hut.obj");
    let mat = dir.join("hut.mtl");
    std::fs::write(&mat, "newmtl clay\nKd 0.2 0.5 0.4\n")?;
    std::fs::write(
        &obj,
        "mtllib hut.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl clay\nf 1 2 3\n",
    )?;
    let (app, _scope) = studio::open(&path, std::slice::from_ref(&obj))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("model");
    let x = ui.component().get_points()[0].x;
    drag(&mut ui, [457., 340.], [489., 340.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_points()[0].x > x + 1.);
    ui.click("inspect");
    field(&mut ui, 0, "field-more");
    field(&mut ui, 1, "field-more");
    field(&mut ui, 2, "field-switch");
    assert!(
        ui.component().get_fields()[2].value == "true",
        "{}",
        ui.component().get_inspector()
    );
    ui.click("save");
    let x = ui.component().get_points()[0].x;
    let child = ui.component().get_points()[1].x;
    let y = ui.component().get_points()[0].oy;
    ui.click("play");
    assert!(
        ui.component().get_playing(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("play");
    assert!(ui.component().get_paused());
    for _ in 0..5 {
        ui.click("step-one");
    }
    assert!(ui.component().get_points()[0].x > x);
    assert!(ui.component().get_points()[0].oy < y);
    assert!(
        (ui.component().get_points()[1].x - child - (ui.component().get_points()[0].x - x)).abs()
            < 1e-5
    );
    field(&mut ui, 0, "field-more");
    assert!(ui.component().get_failed());
    ui.click("stop");
    assert_eq!(ui.component().get_points()[0].x, x);
    assert!(!ui.component().get_dirty());
    ui.click("export-project");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("export-project");
    assert!(ui.component().get_failed());
    std::fs::remove_file(obj)?;
    std::fs::remove_file(mat)?;
    let project = dir.join("game.xrgame");
    let (reopened, _scope) = studio::open_project(&project, true)?;
    assert!(reopened.get_playing());
    assert_eq!(reopened.get_points()[0].oy, y);
    assert!(
        reopened
            .get_library()
            .iter()
            .any(|a| a.label.contains("hut.obj"))
    );
    std::fs::remove_file(project.join("assets/0000/hut.mtl"))?;
    assert!(studio::open_project(&project, true).is_err());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn clock_drives_spawn_and_pause_freezes_it() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("clock-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let start = ui.component().get_points().last().unwrap().clone();
    ui.click("play");
    drag(&mut ui, [601., 271.], [601., 271.])?;
    for _ in 0..10 {
        ui.advance_frame(std::time::Duration::from_millis(21));
    }
    let moved = ui.component().get_points().last().unwrap().clone();
    assert!(
        moved.x > start.x && moved.z < start.z,
        "{}",
        ui.component().get_status()
    );
    ui.click("play");
    for _ in 0..10 {
        ui.advance_frame(std::time::Duration::from_millis(21));
    }
    assert_eq!(ui.component().get_points().last().unwrap().z, moved.z);
    ui.click("stop");
    assert_eq!(ui.component().get_points().last().unwrap().z, start.z);
    Ok(())
}

#[test]
fn component_controls_and_visual_tools_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("inspector-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("model");
    ui.click("rotate-tool");
    drag(&mut ui, [457., 340.], [547., 340.])?;
    assert_eq!(ui.component().get_points()[0].yaw, 30.);
    ui.click("scale-tool");
    drag(&mut ui, [457., 340.], [507., 340.])?;
    assert_eq!(ui.component().get_points()[0].size_factor, 1.25);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].size_factor, 1.);
    ui.click("redo");
    ui.click("inspect");
    ui.click("next-component");
    assert!(
        ui.component()
            .get_component_name()
            .starts_with("Appearance")
    );
    assert_eq!(ui.component().get_fields()[0].value, "30");
    field(&mut ui, 0, "field-more");
    assert_eq!(ui.component().get_points()[0].yaw, 45.);
    ui.click("next-component");
    assert!(ui.component().get_component_name().starts_with("Collider"));
    ui.click("toggle-component");
    assert_eq!(ui.component().get_points()[0].collider_size, 0.8);
    field(&mut ui, 0, "field-switch");
    assert!(!ui.component().get_points()[0].round_body);
    field(&mut ui, 1, "field-more");
    assert_eq!(ui.component().get_points()[0].collider_size, 1.);
    ui.click("body-tool");
    ui.click("save");
    ui.click("play");
    ui.click("step-one");
    assert!(
        ui.component().get_status().contains("2 个刚体"),
        "{}",
        ui.component().get_notice()
    );
    ui.click("stop");
    ui.click("toggle-component");
    assert_eq!(ui.component().get_points()[0].collider_size, 0.);
    let (saved, _scope) = studio::open(&file, &[])?;
    let point = &saved.get_points()[0];
    assert_eq!(
        (
            point.yaw,
            point.size_factor,
            point.collider_size,
            point.round_body
        ),
        (45., 1.25, 1., false)
    );
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn freeform_number_commit_and_rejected_edit_keep_the_document_consistent()
-> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("xrack-typed-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&path, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("inspect");
    field(&mut ui, 0, "value-input");
    ui.fill_focused("-4");
    assert_eq!(
        ui.scene().find("value-input").unwrap().text("text"),
        Some("-4")
    );
    field(&mut ui, 1, "value-input");
    assert_eq!(
        ui.component().get_fields()[0].value,
        "-4",
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.focused(), Some("value-input"));
    ui.fill_focused("123");
    field(&mut ui, 0, "value-input");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_fields()[1].value, "0");
    ui.click("undo");
    assert!(!ui.component().get_attached());
    ui.click("redo");
    assert_eq!(
        ui.component().get_fields()[0].value,
        "-4",
        "{}",
        ui.component().get_notice()
    );
    Ok(())
}

#[test]
fn released_drag_is_one_edit_and_cancel_discards_its_preview()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("preview-drag-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("model");
    ui.click("rotate-tool");
    let send = |ui: &mut UiDriver<Studio>, phase, at| {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button: ContactButton::Primary,
            phase,
            at,
        })
    };
    for (release, expected) in [(970., 0.), (547., 30.)] {
        send(&mut ui, ContactPhase::Down, [457., 340.])?;
        send(&mut ui, ContactPhase::Move, [502., 340.])?;
        assert_eq!(ui.component().get_points()[0].yaw, 15.);
        send(&mut ui, ContactPhase::Move, [547., 340.])?;
        assert_eq!(ui.component().get_points()[0].yaw, 30.);
        send(&mut ui, ContactPhase::Up, [release, 340.])?;
        assert_eq!(ui.component().get_points()[0].yaw, expected);
    }
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].yaw, 0.);
    Ok(())
}

#[test]
fn patrol_route_editor_updates_nested_rows_and_simulates() -> Result<(), Box<dyn std::error::Error>>
{
    let path = std::env::temp_dir().join(format!("route-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&path, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("inspect");
    for _ in 0..3 {
        ui.click("next-component");
    }
    assert!(ui.component().get_component_name().starts_with("Patrol"));
    assert!(!ui.component().get_attached());
    ui.click("waypoint");
    drag(&mut ui, [525., 335.], [525., 335.])?;
    assert_eq!(ui.component().get_knots().len(), 1);
    assert_eq!(ui.component().get_fields()[0].key, "points[0].x");
    assert_eq!(ui.component().get_fields()[0].value, "4");
    drag(&mut ui, [525., 455.], [525., 455.])?;
    ui.click("waypoint");
    assert_eq!(ui.component().get_knots().len(), 2);
    assert_eq!(ui.component().get_fields()[1].value, "6");
    drag(&mut ui, [525., 455.], [565., 455.])?;
    assert_eq!(ui.component().get_fields()[0].value, "6");
    ui.click("undo");
    assert_eq!(ui.component().get_fields()[0].value, "4");
    ui.click("earlier");
    assert_eq!(ui.component().get_fields()[1].key, "points[0].z");
    assert_eq!(ui.component().get_fields()[1].value, "6");
    ui.click("later");
    ui.click("drop-point");
    assert_eq!(ui.component().get_knots().len(), 1);
    ui.click("undo");
    assert_eq!(ui.component().get_knots().len(), 2);
    ui.click("prev-fields");
    assert_eq!(ui.component().get_fields()[0].key, "mode");
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[0].value, "ping-pong");
    field(&mut ui, 0, "field-reset");
    assert_eq!(ui.component().get_fields()[0].value, "loop");
    ui.click("next-fields");
    field(&mut ui, 2, "field-more");
    assert_eq!(ui.component().get_fields()[2].value, "5");
    ui.click("save");
    let map = xrack_game::map::WorldMap::from_tiled(&std::fs::read(&path)?)?;
    let fields = &map.scene.components(1).unwrap()["Patrol"];
    assert_eq!(fields["points[0].wait"], "5");
    assert_eq!(fields["points[1].z"], "6");
    let start = ui.component().get_points()[0].clone();
    ui.click("play");
    ui.click("step-one");
    let after = ui.component().get_points()[0].clone();
    assert!(after.x > start.x);
    assert_eq!(after.z, start.z);
    ui.click("stop");
    assert_eq!(ui.component().get_points()[0].x, start.x);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn model_reference_and_rgb_survive_export_and_resolve_in_new_location()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("model-binding-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("scene.tmj");
    let obj = dir.join("stone.obj");
    std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&path, std::slice::from_ref(&obj))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("inspect");
    ui.click("prior-component");
    assert!(ui.component().get_component_name().starts_with("Visual"));
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[0].value, "stone.obj");
    assert!(ui.component().get_points()[0].file);
    ui.click("next-fields");
    assert_eq!(ui.component().get_fields()[0].key, "tint[2]");
    field(&mut ui, 0, "value-input");
    ui.fill_focused("80");
    ui.tab();
    assert_eq!(
        ui.component().get_points()[0].tint,
        xrack_runtime::Color(0xffff50ff)
    );
    ui.click("save");
    ui.click("export-project");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_file(&obj)?;
    let (moved, _scope) = studio::open_project(&dir.join("scene.xrgame"), true)?;
    assert!(moved.get_points()[0].file);
    assert_eq!(moved.get_points()[0].tint, xrack_runtime::Color(0xffff50ff));
    let (missing, _scope) = studio::open(&path, &[])?;
    let mut missing = UiDriver::headless(missing, Size::new(1200., 740.));
    missing.click("play");
    assert!(missing.component().get_failed());
    assert!(missing.component().get_notice().contains("stone.obj"));
    assert!(studio::export(&path, &[], &dir.join("missing")).is_err());
    assert!(!dir.join("missing").exists());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn old_collider_migrates_in_memory_and_future_reload_preserves_the_open_draft()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let path = std::env::temp_dir().join(format!("old-collider-{}.tmj", std::process::id()));
    let mut map = WorldMap::new([16, 16], [32, 32])?;
    let id = map.place("box", [64, 64])?;
    map.set_components(
        id,
        [(
            "Collider".into(),
            [
                ("sphere".into(), "false".into()),
                ("radius".into(), "80".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    let legacy = map.to_tiled()?;
    std::fs::write(&path, &legacy)?;
    let (app, _scope) = studio::open(&path, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert!(ui.component().get_dirty());
    assert_eq!(std::fs::read(&path)?, legacy);
    assert!(!ui.component().get_points()[0].round_body);
    ui.click("save");
    let saved = WorldMap::from_tiled(&std::fs::read(&path)?)?;
    let migrated = &saved.scene.components(id).unwrap()["Collider"];
    assert_eq!(migrated["$version"], "2");
    assert_eq!(migrated["shape"], "box");
    assert!(!migrated.contains_key("sphere"));
    map.set_components(
        id,
        [("Collider".into(), [("$version".into(), "99".into())].into())].into(),
    )?;
    let future = map.to_tiled()?;
    std::fs::write(&path, &future)?;
    ui.click("reload");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_points()[0].collider_size, 1.6);
    ui.click("save");
    assert!(ui.component().get_failed());
    assert_eq!(std::fs::read(&path)?, future);
    std::fs::remove_file(path)?;
    Ok(())
}

fn lookup(ui: &mut UiDriver<Studio>, name: &str) -> Result<(), String> {
    if !ui.component().get_properties() {
        ui.click("inspect");
    }
    if !ui.component().get_catalog() {
        ui.click("catalog");
    }
    ui.click("filter");
    ui.fill_focused(name);
    assert!(!ui.component().get_empty_results(), "missing {name}");
    drag(ui, [1022., 145.], [1022., 145.])?;
    assert!(!ui.component().get_catalog());
    assert!(
        ui.component().get_component_name().starts_with(name),
        "{}",
        ui.component().get_component_name()
    );
    Ok(())
}

#[test]
fn live_inspector_saves_restores_and_never_changes_the_draft()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-save-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let map = dir.join("test.tmj");
    let (app, _scope) = studio::open(&map, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Patrol")?;
    ui.click("toggle-component");
    ui.click("save");
    let original = std::fs::read(&map)?;
    let start = ui.component().get_points()[0].x;
    ui.click("play");
    ui.click("live-edit");
    assert!(ui.component().get_live() && ui.component().get_paused());
    field(&mut ui, 1, "field-more");
    assert_eq!(ui.component().get_fields()[1].value, "4");
    for _ in 0..20 {
        ui.click("step-one");
    }
    let saved = ui.component().get_points()[0].x;
    assert!((saved - start - 1.6).abs() < 1e-8);
    ui.click("save-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let save = map.with_extension("xrsave");
    assert!(save.is_file());
    for _ in 0..30 {
        ui.click("step-one");
    }
    let expected = ui.component().get_points()[0].clone();
    ui.click("stop");
    assert_eq!(ui.component().get_fields()[1].value, "3");
    assert!(!ui.component().get_dirty());
    assert_eq!(std::fs::read(&map)?, original);
    let (app, _scope) = studio::open(&map, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("play");
    ui.click("restore-game");
    assert!(
        ui.component().get_paused(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_points()[0].x, saved);
    assert!(ui.component().get_status().contains("20 帧"));
    for _ in 0..30 {
        ui.click("step-one");
    }
    let actual = ui.component().get_points()[0].clone();
    assert_eq!((actual.x, actual.z), (expected.x, expected.z));
    std::fs::write(&save, b"damaged")?;
    ui.click("restore-game");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_points()[0].z, actual.z);
    assert!(ui.component().get_status().contains("50 帧"));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn catalog_custom_components_dependencies_and_batch_history()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Component, Reflect};
    #[derive(Component, Reflect, Default, Clone)]
    struct Traits {
        rank: u32,
    }
    #[derive(Component, Reflect, Default, Clone)]
    struct Stats {
        #[inspect(label = "奔跑值", max = 2)]
        speed: i32,
    }
    let file = std::env::temp_dir().join(format!("registered-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open_with(&file, &[], |r| {
        r.register::<Stats>("Stats")?;
        r.register::<Traits>("Traits")?;
        r.require("Stats", "Traits")
    })?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Stats")?;
    ui.click("toggle-component");
    field(&mut ui, 0, "field-more");
    ui.click("copy-component");
    lookup(&mut ui, "Traits")?;
    assert!(ui.component().get_attached());
    ui.click("toggle-component");
    assert!(ui.component().get_failed());
    lookup(&mut ui, "Stats")?;
    ui.update(|app| app.invoke_send("select".into(), 2., 0., 0., 0.));
    ui.click("paste-component");
    assert_eq!(ui.component().get_fields()[0].value, "1");
    field(&mut ui, 0, "field-more");
    ui.click("multi");
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_selected_count(), 2);
    field(&mut ui, 0, "field-more");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_fields()[0].value, "1");
    field(&mut ui, 0, "value-input");
    ui.fill_focused("0");
    ui.tab();
    ui.click("save");
    let saved = xrack_game::map::WorldMap::from_tiled(&std::fs::read(&file)?)?;
    for id in [1, 2] {
        let data = saved.scene.components(id).unwrap();
        assert_eq!(data["Stats"]["speed"], "0");
        assert!(data.contains_key("Traits"));
    }
    ui.click("undo");
    ui.click("save");
    let restored = xrack_game::map::WorldMap::from_tiled(&std::fs::read(&file)?)?;
    assert_eq!(restored.scene.components(1).unwrap()["Stats"]["speed"], "1");
    assert_eq!(restored.scene.components(2).unwrap()["Stats"]["speed"], "2");
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn behavior_payloads_drive_a_timed_action_and_optional_deadline()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("behavior-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Behavior")?;
    ui.click("toggle-component");
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[1].key, "trigger.delay.ticks");
    field(&mut ui, 1, "field-more");
    field(&mut ui, 2, "field-switch");
    ui.click("next-fields");
    assert_eq!(ui.component().get_fields()[0].key, "action.follow.0");
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[0].value, "2");
    field(&mut ui, 1, "field-switch");
    field(&mut ui, 2, "value-input");
    ui.fill_focused("14");
    ui.tab();
    ui.click("save");
    let start = ui.component().get_points()[0].x;
    ui.click("play");
    assert!(
        ui.component().get_playing(),
        "{}",
        ui.component().get_notice()
    );
    for _ in 0..10 {
        ui.click("step-one");
    }
    assert_eq!(ui.component().get_points()[0].x, start);
    for _ in 0..4 {
        ui.click("step-one");
    }
    let end = ui.component().get_points()[0].x;
    assert!(end > start);
    ui.click("step-one");
    assert_eq!(ui.component().get_points()[0].x, end);
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn watch_applies_complete_imports_and_keeps_dirty_maps() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let dir = std::env::temp_dir().join(format!("watch-editor-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let file = dir.join("watch.tmj");
    let mesh = dir.join("sample.obj");
    let mut map = WorldMap::new([16, 16], [32, 32])?;
    map.place("sample.obj", [64, 64])?;
    std::fs::write(&file, map.to_tiled()?)?;
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("watch");
    let first = ui.component().get_points()[0].scale;
    let wait = |ui: &mut UiDriver<Studio>, ready: &dyn Fn(&Studio) -> bool| {
        let start = std::time::Instant::now();
        while !ready(ui.component()) {
            ui.advance_frame(std::time::Duration::from_millis(250));
            assert!(
                start.elapsed().as_secs() < 5,
                "{}",
                ui.component().get_notice()
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    std::fs::write(&mesh, "bad")?;
    wait(&mut ui, &|c| c.get_failed());
    assert_eq!(ui.component().get_points()[0].scale, first);
    std::fs::write(&mesh, "v 0 0 0\nv 10 0 0\nv 0 1 0\nf 1 2 3\n")?;
    wait(&mut ui, &|c| c.get_points()[0].scale < first);
    map.place("oak", [80, 180])?;
    std::fs::write(&file, map.to_tiled()?)?;
    wait(&mut ui, &|c| c.get_points().len() == 2);
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    ui.click("right");
    assert!(ui.component().get_dirty());
    map.place("oak", [150, 180])?;
    std::fs::write(&file, map.to_tiled()?)?;
    wait(&mut ui, &|c| c.get_notice().contains("保留"));
    assert_eq!(ui.component().get_points().len(), 2);
    ui.click("save");
    assert!(ui.component().get_failed());
    assert_eq!(
        WorldMap::from_tiled(&std::fs::read(&file)?)?.objects.len(),
        3
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn savegame_continues_manual_destination_and_falling_body() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = std::env::temp_dir().join(format!("checkpoint-motion-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let map = dir.join("physics.tmj");
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_action("properties".into());
    for _ in 0..4 {
        app.invoke_send("adjust".into(), 1., 1., 0., 0.);
    }
    app.invoke_send("adjust".into(), 2., 1., 0., 0.);
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    app.invoke_send("canvas".into(), 400., 250., 400., 250.);
    for _ in 0..9 {
        app.invoke_action("step".into());
    }
    app.invoke_action("save-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..10 {
        app.invoke_action("step".into());
    }
    let expected = app.get_points();
    app.invoke_action("restore-game".into());
    assert!(
        app.get_paused() && !app.get_failed(),
        "{}",
        app.get_notice()
    );
    for _ in 0..10 {
        app.invoke_action("step".into());
    }
    let after = app.get_points();
    assert!((after[0].oy - expected[0].oy).abs() < 1e-5);
    assert_eq!(after[10].x, expected[10].x);
    assert_eq!(after[10].z, expected[10].z);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn scene_tabs_keep_drafts_history_and_entry_point() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-tabs-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let initial = ui.component().get_points()[0].x;
    ui.click("right");
    ui.click("project-tab");
    assert_eq!(ui.component().get_levels().len(), 2);
    assert!(ui.component().get_levels()[1].label.contains("•"));
    drag(&mut ui, [326., 276.], [326., 276.])?;
    assert!(ui.component().get_scene_label().starts_with("scene"));
    assert!(!ui.component().get_dirty());
    ui.click("next-level");
    assert!(ui.component().get_points()[0].x > initial);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, initial);
    ui.click("project-tab");
    ui.click("clone-level");
    assert!(ui.component().get_scene_label().starts_with("level-01"));
    ui.click("project-tab");
    ui.click("start-level");
    ui.click("close-panel");
    ui.click("save");
    let (again, _scope) = studio::open_project(&root, false)?;
    assert!(again.get_scene_label().starts_with("level-01"));
    assert_eq!(again.get_points()[0].x, initial);
    assert!(root.join("level-01.tmj").is_file());
    std::fs::write(
        root.join("scenes.json"),
        br#"{"version":1,"entry":0,"names":["../escape"]}"#,
    )?;
    assert!(studio::open_project(&root, false).is_err());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn edit_rules_cast_checkpoint_and_profile_with_actual_controls()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::KeyEvent;
    let root = std::env::temp_dir().join(format!("studio-combat-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    drag(&mut ui, [55., 177.], [55., 177.])?;
    ui.click("logic-tab");
    assert_eq!(ui.component().get_rules().len(), 3);
    field(&mut ui, 0, "rule-task");
    assert_ne!(ui.component().get_rules()[0].task, "施放技能");
    ui.click("undo");
    assert_eq!(ui.component().get_rules()[0].task, "施放技能");
    ui.click("add-rule");
    assert_eq!(ui.component().get_rules().len(), 4);
    ui.click("raise-rule");
    assert!(ui.component().get_rules()[2].chosen);
    ui.click("delete-rule");
    assert_eq!(ui.component().get_rules().len(), 3);
    ui.click("motion-view");
    ui.click("transitions");
    assert_eq!(ui.component().get_fields()[0].key, "stride_ticks");
    ui.click("close-panel");
    ui.click("play");
    ui.click("cast");
    ui.click("step-one");
    let first = ui.component().get_points()[1].health;
    assert!(first > 0. && first < 1.);
    ui.click("cast");
    assert!(ui.component().get_failed());
    ui.click("save-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    for _ in 0..6 {
        ui.click("step-one");
    }
    let pose = ui.component().get_points()[1].clone();
    ui.click("restore-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    for _ in 0..6 {
        ui.click("step-one");
    }
    let replay = ui.component().get_points()[1].clone();
    assert_eq!(
        (pose.health, pose.x, pose.clip_time, pose.blend),
        (replay.health, replay.x, replay.clip_time, replay.blend)
    );
    ui.click("debug-tab");
    ui.click("step-one");
    assert!(ui.component().get_entity_info().contains("Brain"));
    assert!(ui.component().get_timings().contains("combat.timers"));
    ui.click("render-graph");
    assert_eq!(ui.component().get_panel(), 7);
    assert_eq!(ui.component().get_graph_nodes().len(), 9);
    assert_eq!(ui.component().get_graph_edges().len(), 10);
    assert!(!ui.component().get_graph_attached());
    ui.update(|component| component.invoke_send("render-node".into(), 7., 0., 0., 0.));
    assert!(ui.component().get_graph_info().contains("覆盖率遮罩"));
    ui.click("render-graph");
    assert_eq!(ui.component().get_panel(), 3);
    ui.dispatch_focus_key(
        &KeyEvent {
            key: "F6".into(),
            ..Default::default()
        },
        true,
    );
    assert!(!ui.component().get_has_skill());
    assert!(ui.component().get_status().contains("0 帧"));
    std::fs::remove_dir_all(root)?;
    Ok(())
}

fn drop_model<C: Component>(
    ui: &mut UiDriver<C>,
    file: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use xrack_layout::{FileDragInput, Interaction, Point};
    let mut input = Interaction::default();
    let paths: std::sync::Arc<[String]> =
        vec![file.canonicalize()?.to_string_lossy().into_owned()].into();
    let point = Point { x: 720., y: 486. };
    let scope = input.file_drop_scope(ui.layout());
    let target = scope
        .target(ui.scene(), ui.layout(), point, &paths)
        .ok_or_else(|| {
            format!(
                "file drop not accepted: {:?}, {:?}, {:?}",
                ui.layout_at(&ui.path("model-drop")).map(|x| x.bounds),
                ui.node("model-drop").strings("file-extensions"),
                ui.node("model-drop").boolean("accept-files", false)
            )
        })?;
    for command in [
        FileDragInput::Moved {
            sequence: 1,
            point,
            paths: paths.clone(),
        },
        FileDragInput::Dropped {
            sequence: 1,
            point,
            paths,
            target,
        },
    ] {
        let events = input
            .file_drag_event(ui.scene(), ui.layout(), command)
            .events;
        ui.update(|app| {
            let scene = app.render_shared();
            for event in events {
                event.apply(app, &scene);
            }
        });
    }
    Ok(())
}
#[test]
fn dropped_model_and_sidecar_are_portable_after_project_save()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("import-assets-{}", std::process::id()));
    let root = dir.join("project");
    std::fs::create_dir(&dir)?;
    studio::create_project(&root, "empty")?;
    let obj = dir.join("token.obj");
    let mtl = dir.join("metal.mtl");
    std::fs::write(
        &obj,
        "mtllib metal.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl metal\nf 1 2 3\n",
    )?;
    std::fs::write(&mtl, "newmtl metal\nKd 0.3 0.8 0.5\n")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("project-tab");
    drop_model(&mut ui, &obj)?;
    wait_for_import(&mut ui)?;
    assert!(
        ui.component().get_browser_title().contains("token.obj"),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_asset_details().contains("metal.mtl"));
    assert!(ui.component().get_browser_model().is_loaded());
    drop_model(&mut ui, &obj)?;
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    ui.click("bind-asset");
    assert!(ui.component().get_points()[0].file);
    ui.click("save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_file(obj)?;
    std::fs::remove_file(mtl)?;
    let moved = dir.join("moved");
    std::fs::rename(root, &moved)?;
    let (restored, _scope) = studio::open_project(&moved, true)?;
    assert!(restored.get_points()[0].file);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn arena_win_restart_and_inactive_scene_conflict() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-win-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, true)?;
    for _ in 0..6 {
        app.invoke_action("cast".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
        for _ in 0..36 {
            app.invoke_action("tick".into());
        }
    }
    assert_eq!(app.get_result(), "试炼完成");
    assert_eq!(app.get_points()[1].health, 0.);
    assert_eq!(app.get_points()[1].clip, "Fallen");
    app.invoke_action("restart".into());
    assert_eq!(app.get_result(), "");
    assert_eq!(app.get_points()[1].health, 1.);
    app.invoke_action("stop".into());
    app.invoke_action("new-scene".into());
    app.invoke_send("scene-change".into(), -1., 0., 0., 0.);
    let conflicting = root.join("level-01.tmj");
    std::fs::write(&conflicting, "external")?;
    app.invoke_action("save".into());
    assert!(app.get_failed());
    assert_eq!(std::fs::read_to_string(&conflicting)?, "external");
    assert!(!std::fs::read_to_string(root.join("scenes.json"))?.contains("level-01"));
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn graph_canvas_links_moves_rejects_cycles_and_reopens() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("graph-canvas-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    drag(&mut ui, [55., 177.], [55., 177.])?;
    ui.click("logic-tab");
    ui.click("open-graph");
    assert_eq!(ui.component().get_panel(), 5);
    assert!(!ui.component().get_graph_attached());
    ui.click("enable-graph");
    assert!(
        ui.component().get_graph_attached(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_graph_edges().len(), 6);
    let root_node = [308., 371.];
    field(&mut ui, 1, "output-pin");
    drag(&mut ui, root_node, root_node)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_graph_edges().len(), 6);
    field(&mut ui, 1, "output-pin");
    drag(&mut ui, root_node, [340., 400.])?;
    let moved = ui.component().get_graph_nodes()[0].clone();
    assert_eq!((moved.x, moved.y), (48, 149));
    ui.click("next-wire");
    ui.click("unlink-wire");
    assert_eq!(ui.component().get_graph_edges().len(), 5);
    ui.click("undo");
    assert_eq!(ui.component().get_graph_edges().len(), 6);
    ui.click("graph-action");
    let extra = ui.component().get_graph_nodes().last().unwrap().clone();
    let pos = [(252 + extra.x + 35) as f32, (229 + extra.y + 20) as f32];
    field(&mut ui, 0, "output-pin");
    drag(&mut ui, pos, pos)?;
    assert_eq!(
        ui.component().get_graph_edges().len(),
        7,
        "{}",
        ui.component().get_notice()
    );
    ui.click("save");
    let (mut restored, _scope) = studio::open_project(&root, false)?;
    restored.invoke_send("select".into(), 2., 0., 0., 0.);
    restored.invoke_send("panel".into(), 2., 0., 0., 0.);
    restored.invoke_action("graph-open".into());
    assert_eq!(restored.get_graph_nodes(), ui.component().get_graph_nodes());
    restored.invoke_action("play".into());
    restored.invoke_action("step".into());
    assert!(
        restored
            .get_graph_nodes()
            .iter()
            .any(|r| r.running && r.title == "接近目标")
    );
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn orbit_and_pan_keep_gizmo_alignment_and_do_not_edit_the_document()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("camera-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("save");
    ui.click("model");
    ui.click("camera-tools");
    ui.click("orbit");
    drag(&mut ui, [555., 360.], [650., 321.])?;
    assert!(ui.component().get_eye_x().abs() > 1.);
    ui.click("near");
    assert!(ui.component().get_view_height() < 26.);
    ui.click("pan");
    drag(&mut ui, [510., 323.], [580., 343.])?;
    assert!(ui.component().get_aim_x().abs() > 0.1);
    ui.click("focus-actor");
    assert!(!ui.component().get_dirty());
    let center = [
        ui.component().get_axis_x() + 240.,
        ui.component().get_axis_y() + 130.,
    ];
    assert_eq!(center, [600., 370.]);
    let handle = ui.component().get_axes()[0].clone();
    let start = [
        (center[0] + handle.dx) as f32,
        (center[1] + handle.dy) as f32,
    ];
    let end = [
        (center[0] + 2. * handle.dx) as f32,
        (center[1] + 2. * handle.dy) as f32,
    ];
    let old = ui.component().get_points()[0].clone();
    drag(&mut ui, start, end)?;
    let point = ui.component().get_points()[0].clone();
    assert!(point.x > old.x);
    assert_eq!(point.z, old.z);
    ui.click("undo");
    let y = ui.component().get_axes()[1].clone();
    drag(
        &mut ui,
        [600., (370. + y.dy) as f32],
        [600., (370. + y.dy - 35.) as f32],
    )?;
    assert!(ui.component().get_points()[0].base_y > old.base_y);
    ui.click("reset-view");
    assert_eq!(ui.component().get_view_height(), 26.);
    std::fs::remove_file(file)?;
    Ok(())
}
#[test]
fn spawned_actor_survives_a_checkpoint_and_can_be_recycled()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("live-pool-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, true)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let count = ui.component().get_points().len();
    ui.click("retire-instance");
    assert!(ui.component().get_failed());
    ui.click("spawn-instance");
    assert_eq!(
        ui.component().get_points().len(),
        count + 1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("step-one");
    ui.click("save-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("retire-instance");
    assert_eq!(ui.component().get_points().len(), count);
    ui.click("restore-game");
    assert_eq!(
        ui.component().get_points().len(),
        count + 1,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|c| c.invoke_send("select".into(), 13., 0., 0., 0.));
    ui.click("retire-instance");
    ui.click("spawn-instance");
    assert!(ui.component().get_pool_info().contains("复用 1"));
    ui.click("stop");
    assert_eq!(ui.component().get_points().len(), count);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn reloading_logic_rejects_incomplete_batches_and_preserves_runtime_state()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let root = std::env::temp_dir().join(format!("studio-refresh-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, true)?;
    let path = root.join("arena.tmj");
    let mut map = WorldMap::from_tiled(&std::fs::read(&path)?)?;
    let set = |map: &mut WorldMap, id: u32, name: &str, key: &str, value: &str| {
        let mut data = map.scene.components(id).unwrap().clone();
        data.get_mut(name).unwrap().insert(key.into(), value.into());
        map.set_components(id, data).unwrap();
    };
    ui.invoke_action("cast".into());
    ui.invoke_action("step".into());
    let position = ui.get_points()[1].x;
    let first = ui.get_points()[1].health;
    assert!(first < 1.);
    set(&mut map, 1, "Skill", "strength", "48");
    set(&mut map, 2, "Brain", "speed", "0");
    std::fs::write(&path, map.to_tiled()?)?;
    ui.invoke_action("reload-logic".into());
    assert!(ui.get_failed());
    ui.invoke_send("tune".into(), 2., 0., 0., 0.);
    ui.invoke_action("live".into());
    assert_eq!(ui.get_fields()[2].value, "22");
    set(&mut map, 2, "Brain", "speed", "4");
    std::fs::write(&path, map.to_tiled()?)?;
    ui.invoke_action("reload-logic".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_eq!(ui.get_fields()[2].value, "48");
    assert_eq!(ui.get_points()[1].x, position);
    assert_eq!(ui.get_points()[1].health, first);
    assert!(ui.get_status().contains("1 帧"));
    ui.invoke_action("cast".into());
    assert!(ui.get_failed(), "cooldown must survive the reload");
    for _ in 0..35 {
        ui.invoke_action("step".into());
    }
    ui.invoke_action("cast".into());
    ui.invoke_action("step".into());
    assert!((first - ui.get_points()[1].health - 56. / 180.).abs() < 1e-6);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn motion_graph_wire_selection_and_guard_changes_survive_disk()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-animation-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("logic-tab");
    ui.click("motion-view");
    ui.click("open-graph");
    ui.click("enable-graph");
    assert_eq!(ui.component().get_graph_edges().len(), 4);
    ui.click("next-wire");
    let i = ui
        .component()
        .get_fields()
        .iter()
        .position(|v| v.key.ends_with("guard"))
        .unwrap();
    field(&mut ui, i, "field-switch");
    assert!(ui.component().get_graph_info().contains("Idle"));
    ui.click("save");
    assert!(!ui.component().get_failed());
    let (mut restored, _scope) = studio::open_project(&root, true)?;
    restored.invoke_action("step".into());
    assert_eq!(restored.get_points()[0].target_clip, "Travel");
    restored.invoke_action("step".into());
    assert_eq!(restored.get_points()[0].target_clip, "Idle");
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn formation_order_restores_a_moving_squad_in_place() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("squad-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, true)?;
    let count = app.get_points().len();
    app.invoke_action("ally".into());
    assert_eq!(app.get_points().len(), count + 1, "{}", app.get_notice());
    app.invoke_send("canvas".into(), 0., 0., 230., 310.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..8 {
        app.invoke_action("step".into());
    }
    let saved = app.get_points();
    app.invoke_action("save-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..24 {
        app.invoke_action("step".into());
    }
    let expected = app.get_points();
    app.invoke_action("restore-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..24 {
        app.invoke_action("step".into());
    }
    let restored = app.get_points();
    for i in [0, count] {
        assert_ne!(saved[i].z, expected[i].z);
        assert_eq!(
            (restored[i].x, restored[i].z),
            (expected[i].x, expected[i].z)
        );
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn author_road_undo_reload_and_bake() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("roads-{}.tmj", std::process::id()));
    let (mut app, _scope) = studio::open(&path, &[])?;
    app.invoke_action("flat".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("road".into());
    assert!(app.get_connecting());
    app.invoke_send("select".into(), 3., 0., 0., 0.);
    assert!(app.get_failed() && app.get_lane_lines().is_empty());
    app.invoke_action("road".into());
    app.invoke_send("select".into(), 4., 0., 0., 0.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    let path_data = app.get_lane_lines();
    assert!(!path_data.is_empty() && !app.get_cell_lines().is_empty());
    app.invoke_action("undo".into());
    assert!(app.get_lane_lines().is_empty());
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let (mut again, _scope2) = studio::open(&path, &[])?;
    again.invoke_action("flat".into());
    again.invoke_action("districts".into());
    assert_eq!(again.get_lane_lines(), path_data);
    again.invoke_action("play".into());
    assert!(again.get_playing());
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn two_live_studios_follow_the_same_authority() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async {
        let dir = std::env::temp_dir().join(format!("studio-pair-{}", std::process::id()));
        studio::create_project(&dir, "empty")?;
        let path = dir.join("scene.tmj");
        let mut host = studio::Authority::open("127.0.0.1:0".parse()?, &path).await?;
        let addr = host.address()?;
        let server = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        let (mut first, _a) = studio::join(addr, dir.join("first.tmj"), &[]).await?;
        let (mut second, _b) = studio::join(addr, dir.join("second.tmj"), &[]).await?;
        assert!(first.get_online() && second.get_online());
        let start = first.get_points()[0].x;
        first.invoke_send("move".into(), 1., 0., 0., 0.);
        let moved = first.get_points()[0].x;
        assert!(moved > start);
        for _ in 0..100 {
            first.invoke_action("sync-tick".into());
            second.invoke_action("sync-tick".into());
            if second.get_points()[0].x == moved && !first.get_dirty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        assert_eq!(second.get_points()[0].x, moved);
        assert!(!first.get_dirty());
        assert!(second.get_room().contains("r2"));
        let (reopened, _scope) = studio::open(&path, &[])?;
        assert_eq!(reopened.get_points()[0].x, moved);
        assert!(!dir.join("first.tmj").exists());
        second.invoke_action("save".into());
        assert!(dir.join("second.tmj").exists());
        server.abort();
        std::fs::remove_dir_all(dir)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn shared_project_transfers_assets_and_isolates_scene_cursors()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    tokio::task::LocalSet::new().block_on(&runtime, async {
        let dir = std::env::temp_dir().join(format!("studio-project-{}", std::process::id()));
        studio::create_project(&dir, "arena")?;
        let mut host = studio::Authority::project("127.0.0.1:0".parse()?, &dir).await?;
        let addr = host.address()?;
        let server = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        // The document authority published an immutable snapshot. Remove
        // this fixture's source files so clients cannot rely on server paths.
        std::fs::remove_dir_all(dir.join("assets"))?;
        let (mut first, a) = studio::join(addr, dir.join("a.tmj"), &[]).await?;
        let (mut second, b) =
            studio::join_scene(addr, dir.join("b.tmj"), &[], None, Some("arena")).await?;
        let (mut third, c) =
            studio::join_scene(addr, dir.join("c.tmj"), &[], None, Some("scene")).await?;
        assert!(first.get_room().contains("arena"));
        assert!(third.get_room().contains("scene"));
        assert!(
            second
                .get_points()
                .iter()
                .any(|p| p.file && p.model.is_loaded())
        );
        assert_ne!(second.get_points()[0].x, third.get_points()[0].x);
        let start = third.get_points()[0].x;
        first.invoke_send("sync-tick".into(), 360., 240., 1., 0.);
        for _ in 0..80 {
            second.invoke_action("sync-tick".into());
            third.invoke_action("sync-tick".into());
            if !second.get_peers().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        let cursor = &second.get_peers()[0];
        assert!((cursor.x - 360.).abs() < 1. && (cursor.y - 240.).abs() < 1.);
        assert!(third.get_peers().is_empty());
        assert!(second.get_room().contains("r1"));
        first.invoke_send("move".into(), 1., 0., 0., 0.);
        for _ in 0..100 {
            first.invoke_action("sync-tick".into());
            second.invoke_action("sync-tick".into());
            third.invoke_action("sync-tick".into());
            if second.get_room().contains("r2") && second.get_peers().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        assert_eq!(first.get_points()[0].x, second.get_points()[0].x);
        assert!(
            second.get_room().contains("r2"),
            "{} / {}",
            second.get_room(),
            first.get_notice()
        );
        assert_eq!(third.get_points()[0].x, start);
        assert!(third.get_room().contains("r1"));
        assert!(second.get_peers().is_empty());
        drop((a, b, c));
        server.abort();
        std::fs::remove_dir_all(dir)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn live_asset_revision_survives_bad_source_then_replaces_models()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    tokio::task::LocalSet::new().block_on(&rt, async {
        let dir = std::env::temp_dir().join(format!("live-asset-{}", std::process::id()));
        studio::create_project(&dir, "arena")?;
        let path = dir.join("assets/prism.gltf");
        let mut original = std::fs::read(&path)?;
        let mut host = studio::Authority::project("127.0.0.1:0".parse()?, &dir).await?;
        let addr = host.address()?;
        let service = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
        });
        let (mut ui, _scope) = studio::join(addr, dir.join("backup.tmj"), &[]).await?;
        let first = ui.get_points()[0].model.clone();
        assert!(first.is_loaded());
        std::fs::write(&path, b"{broken")?;
        for _ in 0..60 {
            ui.invoke_action("sync-tick".into());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(ui.get_points()[0].model, first);
        assert!(!ui.get_disconnected());
        original.extend_from_slice(b"\n  ");
        std::fs::write(&path, &original)?;
        for _ in 0..500 {
            ui.invoke_action("sync-tick".into());
            if ui.get_notice().contains("资源版本 2") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            ui.get_notice()
                .contains(&format!("{} 字节", original.len())),
            "{}",
            ui.get_notice()
        );
        assert!(ui.get_points()[0].model.is_loaded());
        assert_ne!(ui.get_points()[0].model, first);
        assert!(ui.get_room().contains("r1"));
        assert!(!ui.get_disconnected());
        service.abort();
        std::fs::remove_dir_all(dir)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn recovery_and_save_all_preflight_inactive_scene_conflicts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("workspace-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let file = root.join("arena.tmj");
    let before = std::fs::read(&file)?;
    let manifest = std::fs::read(root.join("scenes.json"))?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_send("move".into(), 1., 0., 0., 0.);
    let edited = app.get_points()[0].x;
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(!app.get_dirty());
    assert_eq!(app.get_unsaved(), 1);
    app.invoke_action("start-scene".into());
    assert_eq!(app.get_unsaved(), 2);
    app.invoke_action("checkpoint".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    drop((app, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert!(app.get_recoverable());
    app.invoke_action("recover".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].x, edited);
    assert_eq!(std::fs::read(&file)?, before);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_send("move".into(), 1., 0., 0., 0.);
    let other = root.join("scene.tmj");
    let prev = std::fs::read(&other)?;
    std::fs::write(&file, [&before[..], b" "].concat())?;
    app.invoke_action("save-all".into());
    assert!(app.get_failed());
    assert_eq!(std::fs::read(&other)?, prev);
    assert_eq!(std::fs::read(root.join("scenes.json"))?, manifest);
    std::fs::write(&file, before)?;
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_unsaved(), 0);
    assert_ne!(std::fs::read(&other)?, prev);
    let (mut reopened, _scope) = studio::open_project(&root, false)?;
    assert!(!reopened.get_recoverable());
    assert!(reopened.get_scene_label().starts_with("scene"));
    reopened.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(reopened.get_points()[0].x, edited);
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn regional_marquee_deduplicates_descendants_and_restores_history()
-> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("marquee-{}.tmj", std::process::id()));
    let (mut ui, _scope) = studio::open(&path, &[])?;
    let all = ui.get_points();
    ui.invoke_send("rectangle".into(), 0., 0., 720., 480.);
    assert_eq!(ui.get_selected_count(), all.len() as i64);
    ui.invoke_send("move".into(), 1., 0., 0., 0.);
    let next = ui.get_points();
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let delta = next[0].x - all[0].x;
    assert!(delta > 0.);
    for (old, new) in all.iter().zip(next) {
        assert!(((new.x - old.x) - delta).abs() < 1e-6);
    }
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].x, all[0].x);
    ui.invoke_action("cell-focus".into());
    assert!(ui.get_isolated() && ui.get_points().len() < all.len());
    let distant: usize = ui.get_distant().iter().map(|g| g.count as usize).sum();
    assert_eq!(ui.get_points().len() + distant, all.len());
    ui.invoke_action("cell-focus".into());
    assert_eq!(ui.get_points().len(), all.len());
    ui.invoke_send("align".into(), 1., 0., 0., 0.);
    ui.invoke_action("projection".into());
    assert!(ui.get_perspective());
    assert!(ui.get_camera_fov() > 1.);
    ui.invoke_action("projection".into());
    assert!(!ui.get_perspective());
    Ok(())
}

#[test]
fn plugin_validation_is_atomic_and_success_is_undoable() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    struct Tool(bool);
    impl studio::EditorPlugin for Tool {
        fn title(&self) -> &str {
            if self.0 { "有效" } else { "无效" }
        }
        fn describe(&self, _: &WorldMap, ids: &[u32]) -> String {
            format!("选中 {}", ids.len())
        }
        fn apply(&self, map: &mut WorldMap, ids: &[u32]) -> std::io::Result<()> {
            map.get_mut(ids[0]).unwrap().at = if self.0 { [11, 12] } else { [u32::MAX, 0] };
            Ok(())
        }
    }
    let root = std::env::temp_dir().join(format!("plugin-{}.xrgame", std::process::id()));
    studio::create_project(&root, "empty")?;
    let (mut ui, _scope) = studio::open_project_with_plugins(
        &root,
        vec![Box::new(Tool(false)), Box::new(Tool(true))],
    )?;
    ui.invoke_action("plugin".into());
    assert_eq!(ui.get_plugin_info(), "选中 1");
    let x = ui.get_points()[0].x;
    ui.invoke_action("plugin-run".into());
    assert!(ui.get_failed());
    assert_eq!(ui.get_points()[0].x, x);
    ui.invoke_send("plugin".into(), 1., 0., 0., 0.);
    ui.invoke_action("plugin-run".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_ne!(ui.get_points()[0].x, x);
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].x, x);
    std::fs::remove_dir_all(root)?;
    Ok(())
}
#[test]
fn graph_layout_and_profile_history_keep_source_and_live_state_separate()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("graph-history-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    ui.invoke_send("select".into(), 2., 0., 0., 0.);
    ui.invoke_send("panel".into(), 2., 0., 0., 0.);
    ui.invoke_action("graph-open".into());
    ui.invoke_action("graph-enable".into());
    let n = ui.get_graph_nodes().len();
    ui.invoke_action("graph-clone".into());
    assert_eq!(ui.get_graph_nodes().len(), n + 1);
    ui.invoke_action("graph-layout".into());
    let rows = ui.get_graph_nodes();
    let positions = rows
        .iter()
        .map(|r| (r.x, r.y))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(positions.len(), n + 1);
    ui.invoke_send("graph-node".into(), rows[0].key as f64, 0., 1000., 510.);
    assert!(ui.get_graph_nodes()[0].x > 580);
    for _ in 0..3 {
        ui.invoke_action("undo".into());
    }
    ui.invoke_action("close-panel".into());
    ui.invoke_action("play".into());
    ui.invoke_send("panel".into(), 3., 0., 0., 0.);
    for _ in 0..4 {
        ui.invoke_action("step".into());
    }
    assert!(ui.get_timeline().len() >= 4, "{}", ui.get_notice());
    ui.invoke_action("peak".into());
    assert!(!ui.get_following());
    assert_eq!(ui.get_timeline().iter().filter(|s| s.active).count(), 1);
    ui.invoke_action("follow".into());
    assert!(ui.get_following());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn material_graph_roundtrip_and_color_evaluation() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::graph::{Domain, MaterialGraph, NodeKind, Wire};
    let mut material = MaterialGraph::default();
    for value in [[255, 0, 0], [0, 0, 255]] {
        let to = material.graph.add(NodeKind::Color(value), 0, 0)?;
        material.graph.connect(
            Domain::Material,
            Wire {
                from: 1,
                to,
                ..Default::default()
            },
        )?;
    }
    assert_eq!(material.tint([255; 3])?, [127, 0, 128]);
    assert!(material.graph.validate(Domain::Behavior).is_err());
    let root = std::env::temp_dir().join(format!("material-{}.xrgame", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-enable".into());
    assert!(app.get_graph_attached(), "{}", app.get_notice());
    app.invoke_send("graph-new".into(), 0., 0., 0., 0.);
    let id = app.get_graph_nodes().last().unwrap().key as f64;
    app.invoke_send("graph-output".into(), 1., 0., 0., 0.);
    app.invoke_send("graph-node".into(), id, 0., 0., 0.);
    assert_eq!(app.get_graph_edges().len(), 1, "{}", app.get_notice());
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let (mut again, _scope) = studio::open_project(&root, false)?;
    again.invoke_action("graph-material".into());
    assert_eq!(again.get_graph_edges().len(), 1);
    studio::check_project(&root, 3)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn drag_hierarchy_to_reparent_and_reject_cycles() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("tree-drag-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let parent = |app: &Studio| app.get_tree().iter().find(|p| p.key == 2).unwrap().parent;
    assert_eq!(parent(ui.component()), -1);
    drag_payload(&mut ui, [75., 176.], [75., 144.]);
    assert_eq!(parent(ui.component()), 1, "{}", ui.component().get_notice());
    drag_payload(&mut ui, [75., 144.], [75., 176.]);
    assert!(ui.component().get_failed());
    assert_eq!(parent(ui.component()), 1);
    ui.click("undo");
    assert_eq!(parent(ui.component()), -1);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn editor_at_map_capacity_keeps_distant_cells_addressable() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_game::map::{MapFile, WorldMap};
    let mut map = WorldMap::new([256, 128], [16, 16])?;
    for z in 0..64 {
        for x in 0..128 {
            map.place("oak", [8 + 32 * x, 8 + 32 * z])?;
        }
    }
    assert!(map.place("oak", [0, 0]).is_err());
    let path = std::env::temp_dir().join(format!("editor-capacity-{}.tmj", std::process::id()));
    MapFile::new(&path).save(&map)?;
    let (mut ui, _scope) = studio::open(&path, &[])?;
    assert_eq!(ui.get_tree().len(), 8192);
    ui.invoke_action("cell-focus".into());
    assert_eq!(ui.get_points().len(), 64);
    assert_eq!(ui.get_distant().len(), 508);
    let last = ui.get_distant().last().unwrap().object;
    ui.invoke_send("select".into(), last as f64, 0., 0., 0.);
    assert_eq!(ui.get_focus_id(), last);
    assert_eq!(ui.get_points().len(), 64);
    ui.invoke_send("move".into(), 1., 0., 0., 0.);
    assert!(ui.get_dirty());
    ui.invoke_action("undo".into());
    assert!(!ui.get_dirty());
    ui.invoke_action("cell-focus".into());
    assert_eq!(ui.get_points().len(), 8192);
    assert_eq!(WorldMap::from_tiled(&std::fs::read(&path)?)?, map);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn switch_workspace_validates_before_discard_and_retains_edit_sessions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-navigation-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let a = root.join("a.xrgame");
    let b = root.join("b.xrgame");
    studio::create_project(&a, "arena")?;
    let (mut app, _scope) = studio::open_project(&a, false)?;
    let x = app.get_points()[0].x;
    app.invoke_send("move".into(), 1., 0., 0., 0.);
    let changed = app.get_points()[0].x;
    assert_ne!(x, changed);
    app.invoke_request_file("empty".into(), b.to_string_lossy().into_owned());
    assert!(!b.exists());
    assert_eq!(app.get_pending_file(), "b.xrgame");
    app.invoke_request_file("cancel".into(), String::new());
    assert_eq!(app.get_pending_file(), "");
    app.invoke_request_file(
        "project".into(),
        root.join("missing").to_string_lossy().into_owned(),
    );
    app.invoke_request_file("discard-open".into(), String::new());
    assert!(app.get_failed());
    assert_eq!(app.get_points()[0].x, changed);
    app.invoke_request_file("cancel".into(), String::new());
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].x, x);
    app.invoke_action("redo".into());
    app.invoke_request_file("empty".into(), b.to_string_lossy().into_owned());
    app.invoke_request_file("save-open".into(), String::new());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_tree().len(), 1);
    assert_eq!(app.get_recent_files()[0].label, "a.xrgame");
    assert_eq!(app.get_unsaved(), 0);
    app.invoke_action("properties".into());
    assert!(!app.get_fields().is_empty());
    app.invoke_request_file("recent".into(), "0".into());
    assert_eq!(app.get_tree().len(), 12);
    assert_eq!(app.get_points()[0].x, changed);
    assert_eq!(app.get_unsaved(), 0);
    app.invoke_request_file("empty".into(), b.to_string_lossy().into_owned());
    assert!(app.get_failed(), "must not overwrite an existing project");
    assert_eq!(app.get_tree().len(), 12);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn numeric_transforms_are_atomic_and_views_belong_to_each_tab()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-poses-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let original = app.get_axes_input();
    assert_eq!(original.len(), 7);
    app.invoke_edit_transform(1, "x".into(), "312".into());
    assert_eq!(app.get_axes_input()[0].value, "312");
    app.invoke_edit_transform(1, "yaw".into(), "45".into());
    assert_eq!(app.get_axes_input()[4].value, "45");
    app.invoke_edit_transform(1, "scale".into(), "999".into());
    assert!(app.get_failed());
    app.invoke_action("undo".into());
    assert_eq!(app.get_axes_input()[4].value, original[4].value);
    app.invoke_action("undo".into());
    assert!(!app.get_dirty());
    app.invoke_send("zoom".into(), 1., 0., 0., 0.);
    app.invoke_action("projection".into());
    let height = app.get_view_height();
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_action("flat".into());
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(height, app.get_view_height());
    assert!(app.get_preview() && app.get_perspective());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_edit_transform(1, "x".into(), "321".into());
    assert!(app.get_failed());
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn browser_filter_placement_visibility_and_scene_cameras() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("browser-studio-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_open_drawer();
    app.set_content_filter(1);
    app.set_content_search("PRISM".into());
    app.invoke_action("content-search".into());
    let cards = app.get_content_items();
    assert_eq!(cards.len(), 1);
    assert!(app.get_content_is_mesh());
    let start = app.get_points().len();
    app.invoke_action("projection".into());
    app.invoke_send("tool".into(), 3., 0., 0., 0.);
    app.invoke_send("canvas".into(), 220., 180., 273., 225.);
    app.invoke_send("asset".into(), cards[0].key as f64, 0., 0., 0.);
    app.invoke_send("canvas".into(), 392., 260., 392., 260.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_preview());
    let placed = app.get_points().last().unwrap().clone();
    assert!(placed.file);
    assert!(
        (placed.screen_x - 392.).abs() < 3. && (placed.screen_y - 260.).abs() < 3.,
        "{}, {}",
        placed.screen_x,
        placed.screen_y
    );
    app.invoke_action("undo".into());
    assert!(!app.get_dirty());
    assert_eq!(app.get_points().len(), start);
    app.invoke_send("visibility".into(), 2., 0., 0., 0.);
    assert!(app.get_tree().iter().any(|p| p.key == 2 && p.hidden));
    assert_eq!(app.get_points().len(), start - 1);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_hidden_count(), 0);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_hidden_count(), 1);
    app.invoke_action("play".into());
    assert!(app.get_playing());
    assert_eq!(app.get_points().len(), start);
    app.invoke_action("stop".into());
    assert_eq!(app.get_points().len(), start - 1);
    app.invoke_action("show-all".into());
    assert_eq!(app.get_points().len(), start);
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

fn drag_payload(ui: &mut UiDriver<Studio>, from: [f32; 2], to: [f32; 2]) {
    use xrack_layout::{Interaction, Point};
    let mut input = Interaction::default();
    let end = Point { x: to[0], y: to[1] };
    input.arm_drag(
        ui.scene(),
        ui.layout(),
        Point {
            x: from[0],
            y: from[1],
        },
    );
    let motion = input.drag_motion(ui.scene(), ui.layout(), end, None);
    assert!(motion.captured);
    let drop = input.finish_drag(ui.scene(), ui.layout(), end, None);
    // Virtual delegates live on the prepared scene, not the source tree.
    let scene = ui.scene().clone();
    assert!(
        drop.events
            .iter()
            .any(|event| matches!(event.event, xrack_runtime::DragEvent::Dropped { .. })),
        "{drop:?}"
    );
    ui.update(|app| {
        for event in motion.events.into_iter().chain(drop.events) {
            let is_drop = matches!(event.event, xrack_runtime::DragEvent::Dropped { .. });
            let applied = event.apply(app, &scene);
            assert!(!is_drop || applied, "drop did not reach the drop target");
        }
    });
}

#[test]
fn drag_content_card_onto_3d_view_and_follow_references() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("drop-3d-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    assert_eq!(ui.component().get_use_count(), 2);
    ui.click("users");
    assert_eq!(ui.component().get_selected_count(), 2);
    ui.click("content-drawer");
    let count = ui.component().get_points().len();
    drag_payload(&mut ui, [230., 518.], [550., 310.]);
    assert!(!ui.component().get_drawer());
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let points = ui.component().get_points();
    assert_eq!(points.len(), count + 1);
    let item = points.last().unwrap();
    assert!(item.file);
    assert!(
        (item.screen_x - 310.).abs() < 3. && (item.screen_y - 180.).abs() < 3.,
        "{}, {}",
        item.screen_x,
        item.screen_y
    );
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn actor_labels_roundtrip_without_changing_gameplay_class() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("names-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_edit_transform(1, "label".into(), "主角起点".into());
    assert!(app.get_tree()[0].label.contains("主角起点"));
    app.invoke_action("undo".into());
    assert!(!app.get_dirty());
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let doc = xrack_game::map::WorldMap::from_tiled(&std::fs::read(root.join("arena.tmj"))?)?;
    assert_eq!(doc.label(1), Some("主角起点"));
    assert_eq!(doc.objects[0].kind, "spawn");
    studio::check_project(&root, 4)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn viewport_shortcuts_and_details_commit_through_controls() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("editor-controls-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let key = |app: &mut UiDriver<Studio>, name: &str| {
        let event = xrack_runtime::KeyEvent {
            key: name.to_owned(),
            ..Default::default()
        };
        app.dispatch_focus_key(&event, true);
        app.dispatch_focus_key(&event, false);
    };
    ui.click("move-tool");
    for (name, tool) in [("e", 1), ("r", 2), ("w", 0)] {
        key(&mut ui, name);
        assert_eq!(ui.component().get_tool(), tool, "key {name}");
    }
    key(&mut ui, "g");
    assert!(ui.component().get_clean_view());
    key(&mut ui, "F11");
    assert!(ui.component().get_immersive());
    key(&mut ui, "Escape");
    assert!(!ui.component().get_immersive());
    field(&mut ui, 0, "scalar");
    ui.fill_focused("317");
    field(&mut ui, 1, "scalar");
    assert_eq!(ui.component().get_axes_input()[0].value, "317");
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    key(&mut ui, "F2");
    assert_eq!(ui.focused(), Some("actor-name"));
    key(&mut ui, "e");
    key(&mut ui, "h");
    assert_eq!(ui.component().get_tool(), 0);
    assert_eq!(ui.component().get_hidden_count(), 0);
    ui.fill_focused("起点一");
    field(&mut ui, 0, "scalar");
    assert!(ui.component().get_tree()[0].label.contains("起点一"));
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn terrain_strokes_use_screen_hits_and_undo_as_one_operation()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::terrain::Surface;
    let root = std::env::temp_dir().join(format!("editor-ground-{}", std::process::id()));
    studio::create_project(&root, "empty")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    assert!(ui.component().get_landscape());
    assert!(!ui.component().get_has_terrain());
    drag(&mut ui, [560., 370.], [641., 370.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_has_terrain());
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    assert!(!ui.component().get_dirty());
    ui.click("redo");
    ui.update(|app| app.set_ground_tool(8));
    drag(&mut ui, [560., 370.], [641., 370.])?;
    ui.click("end-terrain");
    ui.click("all-save");
    let map = xrack_game::map::WorldMap::from_tiled(&std::fs::read(root.join("scene.tmj"))?)?;
    let ground = map.scene.terrain.as_ref().unwrap();
    assert!(ground.elevation([0., 0.]) > 0.15);
    assert_eq!(ground.surface([0., 0.]), Surface::Water);
    assert_eq!(ground.surface([10., 6.]), Surface::Grass);
    let (again, _scope) = studio::open_project(&root, false)?;
    assert!(again.get_has_terrain());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn view_deck_shares_selection_drag_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("deck-{}", std::process::id()));
    studio::create_project(&root, "empty")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let start = ui.component().get_points()[0].x;
    ui.click("quad-layout");
    assert!(ui.component().get_quad());
    let top = ui.component().get_projections()[0].clone();
    assert!((24.0..=48.0).contains(&top.step));
    let at = [600. + top.x as f32, 130. + top.y as f32];
    drag(&mut ui, at, [980., at[1]])?;
    assert_eq!(ui.component().get_points()[0].x, start);
    assert!(!ui.component().get_dirty());
    drag(&mut ui, at, [at[0] + 25., at[1]])?;
    assert!(
        ui.component().get_points()[0].x > start,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_active_view(), 1);
    let front = ui.component().get_projections()[1].clone();
    let at = [240. + front.x as f32, 370. + front.y as f32];
    drag(&mut ui, at, [at[0], at[1] - 19.])?;
    assert_eq!(
        ui.component().get_axes_input()[1].value,
        "2",
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert_eq!(ui.component().get_axes_input()[1].value, "0");
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, start);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn right_mouse_flight_and_release_never_edit_objects() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("fly-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_action("projection".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let mouse = |phase, at| PointerStep {
        device: PointerDevice::Mouse,
        contact: 1,
        button: ContactButton::Secondary,
        phase,
        at,
    };
    let key = xrack_runtime::KeyEvent {
        key: "w".into(),
        ..Default::default()
    };
    let eye = ui.component().get_eye_z();
    ui.dispatch_pointer_event(mouse(ContactPhase::Down, [580., 330.]))?;
    ui.dispatch_pointer_event(mouse(ContactPhase::Move, [621., 350.]))?;
    assert!((ui.component().get_eye_z() - eye).abs() < 1e-6);
    assert!(ui.component().get_aim_x().abs() > 0.1);
    ui.dispatch_focus_key(&key, true);
    for _ in 0..10 {
        ui.advance_frame(std::time::Duration::from_millis(17));
    }
    let moved = ui.component().get_eye_z();
    assert!(moved < eye - 0.1, "movement {moved} vs {eye}");
    ui.dispatch_pointer_event(mouse(ContactPhase::Up, [621., 350.]))?;
    for _ in 0..3 {
        ui.advance_frame(std::time::Duration::from_millis(21));
    }
    assert_eq!(ui.component().get_eye_z(), moved);
    assert_eq!(ui.component().get_focus_id(), 1);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn workspace_layout_and_bookmarks_survive_reopen_without_dirtying_scenes()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("camera-profiles-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let original = std::fs::read(root.join("arena.tmj"))?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_preset(1);
    assert!(app.get_quad() && app.get_preview());
    app.invoke_preferences("save".into(), 0);
    assert!(app.get_profiles()[0].chosen, "{}", app.get_notice());
    app.invoke_nav("look".into(), 0, 38., -100., 0., 0.);
    app.invoke_nav("fly".into(), 0, 1., 0., 1., 0.1);
    let eye = app.get_eye_x();
    app.invoke_preferences("mark".into(), 1);
    assert!(app.get_camera_marks()[1].chosen);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(!app.get_camera_marks()[1].chosen);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_preset(2);
    let key = app.get_content_key();
    assert!(key >= 0);
    app.invoke_preferences("star".into(), key);
    assert!(app.get_starred());
    assert!(app.get_shelf() && !app.get_quad());
    assert_eq!(app.get_unsaved(), 0);
    drop((app, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert!(app.get_shelf());
    assert!(app.get_starred());
    app.invoke_action("model".into());
    app.invoke_preferences("recall".into(), 1);
    assert!((app.get_eye_x() - eye).abs() < 1e-9);
    assert!(app.get_perspective());
    app.invoke_preferences("restore".into(), 0);
    assert!(app.get_quad() && !app.get_shelf());
    app.invoke_preferences("reset".into(), 0);
    assert!(!app.get_quad());
    assert!(app.get_profiles()[0].chosen);
    assert!(app.get_camera_marks()[1].chosen);
    assert_eq!(std::fs::read(root.join("arena.tmj"))?, original);
    assert_eq!(app.get_unsaved(), 0);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn competing_layout_writers_cannot_clobber_each_other() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("concurrent-layout-{}", std::process::id()));
    studio::create_project(&root, "empty")?;
    let path = root.join(".xrack-recovery.layout");
    std::fs::write(&path, br#"["",0.55]"#)?;
    let (mut a, _a) = studio::open_project(&root, false)?;
    let (mut b, _b) = studio::open_project(&root, false)?;
    assert_eq!(a.get_stage_ratio(), 0.55);
    a.invoke_preferences("save".into(), 0);
    assert!(!a.get_failed());
    let bytes = std::fs::read(&path)?;
    b.invoke_preferences("save".into(), 1);
    assert!(b.get_failed());
    assert_eq!(std::fs::read(path)?, bytes);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

fn wait_for_import(ui: &mut UiDriver<Studio>) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_secs(10);
    while ui.component().get_import_busy() {
        if Instant::now() > until {
            return Err(format!(
                "asset job did not finish: {}",
                ui.component().get_notice()
            ));
        }
        ui.advance_time(Duration::from_millis(75));
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

#[test]
fn directory_import_is_atomic_cancelable_and_preserves_dependencies()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("import-queue-{}", std::process::id()));
    let project = root.join("game");
    let inputs = root.join("source");
    std::fs::create_dir_all(inputs.join("inner"))?;
    studio::create_project(&project, "empty")?;
    let model = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    std::fs::write(inputs.join("a.obj"), model)?;
    let second = inputs.join("inner/a.obj");
    std::fs::write(&second, b"not a mesh")?;
    std::fs::write(inputs.join("ignore.png"), b"not a height field")?;
    let (app, _scope) = studio::open_project(&project, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let begin = |app: &mut Studio| app.invoke_import_folder(inputs.to_string_lossy().into_owned());
    ui.update(begin);
    assert!(ui.component().get_import_busy());
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_unsaved(), 0);
    assert!(
        !ui.component()
            .get_library()
            .iter()
            .any(|e| e.label.ends_with(".obj"))
    );
    std::fs::write(&second, model)?;
    ui.update(begin);
    ui.click("cancel-import");
    assert!(!ui.component().get_import_busy());
    ui.advance_time(std::time::Duration::from_millis(150));
    assert_eq!(ui.component().get_unsaved(), 0);
    ui.update(begin);
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        ui.component()
            .get_library()
            .iter()
            .filter(|e| e.label.ends_with(".obj"))
            .count(),
        2
    );
    ui.click("all-save");
    assert_eq!(ui.component().get_unsaved(), 0);
    std::fs::remove_dir_all(&inputs)?;
    let (again, _scope) = studio::open_project(&project, false)?;
    assert_eq!(
        again
            .get_library()
            .iter()
            .filter(|e| e.label.ends_with(".obj"))
            .count(),
        2
    );
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn reference_viewer_follows_parked_drafts_and_preserves_history()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("references-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 4., 0., 0., 0.);
    app.invoke_action("copy".into());
    assert!(app.get_dirty(), "{}", app.get_notice());
    let copy = app.get_focus_id();
    assert!(copy > 4);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(app.get_scene_label().starts_with("scene"));
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    ui.click("view-references");
    assert!(
        ui.component().get_viewing_references(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_content_title(), "beacon.obj");
    assert!(!ui.component().get_input_files().is_empty());
    let rows = ui.component().get_usage_rows();
    assert_eq!(rows.iter().filter(|r| r.scene == "arena").count(), 3);
    let row = rows
        .iter()
        .find(|r| r.scene == "arena" && r.object == copy)
        .unwrap();
    ui.update(|app| app.invoke_follow_reference(999));
    assert!(ui.component().get_failed() && ui.component().get_viewing_references());
    field(&mut ui, row.slot as usize, "follow-object");
    assert!(
        ui.component().get_scene_label().starts_with("arena"),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_drawer() && !ui.component().get_viewing_references());
    assert_eq!(ui.component().get_focus_id(), copy);
    let p = ui
        .component()
        .get_points()
        .into_iter()
        .find(|p| p.chosen)
        .unwrap();
    assert!((p.screen_x - 360.).abs() < 1.0);
    assert!(ui.component().get_dirty());
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn timeline_scrubs_and_plays_in_editor_without_ticking_gameplay()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("timeline-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("camera-tools");
    ui.click("open-track");
    assert!(
        ui.component().get_sequencing(),
        "{}",
        ui.component().get_notice()
    );
    let origin = ui.component().get_eye_x();
    ui.click("record-key");
    assert_eq!(ui.component().get_track_keys(), vec![0]);
    ui.click("change-curve");
    assert_eq!(ui.component().get_curve_name(), "线性");
    // Timeline starts at x=270, at 2.2 logical pixels per frame.
    drag(&mut ui, [270., 575.], [402., 575.])?;
    assert_eq!(ui.component().get_track_frame(), 60);
    ui.update(|app| app.invoke_nav("truck".into(), 0, 95., 0., 0., 0.));
    let end = ui.component().get_eye_x();
    assert!((origin - end).abs() > 1.);
    ui.click("record-key");
    assert_eq!(ui.component().get_track_keys(), vec![0, 60]);
    drag(&mut ui, [402., 575.], [336., 575.])?;
    assert_eq!(ui.component().get_track_frame(), 30);
    assert!((ui.component().get_eye_x() - (origin + end) * 0.5).abs() < 1e-6);
    for (name, shift, frame) in [
        ("ArrowLeft", false, 29),
        ("ArrowRight", true, 60),
        ("ArrowLeft", true, 0),
    ] {
        let mut event = xrack_runtime::KeyEvent {
            key: name.into(),
            ..Default::default()
        };
        event.modifiers.shift = shift;
        let handled = ui.dispatch_focus_key(&event, true);
        ui.dispatch_focus_key(&event, false);
        assert_eq!(
            ui.component().get_track_frame(),
            frame,
            "{handled:?} {name} {}",
            ui.component().get_notice()
        );
    }
    ui.click("play-track");
    for _ in 0..30 {
        ui.advance_frame(std::time::Duration::from_millis(34));
    }
    assert!(ui.component().get_track_running());
    ui.click("play-track");
    assert!(!ui.component().get_track_running());
    ui.click("play-track");
    for _ in 0..38 {
        ui.advance_frame(std::time::Duration::from_millis(34));
    }
    assert!(!ui.component().get_track_running());
    assert_eq!(ui.component().get_track_frame(), 60);
    assert!((ui.component().get_eye_x() - end).abs() < 1e-6);
    assert!(!ui.component().get_dirty() && !ui.component().get_playing());
    ui.click("restore-track");
    assert_eq!(ui.component().get_eye_x(), origin);
    assert!(!ui.component().get_sequencing());
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_movie("open".into());
    assert_eq!(app.get_track_keys(), vec![0, 60]);
    app.invoke_movie("delete".into());
    assert_eq!(app.get_track_keys(), vec![60]);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(!app.get_sequencing());
    app.invoke_action("model".into());
    app.invoke_movie("open".into());
    assert!(app.get_track_keys().is_empty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn layout_picker_hides_and_reopens_panels_without_changing_history()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("pick-layout-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("layouts");
    ui.click("panel-outline");
    ui.click("panel-details");
    assert!(ui.component().get_hide_outline() && ui.component().get_hide_details());
    ui.click("close-layout");
    ui.click("layouts");
    // Four-view preset, sampled at the center of the miniature.
    drag(&mut ui, [526., 263.], [526., 263.])?;
    assert!(!ui.component().get_hide_outline() && !ui.component().get_hide_details());
    assert!(ui.component().get_quad() && ui.component().get_preview());
    ui.click("quad-layout");
    assert!(ui.component().get_projections().is_empty());
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}
