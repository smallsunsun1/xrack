#![cfg(test)]

use studio_ui::{InspectorField, Studio};
mod gameplay_test;
mod projects;
use xrack_game_editor as studio;
use xrack_runtime::{Component, Value};
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

// Fluent isolates interpolated values with FSI/PDI. Compare the visible
// words and numbers while preserving the directional controls in the UI.
fn display_status(ui: &Studio) -> String {
    ui.get_status().replace(['\u{2068}', '\u{2069}'], "")
}

fn field<C: Component>(ui: &mut UiDriver<C>, slot: usize, id: &str) {
    let path = element_path(ui, slot, id);
    ui.click_at_path(&path);
}
fn element_path<C: Component>(ui: &UiDriver<C>, slot: usize, id: &str) -> Vec<usize> {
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
    paths.remove(slot)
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
    let file = root.join("world.xrscene");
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
    assert!(!ui.component().get_linked_prefab());
    assert!(!ui.can_hit("compare-prefab"));
    ui.click("prefab");
    assert!(!ui.component().get_failed());
    assert!(ui.component().get_linked_prefab());
    assert!(ui.can_hit("compare-prefab"));
    assert!(
        ui.component()
            .get_library()
            .iter()
            .any(|row| row.label.contains("Prefab"))
    );
    drag(&mut ui, [1030., 335.], [632., 345.])?;
    assert_eq!(ui.component().get_points().len(), 14);
    ui.click("save");
    let captured = WorldMap::from_scene(&std::fs::read(&file)?)?;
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
    let map = WorldMap::from_scene(&std::fs::read(&file)?)?;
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
fn embedded_game_frames_are_independent_of_simulation_in_both_hosts()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc, time::Duration};
    let path = "crates/xrack-game-editor/ui/studio.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../../crates/xrack-game-editor/ui/studio.xr"),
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
    native.set_game_host(true);
    native.set_game_mode(2);
    live.set("game-host", Value::Bool(true))?;
    live.set("game-mode", Value::Int(2))?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let record = a.clone();
    let _a = native.issue().connect(move |(verb, seconds, _, _, _)| {
        if matches!(verb.as_str(), "pie-tick" | "pie-present") {
            record.borrow_mut().push((verb.clone(), *seconds));
        }
    });
    let record = b.clone();
    let _b = live.connect("issue", move |args| {
        if let [Value::String(verb), Value::Float(seconds), ..] = args
            && matches!(verb.as_str(), "pie-tick" | "pie-present")
        {
            record.borrow_mut().push((verb.clone(), *seconds));
        }
    })?;
    let mut generated = UiDriver::headless(native, Size::new(1440., 900.));
    let mut interpreted = UiDriver::headless(live, Size::new(1440., 900.));
    for ms in [0, 16, 17, 17, 16, 17, 17] {
        generated.advance_frame(Duration::from_millis(ms));
        interpreted.advance_frame(Duration::from_millis(ms));
    }
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        a.borrow().iter().filter(|(k, _)| k == "pie-tick").count(),
        2
    );
    assert!(
        a.borrow()
            .iter()
            .filter(|(k, _)| k == "pie-present")
            .count()
            >= 5
    );
    let count = a.borrow().len();
    generated.update(|g| g.set_game_paused(true));
    interpreted.update(|g| g.set("game-paused", Value::Bool(true)).unwrap());
    generated.advance_frame(Duration::from_millis(100));
    interpreted.advance_frame(Duration::from_millis(100));
    assert_eq!(a.borrow().len(), count);
    assert_eq!(*a.borrow(), *b.borrow());
    Ok(())
}

#[test]
fn interpreted_and_generated_editor_commands_agree() -> Result<(), Box<dyn std::error::Error>> {
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../../crates/xrack-game-editor/ui/studio.xr"),
        "crates/xrack-game-editor/ui/studio.xr",
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        "crates/xrack-game-editor/ui/studio.xr",
        catalog,
    )?;
    let locale = xrack_runtime::LocaleContext::default();
    let live = program.create_with_locale("Studio", locale.clone())?;
    let mut a = UiDriver::headless(
        Studio::new_with_locale(locale.clone()),
        Size::new(1200., 740.),
    );
    let mut b = UiDriver::headless(live.clone(), Size::new(1200., 740.));
    check_transform_motion_and_project_hub(&mut a, &mut b, &live, &locale)?;
    check_workbench_commands(&mut a, &mut b, &live)?;
    check_world_and_motion_tools(&mut a, &mut b, &live)?;
    check_script_tools(&mut a, &mut b, &live)?;
    let source = include_str!("samples/events.xr");
    let arg = source.find("100 + seconds").unwrap() as i64;
    a.update(|ui| ui.set_xr_buffer(source.into()));
    b.update(|ui| ui.set("xr-buffer", Value::String(source.into())).unwrap());
    let generated_offset = std::rc::Rc::new(std::cell::Cell::new(0.));
    let interpreted_offset = std::rc::Rc::new(std::cell::Cell::new(0.));
    let x = generated_offset.clone();
    let _graph_a = a.component().issue().connect(move |(cmd, n, _, _, _)| {
        if cmd == "xr-locate" {
            x.set(*n);
        }
    });
    let y = interpreted_offset.clone();
    let _graph_b = live.connect("issue", move |args| {
        if let [Value::String(cmd), Value::Float(n), ..] = args
            && cmd == "xr-locate"
        {
            y.set(*n);
        }
    })?;
    for id in ["xr-text-tab", "xr-editor"] {
        a.click(id);
        b.click(id);
    }
    a.edit_focused(xrack_testing::EditAction::ReplaceRange {
        start: arg,
        end: arg + 3,
        text: "110",
    });
    b.edit_focused(xrack_testing::EditAction::ReplaceRange {
        start: arg,
        end: arg + 3,
        text: "110",
    });
    a.click("xr-source-locate");
    b.click("xr-source-locate");
    assert_eq!(generated_offset.get(), (arg + 3) as f64);
    assert_eq!(interpreted_offset.get(), generated_offset.get());
    a.click("xr-text-tab");
    b.click("xr-text-tab");
    a.update(|ui| {
        ui.set_xr_project(true);
        ui.set_xr_shared(String::new());
    });
    b.update(|ui| {
        ui.set("xr-project", Value::Bool(true)).unwrap();
        ui.set("xr-shared", Value::String(String::new())).unwrap();
    });
    for (button, action) in [
        ("xr-file-link", "xr-file-link"),
        ("xr-file-reload", "xr-file-reload"),
        ("xr-file-write", "xr-file-write"),
        ("xr-file-unlink", "xr-unique"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), action);
        assert_eq!(live.get("command")?, Value::String(action.into()));
        if button == "xr-file-link" {
            a.update(|ui| ui.set_xr_linked_file("scripts/Hero.xr".into()));
            b.update(|ui| {
                ui.set("xr-linked-file", Value::String("scripts/Hero.xr".into()))
                    .unwrap()
            });
        }
    }
    check_panels_and_scene_tools(&mut a, &mut b, &live)?;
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
    for (id, command) in [
        ("organize-level", "scene-file-open"),
        ("scene-up", "scene-file-up"),
        ("scene-down", "scene-file-down"),
        ("scene-rename", "scene-file-rename"),
    ] {
        if id == "scene-up" {
            a.update(|ui| ui.set_organizing_scene(true));
            b.update(|ui| ui.set("organizing-scene", Value::Bool(true)).unwrap());
        }
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    a.click("scene-file-dismiss");
    b.click("scene-file-dismiss");
    assert!(!a.component().get_organizing_scene());
    assert_eq!(live.get("organizing-scene")?, Value::Bool(false));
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
    for (mode, id, verb) in [
        (9, "mat-isolate", "graph-preview-node"),
        (9, "mat-prune", "graph-prune"),
        (9, "function-library", "mf-open"),
        (9, "fn-store", "mf-store"),
        (9, "fn-history-prev", "mf-previous"),
        (9, "fn-history-next", "mf-next"),
        (9, "fn-publish", "mf-publish"),
        (9, "fn-link-wrap", "mf-link-wrap"),
        (6, "probe-test", "graph-probe"),
        (6, "state-repeat", "graph-loop"),
    ] {
        a.update(|ui| ui.set_panel(mode));
        b.update(|ui| ui.set("panel", Value::Int(mode)).unwrap());
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.update(|ui| {
        ui.set_edge_editor(true);
        ui.set_edge_selected(true);
        ui.set_edge_priority(3);
    });
    b.update(|ui| {
        ui.set("edge-editor", Value::Bool(true)).unwrap();
        ui.set("edge-selected", Value::Bool(true)).unwrap();
        ui.set("edge-priority", Value::Int(3)).unwrap();
    });
    for (button, cmd) in [
        ("edge-mode", "graph-advance"),
        ("edge-cost-down", "graph-priority"),
        ("edge-cost-up", "graph-priority"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    assert_eq!(live.take_error(), None);
    let mut generated = Studio::new();
    generated.set_properties(true);
    generated.set_playing(true);
    generated.set_paused(true);
    generated.set_can_keep_spawn(true);
    generated.set_many_scenes(true);
    generated.set_has_skill(true);
    generated.set_fields(vec![InspectorField {
        label: "Speed".into(),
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
                    ("label", Value::String("Speed".into())),
                    ("choice", Value::String(String::new())),
                    ("modified", Value::Bool(false)),
                    ("mixed", Value::Bool(false)),
                    ("inherited", Value::String(String::new())),
                    ("prefab", Value::String(String::new())),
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
        "can-keep-spawn",
    ] {
        live.set(name, Value::Bool(true))?;
    }
    let mut a = UiDriver::headless(generated, Size::new(1200., 740.));
    let mut b = UiDriver::headless(live.clone(), Size::new(1200., 740.));
    field(&mut a, 0, "field-more");
    field(&mut b, 0, "field-more");
    assert_eq!(a.component().get_command(), "adjust");
    assert_eq!(live.get("command")?, Value::String("adjust".into()));
    a.update(|ui| ui.set_playing(false));
    b.update(|ui| ui.set("playing", Value::Bool(false)).unwrap());
    for expected in [true, false] {
        a.click("changed-fields");
        b.click("changed-fields");
        assert_eq!(a.component().get_modified_only(), expected);
        assert_eq!(live.get("modified-only")?, Value::Bool(expected));
        assert_eq!(a.component().get_command(), "filter-fields");
        assert_eq!(live.get("command")?, Value::String("filter-fields".into()));
    }
    for id in ["show-quick-add", "close-quick-add"] {
        a.click(id);
        b.click(id);
        assert_eq!(a.can_hit("find-asset"), id == "show-quick-add");
        assert_eq!(a.can_hit("find-asset"), b.can_hit("find-asset"));
    }
    a.update(|ui| ui.set_playing(true));
    b.update(|ui| ui.set("playing", Value::Bool(true)).unwrap());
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
        ("keep-spawn", "keep-spawn"),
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

fn check_transform_motion_and_project_hub(
    a: &mut UiDriver<Studio>,
    b: &mut UiDriver<xrack_interpreter::Instance>,
    live: &xrack_interpreter::Instance,
    locale: &xrack_runtime::LocaleContext,
) -> Result<(), Box<dyn std::error::Error>> {
    {
        use std::{cell::RefCell, rc::Rc};
        let a_edits = Rc::new(RefCell::new(Vec::new()));
        let b_edits = Rc::new(RefCell::new(Vec::new()));
        let edits = a_edits.clone();
        let _native = a
            .component()
            .commit_transform()
            .connect(move |args| edits.borrow_mut().push(args.clone()));
        let edits = b_edits.clone();
        let _interpreted = live.connect("commit-transform", move |args| {
            if let [Value::Int(id), Value::String(key), Value::String(text)] = args {
                edits.borrow_mut().push((*id, key.clone(), text.clone()));
            }
        })?;
        a.update(|ui| {
            ui.set_preview(true);
            ui.set_focus_id(23);
        });
        live.set("preview", Value::Bool(true))?;
        live.set("focus-id", Value::Int(23))?;
        b.update(|_| {});
        a.click("enable-spatial");
        b.click("enable-spatial");
        assert_eq!(
            &*a_edits.borrow(),
            &[(23, "enable-3d".to_owned(), String::new())]
        );
        assert_eq!(*a_edits.borrow(), *b_edits.borrow());
        a.update(|ui| {
            ui.set_preview(false);
            ui.set_focus_id(-1);
        });
        live.set("preview", Value::Bool(false))?;
        live.set("focus-id", Value::Int(-1))?;
    }
    for (tag, expected) in [("en-US", "Undo"), ("zh-CN", "撤销"), ("fr-FR", "Undo")] {
        locale.set_locale(tag)?;
        a.update(|_| {});
        b.update(|_| {});
        assert_eq!(a.node("undo").text("text"), Some(expected));
        assert_eq!(b.node("undo").text("text"), Some(expected));
    }
    a.update(|ui| {
        ui.set_movement_keys("I J K L".into());
        ui.set_interact_key("Space".into());
    });
    live.set("movement-keys", Value::String("I J K L".into()))?;
    live.set("interact-key", Value::String("Space".into()))?;
    for (tag, caption) in [("zh-CN", "空格"), ("en-US", "Space")] {
        locale.set_locale(tag)?;
        a.update(|_| {});
        b.update(|_| {});
        let text = a.component().get_control_guide();
        assert!(text.contains("I J K L") && text.contains(caption), "{text}");
        assert_eq!(live.get("control-guide")?, Value::String(text));
    }
    let clips = vec![
        "Idle".to_owned(),
        "Travel".to_owned(),
        "QuickCast".to_owned(),
    ];
    a.update(|ui| {
        ui.set_panel(4);
        ui.set_clips(clips.clone());
        ui.set_has_motion_graph(true);
        ui.set_has_animator(true);
        ui.set_animation_step(19);
        ui.set_animation_weight(58);
        ui.set_animation_source("Take_1".into());
        ui.set_animation_target("Take_2".into());
    });
    live.set("panel", Value::Int(4))?;
    live.set("clips", Value::StringList(clips))?;
    live.set("has-motion-graph", Value::Bool(true))?;
    live.set("has-animator", Value::Bool(true))?;
    live.set("animation-step", Value::Int(19))?;
    live.set("animation-weight", Value::Int(58))?;
    live.set("animation-source", Value::String("Take_1".into()))?;
    live.set("animation-target", Value::String("Take_2".into()))?;
    for phase in ["", "Idle"] {
        a.update(|ui| ui.set_pose(phase.into()));
        live.set("pose", Value::String(phase.into()))?;
        let mut captions = Vec::new();
        for language in ["en-US", "zh-CN", "en-US"] {
            locale.set_locale(language)?;
            a.update(|_| {});
            b.update(|_| {});
            let clip = a.node("cast-clip").text("text").unwrap();
            assert!(
                clip.contains("QuickCast")
                    && !clip.contains(
                        r"
"
                    ),
                "{clip}"
            );
            assert_eq!(b.node("cast-clip").text("text"), Some(clip));
            let message = a.component().get_animation_status();
            assert!(!message.is_empty());
            assert_eq!(
                live.get("animation-status")?,
                Value::String(message.clone())
            );
            if !phase.is_empty() {
                assert!(
                    ["Take_1", "Take_2", "19", "58"]
                        .iter()
                        .all(|part| message.contains(part)),
                    "{message}"
                );
            }
            captions.push(message);
        }
        assert_ne!(captions[0], captions[1]);
        assert_eq!(captions[0], captions[2]);
    }
    a.update(|ui| {
        ui.set_panel(0);
        ui.set_clips(vec![]);
        ui.set_has_motion_graph(false);
        ui.set_pose(String::new());
        ui.set_has_animator(false);
    });
    live.set("panel", Value::Int(0))?;
    live.set("clips", Value::StringList(vec![]))?;
    live.set("has-motion-graph", Value::Bool(false))?;
    live.set("pose", Value::String(String::new()))?;
    live.set("has-animator", Value::Bool(false))?;
    // Use separate contexts: one successful click must not update the other backend.
    let a_locale = xrack_runtime::LocaleContext::default();
    let b_locale = xrack_runtime::LocaleContext::default();
    a.update(|component| {
        component.set_locale_context(a_locale.clone());
        component.on_select_language(move |tag| a_locale.set_locale(&tag).unwrap());
    });
    b.update(|component| component.set_locale_context(b_locale.clone()));
    live.on_mut("select-language", move |args| {
        let [Value::String(language)] = args else {
            return Err("missing locale".into());
        };
        b_locale.set_locale(language)?;
        Ok(None)
    })?;
    for (id, tag, caption) in [
        ("language-zh", "zh-CN", "撤销"),
        ("language-en", "en-US", "Undo"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_ui_language(), tag);
        assert_eq!(live.get("ui-language")?, Value::String(tag.into()));
        assert_eq!(a.node("undo").text("text"), Some(caption));
        assert_eq!(b.node("undo").text("text"), Some(caption));
    }
    a.update(|u| u.set_hub(true));
    b.update(|u| u.set("hub", Value::Bool(true)).unwrap());
    fn caption(root: &xrack_runtime::Node, label: &str) -> bool {
        root.text("text") == Some(label) || root.children.iter().any(|child| caption(child, label))
    }
    for scene in [a.scene(), b.scene()] {
        assert!(caption(scene, "New empty project…"));
        assert!(!caption(scene, "Patrol route"));
    }
    // Selection, pin and forget must keep the original key through a filter.
    {
        use std::{cell::RefCell, rc::Rc};
        let native_ops = Rc::new(RefCell::new(Vec::new()));
        let live_ops = Rc::new(RefCell::new(Vec::new()));
        let trace = native_ops.clone();
        let _native = a
            .component()
            .file_action()
            .connect(move |op| trace.borrow_mut().push(op.clone()));
        let trace = live_ops.clone();
        let _live = live.connect("file-action", move |args| {
            if let [Value::String(verb), Value::String(key)] = args {
                trace.borrow_mut().push((verb.clone(), key.clone()));
            }
        })?;
        a.update(|ui| {
            ui.set_recent_files(vec![studio_ui::RecentPlace {
                key: 7,
                label: "Harbor".into(),
                location: "/workspace/Harbor".into(),
                project: true,
                pinned: false,
                available: true,
                recovery: true,
            }])
        });
        b.update(|ui| {
            ui.set(
                "recent-files",
                Value::RecordList(xrack_runtime::RecordList::new(
                    "RecentPlace",
                    vec![xrack_runtime::RecordValue::new(
                        "RecentPlace",
                        [
                            ("key".into(), Value::Int(7)),
                            ("label".into(), Value::String("Harbor".into())),
                            ("location".into(), Value::String("/workspace/Harbor".into())),
                            ("project".into(), Value::Bool(true)),
                            ("pinned".into(), Value::Bool(false)),
                            ("available".into(), Value::Bool(true)),
                            ("recovery".into(), Value::Bool(true)),
                        ]
                        .into(),
                    )],
                )),
            )
            .unwrap()
        });
        for (id, operation) in [
            ("recent-pin", "history-pin"),
            ("recent-open", "recent"),
            ("recent-remove", "history-remove"),
        ] {
            a.click(id);
            b.click(id);
            assert_eq!(*native_ops.borrow(), *live_ops.borrow());
            assert_eq!(
                native_ops.borrow().last().unwrap(),
                &(operation.to_owned(), "7".to_owned())
            );
        }
        a.update(|u| u.set_recent_files(Vec::new()));
        b.update(|u| {
            u.set(
                "recent-files",
                Value::RecordList(xrack_runtime::RecordList::new("RecentPlace", vec![])),
            )
            .unwrap()
        });
    }
    a.update(|ui| {
        ui.set_project_examples(vec![studio_ui::Entry {
            slot: 0,
            key: 0,
            label: "patrol".into(),
            chosen: false,
        }])
    });
    b.update(|ui| {
        ui.set(
            "project-examples",
            Value::RecordList(xrack_runtime::RecordList::new(
                "Entry",
                vec![xrack_runtime::RecordValue::new(
                    "Entry",
                    [
                        ("slot".into(), Value::Int(0)),
                        ("key".into(), Value::Int(0)),
                        ("label".into(), Value::String("patrol".into())),
                        ("chosen".into(), Value::Bool(false)),
                    ]
                    .into(),
                )],
            )),
        )
        .unwrap()
    });
    assert!(caption(a.scene(), "Patrol route"));
    assert!(caption(b.scene(), "Patrol route"));
    for (id, tag) in [("hub-zh", "zh-CN"), ("hub-en", "en-US")] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_ui_language(), tag);
        assert_eq!(live.get("ui-language")?, Value::String(tag.into()));
    }
    assert!(caption(a.scene(), "Patrol route"));
    assert!(caption(b.scene(), "Patrol route"));
    a.update(|ui| ui.set_native_project(true));
    b.update(|ui| ui.set("native-project", Value::Bool(true)).unwrap());
    a.click("sync-native");
    b.click("sync-native");
    assert_eq!(a.component().get_command(), "review-native");
    assert_eq!(live.get("command")?, Value::String("review-native".into()));
    a.click("files");
    b.click("files");
    a.click("hub-close");
    b.click("hub-close");

    Ok(())
}

fn check_workbench_commands(
    a: &mut UiDriver<Studio>,
    b: &mut UiDriver<xrack_interpreter::Instance>,
    live: &xrack_interpreter::Instance,
) -> Result<(), Box<dyn std::error::Error>> {
    a.update(|u| u.set_linked_prefab(true));
    b.update(|u| u.set("linked-prefab", Value::Bool(true)).unwrap());
    for (id, cmd) in [
        ("districts-tool", "districts"),
        ("road-tool", "road"),
        ("compare-prefab", "review-prefab"),
        ("arrange-group", "review-arrange"),
        ("project-tab", "panel"),
        ("logic-tab", "panel"),
        ("xr-tab", "xr-open"),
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
    for (mode, controls) in [
        (
            2,
            vec![
                ("align-x", "review-placement"),
                ("spread-z", "review-placement"),
                ("turn-left", "review-placement"),
                ("grid-step", "review-placement"),
                ("local-z", "review-placement"),
                ("parent-all", "review-placement"),
                ("review-close", "review-close"),
            ],
        ),
        (
            1,
            vec![
                ("review-publish", "review-apply-all"),
                ("review-cancel", "review-revert-all"),
            ],
        ),
        (
            3,
            vec![
                ("review-scope", "review-model"),
                ("review-commit", "review-commit"),
            ],
        ),
    ] {
        a.update(|app| {
            app.set_review_mode(mode);
            app.set_review_ready(true);
        });
        b.update(|app| {
            app.set("review-mode", Value::Int(mode)).unwrap();
            app.set("review-ready", Value::Bool(true)).unwrap();
        });
        for (button, action) in controls {
            a.click(button);
            b.click(button);
            assert_eq!(a.component().get_command(), action);
            assert_eq!(live.get("command")?, Value::String(action.into()));
        }
    }
    a.update(|app| app.set_review_mode(0));
    b.update(|app| app.set("review-mode", Value::Int(0)).unwrap());
    a.click("work-launch");
    b.click("work-launch");
    assert_eq!(a.component().get_command(), "wb-open");
    assert_eq!(live.get("command")?, Value::String("wb-open".into()));
    a.update(|ui| ui.set_work_mode(1));
    b.update(|ui| ui.set("work-mode", Value::Int(1)).unwrap());
    a.click("bind-reset");
    b.click("bind-reset");
    assert_eq!(a.component().get_command(), "wb-bind-reset");
    assert_eq!(live.get("command")?, Value::String("wb-bind-reset".into()));
    for tool in [
        "work-home",
        "work-prefabs",
        "work-assets",
        "work-materials",
        "work-clips",
        "work-bodies",
    ] {
        a.click(tool);
        b.click(tool);
        assert_eq!(a.component().get_command(), "wb-tab");
        assert_eq!(live.get("command")?, Value::String("wb-tab".into()));
    }
    let tab = studio_ui::Entry {
        key: 7,
        slot: 0,
        label: "Animation · Left".into(),
        chosen: true,
    };
    a.update(|ui| {
        ui.set_work_tabs(vec![tab]);
        ui.set_work_mode(6);
    });
    b.update(|ui| {
        ui.set("work-mode", Value::Int(6)).unwrap();
        ui.set(
            "work-tabs",
            Value::RecordList(xrack_runtime::RecordList::new(
                "Entry",
                vec![xrack_runtime::RecordValue::new(
                    "Entry",
                    [
                        ("key".into(), Value::Int(7)),
                        ("slot".into(), Value::Int(0)),
                        ("label".into(), Value::String("Animation · Left".into())),
                        ("chosen".into(), Value::Bool(true)),
                    ]
                    .into_iter()
                    .collect(),
                )],
            )),
        )
        .unwrap();
    });
    for (button, command) in [
        ("focus-doc", "wb-focus"),
        ("drop-doc", "wb-drop"),
        ("reset-anchor", "wb-anchor-reset"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    let Value::Record(data) = live.get("work-data")? else {
        panic!("missing workbench")
    };
    let mut fields = data
        .fields()
        .map(|(k, v)| (k.to_owned(), v.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    fields.insert("axes".into(), Value::Int(4));
    a.update(|ui| {
        ui.set_work_mode(5);
        ui.set_work_data(studio_ui::BenchData {
            axes: 4,
            ..Default::default()
        });
    });
    b.update(|ui| {
        ui.set("work-mode", Value::Int(5)).unwrap();
        ui.set(
            "work-data",
            Value::Record(xrack_runtime::RecordValue::new("BenchData", fields)),
        )
        .unwrap();
    });
    a.click("layer-tools-toggle");
    b.click("layer-tools-toggle");
    for (button, command) in [
        ("layer-add", "wb-layer-add"),
        ("layer-mix", "wb-layer-mix"),
        ("layer-minus", "wb-layer-weight"),
        ("layer-replace", "wb-layer-replace"),
        ("layer-remove", "wb-layer-remove"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    a.click("layer-tools-toggle");
    b.click("layer-tools-toggle");
    for (button, command) in [
        ("insert-key", "wb-key-set"),
        ("prev-key", "wb-key-step"),
        ("remove-pose-key", "wb-key-delete"),
        ("reset-keys", "wb-key-reset"),
        ("clip-undo", "wb-undo"),
        ("clip-redo", "wb-redo"),
        ("map-open", "wb-tab"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    a.update(|u| u.set_work_rig_open(true));
    b.update(|u| u.set("work-rig-open", Value::Bool(true)).unwrap());
    for (id, verb) in [
        ("foot-scan", "wb-control-contacts"),
        ("drive-root", "wb-control-drive"),
        ("gait-match", "wb-control-match"),
        ("rig-sequence", "wb-control-sequence"),
        ("rig-root", "wb-control-root"),
        ("rig-balance", "wb-control-balance"),
        ("rig-pole", "wb-control-pole"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.update(|u| u.set_work_rig_open(false));
    b.update(|u| u.set("work-rig-open", Value::Bool(false)).unwrap());
    a.click("open-space");
    b.click("open-space");
    assert_eq!(a.component().get_command(), "wb-tab");
    assert_eq!(live.get("command")?, Value::String("wb-tab".into()));
    for (mode, buttons) in [
        (
            9,
            vec![
                ("fx-increase", "wb-fx-adjust"),
                ("fx-toggle", "wb-fx-toggle"),
                ("fx-apply", "wb-fx-apply"),
            ],
        ),
        (
            10,
            vec![
                ("mi-compare", "wb-mi-compare"),
                ("mi-inherit", "wb-mi-inherit"),
                ("mi-apply", "wb-mi-apply"),
            ],
        ),
    ] {
        a.update(|app| app.set_work_mode(mode));
        b.update(|app| app.set("work-mode", Value::Int(mode)).unwrap());
        for (button, cmd) in buttons {
            a.click(button);
            b.click(button);
            assert_eq!(a.component().get_command(), cmd);
            assert_eq!(live.get("command")?, Value::String(cmd.into()));
        }
        if mode == 9 {
            a.click("fx-graph-toggle");
            b.click("fx-graph-toggle");
            assert!(a.component().get_work_fx_graph());
            assert_eq!(live.get("work-fx-graph")?, Value::Bool(true));
            for (id, verb) in [
                ("fx-node-add", "wb-fx-node-add"),
                ("fx-node-up", "wb-fx-node-shift"),
                ("fx-node-more", "wb-fx-node-adjust"),
                ("fx-node-toggle", "wb-fx-node-toggle"),
                ("fx-node-delete", "wb-fx-node-remove"),
            ] {
                a.click(id);
                b.click(id);
                assert_eq!(a.component().get_command(), verb);
                assert_eq!(live.get("command")?, Value::String(verb.into()));
            }
            a.click("fx-graph-toggle");
            b.click("fx-graph-toggle");
        }
    }
    a.update(|app| app.set_work_mode(8));
    b.update(|app| app.set("work-mode", Value::Int(8)).unwrap());
    for (button, cmd) in [
        ("map-root", "wb-map-root"),
        ("map-input", "wb-map-input"),
        ("map-auto", "wb-map-auto"),
        ("map-influence", "wb-map-influence"),
        ("map-apply", "wb-map-apply"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    a.update(|app| app.set_work_mode(3));
    b.update(|app| app.set("work-mode", Value::Int(3)).unwrap());
    a.click("geometry-test");
    b.click("geometry-test");
    assert_eq!(a.component().get_command(), "wb-geometry");
    assert_eq!(live.get("command")?, Value::String("wb-geometry".into()));
    a.click("impact-view");
    b.click("impact-view");
    assert_eq!(a.component().get_command(), "wb-impact");
    assert_eq!(live.get("command")?, Value::String("wb-impact".into()));
    for (id, verb) in [
        ("doc-pin", "wb-doc-pin"),
        ("doc-reopen", "wb-doc-reopen"),
        ("doc-only", "wb-doc-only"),
    ] {
        a.click("document-menu");
        b.click("document-menu");
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.update(|app| app.set_work_mode(7));
    b.update(|app| app.set("work-mode", Value::Int(7)).unwrap());
    for (button, command) in [
        ("tree-toggle", "wb-space-tree"),
        ("space-free", "wb-space-free"),
        ("space-drive", "wb-space-auto"),
        ("apply-space", "wb-space-apply"),
        ("speed-more", "wb-space-speed"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    a.click("asset-top");
    b.click("asset-top");
    assert_eq!(a.component().get_work_side(), 4);
    assert_eq!(live.get("work-side")?, Value::Int(4));
    a.click("asset-bottom");
    b.click("asset-bottom");
    assert_eq!(a.component().get_work_side(), 5);
    assert_eq!(live.get("work-side")?, Value::Int(5));
    a.click("asset-right");
    b.click("asset-right");
    assert_eq!(a.component().get_work_side(), 2);
    assert_eq!(live.get("work-side")?, Value::Int(2));
    a.click("asset-float");
    b.click("asset-float");
    assert!(a.component().get_work_floating());
    assert_eq!(live.get("work-floating")?, Value::Bool(true));
    {
        let mount = |app: &dyn Component| {
            let windows = app.secondary_windows().unwrap();
            assert_eq!(windows.len(), 1);
            UiDriver::headless(windows[0].mount().unwrap(), Size::new(1090., 703.))
        };
        let mut aw = mount(a.component());
        let mut bw = mount(b.component());
        aw.click("return-clips");
        bw.click("return-clips");
        assert_eq!(a.component().get_command(), "wb-tab");
        assert_eq!(live.get("command")?, Value::String("wb-tab".into()));
        aw.click("asset-left");
        bw.click("asset-left");
    }
    assert_eq!(a.component().get_work_side(), 1);
    assert_eq!(live.get("work-side")?, Value::Int(1));
    assert_eq!(live.get("work-floating")?, Value::Bool(false));
    a.update(|_| {});
    b.update(|_| {});
    a.click("asset-center");
    b.click("asset-center");
    a.click("work-close");
    b.click("work-close");
    assert_eq!(a.component().get_command(), "wb-close");
    assert_eq!(live.get("command")?, Value::String("wb-close".into()));
    a.update(|ui| ui.set_work_mode(0));
    b.update(|ui| ui.set("work-mode", Value::Int(0)).unwrap());
    a.click("edit-tools");
    b.click("edit-tools");
    assert_eq!(a.component().get_command(), "tools-open");
    assert_eq!(live.get("command")?, Value::String("tools-open".into()));
    a.update(|u| u.set_tools_open(true));
    b.update(|u| u.set("tools-open", Value::Bool(true)).unwrap());
    {
        let mount = |app: &dyn Component| {
            UiDriver::headless(
                app.secondary_windows().unwrap()[0].mount().unwrap(),
                Size::new(598., 568.),
            )
        };
        let mut aw = mount(a.component());
        let mut bw = mount(b.component());
        for (button, verb) in [
            ("tool-layers", Some("layer-open")),
            ("tool-details", Some("details-open")),
            ("tool-lab", Some("lab-open")),
            ("history-back", Some("undo")),
            ("show-gizmo", None),
            ("gizmo-local", Some("gizmo-local")),
            ("nudge-x", Some("gizmo-nudge")),
            ("gizmo-pivot", Some("gizmo-pivot")),
            ("gizmo-ground", Some("gizmo-ground")),
            ("gizmo-vertices", Some("gizmo-vertices")),
            ("show-resources", None),
            ("show-links", None),
            ("prefab-refresh", Some("gizmo-prefab-refresh")),
            ("show-gizmo", None),
            ("gizmo-surface", Some("gizmo-surface")),
            ("gizmo-pin", Some("gizmo-pin")),
            ("gizmo-quarter", Some("gizmo-quarter")),
            ("show-prefabs", None),
            ("variant-create", Some("gizmo-variant")),
            ("show-extensions", Some("ext-refresh")),
        ] {
            aw.click(button);
            bw.click(button);
            assert_eq!(
                live.get("tools-tab")?,
                Value::Int(a.component().get_tools_tab())
            );
            if let Some(verb) = verb {
                assert_eq!(a.component().get_command(), verb);
                assert_eq!(live.get("command")?, Value::String(verb.into()));
            }
        }
    }
    a.update(|u| u.set_tools_open(false));
    b.update(|u| u.set("tools-open", Value::Bool(false)).unwrap());

    Ok(())
}

fn check_world_and_motion_tools(
    a: &mut UiDriver<Studio>,
    b: &mut UiDriver<xrack_interpreter::Instance>,
    live: &xrack_interpreter::Instance,
) -> Result<(), Box<dyn std::error::Error>> {
    a.update(|u| u.set_layers_open(true));
    b.update(|u| u.set("layers-open", Value::Bool(true)).unwrap());
    {
        let mount = |app: &dyn Component| {
            UiDriver::headless(
                app.secondary_windows().unwrap()[0].mount().unwrap(),
                Size::new(812., 619.),
            )
        };
        let mut left = mount(a.component());
        let mut right = mount(b.component());
        left.click("layer-preview");
        right.click("layer-preview");
        assert_eq!(live.get("command")?, Value::String("layer-preview".into()));
        assert_eq!(a.component().get_command(), "layer-preview");
    }
    a.update(|u| u.set_layers_open(false));
    b.update(|u| u.set("layers-open", Value::Bool(false)).unwrap());
    a.update(|u| u.set_lab_open(true));
    b.update(|u| u.set("lab-open", Value::Bool(true)).unwrap());
    {
        let mount = |app: &dyn Component| {
            UiDriver::headless(
                app.secondary_windows().unwrap()[0].mount().unwrap(),
                Size::new(982., 750.),
            )
        };
        let mut left = mount(a.component());
        let mut right = mount(b.component());
        for id in [
            "lab-clients",
            "lab-lag",
            "lab-loss",
            "lab-up-delay",
            "lab-up-loss",
            "lab-jitter",
        ] {
            left.click(id);
            right.click(id);
        }
        assert_eq!(live.get("lab-input-lag")?, Value::Int(2));
        assert_eq!(live.get("lab-uplink-loss")?, Value::Int(20));
        assert_eq!(live.get("lab-jitter")?, Value::Int(2));
        assert_eq!(a.component().get_lab_input_lag(), 2);
        assert_eq!(a.component().get_lab_uplink_loss(), 20);
        assert_eq!(a.component().get_lab_jitter(), 2);
        assert_eq!(live.get("lab-count")?, Value::Int(3));
        assert_eq!(a.component().get_lab_count(), 3);
        assert_eq!(live.get("lab-loss")?, Value::Int(10));
        assert_eq!(a.component().get_lab_loss(), 10);
        assert_eq!(live.get("lab-lag")?, Value::Int(2));
        assert_eq!(a.component().get_lab_lag(), 2);
    }
    a.update(|u| u.set_lab_open(false));
    b.update(|u| u.set("lab-open", Value::Bool(false)).unwrap());
    a.update(|ui| ui.set_landscape(true));
    b.update(|ui| ui.set("landscape", Value::Bool(true)).unwrap());
    for button in ["ramp-tool", "harder"] {
        a.click(button);
        b.click(button);
    }
    assert_eq!(a.component().get_ground_tool(), 10);
    assert_eq!(live.get("ground-tool")?, Value::Int(10));
    a.click("grade-road");
    b.click("grade-road");
    assert_eq!(a.component().get_ground_tool(), 13);
    assert_eq!(live.get("ground-tool")?, Value::Int(13));
    assert_eq!(a.component().get_hardness(), 10);
    assert_eq!(live.get("hardness")?, Value::Int(10));
    for (id, verb) in [
        ("paint-mode", "paint-layer-open"),
        ("paint-lock", "paint-layer-lock"),
        ("paint-up", "paint-layer-move"),
        ("paint-fade", "paint-layer-fade"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.click("paint-mode");
    b.click("paint-mode");
    a.update(|ui| ui.set_ground_mode(2));
    b.update(|ui| ui.set("ground-mode", Value::Int(2)).unwrap());
    for (id, verb) in [
        ("world-budget", Some("world-budget")),
        ("world-light", Some("world-light")),
        ("world-quality", Some("world-quality")),
        ("world-bookmarks", None),
        ("area-save", Some("world-set-save")),
        ("area-include", Some("world-set-load")),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(
            live.get("world-saved")?,
            Value::Bool(a.component().get_world_saved())
        );
        if let Some(verb) = verb {
            assert_eq!(a.component().get_command(), verb);
            assert_eq!(live.get("command")?, Value::String(verb.into()));
        }
    }
    a.update(|ui| ui.set_landscape(false));
    b.update(|ui| ui.set("landscape", Value::Bool(false)).unwrap());
    a.update(|ui| ui.set_drawer(true));
    b.update(|ui| ui.set("drawer", Value::Bool(true)).unwrap());
    for (id, verb) in [
        ("batch-toggle", "content-search"),
        ("batch-select", "batch-all"),
        ("batch-star", "batch-star"),
        ("batch-review", "batch-review"),
        ("batch-place", "batch-place"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.update(|ui| ui.set_drawer(false));
    b.update(|ui| ui.set("drawer", Value::Bool(false)).unwrap());
    a.update(|ui| {
        ui.set_film_open(true);
        ui.set_film_end(300);
    });
    b.update(|ui| {
        ui.set("film-open", Value::Bool(true)).unwrap();
        ui.set("film-end", Value::Int(300)).unwrap();
    });
    for (button, cmd) in [
        ("film-write", "film-record"),
        ("film-play", "film-play"),
        ("film-loop", "film-loop"),
        ("film-add", "film-add"),
        ("film-close", "film-close"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    a.update(|ui| ui.set_film_lane(2));
    b.update(|ui| ui.set("film-lane", Value::Int(2)).unwrap());
    a.click("film-timing");
    b.click("film-timing");
    a.click("film-split");
    b.click("film-split");
    assert_eq!(a.component().get_command(), "film-split");
    assert_eq!(live.get("command")?, Value::String("film-split".into()));
    a.update(|ui| ui.set_film_batch(true));
    b.update(|ui| ui.set("film-batch", Value::Bool(true)).unwrap());
    for (id, verb) in [
        ("range-all", "film-range-all"),
        ("range-copy", "film-range-copy"),
        ("range-stretch", "film-range-stretch"),
        ("range-loop", "film-range-loop"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.update(|ui| {
        ui.set_film_open(false);
        ui.set_panel(8);
    });
    b.update(|ui| {
        ui.set("film-open", Value::Bool(false)).unwrap();
        ui.set("panel", Value::Int(8)).unwrap();
    });
    a.update(|ui| ui.set_plugin_argument("X".into()));
    b.update(|ui| {
        ui.set("plugin-argument", Value::String("X".into()))
            .unwrap()
    });
    a.click("plugin-save");
    b.click("plugin-save");
    assert_eq!(a.component().get_command(), "plugin-save");
    assert_eq!(live.get("command")?, Value::String("plugin-save".into()));
    a.click("packages-launch");
    b.click("packages-launch");
    assert_eq!(a.component().get_command(), "package-open");
    assert_eq!(live.get("command")?, Value::String("package-open".into()));
    a.update(|u| u.set_packages_open(true));
    b.update(|u| u.set("packages-open", Value::Bool(true)).unwrap());
    a.click("package-return");
    b.click("package-return");
    assert_eq!(a.component().get_command(), "package-close");
    assert_eq!(live.get("command")?, Value::String("package-close".into()));
    a.update(|u| u.set_packages_open(false));
    b.update(|u| u.set("packages-open", Value::Bool(false)).unwrap());
    a.click("plugin-preview");
    b.click("plugin-preview");
    assert_eq!(a.component().get_command(), "plugin-preview");
    assert_eq!(live.get("command")?, Value::String("plugin-preview".into()));
    a.update(|ui| ui.set_panel(6));
    b.update(|ui| ui.set("panel", Value::Int(6)).unwrap());
    a.update(|ui| ui.set_graph_attached(true));
    b.update(|ui| ui.set("graph-attached", Value::Bool(true)).unwrap());
    a.click("state-edit");
    b.click("state-edit");
    assert_eq!(a.component().get_command(), "wb-state-open");
    assert_eq!(live.get("command")?, Value::String("wb-state-open".into()));
    a.click("motion-find");
    b.click("motion-find");
    assert_eq!(a.component().get_command(), "motion-find");
    assert_eq!(live.get("command")?, Value::String("motion-find".into()));
    for (x, y) in [(3200, 1800), (35, 10)] {
        a.update(|ui| ui.invoke_reveal_motion_node(x, y));
        b.update(|ui| {
            ui.invoke("reveal-motion-node", &[Value::Int(x), Value::Int(y)])
                .unwrap();
        });
        let view = a.component();
        let (left, top) = (view.get_graph_offset_x(), view.get_graph_offset_y());
        assert_eq!(live.get("graph-offset-x")?, Value::Length(left));
        assert_eq!(live.get("graph-offset-y")?, Value::Length(top));
        assert!(left.0 + x as f64 >= 0. && left.0 + x as f64 + 112. <= 681.);
        assert!(top.0 + y as f64 >= 0. && top.0 + y as f64 + 50. <= 256.);
    }
    a.click("motion-break");
    b.click("motion-break");
    assert_eq!(a.component().get_command(), "motion-break");
    assert_eq!(live.get("command")?, Value::String("motion-break".into()));
    a.update(|ui| ui.set_playing(true));
    b.update(|ui| ui.set("playing", Value::Bool(true)).unwrap());
    for action in ["motion-travel", "motion-release"] {
        a.click(action);
        b.click(action);
        assert_eq!(a.component().get_command(), action);
        assert_eq!(live.get("command")?, Value::String(action.into()));
    }
    a.update(|ui| ui.set_playing(false));
    b.update(|ui| ui.set("playing", Value::Bool(false)).unwrap());

    Ok(())
}

fn check_script_tools(
    a: &mut UiDriver<Studio>,
    b: &mut UiDriver<xrack_interpreter::Instance>,
    live: &xrack_interpreter::Instance,
) -> Result<(), Box<dyn std::error::Error>> {
    a.update(|ui| ui.set_panel(10));
    b.update(|ui| ui.set("panel", Value::Int(10)).unwrap());
    a.click("xr-assets");
    b.click("xr-assets");
    assert_eq!(a.component().get_command(), "xr-bp-open");
    assert_eq!(live.get("command")?, Value::String("xr-bp-open".into()));
    a.update(|ui| ui.set_asset_shelf(true));
    b.update(|ui| ui.set("asset-shelf", Value::Bool(true)).unwrap());
    for (button, cmd) in [
        ("bp-create", "xr-bp-create"),
        ("bp-derive", "xr-bp-derive"),
        ("bp-mount", "xr-bp-mount"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    a.click("bp-close");
    b.click("bp-close");
    a.click("xr-library-toggle");
    b.click("xr-library-toggle");
    assert!(a.component().get_xr_shelf());
    assert_eq!(live.get("xr-shelf")?, Value::Bool(true));
    a.click("library-close");
    b.click("library-close");
    for (id, command) in [
        ("xr-new", "xr-create"),
        ("xr-let", "xr-let"),
        ("xr-mut", "xr-mut"),
        ("xr-assign", "xr-assign"),
        ("xr-if", "xr-if"),
        ("xr-run", "xr-preview"),
        ("xr-step", "xr-step"),
        ("xr-back", "close-panel"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    a.update(|u| u.set_xr_statement(true));
    b.update(|u| u.set("xr-statement", Value::Bool(true)).unwrap());
    for name in ["xr-duplicate", "xr-guard", "xr-delete"] {
        a.click(name);
        b.click(name);
        assert_eq!(a.component().get_command(), name);
        assert_eq!(live.get("command")?, Value::String(name.into()));
    }
    a.update(|ui| {
        ui.set_xr_attached(true);
        ui.set_xr_field_count(1);
        ui.set_xr_fields(vec![studio_ui::XrField {
            slot: 0,
            owner: "Appearance".into(),
            path: "yaw".into(),
            kind: "int".into(),
            caption: "Rotation".into(),
            value: "10".into(),
            watching: false,
            writable: true,
        }]);
    });
    b.update(|ui| {
        ui.set("xr-attached", Value::Bool(true)).unwrap();
        ui.set("xr-field-count", Value::Int(1)).unwrap();
        ui.set(
            "xr-fields",
            Value::RecordList(xrack_runtime::RecordList::new(
                "XrField",
                vec![xrack_runtime::RecordValue::new(
                    "XrField",
                    [
                        ("slot", Value::Int(0)),
                        ("owner", Value::String("Appearance".into())),
                        ("path", Value::String("yaw".into())),
                        ("kind", Value::String("int".into())),
                        ("caption", Value::String("Rotation".into())),
                        ("value", Value::String("10".into())),
                        ("watching", Value::Bool(false)),
                        ("writable", Value::Bool(true)),
                    ]
                    .into_iter()
                    .map(|(k, v)| (k.into(), v))
                    .collect(),
                )],
            )),
        )
        .unwrap();
    });
    a.click("xr-show-fields");
    b.click("xr-show-fields");
    assert!(a.component().get_xr_palette());
    assert_eq!(live.get("xr-palette")?, Value::Bool(true));
    for (id, cmd) in [
        ("xr-watch", "xr-watch"),
        ("xr-read-field", "xr-read"),
        ("xr-write-field", "xr-write"),
    ] {
        field(a, 0, id);
        field(b, 0, id);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    for (tab, mode, item, verb) in [
        ("xr-variables-tab", 6, "xr-var-load", "xr-variable-read"),
        ("xr-methods-tab", 1, "xr-add-call", "xr-call"),
        ("xr-events-tab", 2, "xr-remove-event", "xr-unsubscribe"),
        ("xr-functions-tab", 3, "xr-use-function", "xr-use-function"),
        ("xr-nodes-tab", 4, "xr-find-node", "xr-find"),
        ("xr-linked-tab", 5, "xr-read-field", "xr-read"),
    ] {
        a.click(tab);
        b.click(tab);
        assert_eq!(a.component().get_xr_mode(), mode);
        assert_eq!(live.get("xr-mode")?, Value::Int(mode));
        field(a, 0, item);
        field(b, 0, item);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.click("xr-fields-tab");
    b.click("xr-fields-tab");
    a.click("xr-variables-tab");
    b.click("xr-variables-tab");
    a.update(|ui| ui.set_xr_variable_name("count".into()));
    b.update(|ui| {
        ui.set("xr-variable-name", Value::String("count".into()))
            .unwrap()
    });
    a.click("xr-var-save");
    b.click("xr-var-save");
    assert_eq!(a.component().get_command(), "xr-variable-save");
    assert_eq!(
        live.get("command")?,
        Value::String("xr-variable-save".into())
    );
    for (id, command) in [
        ("xr-var-edit", "xr-variable-edit"),
        ("xr-var-store", "xr-variable-write"),
        ("xr-var-delete", "xr-variable-remove"),
    ] {
        field(a, 0, id);
        field(b, 0, id);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    a.click("xr-var-new");
    b.click("xr-var-new");
    assert_eq!(a.component().get_xr_variable_name(), "");
    assert_eq!(live.get("xr-variable-name")?, Value::String("".into()));
    a.click("xr-hide-fields");
    b.click("xr-hide-fields");
    assert!(!a.component().get_xr_palette());
    assert_eq!(live.get("xr-palette")?, Value::Bool(false));
    a.click("xr-debugger");
    b.click("xr-debugger");
    assert_eq!(a.component().get_command(), "xr-debug");
    assert_eq!(live.get("command")?, Value::String("xr-debug".into()));
    a.update(|ui| ui.set_xr_debug(true));
    b.update(|ui| ui.set("xr-debug", Value::Bool(true)).unwrap());
    for (id, verb) in [
        ("xr-toggle-break", "xr-break"),
        ("xr-clear-breaks", "xr-clear-breaks"),
        ("xr-rule-edit", "xr-rule-edit"),
        ("rule-apply", "xr-rule-apply"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), verb);
        assert_eq!(live.get("command")?, Value::String(verb.into()));
    }
    a.update(|ui| {
        ui.set_playing(true);
        ui.set_xr_editing_rule(-1);
    });
    b.update(|ui| {
        ui.set("playing", Value::Bool(true)).unwrap();
        ui.set("xr-editing-rule", Value::Int(-1)).unwrap();
    });
    for id in ["xr-pin-sample", "xr-previous-hit", "xr-next-hit"] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), id);
        assert_eq!(live.get("command")?, Value::String(id.into()));
    }
    a.update(|ui| ui.set_playing(false));
    b.update(|ui| ui.set("playing", Value::Bool(false)).unwrap());
    a.update(|ui| ui.set_xr_debug(false));
    b.update(|ui| ui.set("xr-debug", Value::Bool(false)).unwrap());

    Ok(())
}

fn check_panels_and_scene_tools(
    a: &mut UiDriver<Studio>,
    b: &mut UiDriver<xrack_interpreter::Instance>,
    live: &xrack_interpreter::Instance,
) -> Result<(), Box<dyn std::error::Error>> {
    a.update(|ui| ui.set_panel(0));
    b.update(|ui| ui.set("panel", Value::Int(0)).unwrap());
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
    {
        use std::{cell::RefCell, rc::Rc};
        let events = Rc::new(RefCell::new(Vec::<(String, i64)>::new()));
        let actual = Rc::new(RefCell::new(Vec::<(String, i64)>::new()));
        let trace = events.clone();
        let _native = a
            .component()
            .preference()
            .connect(move |(op, id, _)| trace.borrow_mut().push((op.clone(), *id)));
        let trace = actual.clone();
        let _vm = live.connect("preference", move |args| {
            if let [Value::String(op), Value::Int(id), _] = args {
                trace.borrow_mut().push((op.clone(), *id));
            }
        })?;
        a.update(|ui| {
            ui.set_profiles(vec![studio_ui::WorkspaceProfile {
                key: 5,
                label: "Review".into(),
                chosen: true,
                docked: true,
                floating: true,
                ..Default::default()
            }])
        });
        b.update(|ui| {
            ui.set(
                "profiles",
                Value::RecordList(xrack_runtime::RecordList::new(
                    "WorkspaceProfile",
                    vec![xrack_runtime::RecordValue::new(
                        "WorkspaceProfile",
                        [
                            ("key".into(), Value::Int(5)),
                            ("label".into(), Value::String("Review".into())),
                            ("chosen".into(), Value::Bool(true)),
                            ("docked".into(), Value::Bool(true)),
                            ("floating".into(), Value::Bool(true)),
                            ("wide".into(), Value::Bool(false)),
                            ("quad".into(), Value::Bool(false)),
                            ("shelf".into(), Value::Bool(false)),
                        ]
                        .into(),
                    )],
                )),
            )
            .unwrap()
        });
        for id in [
            "layouts",
            "rename-profile",
            "cancel-layout-name",
            "update-profile",
            "cancel-profile-change",
            "remove-profile",
        ] {
            a.click(id);
            b.click(id);
            assert_eq!(
                live.get("layout-name")?,
                Value::String(a.component().get_layout_name())
            );
            assert_eq!(
                live.get("layout-prompt")?,
                Value::String(a.component().get_layout_prompt())
            );
            assert_eq!(
                live.get("layout-edit")?,
                Value::Int(a.component().get_layout_edit())
            );
        }
        assert!(events.borrow().is_empty());
        assert_eq!(a.component().get_layout_prompt(), "delete-layout");
        a.click("confirm-profile-change");
        b.click("confirm-profile-change");
        assert_eq!(*events.borrow(), vec![("delete-layout".into(), 5)]);
        assert_eq!(*events.borrow(), *actual.borrow());
        a.click("close-layout");
        b.click("close-layout");
        assert_eq!(live.get("layout-edit")?, Value::Int(-1));
        assert_eq!(a.component().get_layout_edit(), -1);
    }
    a.update(|ui| ui.set_preview(true));
    b.update(|ui| ui.set("preview", Value::Bool(true)).unwrap());
    {
        use xrack_runtime::{Color, Point3D, Quaternion3D, RecordList, RecordValue, Vector3D};
        let tint = Color(0x425ed7ff);
        let shape = studio_ui::ShapeView {
            guide: true,
            mesh: "primitive:box".into(),
            position: Point3D::new(0., 2., 0.),
            orientation: Quaternion3D::IDENTITY,
            extent: Vector3D::new(0.1, 0.1, 2.),
            tint,
            alpha: 1.,
        };
        let row = RecordValue::new(
            "ShapeView",
            [
                ("guide".into(), Value::Bool(true)),
                ("mesh".into(), Value::String(shape.mesh.clone())),
                ("position".into(), Value::Point3D(shape.position)),
                ("orientation".into(), Value::Quaternion3D(shape.orientation)),
                ("extent".into(), Value::Vector3D(shape.extent)),
                ("tint".into(), Value::Color(tint)),
                ("alpha".into(), Value::Float(1.)),
            ]
            .into(),
        );
        a.update(|ui| ui.set_sensor_shapes(vec![shape]));
        b.update(|ui| {
            ui.set(
                "sensor-shapes",
                Value::RecordList(RecordList::new("ShapeView", vec![row])),
            )
            .unwrap()
        });
        fn visible(root: &xrack_runtime::Node, tint: Color) -> bool {
            matches!(root.properties.get("model"), Some(Value::SceneObjects(data))
                if data.objects().iter().any(|item| item.color == tint && !item.casts_shadow))
                || root.children.iter().any(|n| visible(n, tint))
        }
        for open in [false, true, false] {
            a.update(|ui| ui.set_details_open(open));
            b.update(|ui| ui.set("details-open", Value::Bool(open)).unwrap());
            assert_eq!(visible(a.scene(), tint), open, "AOT guide");
            assert_eq!(visible(b.scene(), tint), open, "interpreted guide");
        }
        a.update(|ui| ui.set_sensor_shapes(vec![]));
        b.update(|ui| {
            ui.set(
                "sensor-shapes",
                Value::RecordList(RecordList::new("ShapeView", vec![])),
            )
            .unwrap()
        });
    }
    {
        a.update(|ui| {
            ui.set_motion_regions_open(true);
            ui.set_motion_group_name("move".into());
            ui.set_motion_group_count(2);
            ui.set_motion_group_entry(1);
        });
        b.update(|ui| {
            ui.set("motion-regions-open", Value::Bool(true)).unwrap();
            ui.set("motion-group-name", Value::String("move".into()))
                .unwrap();
            ui.set("motion-group-count", Value::Int(2)).unwrap();
            ui.set("motion-group-entry", Value::Int(1)).unwrap();
        });
        let mount = |app: &dyn Component| {
            let windows = app.secondary_windows().unwrap();
            assert_eq!(windows.len(), 1);
            UiDriver::headless(windows[0].mount().unwrap(), Size::new(772., 510.))
        };
        let mut first = mount(a.component());
        let mut second = mount(b.component());
        first.click("motion-group");
        second.click("motion-group");
        assert_eq!(a.component().get_command(), "motion-region-group");
        assert_eq!(
            live.get("command")?,
            Value::String("motion-region-group".into())
        );
        a.update(|ui| ui.set_motion_regions_open(false));
        b.update(|ui| ui.set("motion-regions-open", Value::Bool(false)).unwrap());
    }
    for expected in [true, false] {
        a.click("quad-layout");
        b.click("quad-layout");
        assert_eq!(a.component().get_quad(), expected);
        assert_eq!(live.get("quad")?, Value::Bool(expected));
        assert_eq!(live.get("command")?, Value::String("quad".into()));
    }
    a.click("terrain-mode");
    b.click("terrain-mode");
    for (id, mode) in [("plants-mode", 1), ("cells-mode", 2), ("sculpt-mode", 0)] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_ground_mode(), mode);
        assert_eq!(live.get("ground-mode")?, Value::Int(mode));
        assert_eq!(live.get("command")?, Value::String("world-mode".into()));
    }
    a.click("cells-mode");
    b.click("cells-mode");
    a.click("partition-preview");
    b.click("partition-preview");
    assert_eq!(a.component().get_command(), "world-preview");
    assert_eq!(live.get("command")?, Value::String("world-preview".into()));
    a.click("end-terrain");
    b.click("end-terrain");
    a.update(|ui| ui.set_preview(false));
    b.update(|ui| ui.set("preview", Value::Bool(false)).unwrap());
    for name in ["tile-mode", "tile-kind", "tile-box-tool", "tile-nav-tool"] {
        a.click(name);
        b.click(name);
    }
    assert!(a.component().get_tile_edit() && a.component().get_tile_passability());
    assert_eq!(a.component().get_tile_tool(), 1);
    assert_eq!(a.component().get_tile_surface(), 4);
    assert_eq!(live.get("tile-edit")?, Value::Bool(true));
    assert_eq!(live.get("tile-passability")?, Value::Bool(true));
    assert_eq!(live.get("tile-tool")?, Value::Int(1));
    assert_eq!(live.get("tile-surface")?, Value::Int(4));
    for name in ["platform-toggle", "platform-kind"] {
        a.click(name);
        b.click(name);
    }
    assert!(a.component().get_platform_paint());
    assert_eq!(a.component().get_platform_brush(), 3);
    assert_eq!(live.get("platform-paint")?, Value::Bool(true));
    assert_eq!(live.get("platform-brush")?, Value::Int(3));
    assert_eq!(live.get("tile-passability")?, Value::Bool(false));
    a.click("platform-toggle");
    b.click("platform-toggle");
    a.update(|ui| ui.set_scene_brushes(vec!["Gate".into()]));
    b.update(|ui| {
        ui.set("scene-brushes", Value::StringList(vec!["Gate".into()]))
            .unwrap()
    });
    for (tool, n, erase) in [
        ("scene-tile-cycle", 1, false),
        ("scene-tile-erase", 1, true),
        ("scene-tile-cycle", 0, false),
    ] {
        a.click(tool);
        b.click(tool);
        assert_eq!(a.component().get_scene_brush(), n);
        assert_eq!(live.get("scene-brush")?, Value::Int(n));
        assert_eq!(a.component().get_scene_erase(), erase);
        assert_eq!(live.get("scene-erase")?, Value::Bool(erase));
    }
    a.click("atlas-launch");
    b.click("atlas-launch");
    assert_eq!(a.component().get_command(), "atlas-open");
    assert_eq!(live.get("command")?, Value::String("atlas-open".into()));
    a.update(|app| app.set_atlas_open(true));
    b.update(|app| app.set("atlas-open", Value::Bool(true)).unwrap());
    for (id, command) in [
        ("atlas-n", "atlas-edge"),
        ("atlas-sprite", "atlas-tab"),
        ("atlas-art", "atlas-tab"),
        ("atlas-close", "atlas-close"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), command);
        assert_eq!(live.get("command")?, Value::String(command.into()));
    }
    a.click("tile-mode");
    b.click("tile-mode");
    {
        use std::{cell::RefCell, rc::Rc};
        let one = Rc::new(RefCell::new(vec![]));
        let two = Rc::new(RefCell::new(vec![]));
        let dest = one.clone();
        let _a = a
            .component()
            .tune()
            .connect(move |e| dest.borrow_mut().push(e.clone()));
        let dest = two.clone();
        let _b = live.connect("tune", move |e| {
            if let [Value::String(verb), Value::Int(n), Value::String(s)] = e {
                dest.borrow_mut().push((verb.clone(), *n, s.clone()));
            }
        })?;
        a.click("open-data");
        b.click("open-data");
        a.update(|app| app.set_tuning_open(true));
        b.update(|app| app.set("tuning-open", Value::Bool(true)).unwrap());
        for id in ["data-prev-col", "data-story"] {
            a.click(id);
            b.click(id);
        }
        a.update(|app| app.set_story_open(true));
        b.update(|app| app.set("story-open", Value::Bool(true)).unwrap());
        for id in ["story-branch", "story-preview", "story-back"] {
            a.click(id);
            b.click(id);
        }
        assert_eq!(*one.borrow(), *two.borrow());
        assert_eq!(
            one.borrow()
                .iter()
                .map(|e| e.0.as_str())
                .collect::<Vec<_>>(),
            [
                "open",
                "columns",
                "story",
                "story-add",
                "story-preview",
                "story-back"
            ]
        );
        a.update(|app| {
            app.set_tuning_open(false);
            app.set_story_open(false);
        });
        b.update(|app| {
            app.set("tuning-open", Value::Bool(false)).unwrap();
            app.set("story-open", Value::Bool(false)).unwrap();
        });
    }
    a.update(|ui| {
        ui.set_panel(9);
        ui.set_graph_attached(true);
    });
    b.update(|ui| {
        ui.set("panel", Value::Int(9)).unwrap();
        ui.set("graph-attached", Value::Bool(true)).unwrap();
    });
    for id in [
        "material-code",
        "float-preview",
        "float-preview",
        "material-code",
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(
            live.get("show-program")?,
            Value::Bool(a.component().get_show_program())
        );
        assert_eq!(
            live.get("swatch-window")?,
            Value::Bool(a.component().get_swatch_window())
        );
    }
    a.update(|ui| {
        ui.set_tabbed(true);
        ui.set_left_active(1);
        ui.set_panel(0);
    });
    b.update(|ui| {
        ui.set("panel", Value::Int(0)).unwrap();
        ui.set("tabbed", Value::Bool(true)).unwrap();
        ui.set("left-active", Value::Int(1)).unwrap();
    });
    for active in [true, false] {
        a.click("pop-library");
        b.click("pop-library");
        assert_eq!(a.component().get_library_window(), active);
        assert_eq!(live.get("library-window")?, Value::Bool(active));
    }
    a.update(|ui| {
        ui.set_tabbed(false);
        ui.set_graph_attached(false);
    });
    b.update(|ui| {
        ui.set("tabbed", Value::Bool(false)).unwrap();
        ui.set("graph-attached", Value::Bool(false)).unwrap();
    });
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
    a.click("resolve-review");
    b.click("resolve-review");
    assert_eq!(a.component().get_command(), "resolve-open");
    assert_eq!(live.get("command")?, Value::String("resolve-open".into()));
    a.update(|u| u.set_resolve_open(true));
    b.update(|u| u.set("resolve-open", Value::Bool(true)).unwrap());
    for id in [
        "resolve-prev",
        "resolve-local",
        "resolve-remote",
        "resolve-apply",
        "resolve-close",
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), id);
        assert_eq!(live.get("command")?, Value::String(id.into()));
    }
    a.update(|u| u.set_resolve_open(false));
    b.update(|u| u.set("resolve-open", Value::Bool(false)).unwrap());
    a.click("accept-remote");
    b.click("accept-remote");
    assert_eq!(a.component().get_command(), "accept-remote");
    assert_eq!(live.get("command")?, Value::String("accept-remote".into()));

    Ok(())
}
#[test]
fn play_edits_are_isolated_and_project_reopens_without_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-export-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("game.xrscene");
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
    let file = std::env::temp_dir().join(format!("clock-{}.xrscene", std::process::id()));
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
    let file = std::env::temp_dir().join(format!("inspector-{}.xrscene", std::process::id()));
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
        display_status(ui.component()).contains("2 rigid bodies"),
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
    let path = std::env::temp_dir().join(format!("xrack-typed-{}.xrscene", std::process::id()));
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
    let file = std::env::temp_dir().join(format!("preview-drag-{}.xrscene", std::process::id()));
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
    let path = std::env::temp_dir().join(format!("route-{}.xrscene", std::process::id()));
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
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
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
    let path = dir.join("scene.xrscene");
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
fn unsupported_collider_records_are_rejected_without_replacing_the_draft()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let path = std::env::temp_dir().join(format!("old-collider-{}.xrscene", std::process::id()));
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
    let unsupported = map.to_scene()?;
    std::fs::write(&path, &unsupported)?;
    assert!(studio::open(&path, &[]).is_err());
    assert_eq!(std::fs::read(&path)?, unsupported);
    map.set_components(
        id,
        [(
            "Collider".into(),
            [
                ("$version".into(), "2".into()),
                ("shape".into(), "box".into()),
                ("radius".into(), "80".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    std::fs::write(&path, map.to_scene()?)?;
    let (app, _scope) = studio::open(&path, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert!(!ui.component().get_dirty());
    assert!(!ui.component().get_points()[0].round_body);
    map.set_components(
        id,
        [("Collider".into(), [("$version".into(), "99".into())].into())].into(),
    )?;
    let future = map.to_scene()?;
    std::fs::write(&path, &future)?;
    ui.click("files");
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
    let map = dir.join("test.xrscene");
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
    assert!(display_status(ui.component()).contains("Frame 20"));
    for _ in 0..30 {
        ui.click("step-one");
    }
    let actual = ui.component().get_points()[0].clone();
    assert_eq!((actual.x, actual.z), (expected.x, expected.z));
    std::fs::write(&save, b"damaged")?;
    ui.click("restore-game");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_points()[0].z, actual.z);
    assert!(display_status(ui.component()).contains("Frame 50"));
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
        #[inspect(label = "Run speed", max = 2)]
        speed: i32,
    }
    let file = std::env::temp_dir().join(format!("registered-{}.xrscene", std::process::id()));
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
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    for id in [1, 2] {
        let data = saved.scene.components(id).unwrap();
        assert_eq!(data["Stats"]["speed"], "0");
        assert!(data.contains_key("Traits"));
    }
    ui.click("undo");
    ui.click("save");
    let restored = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    assert_eq!(restored.scene.components(1).unwrap()["Stats"]["speed"], "1");
    assert_eq!(restored.scene.components(2).unwrap()["Stats"]["speed"], "2");
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn behavior_payloads_drive_a_timed_action_and_optional_deadline()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("behavior-{}.xrscene", std::process::id()));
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
    let file = dir.join("watch.xrscene");
    let mesh = dir.join("sample.obj");
    let mut map = WorldMap::new([16, 16], [32, 32])?;
    map.place("sample.obj", [64, 64])?;
    std::fs::write(&file, map.to_scene()?)?;
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("files");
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
    std::fs::write(&file, map.to_scene()?)?;
    wait(&mut ui, &|c| c.get_points().len() == 2);
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    ui.click("right");
    assert!(ui.component().get_dirty());
    map.place("oak", [150, 180])?;
    std::fs::write(&file, map.to_scene()?)?;
    wait(&mut ui, &|c| c.get_notice().contains("Unsaved edits"));
    assert_eq!(ui.component().get_points().len(), 2);
    ui.click("save");
    assert!(ui.component().get_failed());
    assert_eq!(
        WorldMap::from_scene(&std::fs::read(&file)?)?.objects.len(),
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
    let map = dir.join("physics.xrscene");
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
    projects::create(&root, "arena")?;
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
    assert!(root.join("level-01.xrscene").is_file());
    std::fs::write(
        root.join("scenes.json"),
        br#"{"version":2,"entry":0,"names":["../escape"]}"#,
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
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    drag(&mut ui, [55., 177.], [55., 177.])?;
    ui.click("logic-tab");
    assert_eq!(ui.component().get_rules().len(), 3);
    field(&mut ui, 0, "rule-task");
    assert_ne!(ui.component().get_rules()[0].task, "Cast ability");
    ui.click("undo");
    assert_eq!(ui.component().get_rules()[0].task, "Cast ability");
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
    assert!(ui.component().get_graph_info().contains("Coverage mask"));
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
    assert!(display_status(ui.component()).contains("Frame 0"));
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
    projects::create(&root, "empty")?;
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
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, true)?;
    for _ in 0..6 {
        app.invoke_action("cast".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
        for _ in 0..36 {
            app.invoke_action("tick".into());
        }
    }
    assert_eq!(app.get_result(), "Trial complete");
    assert_eq!(app.get_points()[1].health, 0.);
    assert_eq!(app.get_points()[1].clip, "Fallen");
    app.invoke_action("restart".into());
    assert_eq!(app.get_result(), "");
    assert_eq!(app.get_points()[1].health, 1.);
    app.invoke_action("stop".into());
    app.invoke_action("new-scene".into());
    app.invoke_send("scene-change".into(), -1., 0., 0., 0.);
    let conflicting = root.join("level-01.xrscene");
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
    projects::create(&root, "arena")?;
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
            .any(|r| r.running && r.title == "Approach target")
    );
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn orbit_and_pan_keep_gizmo_alignment_and_do_not_edit_the_document()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("camera-{}.xrscene", std::process::id()));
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
    projects::create(&root, "arena")?;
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
    assert!(ui.component().get_pool_info().contains("Reuse 1"));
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
    projects::create(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, true)?;
    let path = root.join("arena.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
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
    std::fs::write(&path, map.to_scene()?)?;
    ui.invoke_action("reload-logic".into());
    assert!(ui.get_failed());
    ui.invoke_send("tune".into(), 2., 0., 0., 0.);
    ui.invoke_action("live".into());
    assert_eq!(ui.get_fields()[2].value, "22");
    set(&mut map, 2, "Brain", "speed", "4");
    std::fs::write(&path, map.to_scene()?)?;
    ui.invoke_action("reload-logic".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_eq!(ui.get_fields()[2].value, "48");
    assert_eq!(ui.get_points()[1].x, position);
    assert_eq!(ui.get_points()[1].health, first);
    assert!(display_status(&ui).contains("Frame 1"));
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
    projects::create(&root, "arena")?;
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
    projects::create(&root, "arena")?;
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
    let path = std::env::temp_dir().join(format!("roads-{}.xrscene", std::process::id()));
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
        projects::create(&dir, "empty")?;
        let path = dir.join("scene.xrscene");
        let mut host = studio::Authority::open("127.0.0.1:0".parse()?, &path).await?;
        let addr = host.address()?;
        let server = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        let (mut first, _a) = studio::join(addr, dir.join("first.xrscene"), &[]).await?;
        let (mut second, _b) = studio::join(addr, dir.join("second.xrscene"), &[]).await?;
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
        for _ in 0..50 {
            first.invoke_send("sync-tick".into(), 390., 230., 1., 0.);
            second.invoke_action("sync-tick".into());
            if !second.get_peers().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        second.invoke_action("peer-follow".into());
        assert!(second.get_follow_id() > 0, "{}", second.get_notice());
        second.invoke_action("peer-follow".into());
        assert_eq!(second.get_follow_id(), 0);
        assert!(!second.get_dirty());
        let (reopened, _scope) = studio::open(&path, &[])?;
        assert_eq!(reopened.get_points()[0].x, moved);
        assert!(!dir.join("first.xrscene").exists());
        second.invoke_action("save".into());
        assert!(dir.join("second.xrscene").exists());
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
        projects::create(&dir, "arena")?;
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
        let (mut first, a) = studio::join(addr, dir.join("a.xrscene"), &[]).await?;
        let (mut second, b) =
            studio::join_scene(addr, dir.join("b.xrscene"), &[], None, Some("arena")).await?;
        let (mut third, c) =
            studio::join_scene(addr, dir.join("c.xrscene"), &[], None, Some("scene")).await?;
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
        projects::create(&dir, "arena")?;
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
        let (mut ui, _scope) = studio::join(addr, dir.join("backup.xrscene"), &[]).await?;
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
            if ui.get_notice().contains("Asset revision 2") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            ui.get_notice()
                .contains(&format!("{} bytes", original.len())),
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
    projects::create(&root, "arena")?;
    let file = root.join("arena.xrscene");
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
    let other = root.join("scene.xrscene");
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
    let path = std::env::temp_dir().join(format!("marquee-{}.xrscene", std::process::id()));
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
            if self.0 { "Valid" } else { "Invalid" }
        }
        fn describe(&self, _: &WorldMap, ids: &[u32]) -> String {
            format!("Selected {}", ids.len())
        }
        fn apply(&self, map: &mut WorldMap, ids: &[u32]) -> std::io::Result<()> {
            let mut pose = map.transform3d(ids[0])?.unwrap();
            pose.x = if self.0 { 11.125 } else { f64::INFINITY };
            map.set_transform3d(ids[0], pose)
        }
    }
    let root = std::env::temp_dir().join(format!("plugin-{}.xrgame", std::process::id()));
    projects::create(&root, "empty")?;
    let (mut ui, _scope) = studio::open_project_with_plugins(
        &root,
        vec![Box::new(Tool(false)), Box::new(Tool(true))],
    )?;
    ui.invoke_action("plugin".into());
    assert_eq!(ui.get_plugin_info(), "Selected 1");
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
    projects::create(&root, "arena")?;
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
    projects::create(&root, "arena")?;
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
    projects::create(&root, "arena")?;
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
    let extra = map.place("oak", [0, 0])?;
    assert!(map.to_tiled().is_err());
    assert!(map.remove(extra));
    let path = std::env::temp_dir().join(format!("editor-capacity-{}.xrscene", std::process::id()));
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
    assert_eq!(WorldMap::from_scene(&std::fs::read(&path)?)?, map);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn project_examples_are_owned_by_the_host() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let empty = folder.path().join("empty");
    let sample = folder.path().join("sample");
    let basic = studio::GameProfile::new()?;
    assert!(basic.create_project(&sample, "arena").is_err());
    assert!(!sample.exists());
    basic.create_project(&empty, "empty")?;
    let (plain, _scope) = studio::open_project(&empty, false)?;
    assert!(plain.get_project_examples().is_empty());
    let custom = basic.with_project_templates(projects::SAMPLES)?;
    let (mut app, _scope) = studio::open_project_with_profile(&empty, false, custom)?;
    assert_eq!(
        app.get_project_examples()
            .into_iter()
            .map(|r| r.label)
            .collect::<Vec<_>>(),
        ["patrol", "arena"]
    );
    app.invoke_request_file(
        "example-arena".into(),
        sample.to_string_lossy().into_owned(),
    );
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_scene_label().starts_with("arena"));
    assert!(sample.join("assets/prism.gltf").is_file());
    assert_eq!(app.get_project_examples().len(), 2);
    assert!(projects::create(&sample, "patrol").is_err());
    assert!(sample.join("arena.xrscene").is_file());
    Ok(())
}

#[test]
fn switch_workspace_validates_before_discard_and_retains_edit_sessions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-navigation-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let a = root.join("a.xrgame");
    let b = root.join("b.xrgame");
    projects::create(&a, "arena")?;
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
fn indexed_viewport_keeps_the_outliner_and_picks_the_nearest_collider()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        scene::SceneTransform,
    };
    let dir = tempfile::tempdir()?;
    let level = dir.path().join("large.xrscene");
    let mut scene = WorldMap::new_scene()?;
    let profile = studio::GameProfile::new()?;
    for p in [[0., 0., 0.], [0., 3.6, 3.]] {
        let id = scene.place_3d("target", None, SceneTransform::at(p))?;
        let mut data = scene.scene.components(id).unwrap().clone();
        profile.attach_data(&mut data, "Collider")?;
        scene.set_components(id, data)?;
    }
    let ids = scene.place_many_3d((0..4100).map(|n| {
        (
            "marker",
            None,
            SceneTransform::at([1500. + f64::from(n) * 75., 0., 0.]),
        )
    }))?;
    MapFile::new(&level).save(&scene)?;
    let (mut app, _scope) = studio::open(&level, &[])?;
    assert!(app.get_preview());
    assert_eq!(app.get_tree().len(), 4102);
    assert_eq!(app.get_points().len(), 2);
    app.invoke_send("canvas".into(), 360., 240., 360., 240.);
    assert_eq!(app.get_focus_id(), 2, "{}", app.get_notice());
    let last = *ids.last().unwrap();
    app.invoke_send("select".into(), last.into(), 0., 0., 0.);
    app.invoke_action("camera-focus".into());
    let points = app.get_points();
    assert!(points.len() < 5);
    assert!(points.iter().any(|p| p.actor_key == i64::from(last)));
    assert!(!app.get_dirty());
    Ok(())
}

#[test]
fn prefab_channels_are_independent_and_validate_before_commit()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        effects::{Emitter, ParticleEffect},
        map::WorldMap,
        scene::SceneTransform,
    };
    let temp = tempfile::tempdir()?;
    let profile = studio::GameProfile::new()?;
    let mut source = WorldMap::new_scene()?;
    let id = source.place_3d("template", None, SceneTransform::at([64., 10., 3.]))?;
    let mut data = source.scene.components(id).unwrap().clone();
    for name in ["Animator", "MaterialGraph"] {
        profile.attach_data(&mut data, name)?;
    }
    let fx = ParticleEffect {
        layers: vec![Emitter::mist()],
    };
    data.insert(
        "ParticleEffect".into(),
        xrack_ecs::Inspection::collect(&fx).stored,
    );
    source.set_components(id, data)?;
    let index = source.capture_hierarchy("Sample".into(), id, &profile)?;
    let asset = temp.path().join("Sample.xrprefab");
    std::fs::write(&asset, source.export_prefab(index)?)?;
    let dir = temp.path().join("Scene.xrgame");
    projects::create(&dir, "empty")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("tools-open".into());
    app.set_prefab_path(asset.display().to_string());
    for action in [
        "gizmo-prefab-material",
        "gizmo-prefab-animation",
        "gizmo-prefab-effect",
    ] {
        app.invoke_action(action.into());
        assert!(!app.get_failed(), "{action} {}", app.get_notice());
    }
    app.invoke_action("undo".into());
    app.invoke_action("save".into());
    let file = dir.join("scene.xrscene");
    let before = WorldMap::from_scene(&std::fs::read(&file)?)?;
    let fields = before.scene.components(1).unwrap();
    assert!(!fields.contains_key("ParticleEffect"));
    assert!(fields.contains_key("Animator") && fields.contains_key("MaterialGraph"));
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let saved = std::fs::read(&file)?;
    let after = WorldMap::from_scene(&saved)?;
    assert!(
        after
            .scene
            .components(1)
            .unwrap()
            .contains_key("ParticleEffect")
    );
    assert_eq!(after.transform3d(1)?, Some(SceneTransform::default()));
    assert!(after.scene.prefabs().is_empty());
    std::fs::write(&asset, b"invalid")?;
    app.invoke_action("gizmo-prefab-animation".into());
    assert!(app.get_failed());
    assert!(!app.get_dirty());
    assert_eq!(std::fs::read(&file)?, saved);
    Ok(())
}

#[test]
fn studio_pins_a_world_pivot_and_exchanges_prefabs_between_projects()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("First.xrgame");
    let dest = temp.path().join("Second.xrgame");
    let asset = temp.path().join("Lookout.xrprefab");
    projects::create(&source, "empty")?;
    projects::create(&dest, "empty")?;
    let (mut a, _scope) = studio::open_project(&source, false)?;
    a.invoke_edit_transform(1, "x".into(), "6.25".into());
    a.invoke_edit_transform(1, "y".into(), "7.5".into());
    a.invoke_action("tools-open".into());
    let mut tools = UiDriver::headless(
        a.secondary_windows().unwrap()[0].mount().unwrap(),
        Size::new(598., 568.),
    );
    tools.click("show-gizmo");
    tools.click("gizmo-ground");
    assert_eq!(a.get_axes_input()[1].value, "0");
    a.invoke_action("undo".into());
    assert_eq!(a.get_axes_input()[1].value, "7.5");
    a.set_pivot_x("1.25".into());
    a.set_pivot_z("0".into());
    tools.click("gizmo-pin");
    assert_eq!(a.get_pivot_mode(), 3, "{}", a.get_notice());
    tools.click("gizmo-quarter");
    let p = a.get_points()[0].clone();
    assert!(
        (p.x - 1.25).abs() < 1e-6 && (p.z + 5.).abs() < 1e-6,
        "{}, {}",
        p.x,
        p.z
    );
    a.set_pivot_x("NaN".into());
    tools.click("gizmo-pin");
    assert!(a.get_failed());
    a.invoke_action("undo".into());
    assert_eq!(a.get_axes_input()[0].value, "6.25");
    a.set_prefab_path(asset.display().to_string());
    a.invoke_action("gizmo-prefab-export".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let saved = std::fs::read(&asset)?;
    a.invoke_action("gizmo-prefab-export".into());
    assert!(a.get_failed());
    assert_eq!(std::fs::read(&asset)?, saved);
    assert!(!a.get_linked_prefab());
    let (mut b, _scope2) = studio::open_project(&dest, false)?;
    b.invoke_action("tools-open".into());
    b.set_prefab_path(asset.display().to_string());
    b.invoke_action("gizmo-prefab-import".into());
    assert!(!b.get_failed(), "{}", b.get_notice());
    b.invoke_send("canvas".into(), 360., 240., 420., 240.);
    assert!(
        !b.get_failed() && b.get_linked_prefab(),
        "{}",
        b.get_notice()
    );
    b.invoke_action("tools-open".into());
    b.set_variant_name("Watchpost".into());
    b.invoke_action("gizmo-variant".into());
    assert_eq!(b.get_prefab_summary(), "Watchpost", "{}", b.get_notice());
    b.invoke_action("save".into());
    let doc = xrack_game::map::WorldMap::from_scene(&std::fs::read(dest.join("scene.xrscene"))?)?;
    assert_eq!(doc.scene.prefabs().len(), 2);
    assert_eq!(doc.scene.prefabs()[1].base(), Some(0));
    Ok(())
}

#[test]
fn new_spatial_level_accepts_distant_viewport_drops_and_exports_native_data()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("World.xrgame");
    projects::create(&root, "empty")?;
    let path = root.join("scene.xrscene");
    assert!(path.is_file());
    assert!(!root.join("scene.tmj").exists());
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert!(app.get_preview());
    assert_eq!(app.get_axes_input().len(), 9);
    for (axis, text) in [("x", "2848.125"), ("z", "-3142.375")] {
        app.invoke_edit_transform(1, axis.into(), text.into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    app.invoke_action("camera-focus".into());
    app.invoke_send("drop".into(), 0., 0., 360., 240.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points().len(), 2);
    app.invoke_action("save".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let bytes = std::fs::read(&path)?;
    let source: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(source["format"], "xrack.scene");
    assert!(source.get("grid").is_none());
    assert!(source["objects"][1]["space"].get("point").is_none());
    let map = WorldMap::from_scene(&bytes)?;
    let node = map.transform3d(2)?.ok_or("Missing spatial drop")?;
    assert!((node.x - 2848.125).abs() < 1e-7 && (node.z + 3142.375).abs() < 1e-7);
    let report: serde_json::Value = serde_json::from_str(&studio::audit_scenes(&root)?)?;
    assert_eq!(
        report["scenes"]["scene"]["outside_map"],
        serde_json::json!([1, 2])
    );
    assert_eq!(
        report["scenes"]["scene"]["stale_anchors"],
        serde_json::json!([])
    );
    let exported = temp.path().join("exported");
    studio::build_project(&root, &exported, false)?;
    let published = WorldMap::from_scene(&std::fs::read(exported.join("scene.xrscene"))?)?;
    assert_eq!(published, map);
    assert_eq!(studio::check_project(&exported, 4)?, 4);
    Ok(())
}

#[test]
fn spatial_inspector_round_trips_through_play_and_the_scene_report()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Spatial.xrgame");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut drv = UiDriver::headless(app, Size::new(1600., 960.));
    drv.click("enable-spatial");
    assert_eq!(
        drv.component().get_axes_input().len(),
        9,
        "{}",
        drv.component().get_notice()
    );
    drv.update(|app| {
        for (key, value) in [
            ("x", "-3.125"),
            ("y", "1.75"),
            ("roll", "17.5"),
            ("scale_x", "1.25"),
            ("scale_z", "0.8"),
        ] {
            app.invoke_edit_transform(1, key.into(), value.into());
            assert!(!app.get_failed(), "{}", app.get_notice());
        }
        app.invoke_edit_transform(1, "scale_x".into(), "0".into());
        assert!(app.get_failed());
        assert_eq!(app.get_axes_input()[6].value, "1.25");
        app.invoke_action("undo".into());
        assert_eq!(app.get_axes_input()[8].value, "2.6");
        app.invoke_action("redo".into());
        app.invoke_action("save".into());
        assert!(!app.get_dirty(), "{}", app.get_notice());
    });
    let file = root.join("arena.xrscene");
    let saved = std::fs::read(&file)?;
    let map = xrack_game::map::WorldMap::from_scene(&saved)?;
    if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
        std::fs::write(
            std::path::PathBuf::from(dir).join("spatial-scene.xrscene"),
            &saved,
        )?;
    }
    let pose = map.transform3d(1)?.ok_or("Missing pose")?;
    assert_eq!(
        [pose.x, pose.y, pose.roll, pose.scale_x, pose.scale_z],
        [-3.125, 1.75, 17.5, 1.25, 0.8]
    );
    let report: serde_json::Value = serde_json::from_str(&studio::audit_scenes(&root)?)?;
    assert_eq!(report["scenes"]["arena"]["non_uniform"], 1);
    assert_eq!(
        report["scenes"]["arena"]["stale_anchors"],
        serde_json::json!([])
    );
    assert_eq!(std::fs::read(&file)?, saved);
    drop(drv);
    drop(_scope);
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    assert_eq!(app.get_axes_input().len(), 9);
    assert_eq!(app.get_axes_input()[0].value, "-3.125");
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    let point = app
        .get_points()
        .into_iter()
        .find(|p| p.actor_key == 1)
        .ok_or("actor missing")?;
    assert!((point.axis_scale.x - 1.25).abs() < 1e-6);
    assert!((point.base_y - 1.75).abs() < 1e-6);
    assert!((point.roll - 17.5).abs() < 1e-6);
    app.invoke_action("stop".into());
    assert_eq!(std::fs::read(&file)?, saved);
    Ok(())
}

#[test]
fn numeric_transforms_are_atomic_and_views_belong_to_each_tab()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-poses-{}", std::process::id()));
    projects::create(&root, "arena")?;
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
    projects::create(&root, "arena")?;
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
    projects::create(&root, "arena")?;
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
    assert_eq!(ui.component().get_axes_input().len(), 9);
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
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_edit_transform(1, "label".into(), "Player spawn".into());
    assert!(app.get_tree()[0].label.contains("Player spawn"));
    app.invoke_action("undo".into());
    assert!(!app.get_dirty());
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let doc = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    assert_eq!(doc.label(1), Some("Player spawn"));
    assert_eq!(doc.objects[0].kind, "spawn");
    studio::check_project(&root, 4)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn viewport_shortcuts_and_details_commit_through_controls() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("editor-controls-{}", std::process::id()));
    projects::create(&root, "arena")?;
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
    ui.fill_focused("Spawn A");
    field(&mut ui, 0, "scalar");
    assert!(ui.component().get_tree()[0].label.contains("Spawn A"));
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn terrain_strokes_use_screen_hits_and_undo_as_one_operation()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::terrain::Surface;
    let root = std::env::temp_dir().join(format!("editor-ground-{}", std::process::id()));
    projects::create(&root, "empty")?;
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
    ui.click("grade-road");
    ui.update(|app| app.set_brush_strength(12));
    drag(&mut ui, [560., 370.], [641., 370.])?;
    assert!(
        ui.component().get_has_terrain(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    // Restore the raised ground for the existing material stroke assertions.
    ui.update(|app| {
        app.set_ground_tool(0);
        app.set_brush_strength(40);
    });
    drag(&mut ui, [560., 370.], [641., 370.])?;
    ui.click("undo");
    ui.click("redo");
    ui.update(|app| app.set_ground_tool(8));
    drag(&mut ui, [560., 370.], [641., 370.])?;
    ui.click("end-terrain");
    ui.click("all-save");
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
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
    projects::create(&root, "empty")?;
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
        "2.058",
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
    projects::create(&root, "arena")?;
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
    projects::create(&root, "arena")?;
    let original = std::fs::read(root.join("arena.xrscene"))?;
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
    assert_eq!(std::fs::read(root.join("arena.xrscene"))?, original);
    assert_eq!(app.get_unsaved(), 0);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn competing_layout_writers_cannot_clobber_each_other() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("concurrent-layout-{}", std::process::id()));
    projects::create(&root, "empty")?;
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
    projects::create(&project, "empty")?;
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
    projects::create(&root, "arena")?;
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
    projects::create(&root, "arena")?;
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
    assert_eq!(ui.component().get_curve_name(), "Linear");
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
    projects::create(&root, "arena")?;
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

#[test]
fn procedural_surface_controls_compile_and_persist() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("surface-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("logic-tab");
    ui.click("material-view");
    ui.click("graph-example");
    assert!(
        ui.component().get_finish().valid,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_graph_nodes().len(), 4);
    let code = ui.component().get_program_text();
    assert!(code.contains("floor(uv.x") && code.contains("result.roughness"));
    let first = element_path(&ui, 0, "adjust-parameter");
    let scene = ui.scene().clone();
    ui.update(|app| {
        assert!(app.adjust_range_at(
            &scene,
            &first,
            xrack_runtime::RangeAction::CommitFraction(0.75)
        ))
    });
    assert_eq!(ui.component().get_material_fields()[0].key, 191);
    assert_ne!(ui.component().get_program_text(), code);
    ui.click("undo");
    assert_eq!(ui.component().get_program_text(), code);
    ui.update(|app| app.invoke_send("graph-node".into(), 3., 0., 0., 0.));
    ui.update(|app| app.invoke_set_node_color(3, xrack_runtime::Color(0x33c585ff)));
    assert_eq!(
        ui.component().get_node_rgb(),
        xrack_runtime::Color(0x33c585ff)
    );
    ui.click("undo");
    assert_eq!(ui.component().get_program_text(), code);
    ui.update(|app| app.invoke_send("graph-node".into(), 1., 0., 0., 0.));
    ui.click("material-code");
    assert!(ui.component().get_show_program());
    ui.click("material-code");
    ui.click("float-preview");
    assert!(ui.component().get_swatch_window());
    ui.click("float-preview");
    // Disconnect and drag the output pin back onto the checker.
    ui.click("next-wire");
    ui.click("unlink-wire");
    assert_eq!(ui.component().get_graph_edges().len(), 2);
    assert!(!ui.component().get_program_text().contains("floor(uv.x"));
    drag_payload(&mut ui, [577., 389.], [689., 389.]);
    assert_eq!(
        ui.component().get_program_text(),
        code,
        "{}",
        ui.component().get_notice()
    );
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    assert_eq!(app.get_program_text(), code);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-copy".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    assert!(!app.get_graph_attached());
    app.invoke_action("graph-paste".into());
    assert_eq!(app.get_program_text(), code);
    app.invoke_action("undo".into());
    assert!(!app.get_finish().valid);
    app.invoke_action("close-panel".into());
    app.invoke_action("play".into());
    assert!(
        app.get_playing() && app.get_points()[0].surface.valid,
        "{}",
        app.get_notice()
    );
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn panel_tabs_move_between_sides_and_remember_resized_widths()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("dock-tabs-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("layouts");
    ui.click("dock-toggle");
    assert!(
        ui.component().get_tabbed() && !ui.component().get_layout_menu(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        (
            ui.component().get_left_active(),
            ui.component().get_right_active()
        ),
        (0, 2)
    );
    drag_payload(&mut ui, [173., 95.], [1180., 95.]);
    assert_eq!(ui.component().get_right_active(), 1);
    assert!(ui.bounds("shelf-body").x > 950.);
    assert_eq!(
        ui.component()
            .get_right_tabs()
            .iter()
            .map(|r| r.key)
            .collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
    ui.click("pop-library");
    assert!(ui.component().get_library_window());
    assert!(!ui.component().get_content_items().is_empty());
    ui.update(|app| app.invoke_toggle_library_window());
    drag_payload(&mut ui, [1010., 95.], [20., 95.]);
    assert_eq!(ui.component().get_left_active(), 2);
    assert!(ui.bounds("inspector-body").x < 2.);
    let split = ui.path("docks");
    let scene = ui.scene().clone();
    ui.update(|app| {
        assert!(app.resize_split_sizes_at(&scene, &split, &[(0, 285.), (1, 665.)]));
    });
    ui.resize(Size::new(1400., 860.));
    assert_eq!(ui.bounds("inspector-body").width, 285.);
    assert_eq!(ui.bounds("outline").width, 285.);
    ui.update(|app| app.invoke_preferences("save".into(), 0));
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert!(ui.component().get_tabbed());
    assert_eq!(
        (
            ui.component().get_left_active(),
            ui.component().get_right_active()
        ),
        (2, 1)
    );
    assert_eq!(ui.bounds("inspector-body").width, 285.);
    ui.update(|app| app.invoke_preset(0));
    assert!(!ui.component().get_tabbed());
    ui.update(|app| app.invoke_preferences("restore".into(), 0));
    assert!(ui.component().get_tabbed());
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn foliage_strokes_regions_undo_and_paged_playback() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use xrack_game::map::WorldMap;
    let root = std::env::temp_dir().join(format!("brush-play-{}", std::process::id()));
    let source = root.join("source");
    std::fs::create_dir(&root)?;
    projects::create(&source, "empty")?;
    let (editor, scope) = studio::open_project(&source, false)?;
    let mut ui = UiDriver::headless(editor, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("plants-mode");
    assert_eq!(ui.component().get_ground_mode(), 1);
    let actors = ui.component().get_tree().len();
    drag(&mut ui, [303., 244.], [891., 249.])?;
    let plants = ui.component().get_plant_count();
    assert!(plants > 60, "{}", ui.component().get_notice());
    assert_eq!(ui.component().get_visible_plants(), plants);
    assert_eq!(ui.component().get_tree().len(), actors);
    assert_eq!(
        ui.component()
            .get_forest()
            .iter()
            .map(|g| g.table.count())
            .sum::<i64>(),
        plants
    );
    drag(&mut ui, [303., 244.], [891., 249.])?;
    assert_eq!(ui.component().get_plant_count(), plants);
    ui.click("undo");
    assert_eq!(ui.component().get_plant_count(), 0);
    assert!(!ui.component().get_dirty());
    ui.click("redo");
    ui.click("erase-plants");
    drag(&mut ui, [303., 244.], [510., 244.])?;
    assert!(ui.component().get_plant_count() < plants);
    ui.click("undo");
    ui.click("cells-mode");
    let cells = ui.component().get_region_tiles();
    assert!(!cells.is_empty());
    let first = &cells[0];
    let point = |tile: &studio_ui::RegionTile| {
        [
            240. + (tile.x + tile.side * 0.5) as f32,
            130. + (tile.y + tile.side * 0.5) as f32,
        ]
    };
    drag(&mut ui, point(first), point(&cells[1]))?;
    assert_eq!(
        ui.component()
            .get_region_tiles()
            .iter()
            .filter(|t| t.selected)
            .count(),
        2
    );
    ui.click("world-only");
    let n = ui.component().get_visible_plants();
    assert!(n > 0 && n < plants);
    assert!(ui.component().get_proxy_count() > 0);
    ui.click("world-proxies");
    assert_eq!(ui.component().get_proxy_count(), 0);
    ui.click("world-exclude");
    assert_eq!(ui.component().get_visible_plants(), plants - n);
    ui.click("world-follow");
    assert_eq!(ui.component().get_world_filter(), 3);
    ui.click("world-all");
    assert_eq!(ui.component().get_visible_plants(), plants);
    ui.click("end-terrain");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let bundle = root.join("package");
    studio::build_project(&source, &bundle, true)?;
    let package = bundle.join("content.xrgame");
    let tmj = package.join("scene.xrscene");
    let map = WorldMap::from_scene(&std::fs::read(&tmj)?)?;
    assert_eq!(map.scene.foliage.len(), plants as usize);
    assert!(map.scene.foliage.plants().is_none());
    assert_eq!(
        std::fs::metadata(tmj.with_extension("xrf"))?.len(),
        plants as u64 * 12
    );
    let (reopened, _edit) = studio::open_project(&package, false)?;
    assert_eq!(reopened.get_visible_plants(), plants);
    let (mut player, _play) = studio::open_project(&package, true)?;
    assert!(player.get_world_pending() > 0 && player.get_proxy_count() > 0);
    player.set_player(true);
    let deadline = Instant::now() + Duration::from_secs(8);
    while player.get_world_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        player.invoke_action("world-poll".into());
    }
    assert_eq!(player.get_world_error(), "");
    assert_eq!(player.get_world_pending(), 0);
    assert!(player.get_loaded_cells() > 0 && player.get_visible_plants() < plants);
    assert!(player.get_proxy_count() > 0);
    let visible_start = player.get_visible_plants();
    player.invoke_send("canvas".into(), 100., 125., 100., 125.);
    for _ in 0..240 {
        player.invoke_action("tick".into());
    }
    assert!(player.get_points()[0].x < -6., "{}", player.get_notice());
    let deadline = Instant::now() + Duration::from_secs(8);
    while player.get_world_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        player.invoke_action("world-poll".into());
    }
    assert_eq!(player.get_world_pending(), 0);
    assert_ne!(player.get_visible_plants(), visible_start);
    let mut bad = std::fs::read(tmj.with_extension("xrf"))?;
    let offset = map
        .scene
        .foliage
        .pages()
        .unwrap()
        .iter()
        .take_while(|p| p.cell[0] < 2)
        .map(|p| p.count as usize)
        .sum::<usize>()
        * 12;
    bad[offset + 2] ^= 1;
    std::fs::write(tmj.with_extension("xrf"), bad)?;
    assert!(studio::check_project(&package, 1).is_err());
    let (mut degraded, _scope) = studio::open_project(&package, true)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while degraded.get_world_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        degraded.invoke_action("world-poll".into());
    }
    assert_eq!(degraded.get_world_pending(), 0);
    assert!(
        degraded.get_world_error().contains("checksum"),
        "{}",
        degraded.get_world_error()
    );
    assert!(degraded.get_visible_plants() > 0 && degraded.get_visible_plants() < visible_start);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn freehand_foliage_commits_once_and_cancel_discards_preview()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("grove-trace-{}", std::process::id()));
    projects::create(&root, "empty")?;
    let (editor, _owner) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(editor, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("plants-mode");
    ui.update(|app| app.set_plant_radius(44));
    for cancel in [true, false] {
        for (phase, at) in [
            (ContactPhase::Down, [405., 268.]),
            (ContactPhase::Move, [420., 435.]),
            (ContactPhase::Move, [565., 441.]),
        ] {
            ui.dispatch_pointer_event(PointerStep {
                phase,
                at,
                contact: 1,
                device: PointerDevice::Mouse,
                button: ContactButton::Primary,
            })?;
        }
        assert_eq!(ui.component().get_plant_count(), 0);
        // Trail points are local to the viewport at (240, 130).
        let path = ui.component().get_paint_trail();
        assert!(
            path.contains("180.0 305.0") && path.matches('L').count() == 2,
            "{path}"
        );
        ui.dispatch_pointer_event(PointerStep {
            phase: ContactPhase::Up,
            at: if cancel { [984., 443.] } else { [740., 443.] },
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Primary,
        })?;
        if cancel {
            assert!(!ui.component().get_dirty());
        }
    }
    assert!(
        ui.component().get_plant_count() > 25,
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert_eq!(ui.component().get_plant_count(), 0);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn foliage_mesh_selection_is_undoable_and_checked_after_save()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("grove-mesh-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(1);
    app.invoke_send("paint-foliage".into(), 85., 112., 253., 129.);
    let n = app.get_plant_count();
    assert!(n > 10, "{}", app.get_notice());
    let original = app.get_forest()[0].model.clone();
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("next-plant-mesh");
    assert_eq!(ui.component().get_foliage_model(), "beacon.obj");
    assert_ne!(ui.component().get_forest()[0].model, original);
    assert_eq!(ui.component().get_plant_count(), n);
    ui.click("undo");
    assert_eq!(ui.component().get_forest()[0].model, original);
    ui.click("redo");
    ui.click("all-save");
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(1);
    assert_eq!(app.get_foliage_model(), "beacon.obj");
    assert_eq!(app.get_plant_count(), n);
    app.invoke_open_drawer();
    app.invoke_action("references".into());
    assert_eq!(app.get_layer_uses(), 1);
    studio::check_project(&root, 30)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

fn drain_cells(app: &mut Studio) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(8);
    while app.get_scenery_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        app.invoke_action("world-poll".into());
    }
    if app.get_scenery_pending() != 0 {
        return Err("stream stalled".into());
    }
    Ok(())
}

#[test]
fn packed_static_actors_and_terrain_follow_the_player_and_unload()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        terrain::{Surface, Terrain},
    };
    let root = std::env::temp_dir().join(format!("xrack-static-{}", std::process::id()));
    let source = root.join("source");
    std::fs::create_dir(&root)?;
    projects::create(&source, "empty")?;
    let mut map = WorldMap::from_scene(&std::fs::read(source.join("scene.xrscene"))?)?;
    let west = map.place("camp", [48, 305])?;
    let west_second = map.place("camp", [52, 307])?;
    let center = map.place("oak", [570, 323])?;
    let east = map.place("gate", [1000, 322])?;
    map.set_label(west, "Gatehouse")?;
    let parent = map.place("camp", [35, 380])?;
    let child = map.place("oak", [35, 385])?;
    map.reparent(child, Some(parent))?;
    map.scene.terrain = Some(Terrain::sample(
        [47, 28],
        50,
        |[x, z]| (x + z) as i16,
        |_| Surface::Grass,
    )?);
    std::fs::write(source.join("scene.xrscene"), map.to_scene()?)?;
    let output = root.join("build");
    studio::build_project(&source, &output, true)?;
    let dir = output.join("content.xrgame");
    let path = dir.join("scene.xrscene");
    let mut file = MapFile::new(&path);
    let trimmed = file.load_streaming(|_| Ok(()))?;
    assert_eq!(trimmed.objects.len(), 3);
    assert!(trimmed.objects.iter().any(|p| p.id == parent));
    assert!(trimmed.objects.iter().any(|p| p.id == child));
    assert_eq!(file.load(|_| Ok(()))?, map);
    let (mut player, _scope) = studio::open_project(&dir, true)?;
    player.set_player(true);
    assert_eq!(player.get_terrain_tiles().len(), 40);
    assert!(player.get_static_ids().is_empty());
    drain_cells(&mut player)?;
    assert_eq!(player.get_scenery_error(), "");
    assert_eq!(player.get_high_tiles(), 25);
    assert!(player.get_middle_tiles() > 0);
    assert_eq!(player.get_hlod_saved(), 1);
    assert_eq!(player.get_cooked_proxies(), 1);
    assert!(
        player
            .get_distant_batches()
            .iter()
            .any(|b| b.cooked && b.model.bounds().valid())
    );
    assert_eq!(player.get_distant_count(), 2);
    assert_eq!(player.get_static_ids(), vec![center as i64]);
    assert!(player.get_points().iter().any(|p| p.label == "oak"));
    player.invoke_send("canvas".into(), 71., 234., 71., 234.);
    for _ in 0..220 {
        player.invoke_action("tick".into());
    }
    drain_cells(&mut player)?;
    assert!(player.get_static_ids().contains(&(west as i64)));
    assert!(player.get_static_ids().contains(&(west_second as i64)));
    assert!(!player.get_static_ids().contains(&(east as i64)));
    player.invoke_action("save-game".into());
    assert!(!player.get_failed(), "{}", player.get_notice());
    player.invoke_send("canvas".into(), 665., 240., 665., 240.);
    for _ in 0..310 {
        player.invoke_action("tick".into());
    }
    drain_cells(&mut player)?;
    assert!(
        player.get_static_ids().contains(&(east as i64)),
        "{:?}",
        player.get_static_ids()
    );
    assert!(!player.get_static_ids().contains(&(west as i64)));
    player.invoke_action("restore-game".into());
    assert!(!player.get_failed(), "{}", player.get_notice());
    drain_cells(&mut player)?;
    assert!(player.get_static_ids().contains(&(west as i64)));
    assert!(!player.get_static_ids().contains(&(east as i64)));
    for entry in std::fs::read_dir(dir.join("cells/objects"))? {
        std::fs::write(entry?.path(), b"corrupt")?;
    }
    assert!(studio::check_project(&dir, 1).is_err());
    let (mut degraded, _scope) = studio::open_project(&dir, true)?;
    drain_cells(&mut degraded)?;
    assert!(!degraded.get_scenery_error().is_empty());
    assert_eq!(degraded.get_terrain_tiles().len(), 40);
    assert!(degraded.get_static_ids().is_empty());
    assert_eq!(degraded.get_distant_count(), 3);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn partition_preview_uses_a_private_save_and_returns_to_untouched_drafts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("xrack-preview-static-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let before = std::fs::read(root.join("arena.xrscene"))?;
    let (mut editor, _scope) = studio::open_project(&root, false)?;
    editor.invoke_action("model".into());
    let mut app = UiDriver::headless(editor, Size::new(1200., 740.));
    app.click("terrain-mode");
    app.click("cells-mode");
    app.click("partition-preview");
    assert!(
        app.component().get_playing(),
        "{}",
        app.component().get_notice()
    );
    for _ in 0..400 {
        if app.component().get_scenery_pending() == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.update(|ui| ui.invoke_action("world-poll".into()));
    }
    assert!(app.component().get_high_tiles() > 0);
    assert!(!app.component().get_static_ids().is_empty());
    app.update(|ui| ui.invoke_action("save-game".into()));
    assert!(!root.join("arena.xrsave").exists());
    app.update(|ui| ui.invoke_action("restart".into()));
    app.update(|ui| ui.invoke_action("restore-game".into()));
    assert!(
        !app.component().get_failed(),
        "{}",
        app.component().get_notice()
    );
    app.click("stop");
    assert!(!app.component().get_playing() && !app.component().get_dirty());
    assert!(app.component().get_terrain_tiles().is_empty());
    assert_eq!(app.component().get_points().len(), 12);
    assert_eq!(std::fs::read(root.join("arena.xrscene"))?, before);
    assert!(!root.join("cells").exists());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn instances_follow_parent_preserve_overrides_and_detach() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("xrack-overrides-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let select = |app: &mut Studio, id: f64| {
        app.invoke_send("select".into(), id, 0., 0., 0.);
        app.invoke_action("graph-material".into());
    };
    select(&mut app, 1.);
    app.invoke_action("graph-example".into());
    app.invoke_action("graph-copy".into());
    select(&mut app, 2.);
    assert!(app.get_can_instance());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("link-instance");
    assert_eq!(
        ui.component().get_parent_material(),
        1,
        "{}",
        ui.component().get_notice()
    );
    let parent = ui.component().get_program_text();
    ui.update(|app| app.invoke_send("graph-value".into(), 1., 0., 22., 0.));
    assert_ne!(ui.component().get_program_text(), parent);
    assert_eq!(ui.component().get_material_fields()[0].key, 22);
    ui.update(|app| select(app, 1.));
    assert_eq!(ui.component().get_program_text(), parent);
    ui.update(|app| app.invoke_send("graph-value".into(), 1., 2., 155., 0.));
    ui.update(|app| app.invoke_action("delete".into()));
    assert!(ui.component().get_failed());
    ui.update(|app| select(app, 2.));
    let params = ui.component().get_material_fields();
    assert_eq!((params[0].key, params[2].key), (22, 155));
    ui.click("all-save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    select(&mut app, 2.);
    assert_eq!(app.get_parent_material(), 1);
    assert_eq!(app.get_material_fields()[0].key, 22);
    app.invoke_action("graph-reset-instance".into());
    assert_eq!(app.get_material_fields()[0].key, 100);
    app.invoke_action("undo".into());
    assert_eq!(app.get_material_fields()[0].key, 22);
    app.invoke_action("graph-unique".into());
    assert_eq!(app.get_parent_material(), 0);
    let independent = app.get_program_text();
    select(&mut app, 1.);
    app.invoke_send("graph-value".into(), 1., 2., 3., 0.);
    select(&mut app, 2.);
    assert_eq!(app.get_program_text(), independent);
    studio::check_project(&root, 60)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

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
    let source = include_str!("samples/countdown.xr");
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
fn reflected_actor_sample_compiles_in_aot_and_runs_on_actual_ecs()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    use xrack_game::map::WorldMap;
    let source = include_str!("samples/field-actor.xr");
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
    let source = include_str!("samples/field-actor.xr").replace("(angle + 2) % 360", "angle + 1");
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

fn event_scene(tag: &str) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    // PIDs can be reused between invocations. Each caller owns and removes
    // the scene directory after its final reopen.
    let dir = tempfile::Builder::new()
        .prefix(&format!("actor-events-{tag}-"))
        .tempdir()?
        .keep();
    let file = dir.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::new([32, 20], [32, 32])?;
    let id = map.place("camp", [300, 300])?;
    map.set_components(
        id,
        [("Appearance".into(), [("yaw".into(), "10".into())].into())].into(),
    )?;
    std::fs::write(&file, map.to_scene()?)?;
    Ok(file)
}

#[test]
fn reflected_event_preview_and_world_route_match_native_rust_signals()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    let file = event_scene("delivery")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    let source = include_str!("samples/events.xr");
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
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[0].yaw, 21.);
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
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
fn blueprint_history_persists_marks_and_pauses_after_one_real_event()
-> Result<(), Box<dyn std::error::Error>> {
    let map = event_scene("bp-history")?;
    let (mut app, scope) = studio::open(&map, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    let original = std::fs::read(&map)?;
    app.set_xr_palette(true);
    app.invoke_action("xr-search".into());
    for path in ["yaw", "scale"] {
        let row = app
            .get_xr_fields()
            .iter()
            .position(|f| f.path == path)
            .unwrap();
        app.invoke_send("xr-watch".into(), row as f64, 0., 0., 0.);
        assert!(app.get_xr_fields()[row].watching, "{}", app.get_notice());
    }
    app.set_xr_palette(false);
    let old = app.get_xr_cards()[3].clone();
    app.invoke_send("xr-select".into(), 3., 0., 52., 17.);
    app.invoke_action("xr-break".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_xr_marked() && app.get_xr_debug());
    assert!(!app.get_dirty());
    assert_eq!(std::fs::read(&map)?, original);
    // Keep the same actor and event through an inserted statement and new line numbers.
    app.set_xr_buffer(
        app.get_xr_source()
            .replace("let angle", "let extra = hp;\n        let angle"),
    );
    app.invoke_action("xr-apply".into());
    assert!(app.get_xr_cards()[4].marked);
    assert_eq!(app.get_xr_cards()[4].x, old.x + 52);
    app.invoke_action("undo".into());
    assert!(app.get_xr_cards()[3].marked);
    drop((scope, app));
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_action("play".into());
    for _ in 1..50 {
        app.invoke_action("tick".into());
        assert!(!app.get_paused(), "{}", app.get_notice());
    }
    assert_eq!(app.get_panel(), 0);
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_hit() && app.get_xr_debug(),
        "{}",
        app.get_notice()
    );
    assert_eq!(app.get_panel(), 10);
    assert_eq!(app.get_xr_key(), 3);
    let node = app.get_xr_cards()[3].clone();
    assert!(node.current && node.marked);
    assert_eq!((node.x, node.y), (old.x + 52, old.y + 17));
    assert_eq!(app.get_xr_sample_name(), "Frame 50   /   second");
    assert_eq!(app.get_xr_arguments(), "seconds = 1");
    assert!(
        app.get_xr_inspection().contains("resize(125)"),
        "{}",
        app.get_xr_inspection()
    );
    assert_eq!(app.get_points()[0].yaw, 61.);
    assert_eq!(app.get_points()[0].size_factor, 1.25);
    assert_eq!(
        app.get_xr_watches()
            .iter()
            .map(|w| w.label.as_str())
            .collect::<Vec<_>>(),
        ["Appearance.yaw  61", "Appearance.scale  125"]
    );
    let records = app.get_xr_history();
    assert_eq!(records.len(), 52);
    assert_eq!(records.iter().filter(|s| s.hit).count(), 1);
    assert!(records[51].event && records[51].active);
    app.invoke_action("xr-prev".into());
    assert_eq!(app.get_xr_key(), 2);
    app.invoke_action("xr-older".into());
    assert_eq!(app.get_xr_arguments(), "frame = 50    hp = 100");
    assert_eq!(app.get_xr_key(), 1);
    app.invoke_send("xr-history".into(), 0., 0., 0., 0.);
    assert_eq!(
        app.get_xr_watches()
            .iter()
            .map(|w| w.label.as_str())
            .collect::<Vec<_>>(),
        ["Appearance.yaw  11", "Appearance.scale  100"]
    );
    assert!(
        app.get_xr_inspection().contains("turn-by(1) = 11"),
        "{}",
        app.get_xr_inspection()
    );
    assert_eq!(app.get_points()[0].yaw, 61.);
    app.invoke_action("xr-pin-sample".into());
    assert!(app.get_xr_baseline(), "{}", app.get_notice());
    let pinned = app.get_xr_key();
    app.invoke_action("xr-next-hit".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_xr_key(), pinned);
    assert!(
        app.get_xr_inspection().contains("Appearance.yaw  11 → 12"),
        "{}",
        app.get_xr_inspection()
    );
    app.invoke_action("xr-previous-hit".into());
    assert_eq!(app.get_xr_watches()[0].label, "Appearance.yaw  11");
    // A source node may execute repeatedly within a single call. Start
    // at its first statement before checking the history boundary.
    app.invoke_send("xr-history".into(), 0., 0., 0., 0.);
    app.invoke_send("xr-goto".into(), 0., 0., 0., 0.);
    app.invoke_action("xr-previous-hit".into());
    assert!(
        app.get_failed(),
        "{} {}",
        app.get_notice(),
        app.get_xr_history_label()
    );
    assert_eq!(app.get_points()[0].yaw, 61.);
    app.invoke_action("xr-pin-sample".into());
    assert!(!app.get_xr_baseline());
    app.invoke_action("xr-latest".into());
    app.invoke_action("xr-clear-breaks".into());
    app.invoke_action("pause".into());
    for _ in 0..121 {
        app.invoke_action("tick".into());
    }
    assert!(!app.get_paused());
    assert_eq!(app.get_xr_history().len(), 120);
    assert_eq!(app.get_xr_watches()[0].label, "Appearance.yaw  182");
    assert_eq!(app.get_points()[0].yaw, 182.);
    app.invoke_action("stop".into());
    assert!(app.get_xr_history().is_empty());
    assert_eq!(app.get_points()[0].yaw, 10.);
    assert_eq!(app.get_xr_break_count(), 0);
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(map.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_history_is_actor_scoped_and_traces_the_committed_frame_zero()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("bp-start")?;
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let second = map.place("camp", [350, 320])?;
    for (id, yaw) in [(1, "10"), (second, "35")] {
        map.set_components(
            id,
            [
                ("Appearance".into(), [("yaw".into(), yaw.into())].into()),
                (
                    "XRack".into(),
                    [(
                        "source".into(),
                        include_str!("samples/field-actor.xr").into(),
                    )]
                    .into(),
                ),
            ]
            .into(),
        )?;
    }
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), second as f64, 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_send("xr-line".into(), 3., 0., 0., 0.);
    app.invoke_action("close-panel".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("play".into());
    assert!(app.get_paused(), "{}", app.get_notice());
    assert_eq!(app.get_panel(), 10);
    assert_eq!(app.get_xr_history()[0].frame, 0);
    assert_eq!(app.get_xr_history().len(), 1);
    assert!(
        app.get_xr_inspection().contains("angle = 35"),
        "{}",
        app.get_xr_inspection()
    );
    assert!(app.get_xr_inspection().contains("next = 37"));
    assert!(app.get_xr_inspection().contains("#0"));
    assert!(!app.get_xr_active_edge().is_empty());
    assert!(app.get_xr_inspection().contains("Appearance.yaw ← 37"));
    assert_eq!(
        app.get_points().iter().map(|o| o.yaw).collect::<Vec<_>>(),
        [12., 37.]
    );
    app.invoke_action("step".into());
    assert!(app.get_paused() && app.get_xr_hit());
    assert_eq!(
        app.get_points().iter().map(|o| o.yaw).collect::<Vec<_>>(),
        [14., 39.]
    );
    app.invoke_action("xr-debug".into());
    assert!(!app.get_xr_debug());
    app.invoke_action("pause".into());
    app.invoke_action("tick".into());
    assert!(app.get_xr_debug() && app.get_paused());
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_debug_controls_attach_during_play_and_preserve_other_windows()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("bp-session")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    let (mut stale, _other) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("play");
    assert!(ui.component().get_playing());
    ui.click("xr-debugger");
    assert!(ui.component().get_xr_debug());
    ui.click("xr-show-fields");
    field(&mut ui, 0, "xr-watch");
    assert!(ui.component().get_xr_fields()[0].watching);
    ui.click("xr-hide-fields");
    field(&mut ui, 1, "xr-line");
    assert_eq!(ui.component().get_xr_break_count(), 1);
    ui.update(|app| app.invoke_action("tick".into()));
    assert!(ui.component().get_paused());
    assert_eq!(ui.component().get_xr_history().len(), 1);
    assert_eq!(ui.component().get_xr_watch_count(), 1);
    ui.click("xr-clear-breaks");
    ui.click("step-one");
    assert_eq!(ui.component().get_xr_history().len(), 2);
    field(&mut ui, 0, "xr-bar-hit");
    assert_eq!(ui.component().get_xr_sample_name(), "Frame 1   /   tick");
    field(&mut ui, 0, "xr-stop-hit");
    assert_eq!(ui.component().get_xr_key(), 0);
    ui.click("xr-latest");
    assert_eq!(ui.component().get_xr_sample_name(), "Frame 2   /   tick");
    stale.invoke_action("xr-open".into());
    stale.invoke_send("xr-select".into(), 1., 0., 30., 0.);
    assert!(
        stale.get_failed() && stale.get_notice().contains("another window"),
        "{}",
        stale.get_notice()
    );
    assert_eq!(stale.get_xr_cards()[1].x, 252);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_source_navigation_uses_utf8_offsets_and_the_innermost_statement()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("bp-locate")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    let text = studio::logic::source::EXAMPLE.replace("if hp", "// 示例: 分支选择\n        if hp");
    app.set_xr_buffer(text.clone());
    app.invoke_action("xr-apply".into());
    let byte = text.find("125").unwrap();
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("xr-text-tab");
    ui.click("xr-editor");
    ui.edit_focused(xrack_testing::EditAction::ReplaceRange {
        start: byte as i64,
        end: (byte + 3) as i64,
        text: "135",
    });
    assert!(ui.component().get_xr_buffer().contains("135"));
    ui.click("xr-source-locate");
    assert!(ui.component().get_failed());
    ui.click("xr-commit");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-source-locate");
    assert_eq!(
        ui.component().get_xr_key(),
        3,
        "{}",
        ui.component().get_notice()
    );
    let target = text.find("100);").unwrap();
    ui.update(|app| app.invoke_send("xr-locate".into(), target as f64, 0., 0., 0.));
    assert_eq!(ui.component().get_xr_key(), 4);
    ui.update(|app| {
        app.invoke_send(
            "xr-locate".into(),
            (text.find('示').unwrap() + 1) as f64,
            0.,
            0.,
            0.,
        )
    });
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_xr_key(), 4);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_project_stops_are_local_to_the_editor() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("debug-project-{}", std::process::id()));
    projects::create(&dir, "patrol")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    app.invoke_send("xr-line".into(), 3., 0., 0., 0.);
    assert!(app.get_xr_marked(), "{}", app.get_notice());
    drop((scope, app));
    assert!(dir.join(".xrack-recovery.layout").is_file());
    let (mut editor, _scope) = studio::open_project(&dir, false)?;
    let (mut player, _player_scope) = studio::open_project(&dir, true)?;
    editor.invoke_action("play".into());
    for _ in 0..50 {
        player.invoke_action("tick".into());
        editor.invoke_action("tick".into());
    }
    assert!(editor.get_paused() && editor.get_xr_hit());
    assert!(!player.get_paused());
    assert!(player.get_xr_history().is_empty());
    assert_eq!(
        editor.get_points()[0].size_factor,
        player.get_points()[0].size_factor
    );
    player.invoke_action("tick".into());
    assert_ne!(editor.get_points()[0].yaw, player.get_points()[0].yaw);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn authoring_prefab_review_resolves_individual_fields_and_preserves_undo()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("review-prefab-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.emit_commit_transform(1, "yaw".into(), "15".into());
    app.invoke_action("prefab".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.emit_commit_transform(1, "yaw".into(), "90".into());
    app.emit_commit_transform(1, "scale".into(), "150".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("compare-prefab");
    assert_eq!(
        ui.component().get_review_mode(),
        1,
        "{}",
        ui.component().get_notice()
    );
    let rows = ui.component().get_review_rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(ui.component().get_review_options().len(), 3);
    let index = rows
        .iter()
        .position(|r| r.detail == "Appearance.yaw")
        .unwrap();
    assert_eq!(rows[index].before, "15");
    assert_eq!(rows[index].after, "90");
    field(&mut ui, index, "full-change");
    assert!(ui.component().get_review_detail());
    assert_eq!(ui.component().get_review_before(), "15");
    assert_eq!(ui.component().get_review_after(), "90");
    ui.click("back-to-diffs");
    field(&mut ui, index, "promote-one");
    assert_eq!(
        ui.component().get_review_rows().len(),
        1,
        "{}",
        ui.component().get_notice()
    );
    field(&mut ui, 0, "reset-one");
    assert!(ui.component().get_review_rows().is_empty());
    assert_eq!(ui.component().get_points()[0].yaw, 90.);
    assert_eq!(ui.component().get_points()[0].size_factor, 1.);
    field(&mut ui, 1, "review-pick");
    assert_eq!(ui.component().get_review_mode(), 0);
    assert_eq!(ui.component().get_focus_id(), 2);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].size_factor, 1.5);
    ui.click("undo");
    ui.click("compare-prefab");
    assert_eq!(ui.component().get_review_rows().len(), 2);
    Ok(())
}

#[test]
fn authoring_arrangement_preview_is_non_destructive_and_single_step()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("review-position-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("multi".into());
    for id in [2, 4, 5] {
        app.invoke_send("select".into(), id as f64, 0., 0., 0.);
    }
    assert_eq!(app.get_selected_count(), 4);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let first = ui.component().get_points();
    ui.click("arrange-group");
    ui.click("align-x");
    assert_eq!(ui.component().get_review_mode(), 2);
    assert!(
        ui.component().get_review_ready(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_review_rows().len(), 4);
    assert_eq!(ui.component().get_points(), first);
    ui.click("review-commit");
    let next = ui.component().get_points();
    assert_eq!(next[0].x, first[4].x);
    assert_eq!(next[3].x, first[4].x);
    assert!(((next[1].x - next[0].x) - (first[1].x - first[0].x)).abs() < 1e-6);
    ui.click("undo");
    assert_eq!(ui.component().get_points(), first);
    ui.click("arrange-group");
    ui.update(|app| app.set_review_param("10000".into()));
    ui.click("local-x");
    assert!(ui.component().get_failed() && !ui.component().get_review_ready());
    assert_eq!(ui.component().get_points(), first);
    ui.click("spread-x");
    ui.update(|app| app.set_review_param("20".into()));
    ui.click("review-commit");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_points(), first);
    Ok(())
}

#[test]
fn authoring_replace_previews_parked_models_before_committing_and_preserves_per_scene_history()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("review-model-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (app, _scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    ui.click("view-references");
    assert_eq!(ui.component().get_content_title(), "beacon.obj");
    field(&mut ui, 0, "dependency-hit");
    assert_eq!(
        ui.component().get_dependency_slot(),
        0,
        "{}",
        ui.component().get_notice()
    );
    assert!(
        ui.component()
            .get_dependents()
            .iter()
            .any(|v| v.name == "beacon.obj" && v.count == 4)
    );
    field(&mut ui, 0, "dependent-hit");
    assert_eq!(ui.component().get_dependency_slot(), -1);
    assert_eq!(ui.component().get_usage_rows().len(), 4);
    ui.click("replace-mesh");
    assert_eq!(ui.component().get_review_mode(), 3);
    assert_eq!(ui.component().get_review_options()[0].label, "prism.gltf");
    field(&mut ui, 0, "review-pick");
    assert_eq!(
        ui.component().get_review_rows().len(),
        1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("review-scope");
    assert!(!ui.component().get_review_ready());
    field(&mut ui, 0, "review-pick");
    let rows = ui.component().get_review_rows();
    assert!(rows.iter().any(|r| r.title == "arena") && rows.iter().any(|r| r.title == "scene"));
    assert!(!ui.component().get_dirty());
    ui.click("review-commit");
    assert_eq!(ui.component().get_review_mode(), 0);
    assert_eq!(
        ui.component().get_unsaved(),
        2,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_use_count(), 0);
    ui.click("close-drawer");
    ui.click("undo");
    assert_eq!(ui.component().get_unsaved(), 1);
    ui.click("all-save");
    drop(ui);
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_open_drawer();
    assert!(app.get_use_count() > 0);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_open_drawer();
    assert_eq!(app.get_use_count(), 0);
    assert!(dir.join("assets/beacon.obj").exists());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn authoring_blueprint_extracts_typed_functions_and_finds_nested_nodes()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("functions")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    app.invoke_send("xr-select".into(), 1., 0., 0., 0.);
    app.set_xr_function("angle-for".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("xr-show-fields");
    ui.click("xr-functions-tab");
    ui.click("xr-extract");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        ui.component().get_xr_source(),
        include_str!("samples/functions.xr")
    );
    ui.click("xr-run");
    assert!(
        ui.component().get_xr_result().contains("Rotation 48°"),
        "{}",
        ui.component().get_xr_result()
    );
    let mut native = functions_ui::ActorLogic::new();
    let yaw = std::rc::Rc::new(std::cell::Cell::new(0));
    let target = yaw.clone();
    let _connection = native.pose().connect(move |(v, _)| target.set(*v));
    native.invoke_tick(24, 45);
    assert_eq!(yaw.get(), 48);
    ui.click("xr-show-fields");
    assert_eq!(ui.component().get_xr_fields().len(), 1);
    field(&mut ui, 0, "xr-use-function");
    let two = ui.component().get_xr_source();
    assert_eq!(two.matches("root.angle-for(").count(), 2);
    ui.click("xr-show-fields");
    field(&mut ui, 0, "xr-edit-function");
    assert_eq!(ui.component().get_xr_expression(), "frame * 2 % 360");
    ui.update(|app| app.set_xr_expression("root.angle-for(frame)".into()));
    ui.click("xr-update-function");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_xr_source(), two);
    ui.update(|app| app.set_xr_expression("frame * 3".into()));
    ui.click("xr-update-function");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-nodes-tab");
    ui.click("xr-search");
    ui.fill_focused("125");
    assert_eq!(ui.component().get_xr_fields().len(), 1);
    field(&mut ui, 0, "xr-find-node");
    assert_eq!(ui.component().get_xr_key(), 4);
    ui.click("xr-run");
    assert!(ui.component().get_xr_result().contains("Rotation 72°"));
    ui.click("undo");
    assert_eq!(ui.component().get_xr_source(), two);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn authoring_extract_uses_compiler_types_for_local_dependencies_and_rejects_unsafe_source()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("locals")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    let source = studio::logic::source::EXAMPLE.replace(
        "if hp < 50",
        "let low = hp < 50;\n        let alert = low && angle > 5;\n        if alert",
    );
    app.set_xr_buffer(source.clone());
    app.invoke_action("xr-apply".into());
    app.invoke_send("xr-select".into(), 3., 0., 0., 0.);
    app.set_xr_function("alert-when".into());
    app.invoke_action("xr-extract".into());
    let text = app.get_xr_source();
    assert!(
        text.contains("private pure function alert-when(low: bool, angle: int) -> bool"),
        "{} / {text}",
        app.get_notice()
    );
    app.invoke_action("xr-preview".into());
    assert!(app.get_xr_result().contains("125%"));
    app.set_xr_buffer(text.replace("low && angle > 5", "root.alert-when(low, angle)"));
    app.invoke_action("xr-apply".into());
    assert!(app.get_failed());
    assert_eq!(app.get_xr_source(), text);
    app.set_xr_buffer(text.clone());
    app.invoke_action("save".into());
    let (mut reopened, _scope) = studio::open(&file, &[])?;
    reopened.invoke_action("play".into());
    assert!(reopened.get_playing(), "{}", reopened.get_notice());
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn authoring_uses_nested_instances_from_the_scene_hierarchy()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("author-nested-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    for id in [2., 1.] {
        app.invoke_send("select".into(), id, 0., 0., 0.);
        app.invoke_action("prefab".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    app.invoke_action("review-prefab".into());
    assert!(app.get_review_summary().contains("Nested 1"));
    app.invoke_action("review-close".into());
    app.invoke_action("save".into());
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let members = map.instantiate(1, [450, 315])?;
    assert_eq!(members.len(), 2);
    assert_eq!(map.scene.instances().len(), 4);
    let child = map.scene.instances().last().unwrap().members()[0];
    assert_eq!(map.scene.parent_id(child), Some(members[0]));
    assert_eq!(map.scene.parent(child).unwrap().prefab(), 0);
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn workbench_prefab_isolation_and_variant_creation_restore_the_view_and_history()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("work-variant-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("prefab".into());
    app.emit_commit_transform(1, "yaw".into(), "45".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let total = ui.component().get_points().len();
    ui.click("work-launch");
    assert_eq!(ui.component().get_work_mode(), 1);
    ui.click("work-prefabs");
    assert_eq!(ui.component().get_work_rows().len(), 3);
    ui.click("variant-name");
    ui.fill_focused("Winter");
    ui.click("create-variant");
    assert!(
        ui.component().get_work_data().variant,
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_work_data().stats.contains("Winter"));
    ui.click("work-solo");
    assert!(ui.component().get_prefab_mode());
    assert_eq!(ui.component().get_points().len(), 3);
    ui.click("exit-prefab");
    assert_eq!(ui.component().get_points().len(), total);
    ui.click("undo");
    ui.click("work-launch");
    ui.click("work-prefabs");
    assert!(!ui.component().get_work_data().variant);
    ui.click("work-close");
    ui.click("redo");
    ui.click("work-launch");
    ui.click("work-prefabs");
    ui.click("work-base");
    ui.click("work-close");
    assert_eq!(ui.component().get_points()[0].yaw, 0.);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].yaw, 45.);
    Ok(())
}

#[test]
fn workbench_cross_actor_reads_are_typed_retargetable_and_aot_compatible()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-links-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    app.set_xr_palette(true);
    app.invoke_xr_category(5);
    let rows = app.get_xr_fields();
    let row = rows
        .iter()
        .find(|r| r.owner == "Skill.target → Appearance" && r.path == "yaw")
        .expect("linked target");
    assert!(!row.writable);
    app.invoke_send("xr-write".into(), row.slot as f64, 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_send("xr-read".into(), row.slot as f64, 0., 0., 0.);
    assert!(
        app.get_xr_source().contains("root.linked-read-int("),
        "{}",
        app.get_notice()
    );
    let source = include_str!("samples/linked.xr");
    app.set_xr_buffer(source.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("xr-preview".into());
    assert!(
        app.get_xr_result()
            .contains("Skill.target → Appearance.yaw = -28"),
        "{}",
        app.get_xr_result()
    );
    let yaw = std::rc::Rc::new(std::cell::Cell::new(0));
    let out = yaw.clone();
    let mut native = linked_ui::ActorLogic::new();
    native.on_linked_read_int(|owner, path, target, field| {
        assert_eq!(
            (
                owner.as_str(),
                path.as_str(),
                target.as_str(),
                field.as_str()
            ),
            ("Skill", "target", "Appearance", "yaw")
        );
        -28
    });
    let _connection = native.pose().connect(move |(v, _)| out.set(*v));
    native.invoke_tick(0, 100);
    for invalid in [
        source.replace("\"target\"", "\"cost\""),
        source.replace("\"yaw\"", "\"missing\""),
        source.replace("linked-read-int", "linked-write-int"),
    ] {
        app.set_xr_buffer(invalid);
        app.invoke_action("xr-apply".into());
        assert!(app.get_failed());
        assert_eq!(app.get_xr_source(), source);
    }
    app.set_xr_buffer(source.into());
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, yaw.get() as f64);
    app.invoke_action("stop".into());
    let path = dir.join("arena.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut data = map.scene.components(1).unwrap().clone();
    data.get_mut("Skill")
        .unwrap()
        .insert("target".into(), "3".into());
    map.set_components(1, data)?;
    std::fs::write(&path, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert_eq!(app.get_points()[0].yaw, 35., "{}", app.get_notice());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_curve_scrubbing_and_animator_assignments_are_undoable()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-clip-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-clips");
    let data = ui.component().get_work_data();
    assert_eq!(data.clip, "Idle");
    assert!(data.duration > 1. && !data.curve.is_empty());
    let r = ui.bounds("seek-clip");
    drag(
        &mut ui,
        [r.x + 5., r.y + 10.],
        [r.x + r.width * 0.5, r.y + 10.],
    )?;
    assert!((ui.component().get_work_seconds() - data.duration * 0.5).abs() < 0.05);
    ui.click("clip-step");
    assert!(ui.component().get_work_seconds() > data.duration * 0.5);
    ui.update(|a| a.invoke_send("wb-pick".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_work_data().clip, "Travel");
    ui.update(|a| a.invoke_send("wb-bind".into(), 0., 0., 0., 0.));
    assert!(
        ui.component()
            .get_work_data()
            .binding
            .contains("Idle  Travel")
    );
    ui.click("work-close");
    ui.click("undo");
    ui.click("work-launch");
    ui.click("work-clips");
    assert!(
        ui.component()
            .get_work_data()
            .binding
            .contains("Idle  Idle")
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_joint_validation_playback_and_restore_use_stable_references()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-physics-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let file = dir.join("level.xrscene");
    let mut map = xrack_game::map::WorldMap::new([32, 20], [32, 32])?;
    let mover = map.place("mover", [480, 320])?;
    let anchor = map.place("anchor", [530, 320])?;
    for id in [mover, anchor] {
        map.set_components(
            id,
            [
                ("Motion".into(), [("height".into(), "4".into())].into()),
                (
                    "Collider".into(),
                    [
                        ("$version".into(), "2".into()),
                        ("radius".into(), "40".into()),
                    ]
                    .into(),
                ),
            ]
            .into(),
        )?;
    }
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), mover as f64, 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-bodies");
    assert_eq!(ui.component().get_work_rows().len(), 2);
    ui.update(|app| app.invoke_send("wb-pick".into(), 1., 0., 0., 0.));
    ui.click("body-box");
    ui.click("body-radius-up");
    ui.click("bounce-up");
    ui.click("apply-body");
    assert!(
        ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("use-gravity");
    ui.click("apply-body");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    assert_eq!(ui.component().get_points()[0].collider_size, 1.);
    let tip = |app: &Studio| {
        let axis = &app.get_axes()[0];
        [
            (240. + app.get_axis_x() + axis.dx) as f32,
            (130. + app.get_axis_y() + axis.dy) as f32,
        ]
    };
    let from = tip(ui.component());
    let at = ui.component().get_axis_x();
    assert!(!ui.component().get_joint_path().is_empty());
    drag(&mut ui, from, [from[0] + 38., from[1]])?;
    let shifted = ui.component().get_axis_x();
    assert!((shifted - at).abs() > 1., "{}", ui.component().get_notice());
    ui.click("undo");
    assert_eq!(ui.component().get_axis_x(), at);
    ui.click("redo");
    assert_eq!(ui.component().get_axis_x(), shifted);
    ui.click("save");
    let loaded = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let data = loaded.scene.components(mover).unwrap();
    assert_eq!(data["JointLink"]["target"], anchor.to_string());
    assert_ne!(data["JointLink"]["anchor_x"], "0");
    assert_eq!(data["Collider"]["shape"], "box");
    assert_eq!(data["Motion"]["gravity"], "true");
    ui.click("play");
    let start = ui.component().get_points()[0].base_y;
    ui.update(|app| {
        for _ in 0..40 {
            app.invoke_action("step".into());
            assert!(!app.get_failed(), "{}", app.get_notice());
        }
    });
    assert!((ui.component().get_points()[0].base_y - start).abs() < 0.05);
    ui.click("save-game");
    ui.click("restore-game");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("stop");
    ui.click("work-launch");
    ui.click("work-bodies");
    ui.click("ball-link");
    ui.click("apply-body");
    ui.click("work-close");
    ui.click("play");
    ui.click("step-one");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_relink_stages_valid_mesh_and_preserves_both_old_source_and_manifest_on_failure()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-source-{}", std::process::id()));
    let project = dir.join("work.xrgame");
    std::fs::create_dir(&dir)?;
    projects::create(&project, "patrol")?;
    let file = project.join("assets.json");
    let before = std::fs::read(&file)?;
    let (mut app, scope) = studio::open_project(&project, false)?;
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    assert_eq!(app.get_work_data().inputs, 2);
    assert_eq!(app.get_work_lines().len(), 3);
    let mesh = dir.join("replacement.obj");
    app.set_work_text(mesh.to_string_lossy().into_owned());
    app.invoke_action("wb-relink".into());
    assert!(app.get_failed());
    assert_eq!(app.get_unsaved(), 0);
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    app.invoke_action("wb-relink".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_work_data().title, "beacon.obj");
    assert_eq!(app.get_work_data().inputs, 1);
    assert_eq!(std::fs::read(&file)?, before);
    app.invoke_action("wb-close".into());
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(project.join("assets/beacon.obj").is_file());
    drop((app, scope));
    std::fs::remove_file(mesh)?;
    let (mut app, _scope) = studio::open_project(&project, false)?;
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    assert!(app.get_work_data().info.ends_with("replacement.obj"));
    app.invoke_action("wb-references".into());
    assert_eq!(app.get_usage_rows().len(), 2);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_binding_updates_the_active_motion_graph_and_base_clip_in_one_edit()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Reflect;
    use xrack_game::{
        animation::Pose,
        graph::{MotionGraph, NodeKind},
    };
    let dir = std::env::temp_dir().join(format!("work-graph-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("animation-view".into());
    app.invoke_action("graph-open".into());
    app.invoke_action("graph-enable".into());
    assert!(app.get_graph_attached(), "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-bind".into(), 0., 0., 0., 0.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-close".into());
    app.invoke_action("save".into());
    let data = xrack_game::map::WorldMap::from_scene(&std::fs::read(dir.join("arena.xrscene"))?)?;
    let actor = data.scene.components(1).unwrap();
    assert_eq!(actor["Animator"]["idle"], "Travel");
    let graph = MotionGraph::from_fields(&actor["MotionGraph"])?;
    assert!(
        graph
            .graph
            .nodes
            .iter()
            .any(|n| matches!(&n.kind,NodeKind::State{pose:Pose::Idle,clip,..} if clip=="Travel"))
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_edits_bone_pose_and_keeps_independent_document_cursors()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-bones-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-clips");
    let before = ui.component().get_work_data();
    assert!(before.rig.contains("Joint"), "{}", before.rig);
    assert_eq!(ui.component().get_work_bones().len(), 6);
    let [left, right] = ["Left", "Right"].map(|name| {
        ui.component()
            .get_work_bones()
            .iter()
            .position(|m| m.label == name)
            .unwrap()
    });
    let handles = [left, right].map(|i| {
        ui.layout_at(&element_path(&ui, i, "bone-pick"))
            .unwrap()
            .bounds
    });
    assert!(
        handles[0].x < handles[1].x && (handles[0].y - handles[1].y).abs() < 30.,
        "{handles:?}"
    );
    field(&mut ui, right, "bone-pick");
    assert!(ui.component().get_work_bones()[right].selected);
    field(&mut ui, left, "bone-pick");
    assert!(ui.component().get_work_bones()[left].selected);
    ui.click("layer-tools-toggle");
    ui.click("layer-add");
    assert_eq!(
        ui.component().get_work_data().layer_count,
        1,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_work_data().layer_mode, "additive");
    ui.click("layer-minus");
    ui.click("layer-mix");
    assert_eq!(ui.component().get_work_data().layer_weight, 90);
    assert_eq!(ui.component().get_work_data().layer_mode, "blend");
    ui.click("layer-remove");
    assert_eq!(ui.component().get_work_data().layer_count, 0);
    ui.click("clip-undo");
    assert_eq!(ui.component().get_work_data().layer_weight, 90);
    ui.click("clip-redo");
    ui.click("layer-tools-toggle");
    let track = ui
        .component()
        .get_work_lines()
        .iter()
        .find(|r| r.label.contains("Left"))
        .unwrap()
        .key;
    ui.update(|a| {
        a.invoke_send("wb-channel".into(), track as f64, 0., 0., 0.);
        a.invoke_send("wb-axis".into(), 2., 0., 0., 0.);
        a.set_work_seconds(0.2);
        a.set_work_yaw(1.3);
        a.set_work_text("NaN".into());
    });
    ui.click("insert-key");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_work_data().model, before.model);
    ui.update(|a| a.set_work_text("0.85".into()));
    ui.click("insert-key");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let edited = ui.component().get_work_data().model;
    let bone = |m: &xrack_runtime::scene3d::MeshAsset3D| m.animation_node("Idle", 0.2, "Left");
    assert!(bone(&edited).valid());
    assert_ne!(bone(&edited), bone(&before.model));
    assert_eq!(
        bone(&ui.component().get_points()[1].model),
        bone(&before.model)
    );
    ui.click("work-materials");
    assert_eq!(ui.component().get_work_tabs().len(), 2);
    field(&mut ui, 0, "focus-doc");
    assert_eq!(ui.component().get_work_mode(), 5);
    assert_eq!(ui.component().get_work_seconds(), 0.2);
    assert_eq!(ui.component().get_work_yaw(), 1.3);
    assert_eq!(ui.component().get_work_data().axis, 2);
    assert!(ui.component().get_work_lines()[track as usize].chosen);
    field(&mut ui, 1, "drop-doc");
    assert_eq!(ui.component().get_work_tabs().len(), 1);
    ui.click("next-key");
    assert!(ui.component().get_work_seconds() > 0.2);
    ui.click("prev-key");
    ui.click("remove-pose-key");
    ui.click("clip-undo");
    assert_eq!(bone(&ui.component().get_work_data().model), bone(&edited));
    ui.click("clip-redo");
    assert_eq!(
        bone(&ui.component().get_work_data().model),
        bone(&before.model)
    );
    ui.click("work-close");
    ui.click("undo");
    assert_eq!(bone(&ui.component().get_points()[0].model), bone(&edited));
    ui.click("save");
    let (mut reopened, _scope) = studio::open_project(&dir, false)?;
    reopened.invoke_action("play".into());
    assert!(reopened.get_playing(), "{}", reopened.get_notice());
    assert_eq!(bone(&reopened.get_points()[0].model), bone(&edited));
    reopened.invoke_action("stop".into());
    reopened.invoke_send("select".into(), 1., 0., 0., 0.);
    reopened.invoke_open_workbench();
    reopened.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    reopened.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    let static_mesh = dir.join("static.obj");
    std::fs::write(&static_mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    reopened.set_work_text(static_mesh.to_string_lossy().into_owned());
    reopened.invoke_action("wb-relink".into());
    assert!(reopened.get_failed());
    reopened.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    assert_eq!(bone(&reopened.get_work_data().model), bone(&edited));
    reopened.invoke_action("wb-key-reset".into());
    assert_eq!(bone(&reopened.get_work_data().model), bone(&before.model));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_routed_methods_and_events_use_typed_targets_and_shared_drafts()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    let dir = std::env::temp_dir().join(format!("xr-routes-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    for (mode, path, action) in [
        (1, "via-skill-target-turn-by", "xr-call"),
        (2, "via-skill-target-ready", "xr-subscribe"),
    ] {
        app.set_xr_palette(true);
        app.invoke_xr_category(mode);
        let slot = app
            .get_xr_fields()
            .iter()
            .find(|r| r.path == path && r.owner == "Skill.target → Appearance")
            .unwrap()
            .slot;
        app.invoke_send(action.into(), slot as f64, 0., 0., 0.);
        assert!(!app.get_failed(), "{}", app.get_notice());
        assert!(app.get_xr_source().contains(path));
        let title = if mode == 1 {
            "→  turn-by"
        } else {
            "←  ready"
        };
        assert!(app.get_xr_cards().iter().any(|card| card.title == title));
    }
    let source = include_str!("samples/routed.xr");
    app.set_xr_buffer(source.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for bad in [
        source.replace("skill-target", "skill-cost"),
        source.replace("degrees: int", "degrees: bool"),
        source.replace("via-skill-target-ready", "via-skill-missing-ready"),
    ] {
        app.set_xr_buffer(bad);
        app.invoke_action("xr-apply".into());
        assert!(app.get_failed());
        assert_eq!(app.get_xr_source(), source);
    }
    app.set_xr_buffer(source.into());
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    let mut native = routed_ui::ActorLogic::new();
    let heading = Rc::new(Cell::new(-28i64));
    let v = heading.clone();
    native.on_via_skill_target_turn_by(move |n| {
        v.set((v.get() + n).rem_euclid(360));
        v.get()
    });
    let pitch = Rc::new(Cell::new(0i64));
    let p = pitch.clone();
    let _slot = native.tilt().connect(move |(v, _)| p.set(*v));
    native.invoke_tick(0, 100);
    native.emit_via_skill_target_ready(2);
    assert_eq!(pitch.get(), 2);
    assert_eq!(app.get_points()[0].pitch, 2.);
    assert_eq!(app.get_points()[0].yaw, heading.get() as f64);
    assert_eq!(app.get_points()[1].yaw, heading.get() as f64);
    app.invoke_action("stop".into());
    assert_eq!(app.get_points()[1].yaw, -28.);
    let file = dir.join("arena.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    // The same receiver is also edited by #2 in its own tick.
    let mut second = map.scene.components(2).unwrap().clone();
    second.insert(
        "XRack".into(),
        [("source".into(), include_str!("samples/events.xr").into())].into(),
    );
    map.set_components(2, second)?;
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert_eq!(app.get_points()[1].yaw, 334., "{}", app.get_notice());
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[1].yaw, 336., "{}", app.get_notice());
    // Retarget a caller without rewriting its aliases. The second actor
    // fails after the first has mutated #3. Neither draft may be published.
    let mut caller = map.scene.components(1).unwrap().clone();
    caller
        .get_mut("Skill")
        .unwrap()
        .insert("target".into(), "3".into());
    map.set_components(1, caller)?;
    let mut failing = map.scene.components(2).unwrap().clone();
    failing.get_mut("XRack").unwrap().insert(
        "source".into(),
        include_str!("samples/events.xr").replace(
            "let angle = root.turn-by(1);",
            "let angle = root.turn-by(1); if frame == 1 { root.resize(9999); } else { root.resize(100); }",
        ),
    );
    map.set_components(2, failing)?;
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert_eq!(app.get_points()[0].pitch, 3., "{}", app.get_notice());
    assert_eq!(app.get_points()[2].yaw, 36.);
    app.invoke_action("step".into());
    assert!(app.get_failed() && app.get_paused(), "{}", app.get_notice());
    assert_eq!(app.get_points()[2].yaw, 36.);
    assert_eq!(app.get_points()[1].yaw, 333.);
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[2].yaw, 37.);
    assert_eq!(app.get_points()[1].yaw, 334.);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_fk_ik_drag_authors_missing_track_once_and_restores_pose()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-rig-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.31);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let bone =
        |app: &Studio, name: &str| app.get_work_data().model.animation_node("Idle", 0.31, name);
    let before = bone(ui.component(), "Left tip");
    assert!(before.valid());
    let initial = ui.component().get_work_lines().len();
    let tip = ui
        .component()
        .get_work_bones()
        .iter()
        .position(|m| m.label == "Left tip")
        .unwrap();
    field(&mut ui, 0, "bone-pick");
    ui.click("rig-fk");
    let r = ui.bounds("work-orbit");
    let start = [r.x + 122., r.y + 195.];
    drag(&mut ui, start, [start[0] + 27., start[1]])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let fk = bone(ui.component(), "Left tip");
    assert_ne!(before.origin, fk.origin);
    ui.click("clip-undo");
    assert_eq!(bone(ui.component(), "Left tip"), before);
    field(&mut ui, tip, "bone-pick");
    assert_eq!(ui.component().get_work_data().joint, "Left tip");
    ui.click("rig-ik");
    drag(&mut ui, start, [r.x + r.width + 17., start[1]])?;
    assert_eq!(bone(ui.component(), "Left tip"), before);
    assert!(!ui.component().get_dirty());
    let parent = bone(ui.component(), "Left");
    field(&mut ui, 0, "bone-pick");
    assert_eq!(ui.component().get_work_data().joint, "Left");
    let hit = ui
        .layout_at(&element_path(&ui, tip, "bone-pick"))
        .unwrap()
        .bounds;
    let start = [hit.x + 8., hit.y + 8.];
    drag(&mut ui, start, [start[0] + 15., start[1] + 5.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_work_data().joint, "Left tip");
    let after = bone(ui.component(), "Left tip");
    assert_eq!(
        ui.component().get_work_lines().len(),
        initial + 1,
        "{} / {} / {} / hit {hit:?}",
        ui.component().get_command(),
        ui.component().get_notice(),
        ui.component().get_work_data().joint
    );
    assert_ne!(after.origin, before.origin);
    let data = ui.component().get_work_data();
    let v = ui.component().get_work_yaw();
    let (s, c) = v.sin_cos();
    let k = data.k * 296. / 3.5;
    let (x, y, z) = (
        after.origin.x - before.origin.x,
        after.origin.y - before.origin.y,
        after.origin.z - before.origin.z,
    );
    assert!(
        ((x * c - z * s) * k - 15.).abs() < 0.2,
        "{before:?} {after:?}"
    );
    assert!(((5. * y - 1.9 * (s * x + c * z)) / 28.61_f64.sqrt() * k + 5.).abs() < 0.2);
    assert_eq!(parent.origin, bone(ui.component(), "Left").origin);
    ui.click("clip-undo");
    assert_eq!(bone(ui.component(), "Left tip"), before);
    assert_eq!(ui.component().get_work_lines().len(), initial);
    ui.click("clip-redo");
    assert_eq!(bone(ui.component(), "Left tip"), after);
    ui.click("work-close");
    ui.click("save");
    let (mut next, _scope) = studio::open_project(&dir, false)?;
    next.invoke_action("play".into());
    assert!(next.get_playing(), "{}", next.get_notice());
    assert_eq!(
        next.get_points()[0]
            .model
            .animation_node("Idle", 0.31, "Left tip"),
        after
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_blend_pad_drives_preview_history_and_live_pose()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-space-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("work-launch");
    ui.click("work-clips");
    ui.click("open-space");
    assert_eq!(ui.component().get_work_mode(), 7);
    ui.update(|app| {
        app.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.);
        app.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
    });
    let r = ui.bounds("space-pad");
    drag(&mut ui, [r.x + 130., r.y + 114.], [r.x + 155., r.y + 64.])?;
    let p = ui.component().get_work_data().mix;
    assert_eq!((p.x, p.y), (0.25, 0.5));
    assert_eq!(p.side, "Cast");
    assert_eq!(p.vertical, "Travel");
    assert_eq!((p.side_weight, p.vertical_weight), (0.5, 0.5));
    assert!(!ui.component().get_dirty());
    ui.click("space-drive");
    ui.click("apply-space");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    ui.click("redo");
    ui.click("save");
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    app.invoke_action("step".into());
    let m = &app.get_points()[0];
    assert_eq!(m.target_clip, "Cast");
    assert_eq!(m.mix.vertical, "Travel");
    assert_eq!(m.blend, 0.5);
    assert!(m.mix.vertical_time > 0.);
    assert!((m.target_time / p.side_length - m.mix.vertical_time / p.vertical_length).abs() < 1e-7);
    app.invoke_action("stop".into());
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-space-remove".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_shared_blueprints_validate_all_instances_and_fork()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-reuse-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("xr-library-toggle");
    ui.update(|a| a.set_xr_component_name("Spin".into()));
    ui.click("share-logic");
    assert_eq!(
        ui.component().get_xr_shared(),
        "Spin",
        "{}",
        ui.component().get_notice()
    );
    let original = ui.component().get_xr_source();
    let choose = |a: &mut Studio, id: f64| {
        a.invoke_action("close-panel".into());
        a.invoke_send("select".into(), id, 0., 0., 0.);
        a.invoke_action("xr-open".into());
    };
    ui.update(|a| choose(a, 4.));
    ui.click("xr-library-toggle");
    ui.click("mount-logic");
    assert_eq!(
        ui.component().get_xr_library()[0].count,
        2,
        "{}",
        ui.component().get_notice()
    );
    let mut app = ui.component().as_weak().upgrade().unwrap();
    choose(&mut app, 1.);
    app.set_xr_buffer(include_str!("samples/routed.xr").into());
    app.invoke_action("xr-apply".into());
    assert!(
        app.get_failed() && app.get_notice().contains("#4"),
        "{}",
        app.get_notice()
    );
    assert_eq!(app.get_xr_source(), original);
    let shared = include_str!("samples/events.xr");
    app.set_xr_buffer(shared.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    choose(&mut app, 4.);
    assert_eq!(app.get_xr_source(), shared);
    app.invoke_action("undo".into());
    assert_eq!(app.get_xr_source(), original);
    app.invoke_action("redo".into());
    assert_eq!(app.get_xr_source(), shared);
    app.invoke_action("save".into());
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    choose(&mut app, 4.);
    assert_eq!(app.get_xr_shared(), "Spin");
    app.invoke_action("xr-unique".into());
    assert_eq!(app.get_xr_shared(), "");
    app.set_xr_buffer(original.clone());
    app.invoke_action("xr-apply".into());
    choose(&mut app, 1.);
    assert_eq!(app.get_xr_source(), shared);
    assert_eq!(app.get_xr_library()[0].count, 1);
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_native_window_edits_mounted_document_and_redocks_to_selection()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-dock-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.23);
    let mut ui = UiDriver::headless(app, Size::new(1560., 960.));
    ui.click("asset-float");
    let windows = ui.component().secondary_windows().unwrap();
    assert_eq!(windows.len(), 1);
    let mut child = UiDriver::headless(windows[0].mount().unwrap(), Size::new(1090., 703.));
    child.click("clip-step");
    assert!((ui.component().get_work_seconds() - 0.23 - 1. / 30.).abs() < 1e-6);
    child.click("insert-key");
    assert!(
        ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    child.click("asset-right");
    assert!(!ui.component().get_work_floating());
    assert_eq!(ui.component().get_work_side(), 2);
    assert!(ui.component().secondary_windows().unwrap().is_empty());
    ui.update(|a| a.invoke_send("select".into(), 2., 0., 0., 0.));
    assert!(ui.component().get_work_data().title.starts_with("#2"));
    assert_eq!(ui.component().get_work_seconds(), 0.);
    ui.update(|a| a.invoke_send("select".into(), 1., 0., 0., 0.));
    assert!((ui.component().get_work_seconds() - 0.23 - 1. / 30.).abs() < 1e-6);
    ui.click("asset-float");
    let registration = ui.component().secondary_windows().unwrap();
    registration[0].closed();
    ui.update(|_| {});
    assert!(!ui.component().get_work_floating());
    assert_eq!(ui.component().get_work_mode(), 5);
    ui.click("asset-float");
    ui.update(|a| a.invoke_action("play".into()));
    assert!(ui.component().get_playing());
    assert!(ui.component().secondary_windows().unwrap().is_empty());
    assert_eq!(ui.component().get_work_mode(), 0);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn production_blueprint_catalog_preserves_instances_across_projects_and_revisions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("asset-library-{}", std::process::id()));
    let export = root.with_extension("copy");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let (mut stale, _other) = studio::open_project(&root, false)?;
    let source = studio::logic::source::EXAMPLE.replace(
        "let angle = frame * 2 % 360;",
        "let speed = 2; let angle = frame * speed % 360;",
    );
    let choose = |a: &mut Studio, id: f64| {
        a.invoke_send("select".into(), id, 0., 0., 0.);
        a.invoke_action("xr-open".into());
        a.invoke_action("xr-bp-open".into());
    };
    choose(&mut app, 1.);
    app.set_xr_buffer(source.clone());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.set_bp_name("Spinner".into());
    app.invoke_action("xr-bp-create".into());
    assert_eq!(app.get_bp_active(), "Spinner", "{}", app.get_notice());
    assert_eq!(app.get_bp_params().len(), 1);
    app.invoke_action("xr-bp-param".into());
    assert_eq!(app.get_bp_key(), "speed");
    app.set_bp_value("4".into());
    app.set_bp_name("Fast".into());
    app.invoke_action("xr-bp-derive".into());
    assert_eq!(app.get_bp_active(), "Fast", "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    app.invoke_send("open-scene".into(), 0., 0., 0., 0.);
    choose(&mut app, 4.);
    app.invoke_action("xr-bp-mount".into());
    assert!(
        app.get_xr_source().contains("let speed = 4;"),
        "{}",
        app.get_notice()
    );
    app.invoke_action("xr-bp-param".into());
    app.set_bp_value("true".into());
    app.invoke_action("xr-bp-override".into());
    assert!(app.get_failed());
    assert!(app.get_xr_source().contains("let speed = 4;"));
    app.set_bp_value("7".into());
    app.invoke_action("xr-bp-override".into());
    assert!(
        app.get_xr_source().contains("let speed = 7;"),
        "{}",
        app.get_notice()
    );
    app.invoke_action("undo".into());
    assert!(app.get_xr_source().contains("let speed = 4;"));
    app.invoke_action("redo".into());
    app.invoke_action("close-panel".into());
    app.invoke_send("open-scene".into(), 1., 0., 0., 0.);
    choose(&mut app, 1.);
    app.invoke_send("xr-bp-select".into(), 1., 0., 0., 0.);
    let first = std::fs::read(root.join("blueprints.json"))?;
    app.set_xr_buffer(studio::logic::source::EXAMPLE.into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("xr-bp-update".into());
    assert!(app.get_failed(), "variant parameter must still exist");
    assert_eq!(first, std::fs::read(root.join("blueprints.json"))?);
    app.set_xr_buffer(source.replace("125", "150"));
    app.invoke_action("xr-apply".into());
    app.invoke_action("xr-bp-update".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    app.invoke_send("open-scene".into(), 0., 0., 0., 0.);
    choose(&mut app, 4.);
    assert!(app.get_xr_source().contains("125"));
    app.invoke_action("xr-bp-pull".into());
    assert!(app.get_xr_source().contains("150"));
    assert!(app.get_xr_source().contains("let speed = 7;"));
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_request_file("export-as".into(), export.to_string_lossy().into_owned());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(export.join("blueprints.json").exists());
    let (mut opened, _scope) = studio::open_project(&export, false)?;
    opened.invoke_send("open-scene".into(), 0., 0., 0., 0.);
    choose(&mut opened, 4.);
    assert_eq!(opened.get_asset_link(), "Fast");
    assert_eq!(opened.get_bp_entries().len(), 2);
    opened.invoke_action("xr-bp-reset".into());
    assert!(opened.get_xr_source().contains("let speed = 4;"));
    opened.invoke_action("xr-bp-fork".into());
    assert_eq!(opened.get_asset_link(), "");
    choose(&mut stale, 1.);
    stale.invoke_action("xr-create".into());
    stale.set_bp_name("Other".into());
    stale.invoke_action("xr-bp-create".into());
    assert!(stale.get_failed());
    std::fs::remove_dir_all(root)?;
    std::fs::remove_dir_all(export)?;
    Ok(())
}

#[test]
fn production_two_pinned_windows_and_vertical_split_restore()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("pin-pair-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1650., 1060.));
    ui.click("pin-asset");
    ui.update(|a| a.invoke_send("select".into(), 2., 0., 0., 0.));
    ui.click("pin-asset");
    let windows = ui.component().secondary_windows().unwrap();
    assert_eq!(windows.len(), 2);
    let mut a = UiDriver::headless(windows[0].mount().unwrap(), Size::new(534., 576.));
    let mut b = UiDriver::headless(windows[1].mount().unwrap(), Size::new(534., 576.));
    a.click("pin-next");
    assert_eq!(ui.component().get_view_a().clip, "Travel");
    assert_eq!(ui.component().get_view_b().clip, "Idle");
    let old = ui.component().get_view_b().object_yaw;
    b.click("pin-turn-up");
    assert_eq!(
        ui.component().get_view_b().object_yaw,
        (old + 15).rem_euclid(360)
    );
    a.click("pin-bind");
    a.click("pin-dock");
    assert_eq!(ui.component().get_focus_id(), 1);
    assert_eq!(ui.component().get_work_data().clip, "Travel");
    assert!(
        ui.component()
            .get_work_data()
            .binding
            .contains("Idle  Travel")
    );
    assert_eq!(ui.component().secondary_windows().unwrap().len(), 1);
    ui.update(|a| a.set_work_fraction(0.61));
    ui.click("asset-bottom");
    assert_eq!(ui.component().get_work_side(), 5);
    ui.click("work-close");
    ui.click("save");
    let (restored, _scope) = studio::open_project(&root, false)?;
    assert_eq!(restored.get_work_side(), 5);
    assert!((restored.get_work_fraction() - 0.61).abs() < 1e-6);
    assert!(restored.secondary_windows().unwrap().is_empty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn production_free_blend_grid_edits_survive_play_and_export_validation()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("blend-grid-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-space-free".into());
    assert!(app.get_work_data().free_space);
    app.invoke_action("wb-space-add".into());
    assert!(app.get_failed());
    assert_eq!(app.get_work_lines().len(), 5);
    app.invoke_send("wb-space-pad".into(), 0., 0.28, 0.42, 0.);
    app.invoke_action("wb-space-add".into());
    app.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
    assert_eq!(app.get_work_lines().len(), 6);
    assert!(!app.get_work_data().curve.is_empty());
    app.invoke_send("wb-space-pad".into(), 0., -0.25, 0.4, 0.);
    app.invoke_action("wb-space-move".into());
    assert_eq!(app.get_work_lines()[5].label, "6   Cast   (-25, 40)");
    app.invoke_action("wb-space-auto".into());
    app.invoke_action("wb-space-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-close".into());
    app.invoke_action("save".into());
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("play".into());
    let mix = &app.get_points()[0].mix;
    let (h, v) = (mix.side_weight, mix.vertical_weight);
    assert!(
        [
            (mix.center.as_str(), (1. - v) * (1. - h)),
            (mix.side.as_str(), (1. - v) * h),
            (mix.vertical.as_str(), v)
        ]
        .into_iter()
        .any(|(n, w)| n == "Cast" && w > 0.999),
        "{}",
        app.get_notice()
    );
    assert_eq!(studio::check_project(&root, 10)?, 10);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn production_rig_constraints_reject_cycles_solve_live_and_bake_contacts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("rig-graph-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.25);
    let select = |app: &mut Studio, label: &str| {
        let node = app
            .get_work_bones()
            .iter()
            .find(|m| m.label == label)
            .unwrap()
            .node;
        app.invoke_send("wb-bone".into(), node as f64, 0., 0., 0.);
    };
    select(&mut app, "Left");
    app.invoke_action("wb-control-source".into());
    select(&mut app, "Right");
    app.invoke_action("wb-control-link".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-control-source".into());
    select(&mut app, "Left");
    app.invoke_action("wb-control-link".into());
    assert!(app.get_failed(), "cycle must not be committed");
    app.invoke_action("wb-control-clear".into());
    for label in ["Left tip", "Right tip"] {
        select(&mut app, label);
        app.invoke_action("wb-control-foot".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    select(&mut app, "Left");
    app.invoke_send("wb-control-limit".into(), 65., 0., 0., 0.);
    assert_eq!(app.get_work_data().limit, 65);
    let before = app
        .get_work_data()
        .model
        .animation_node("Idle", 0.25, "Left tip");
    app.invoke_action("wb-control-preview".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let solved = app
        .get_work_data()
        .model
        .animation_node("Idle", 0.25, "Left tip");
    assert!(
        solved.origin.y < before.origin.y,
        "{before:?} -> {solved:?}"
    );
    assert_eq!(
        app.get_points()[0]
            .model
            .animation_node("Idle", 0.25, "Left tip"),
        before
    );
    app.invoke_action("wb-control-live".into());
    assert!(app.get_work_data().live_rig);
    app.invoke_action("wb-close".into());
    app.invoke_action("save".into());
    let (mut loaded, _scope) = studio::open_project(&root, false)?;
    loaded.invoke_action("play".into());
    assert!(loaded.get_playing(), "{}", loaded.get_notice());
    assert_eq!(loaded.get_points()[0].overrides.snapshot().len(), 4);
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    app.set_work_seconds(0.25);
    app.invoke_action("wb-control-bake".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(
        app.get_points()[0]
            .model
            .animation_node("Idle", 0.25, "Left tip"),
        solved
    );
    assert!(!app.get_work_data().live_rig);
    app.invoke_action("wb-undo".into());
    assert_eq!(
        app.get_points()[0]
            .model
            .animation_node("Idle", 0.25, "Left tip"),
        before
    );
    assert!(app.get_work_data().live_rig);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn production_cinematic_tracks_are_portable_and_seek_never_dispatches_cues()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("xr-cutscene-{}", std::process::id()));
    let export = root.with_extension("copy");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("model".into());
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(
        r#"export component ActorLogic inherits Object {
        signal pose(yaw: int, scale: int);
        signal tilt(pitch: int, roll: int);
        signal drive(vx: int, vz: int);
        public function tick(frame: int, hp: int) {}
        signal scene-cue(code: int);
        on root.scene-cue(code) => {root.tilt.emit(code, 0);}
    }"#
        .into(),
    );
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("camera-tools");
    ui.click("open-track");
    ui.click("record-key");
    ui.update(|a| {
        a.invoke_seek_track(30.);
        a.invoke_nav("truck".into(), 0, 80., 0., 0., 0.);
    });
    ui.click("record-key");
    ui.click("restore-track");
    ui.click("camera-tools");
    ui.click("film-launch");
    assert!(ui.component().get_film_open());
    ui.click("film-import");
    assert_eq!(ui.component().get_film_lanes()[0].count, 2);
    ui.click("film-add");
    assert_eq!(ui.component().get_film_lanes().len(), 4);
    let start = ui.component().get_film_x().parse::<f64>()?;
    ui.update(|a| {
        a.invoke_send("film-seek".into(), 30., 0., 0., 0.);
        a.set_film_x((start + 6.).to_string());
    });
    ui.click("film-write");
    ui.update(|a| a.invoke_send("film-seek".into(), 15., 0., 0., 0.));
    assert!((ui.component().get_points()[0].x - start - 3.).abs() < 0.001);
    ui.update(|a| {
        a.invoke_send("film-select".into(), 1., 2., 0., 0.);
        a.set_film_clip("No clip".into());
        a.invoke_action("film-record".into());
        assert!(a.get_failed());
        a.set_film_clip("Travel".into());
        a.set_film_speed("0".into());
        a.invoke_action("film-record".into());
        assert!(a.get_failed());
        a.set_film_speed("50".into());
        a.set_film_offset("3".into());
        a.set_film_span("21".into());
        a.invoke_action("film-record".into());
        assert_eq!(a.get_points()[0].clip, "Travel", "{}", a.get_notice());
        a.invoke_send("film-seek".into(), 10., 0., 0., 0.);
        let before = a.get_points()[0].clip_time;
        a.invoke_action("film-split".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert_eq!(a.get_film_offset(), "8");
        assert_eq!(a.get_film_span(), "11");
        assert_eq!(a.get_points()[0].clip_time, before);
        a.invoke_send("film-select".into(), 1., 3., 3., 0.);
        a.set_film_code("42".into());
        a.invoke_action("film-record".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    });
    ui.click("film-later");
    assert_eq!(ui.component().get_film_frame(), 4);
    ui.click("film-earlier");
    ui.update(|a| {
        a.invoke_send("film-duration".into(), 10., 0., 0., 0.);
        assert!(a.get_failed());
        assert_eq!(a.get_film_end(), 300);
        a.invoke_send("film-seek".into(), 0., 0., 0., 0.);
        a.invoke_send("film-seek".into(), 3., 0., 0., 0.);
        assert_ne!(a.get_points()[0].pitch, 42.);
    });
    ui.click("film-auto");
    ui.click("film-close");
    assert!((ui.component().get_points()[0].x - start).abs() < 0.001);
    ui.click("save");
    let mut app = ui.component().as_weak().upgrade().unwrap();
    app.invoke_request_file("export-as".into(), export.to_string_lossy().into_owned());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let (mut opened, _scope) = studio::open_project(&export, false)?;
    opened.invoke_action("play".into());
    assert_eq!(
        opened.get_points()[0].clip,
        "Travel",
        "{}",
        opened.get_notice()
    );
    for i in 1..=25 {
        opened.invoke_action("step".into());
        assert_eq!(
            opened.get_points()[0].pitch == 42.,
            i == 5,
            "step {i} · {}",
            opened.get_notice()
        );
        if i == 5 {
            opened.invoke_action("save-game".into());
            opened.invoke_action("restore-game".into());
            assert!(!opened.get_failed(), "{}", opened.get_notice());
        }
    }
    assert!((opened.get_points()[0].x - start - 3.).abs() < 0.001);
    if let Some(capture) = std::env::var_os("IRONWOOD_CAPTURE") {
        std::fs::copy(
            root.join("arena.xrscene"),
            std::path::PathBuf::from(capture).join("sequence.xrscene"),
        )?;
    }
    std::fs::remove_dir_all(root)?;
    std::fs::remove_dir_all(export)?;
    Ok(())
}

#[test]
fn production_animation_graph_breaks_after_actual_guard_and_browses_without_replay()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::{
        animation::Animator,
        graph::{Graph, Guard, MotionGraph},
        map::WorldMap,
    };
    let dir = std::env::temp_dir().join(format!("motion-stop-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let path = dir.join("arena.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut graph = Graph::from_animator(&Animator::default());
    graph.wires[0].guard = Guard::After(1);
    let far = graph.nodes.iter_mut().find(|n| n.id == 4).unwrap();
    far.x = 3200;
    far.y = 1800;
    graph.nodes.swap(0, 3);
    let mut data = map.scene.components(1).unwrap().clone();
    data.insert(
        "MotionGraph".into(),
        Inspection::collect(&MotionGraph { graph }).stored,
    );
    map.set_components(1, data)?;
    std::fs::write(path, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("animation-view".into());
    app.invoke_action("graph-open".into());
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.invoke_action("motion-break".into());
    assert!(app.get_motion_stop(), "{}", app.get_notice());
    app.invoke_action("play".into());
    for _ in 0..6 {
        app.invoke_action("tick".into());
        if app.get_paused() {
            break;
        }
    }
    assert!(
        app.get_paused() && app.get_motion_trace().contains("After(1)"),
        "{}",
        app.get_motion_trace()
    );
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|n| n.running && n.key == 2)
    );
    assert!(app.get_graph_edges().iter().any(|n| n.lit));
    let before = app.get_points();
    app.invoke_action("motion-older".into());
    assert!(app.get_motion_history());
    assert!(!app.get_motion_following());
    assert_eq!(app.get_motion_readout().cause, "entry");
    let english = app.get_motion_trace();
    assert!(english.contains("Entry"), "{english}");
    app.invoke_select_language("zh-CN".into());
    assert_ne!(app.get_motion_trace(), english);
    assert_eq!(app.get_motion_readout().cause, "entry");
    app.invoke_select_language("en-US".into());
    assert_eq!(app.get_points(), before);
    app.invoke_action("motion-follow".into());
    assert!(!app.get_motion_history());
    app.invoke_action("step".into());
    assert!(app.get_motion_trace().contains("#2 → #1"));
    assert!(app.get_motion_following());
    assert!(
        app.get_fields()
            .iter()
            .any(|row| row.key.ends_with("kind.State.clip") && row.value == "Idle")
    );
    app.set_motion_query("#4".into());
    app.invoke_action("motion-find".into());
    assert!(app.get_graph_offset_x().0 < -2500. && app.get_graph_offset_y().0 < -1500.);
    assert!(!app.get_motion_following());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 4 && n.chosen));
    app.set_motion_query("does-not-exist".into());
    app.invoke_action("motion-find".into());
    assert!(app.get_failed());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 4 && n.chosen));
    app.set_motion_query("huRt".into());
    app.invoke_action("motion-find".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("motion-travel".into());
    assert_eq!(app.get_motion_goal(), 4, "{}", app.get_notice());
    assert!(app.get_motion_following());
    for _ in 0..8 {
        app.invoke_action("step".into());
    }
    assert!(
        app.get_motion_trace().contains("Travel"),
        "{}",
        app.get_motion_trace()
    );
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|n| n.running && n.key == 4)
    );
    app.invoke_action("save-game".into());
    app.invoke_action("restore-game".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_panel(), 6);
    assert_eq!(app.get_motion_goal(), 4, "{}", app.get_notice());
    app.invoke_send("graph-node".into(), 5., 0., 0., 0.);
    app.invoke_action("step".into());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 5 && n.chosen));
    app.invoke_action("motion-follow".into());
    assert!(app.get_graph_nodes().iter().any(|n| n.key == 4 && n.chosen));
    assert!(app.get_graph_offset_x().0 < -2500. && app.get_graph_offset_y().0 < -1500.);
    app.invoke_action("motion-release".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("step".into());
    assert_eq!(app.get_motion_goal(), 0);
    assert!(
        app.get_fields()
            .iter()
            .any(|row| row.label == "#1 · Clip" && row.value == "Idle")
    );
    assert!(
        app.get_fields()
            .iter()
            .any(|row| row.key.ends_with("kind.State.clip") && row.value == "Idle")
    );
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|n| n.running && n.key == 1),
        "{}",
        app.get_motion_trace()
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn production_plugin_preview_is_validated_committed_once_and_observable()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    use studio::{EditorPlugin, PluginCommand, PluginEvent, PluginInput};
    use xrack_game::map::WorldMap;
    struct Shift(Rc<Cell<u32>>, Rc<RefCell<Vec<PluginEvent>>>);
    impl EditorPlugin for Shift {
        fn title(&self) -> &str {
            "Shift"
        }
        fn describe(&self, _: &WorldMap, _: &[u32]) -> String {
            "Test".into()
        }
        fn apply(&self, _: &mut WorldMap, _: &[u32]) -> std::io::Result<()> {
            unreachable!()
        }
        fn commands(&self) -> &'static [PluginCommand] {
            &[PluginCommand {
                key: "shift",
                title: "Move",
                input: Some(PluginInput {
                    label: "px",
                    initial: 1,
                    min: -10,
                    max: 10,
                }),
            }]
        }
        fn run(&self, key: &str, n: i32, map: &mut WorldMap, ids: &[u32]) -> std::io::Result<()> {
            assert_eq!(key, "shift");
            self.0.set(self.0.get() + 1);
            map.move_subtrees(ids, [i64::from(n), 0])
        }
        fn validate(&self, map: &WorldMap) -> std::io::Result<()> {
            if map.objects[0].at[0] > 520 {
                return Err(std::io::Error::other("outside"));
            }
            Ok(())
        }
        fn on_event(&self, e: PluginEvent, _: &WorldMap, _: &[u32]) {
            self.1.borrow_mut().push(e);
        }
    }
    let dir = std::env::temp_dir().join(format!("extension-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let count = Rc::new(Cell::new(0));
    let events = Rc::new(RefCell::new(vec![]));
    let (mut app, _scope) = studio::open_project_with_plugins(
        &dir,
        vec![Box::new(Shift(count.clone(), events.clone()))],
    )?;
    app.invoke_action("plugin".into());
    let before = app.get_points()[0].x;
    app.invoke_send("plugin-input".into(), 11., 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_send("plugin-input".into(), 10., 0., 0., 0.);
    app.invoke_action("plugin-preview".into());
    assert!(app.get_failed());
    assert_eq!(app.get_points()[0].x, before);
    app.invoke_send("plugin-input".into(), 5., 0., 0., 0.);
    app.invoke_action("plugin-preview".into());
    assert!(app.get_plugin_staged(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].x, before);
    app.invoke_action("plugin-run".into());
    assert_eq!(count.get(), 2);
    assert!(app.get_points()[0].x > before);
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].x, before);
    assert_eq!(
        events.borrow().as_slice(),
        [
            PluginEvent::Opened,
            PluginEvent::CommandApplied,
            PluginEvent::Undo
        ]
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn production_retarget_transfers_rotations_between_two_assets_without_moving_the_bind_joints()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-retarget-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let source = std::fs::read_to_string(dir.join("assets/prism.gltf"))?
        .replace("[-0.22,0.65,0]", "[-0.44,0.58,0]")
        .replace("[0.22,0.65,0]", "[0.44,0.58,0]");
    std::fs::write(dir.join("assets/donor.gltf"), &source)?;
    let manifest = dir.join("assets.json");
    std::fs::write(&manifest,std::fs::read_to_string(&manifest)?.replacen("\"assets\": {",r#""assets": {"donor.gltf":{"file":"assets/donor.gltf","inputs":["assets/donor.gltf"],"revision":1},"#,1))?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let original = app.get_points()[0].model.clone();
    let left = |m: &xrack_runtime::scene3d::MeshAsset3D| m.animation_node("Idle", 0.32, "Left");
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 8., 0., 0., 0.);
    assert_eq!(app.get_work_rows().len(), 2);
    assert!(
        app.get_work_rows()
            .iter()
            .any(|e| e.chosen && e.label == "donor.gltf")
    );
    assert_eq!(app.get_work_lines().len(), 6);
    app.invoke_send("wb-map-input".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_work_data().input_clip, "Travel");
    assert!(!app.get_work_data().warning, "{}", app.get_work_data().info);
    let after = left(&app.get_work_data().model);
    assert_eq!(after.origin, left(&original).origin);
    assert_ne!(after.axis_x, left(&original).axis_x);
    assert_eq!(left(&app.get_points()[0].model), left(&original));
    let slot = app
        .get_work_lines()
        .iter()
        .find(|line| line.label.contains("→  Left   "))
        .unwrap()
        .key;
    app.invoke_send("wb-map-select".into(), slot as f64, 0., 0., 0.);
    app.invoke_action("wb-map-influence".into());
    assert!(app.get_work_lines()[slot as usize].label.ends_with("75%"));
    assert_ne!(left(&app.get_work_data().model).axis_x, after.axis_x);
    for _ in 0..4 {
        app.invoke_action("wb-map-influence".into());
    }
    assert_eq!(left(&app.get_work_data().model), after);
    app.invoke_action("wb-map-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(left(&app.get_points()[0].model), after);
    assert_eq!(left(&app.get_points()[1].model), left(&original));
    app.invoke_action("wb-close".into());
    app.invoke_action("undo".into());
    assert_eq!(left(&app.get_points()[0].model), left(&original));
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let (mut next, _scope) = studio::open_project(&dir, false)?;
    next.invoke_action("play".into());
    assert_eq!(left(&next.get_points()[0].model), after);
    assert_eq!(
        std::fs::read_to_string(dir.join("assets/donor.gltf"))?,
        source
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_layered_particles_survive_timeline_undo_and_playback()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("forge-fx-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("quick-fx");
    assert_eq!(ui.component().get_work_mode(), 9);
    ui.click("fx-increase");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        89.
    );
    for k in 1..=3 {
        ui.update(|a| a.invoke_send("wb-fx-add".into(), k as f64, 0., 0., 0.));
    }
    assert_eq!(ui.component().get_work_rows().len(), 4);
    assert!(ui.component().get_effects().is_empty());
    ui.click("fx-toggle");
    assert_eq!(ui.component().get_work_data().emitters.snapshot().len(), 3);
    ui.click("fx-toggle");
    ui.click("fx-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_effects().len(), 4);
    ui.click("work-close");
    ui.click("undo");
    assert!(ui.component().get_effects().is_empty());
    ui.click("redo");
    ui.click("save");
    let (mut reopened, _scope) = studio::open_project(&dir, false)?;
    reopened.invoke_action("play".into());
    assert!(reopened.get_playing(), "{}", reopened.get_notice());
    let first = reopened.get_effect_time();
    reopened.invoke_action("step".into());
    assert!(reopened.get_effect_time() > first);
    let layers = reopened.get_effects();
    assert_eq!(layers.len(), 4);
    assert_eq!(layers[2].trail_segments, 12);
    assert_eq!(layers[3].bursts.snapshot()[0].count, 100);
    assert_eq!(layers[0].position.x, reopened.get_points()[0].x);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_material_channels_preview_and_independent_reset() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_ecs::Reflect;
    use xrack_game::{
        graph::{MaterialGraph, MaterialInstance, NodeKind},
        map::WorldMap,
    };
    let dir = std::env::temp_dir().join(format!("forge-material-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_action("close-panel".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("quick-mi");
    assert_eq!(ui.component().get_work_mode(), 10);
    assert!(
        !ui.component().get_work_data().warning,
        "{}",
        ui.component().get_work_data().info
    );
    let slot = |ui: &UiDriver<Studio>, field: &str| {
        ui.component()
            .get_work_lines()
            .iter()
            .find(|r| r.label.contains(field))
            .unwrap()
            .key
    };
    let mut input = xrack_layout::Interaction::default();
    let thumb = xrack_layout::SliderGeometry::new(
        ui.bounds("mi-slider"),
        xrack_runtime::Orientation::Horizontal,
    );
    let scene = ui.scene().clone();
    assert!(input.range_pointer_press(&scene, ui.layout(), thumb.position(0.36)));
    if let Some(press) = input.slider_press(&scene, ui.layout()) {
        ui.update(|a| {
            a.adjust_range_at(&scene, &press.path, press.action);
        });
    }
    let scene = ui.scene().clone();
    input.pointer_move(&scene, ui.layout(), thumb.position(0.78));
    if let Some(drag) = input.slider_drag(&scene, ui.layout()) {
        ui.update(|a| assert!(a.adjust_range_at(&scene, &drag.path, drag.action)));
    }
    let scene = ui.scene().clone();
    let release = input.slider_release(&scene, ui.layout()).unwrap();
    assert_eq!(release.path, ui.path("mi-slider"));
    ui.update(|a| assert!(a.adjust_range_at(&scene, &release.path, release.action)));
    let preview = ui.component().get_work_data();
    assert!(
        preview.changed && (175..220).contains(&preview.value),
        "{}",
        preview.value
    );
    ui.click("mi-clear");
    assert!(!ui.component().get_work_data().changed);
    for (key, n) in [
        (slot(&ui, "Roughness"), 222),
        (slot(&ui, "Red"), 197),
        (slot(&ui, "Density"), 11),
    ] {
        ui.update(|a| {
            a.invoke_send("wb-mi-field".into(), key as f64, 0., 0., 0.);
            a.invoke_send("wb-mi-set".into(), n as f64, 0., 0., 0.);
        });
        assert!(
            ui.component().get_work_data().changed,
            "{}",
            ui.component().get_notice()
        );
    }
    assert_eq!(ui.component().get_parent_material(), 0);
    let preset = dir.join("Params.xrmi");
    ui.update(|a| {
        a.set_work_text(preset.display().to_string());
        a.invoke_action("wb-mi-export".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        a.invoke_action("wb-mi-clear".into());
        a.set_work_text(preset.display().to_string());
        a.invoke_action("wb-mi-import".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert_eq!(a.get_work_data().value, 222);
    });
    assert!(!std::fs::read_to_string(&preset)?.contains("\"source\""));
    let density_slot = slot(&ui, "Density");
    ui.update(|a| a.invoke_send("wb-mi-field".into(), density_slot as f64, 0., 0., 0.));
    ui.click("mi-compare");
    assert!(ui.component().get_work_data().comparing);
    ui.click("mi-inherit");
    assert!(!ui.component().get_work_data().changed);
    ui.click("mi-apply");
    assert_eq!(
        ui.component().get_parent_material(),
        1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    ui.click("undo");
    assert_eq!(ui.component().get_parent_material(), 0);
    ui.click("redo");
    ui.click("save");
    let map = WorldMap::from_scene(&std::fs::read(dir.join("arena.xrscene"))?)?;
    let mut parent =
        MaterialGraph::from_fields(&map.scene.components(1).unwrap()["MaterialGraph"])?;
    let child =
        MaterialInstance::from_fields(&map.scene.components(2).unwrap()["MaterialInstance"])?;
    assert_eq!(child.roughness, 222);
    assert_eq!(child.overrides.len(), 1);
    if let Some(capture) = std::env::var_os("IRONWOOD_CAPTURE") {
        let path = std::path::PathBuf::from(capture);
        std::fs::copy(&preset, path.join("Paint.xrmi"))?;
        std::fs::copy(dir.join("arena.xrscene"), path.join("paint.xrscene"))?;
    }
    let id = child.overrides[0].node;
    parent
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .kind = NodeKind::Color([42, 64, 78]);
    assert_eq!(
        child.resolve(parent.clone())?.graph.node(id).unwrap().kind,
        NodeKind::Color([197, 64, 78])
    );
    parent.graph.nodes.retain(|n| n.id != id);
    assert!(child.resolve(parent).is_err());
    studio::check_project(&dir, 10)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_split_stacks_persist_move_collapse_and_restore() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = std::env::temp_dir().join(format!("forge-dock-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_preferences("tabs".into(), 0);
    app.invoke_dock(1, 2, 1.);
    app.invoke_dock(3, 3, 1.);
    let mut ui = UiDriver::headless(app, Size::new(1540., 990.));
    let top = ui.bounds("tree-body");
    let low = ui.bounds("shelf-body");
    assert!(top.y + top.height <= low.y && low.height > 200.);
    assert_eq!(ui.component().get_lower_left(), 1);
    assert_eq!(ui.component().get_lower_right(), 3);
    let grip = ui.bounds("west-grip");
    drag(
        &mut ui,
        [grip.x + 65., grip.y + 3.],
        [grip.x + 65., grip.y + 49.],
    )?;
    let after = ui.bounds("tree-body");
    assert!(
        after.height > top.height + 28.,
        "{top:?} -> {after:?}, grip={grip:?}, low={low:?}, ratio={}",
        ui.component().get_left_ratio()
    );
    let ratio = ui.component().get_left_ratio();
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let (mut restored, _scope) = studio::open_project(&dir, false)?;
    assert_eq!(restored.get_lower_right(), 3);
    assert_eq!(restored.get_lower_left(), 1);
    assert!((restored.get_left_ratio() - ratio).abs() < 1e-6);
    restored.invoke_dock(0, 1, 1.);
    assert_eq!(restored.get_left_active(), 1);
    assert_eq!(restored.get_lower_left(), -1);
    let mut ids = restored.get_left_tabs();
    ids.extend(restored.get_right_tabs());
    ids.extend(restored.get_lower_right_tabs());
    let mut keys = ids.iter().map(|v| v.key).collect::<Vec<_>>();
    keys.sort();
    assert_eq!(keys, vec![0, 1, 2, 3]);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_profiler_freezes_independently_and_exports_capture()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("forge-profile-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    app.invoke_send("panel".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("open-profiler");
    let windows = ui.component().secondary_windows().unwrap();
    let mut child = UiDriver::headless(windows[0].mount().unwrap(), Size::new(912., 674.));
    ui.update(|a| {
        for _ in 0..16 {
            a.invoke_action("step".into());
        }
    });
    let count = ui.component().get_profile_bars().len();
    assert_eq!(count, 16);
    assert!(ui.component().get_profile_cpu().contains("P95"));
    assert!(
        ui.component()
            .get_profile_present()
            .contains("No valid samples")
    );
    child.update(|_| {});
    child.click("freeze-profile");
    ui.update(|a| {
        for _ in 0..4 {
            a.invoke_action("step".into());
        }
    });
    assert_eq!(ui.component().get_profile_bars().len(), count);
    child.click("slowest-profile");
    child.click("export-profile");
    let exported = std::path::PathBuf::from(ui.component().get_profile_path());
    let summary: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported.join("summary.json"))?)?;
    assert_eq!(summary["cpu"]["samples"], 16);
    assert!(summary["peak_ecs_buffer_bytes"].as_u64().unwrap() > 0);
    assert!(!ui.component().get_profile_timeline().is_empty());
    assert!(ui.component().get_profile_memory_bytes() > 0);
    let timeline: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported.join("timeline.json"))?)?;
    let spans = timeline["traceEvents"].as_array().unwrap();
    assert!(
        spans
            .iter()
            .any(|v| v["ph"] == "X" && v["tid"].as_u64().unwrap() > 0)
    );
    assert!(
        spans
            .iter()
            .any(|v| v["ph"] == "C" && v["args"]["reserved"].as_u64().is_some_and(|n| n > 0))
    );
    assert!(std::fs::read_to_string(exported.join("systems.folded"))?.contains("ECS;"));
    assert!(
        std::fs::read_to_string(exported.join("ecs-buffers.csv"))?
            .lines()
            .count()
            > 16
    );
    assert!(
        std::fs::read_to_string(exported.join("ecs-events.csv"))?.contains("current,previous,sent")
    );
    assert!(summary["gpu"].is_null() && summary["presentation"].is_null());
    assert_eq!(
        std::fs::read_to_string(exported.join("frames.csv"))?
            .lines()
            .count(),
        17
    );
    assert!(
        std::fs::read_to_string(exported.join("systems.csv"))?
            .lines()
            .count()
            > 17
    );
    assert_eq!(
        std::fs::read_to_string(exported.join("viewport.csv"))?
            .lines()
            .count(),
        1
    );
    child.click("clear-profile");
    assert!(ui.component().get_profile_bars().is_empty());
    child.click("freeze-profile");
    ui.update(|a| a.invoke_action("step".into()));
    assert_eq!(ui.component().get_profile_bars().len(), 1);
    ui.update(|a| {
        a.invoke_send("profile-fps".into(), 120., 0., 0., 0.);
        for _ in 0..129 {
            a.invoke_action("step".into());
        }
    });
    let bars = ui.component().get_profile_bars();
    assert_eq!(bars.len(), 120);
    assert!(bars[0].frame < bars[119].frame && bars[119].selected);
    assert_eq!(ui.component().get_profile_fps(), 120);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_bent_sculpt_and_masked_forest_are_distinct_transactions()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{foliage::Species, map::WorldMap};
    let dir = std::env::temp_dir().join(format!("forge-path-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let (app, _scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("harder");
    ui.update(|a| a.set_brush_radius(2));
    for (phase, at) in [
        (ContactPhase::Down, [440., 265.]),
        (ContactPhase::Move, [600., 370.]),
        (ContactPhase::Up, [760., 265.]),
    ] {
        ui.dispatch_pointer_event(PointerStep {
            phase,
            at,
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Primary,
        })?;
    }
    assert!(
        ui.component().get_has_terrain(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_paint_trail().is_empty());
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    ui.click("redo");
    ui.click("plants-mode");
    ui.click("plant-set");
    assert_eq!(ui.component().get_biome(), 1);
    ui.update(|a| {
        a.set_plant_radius(48);
        a.set_density(90);
    });
    for _ in 0..3 {
        ui.click("min-plant");
    }
    assert_eq!(ui.component().get_low_altitude(), 100);
    drag(&mut ui, [420., 457.], [770., 457.])?;
    assert_eq!(ui.component().get_plant_count(), 0);
    ui.click("plant-unbound");
    drag(&mut ui, [420., 457.], [770., 457.])?;
    assert!(
        ui.component().get_plant_count() > 20,
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert!(ui.component().get_has_terrain());
    assert_eq!(ui.component().get_plant_count(), 0);
    ui.click("redo");
    ui.click("end-terrain");
    ui.click("all-save");
    let map = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert!(map.scene.terrain.as_ref().unwrap().elevation([0., 0.]) > 0.15);
    let plants = map.scene.foliage.plants().unwrap();
    for kind in [Species::Fir, Species::Oak, Species::Grass] {
        assert!(plants.iter().any(|p| p.1 == kind));
    }
    assert!(!plants.iter().any(|p| p.1 == Species::Rock));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn conditional_breakpoints_match_committed_frames_and_real_locals()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("conditional")?;
    let (mut app, scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    let original = std::fs::read(&file)?;
    app.invoke_send("xr-select".into(), 0., 0., 0., 0.);
    app.set_xr_palette(true);
    app.invoke_action("xr-search".into());
    let watch = app
        .get_xr_fields()
        .iter()
        .position(|v| v.path == "yaw")
        .unwrap();
    app.invoke_send("xr-watch".into(), watch as f64, 0., 0., 0.);
    app.set_xr_palette(false);
    app.set_xr_rule_source("Appearance.yaw".into());
    app.set_xr_rule_limit("13".into());
    app.set_xr_rule_every("0".into());
    app.invoke_action("xr-rule-apply".into());
    assert!(app.get_failed() && !app.get_xr_marked());
    app.set_xr_rule_every("2".into());
    app.invoke_action("xr-rule-apply".into());
    assert!(
        app.get_xr_marked() && !app.get_failed(),
        "{}",
        app.get_notice()
    );
    assert_eq!(std::fs::read(&file)?, original);
    drop((app, scope));
    let (mut app, scope) = studio::open(&file, &[])?;
    app.invoke_action("play".into());
    // This actor runs tick(0) when Play initializes, raising yaw from 10 to 11.
    assert_eq!(app.get_points()[0].yaw, 11.);
    for _ in 0..2 {
        app.invoke_action("tick".into());
        assert!(!app.get_paused(), "{}", app.get_notice());
    }
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_hit(),
        "{} {}",
        app.get_notice(),
        app.get_xr_rule_summary()
    );
    assert!(app.get_xr_rule_summary().contains("Matches 2"));
    assert_eq!(app.get_points()[0].yaw, 14.);
    app.invoke_action("xr-rule-edit".into());
    assert_eq!(app.get_xr_rule_source(), "Appearance.yaw");
    assert!(app.get_xr_inspection().contains("Call stack"));
    assert!(app.get_xr_watches()[0].chosen);
    app.invoke_send("xr-watch-back".into(), 0., 0., 0., 0.);
    assert_eq!(app.get_xr_watches()[0].label, "Appearance.yaw  13");
    assert_eq!(app.get_points()[0].yaw, 14.);
    app.invoke_action("xr-latest".into());
    app.invoke_action("xr-clear-breaks".into());
    assert_eq!(app.get_xr_rule_summary(), "");
    app.invoke_action("stop".into());
    app.invoke_action("xr-open".into());
    app.invoke_send("xr-select".into(), 0., 0., 0., 0.);
    app.set_xr_rule_source("tick".into());
    app.set_xr_rule_op(7);
    app.set_xr_rule_limit(String::new());
    app.set_xr_rule_every("1".into());
    app.invoke_action("xr-rule-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("play".into());
    // tick(0) seeds the previous sample at session initialization.
    assert!(!app.get_paused());
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_rule_summary().contains("Increased"),
        "{}",
        app.get_xr_rule_summary()
    );
    app.invoke_action("xr-clear-breaks".into());
    drop((app, scope));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(studio::logic::source::EXAMPLE.into());
    app.invoke_action("xr-apply".into());
    app.invoke_send("xr-select".into(), 2., 0., 0., 0.);
    app.set_xr_rule_source("angle".into());
    app.set_xr_rule_limit("6".into());
    app.set_xr_rule_op(2);
    app.invoke_action("xr-rule-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("play".into());
    for _ in 0..2 {
        app.invoke_action("tick".into());
        assert!(!app.get_paused());
    }
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_inspection().contains("angle = 6"),
        "{} {}",
        app.get_xr_inspection(),
        app.get_notice()
    );
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn named_regions_compose_and_reopen_without_modifying_authored_scene()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-regions-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let (app, scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("cells-mode");
    let cells = ui.component().get_region_tiles();
    for (i, name) in [(0, "North"), (cells.len() - 1, "Valley")] {
        let cell = &cells[i];
        let p = [
            240. + (cell.x + cell.side / 2.) as f32,
            130. + (cell.y + cell.side / 2.) as f32,
        ];
        drag(&mut ui, p, p)?;
        ui.click("world-bookmarks");
        ui.update(|a| a.set_world_set_name(name.into()));
        ui.click("area-save");
        assert!(
            !ui.component().get_failed(),
            "{}",
            ui.component().get_notice()
        );
        ui.click("world-bookmarks");
    }
    ui.click("world-bookmarks");
    ui.click("area-include");
    assert_eq!(ui.component().get_world_filter(), 5);
    let active = |a: &Studio| a.get_region_tiles().iter().filter(|c| c.active).count();
    assert_eq!(active(ui.component()), 2);
    ui.update(|a| a.invoke_send("world-set-toggle".into(), 0., 0., 0., 0.));
    assert_eq!(active(ui.component()), 1);
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let (app, _scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("cells-mode");
    assert_eq!(ui.component().get_world_sets().len(), 2);
    assert!(!ui.component().get_world_sets()[0].chosen);
    ui.click("world-bookmarks");
    ui.click("area-exclude");
    assert_eq!(active(ui.component()), cells.len() - 1);
    ui.update(|a| a.invoke_send("world-set-remove".into(), 1., 0., 0., 0.));
    assert_eq!(active(ui.component()), cells.len());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn material_isolation_swap_prune_and_undo_preserve_scene_output()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-focus-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_action("save".into());
    let original = app.get_program_text();
    app.invoke_send("graph-node".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("mat-isolate");
    assert!(
        ui.component().get_node_solo() && ui.component().get_node_finish().valid,
        "{}",
        ui.component().get_notice()
    );
    assert_ne!(ui.component().get_node_code(), original);
    assert_eq!(ui.component().get_program_text(), original);
    assert!(!ui.component().get_dirty());
    ui.click("mat-isolate");
    ui.update(|a| a.invoke_send("graph-node".into(), 2., 0., 0., 0.));
    ui.click("mat-swap");
    assert_ne!(ui.component().get_program_text(), original);
    ui.click("undo");
    assert_eq!(ui.component().get_program_text(), original);
    ui.click("graph-color");
    assert_eq!(ui.component().get_unused_nodes(), 1);
    ui.click("mat-prune");
    assert_eq!(ui.component().get_unused_nodes(), 0);
    assert_eq!(ui.component().get_graph_nodes().len(), 4);
    ui.click("undo");
    assert_eq!(ui.component().get_unused_nodes(), 1);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn transition_probe_matches_runtime_priority_and_is_read_only()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Reflect;
    use xrack_game::{animation::Pose, graph::MotionGraph, map::WorldMap};
    let dir = std::env::temp_dir().join(format!("xrack-transitions-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("animation-view".into());
    app.invoke_action("graph-open".into());
    if !app.get_graph_attached() {
        app.invoke_action("graph-enable".into());
    }
    app.invoke_send("graph-node".into(), 1., 0., 0., 0.);
    app.invoke_action("save".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("probe-test");
    assert!(
        ui.component().get_probe_info().contains("#1 → #2"),
        "{} {}",
        ui.component().get_probe_info(),
        ui.component().get_notice()
    );
    assert!(!ui.component().get_dirty());
    ui.click("edge-edit");
    ui.click("edge-next");
    let original = ui.component().get_edge_blend();
    ui.click("edge-longer");
    assert_eq!(ui.component().get_edge_blend(), original + 1);
    ui.click("edge-delay");
    assert_eq!(ui.component().get_edge_after(), 15);
    ui.click("probe-pose");
    ui.click("probe-test");
    assert_eq!(ui.component().get_motion_probe().other, 1);
    let english = ui.component().get_probe_info();
    assert!(english.contains("Lower-priority matches"), "{english}");
    ui.update(|app| app.invoke_select_language("zh-CN".into()));
    assert_ne!(ui.component().get_probe_info(), english);
    assert_eq!(ui.component().get_motion_probe().other, 1);
    ui.update(|app| app.invoke_select_language("en-US".into()));
    assert_eq!(ui.component().get_edge_priority(), 1);
    ui.click("edge-cost-up");
    assert_eq!(ui.component().get_edge_priority(), 2);
    assert!(ui.component().get_probe_info().contains("#1 → #3"));
    ui.click("edge-cost-down");
    assert_eq!(ui.component().get_edge_priority(), 1);
    assert!(ui.component().get_probe_info().contains("#1 → #2"));
    for mode in [1, 2, 0] {
        ui.click("edge-mode");
        assert_eq!(ui.component().get_edge_advance(), mode);
        let target = if mode == 0 { "#1 → #2" } else { "#1 → #3" };
        assert!(ui.component().get_probe_info().contains(target));
    }
    ui.click("edge-lower");
    assert!(ui.component().get_probe_info().contains("#1 → #3"));
    ui.click("save");
    let map = WorldMap::from_scene(&std::fs::read(dir.join("arena.xrscene"))?)?;
    let graph = MotionGraph::from_fields(&map.scene.components(1).unwrap()["MotionGraph"])?.graph;
    assert_eq!(graph.transition(1, Pose::Cast, 15).unwrap().to, 3);
    assert_eq!(graph.matching_transitions(1, Pose::Cast, 15).count(), 2);
    ui.click("undo");
    assert!(ui.component().get_probe_info().contains("#1 → #2"));
    ui.click("probe-end");
    assert!(!ui.component().get_probe_active());
    ui.click("state-pose-next");
    assert_eq!(ui.component().get_state_pose(), "Travel");
    ui.click("state-repeat");
    assert!(!ui.component().get_state_loop());
    let clip = ui.component().get_state_clip();
    ui.click("state-clip-next");
    assert_ne!(
        ui.component().get_state_clip(),
        clip,
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn extension_presets_recall_both_offsets_and_preview_is_atomic()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-plugin-preset-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("plugin".into());
    app.set_plugin_query("Plane offset".into());
    app.invoke_action("plugin-filter".into());
    let tools = app.get_plugin_commands();
    assert_eq!(tools.len(), 1);
    app.invoke_send("plugin-pick".into(), tools[0].key as f64, 0., 0., 0.);
    assert_eq!(app.get_plugin_parameters().len(), 2);
    app.invoke_send("plugin-input".into(), 35., 0., 0., 0.);
    app.invoke_send("plugin-parameter".into(), 1., 0., 0., 0.);
    app.invoke_send("plugin-input".into(), -26., 0., 0., 0.);
    app.invoke_action("plugin-save".into());
    assert!(
        app.get_plugin_preset() && !app.get_dirty(),
        "{}",
        app.get_notice()
    );
    drop((app, scope));
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("plugin".into());
    app.invoke_send("plugin-command".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("plugin-restore");
    assert_eq!(ui.component().get_plugin_value(), 35);
    ui.update(|a| a.invoke_send("plugin-parameter".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_plugin_value(), -26);
    let p = ui.component().get_points()[0].clone();
    ui.click("plugin-preview");
    assert!(ui.component().get_plugin_staged());
    ui.click("plugin-more");
    assert!(!ui.component().get_plugin_staged());
    ui.click("plugin-restore");
    ui.click("plugin-preview");
    assert_eq!(ui.component().get_points()[0].x, p.x);
    ui.click("apply-plugin");
    let moved = ui.component().get_points()[0].clone();
    assert_ne!(p.x, moved.x);
    assert_ne!(p.z, moved.z);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, p.x);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn material_cleanup_rejects_removing_an_inherited_override_target()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-prune-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_action("close-panel".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 10., 0., 0., 0.);
    let key = app
        .get_work_lines()
        .iter()
        .find(|line| line.label.contains("Red"))
        .unwrap()
        .key;
    app.invoke_send("wb-mi-field".into(), key as f64, 0., 0., 0.);
    app.invoke_send("wb-mi-set".into(), 184., 0., 0., 0.);
    app.invoke_action("wb-mi-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-close".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.invoke_action("graph-wire".into());
    app.invoke_action("graph-unlink".into());
    assert_eq!(app.get_unused_nodes(), 1);
    app.invoke_action("graph-prune".into());
    assert!(app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_graph_nodes().len(), 4);
    app.invoke_action("undo".into());
    assert_eq!(app.get_unused_nodes(), 0);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn named_plugin_schema_and_cross_plugin_search_respect_stable_ids()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::{EditorPlugin, PluginInput, PluginParameter};
    use xrack_game::map::WorldMap;
    struct Tool(&'static str, &'static str, bool);
    const X: PluginParameter = PluginParameter {
        key: "x",
        input: PluginInput {
            label: "Offset",
            min: -10,
            max: 10,
            initial: 0,
        },
    };
    impl EditorPlugin for Tool {
        fn id(&self) -> &str {
            self.0
        }
        fn title(&self) -> &str {
            self.1
        }
        fn describe(&self, _: &WorldMap, _: &[u32]) -> String {
            self.0.into()
        }
        fn parameters(&self, _: &str) -> &'static [PluginParameter] {
            if self.2 { &[X, X] } else { &[X] }
        }
    }
    let dir = std::env::temp_dir().join(format!("xrack-schemas-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    assert!(studio::open_project_with_plugins(&dir, vec![Box::new(Tool("a", "A", true))]).is_err());
    assert!(
        studio::open_project_with_plugins(
            &dir,
            vec![
                Box::new(Tool("a", "A", false)),
                Box::new(Tool("a", "B", false))
            ]
        )
        .is_err()
    );
    let (mut app, _scope) = studio::open_project_with_plugins(
        &dir,
        vec![
            Box::new(Tool("north", "Left", false)),
            Box::new(Tool("south", "Right", false)),
        ],
    )?;
    app.invoke_action("plugin".into());
    app.set_plugin_query("SOUTH apply".into());
    app.invoke_action("plugin-filter".into());
    let commands = app.get_plugin_commands();
    assert_eq!(commands.len(), 1);
    app.invoke_send("plugin-pick".into(), commands[0].key as f64, 0., 0., 0.);
    assert_eq!(app.get_plugin_info(), "south");
    app.invoke_send("plugin-input".into(), 11., 0., 0., 0.);
    assert!(app.get_failed());
    assert_eq!(app.get_plugin_value(), 0);
    app.invoke_send("plugin-input".into(), 6., 0., 0., 0.);
    app.invoke_action("plugin-save".into());
    app.invoke_send("plugin-pick".into(), 0., 0., 0., 0.);
    assert!(!app.get_plugin_preset());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn transaction_window_groups_reversible_changes_and_rejects_stale_targets()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("history-tools-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("edit-tools");
    let windows = ui.component().secondary_windows().unwrap();
    assert_eq!(windows.len(), 1);
    let mut tools = UiDriver::headless(windows[0].mount().unwrap(), Size::new(598., 568.));
    let start = ui.component().get_history_cursor();
    let original = ui.component().get_points()[0].x;
    ui.update(|a| a.invoke_edit_transform(1, "x".into(), "312".into()));
    let mid = ui.component().get_history_cursor();
    ui.update(|a| a.invoke_edit_transform(1, "yaw".into(), "90".into()));
    let end = ui.component().get_history_cursor();
    assert_eq!(ui.component().get_history_rows().len(), 3);
    ui.update(|a| {
        a.set_history_group("Place actors".into());
        a.invoke_send("history-group".into(), start as f64, 0., 0., 0.);
    });
    assert_eq!(
        ui.component().get_history_rows().len(),
        2,
        "{}",
        ui.component().get_notice()
    );
    assert!(
        ui.component().get_history_rows()[0]
            .label
            .contains("Place actors")
    );
    tools.update(|_| {});
    tools.click("history-back");
    assert_eq!(ui.component().get_history_cursor(), start);
    assert_eq!(ui.component().get_points()[0].x, original);
    assert!(!ui.component().get_dirty());
    ui.update(|a| a.invoke_send("history-jump".into(), mid as f64, 0., 0., 0.));
    assert!(ui.component().get_failed());
    tools.click("history-forward");
    assert_eq!(ui.component().get_history_cursor(), end);
    ui.update(|a| a.invoke_send("open-scene".into(), 0., 0., 0., 0.));
    assert_ne!(ui.component().get_history_cursor(), end);
    ui.update(|a| a.invoke_send("history-jump".into(), end as f64, 0., 0., 0.));
    assert!(ui.component().get_failed());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn local_handles_nudges_and_drag_share_the_yaw_basis() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("local-tools-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_action("model".into());
    app.invoke_edit_transform(1, "yaw".into(), "90".into());
    app.invoke_action("tools-open".into());
    let world = app.get_axes()[2].clone();
    let windows = app.secondary_windows().unwrap();
    let mut tools = UiDriver::headless(windows[0].mount().unwrap(), Size::new(598., 568.));
    tools.click("show-gizmo");
    tools.click("gizmo-local");
    tools.click("gizmo-fine");
    tools.click("gizmo-turn");
    tools.click("gizmo-size");
    assert!(app.get_local_axes() && app.get_fine_drag());
    assert_eq!(app.get_turn_unit(), 30);
    assert_eq!(app.get_size_unit(), 10);
    let local = app.get_axes()[0].clone();
    assert!((world.dx + local.dx).abs() < 0.01 && (world.dy + local.dy).abs() < 0.01);
    let original = app.get_points()[0].clone();
    tools.click("gizmo-grid");
    tools.click("gizmo-grid");
    tools.click("gizmo-snap");
    assert_eq!(app.get_grid_unit(), "2 px");
    tools.click("nudge-x");
    let moved = app.get_points()[0].clone();
    assert_eq!(original.x, moved.x);
    assert!(moved.z < original.z);
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].z, original.z);
    drop((tools, windows, app, scope));
    let (mut app, _owner) = studio::open_project(&dir, false)?;
    app.invoke_action("tools-open".into());
    assert!(app.get_local_axes() && app.get_fine_drag());
    assert_eq!(app.get_grid_unit(), "2 px");
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn nested_blend_tree_preserves_clips_across_undo_save_and_play()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("blend-tree-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tree-toggle");
    assert!(
        ui.component().get_work_data().tree,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|a| a.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.));
    ui.click("tree-split");
    assert_eq!(ui.component().get_work_lines().len(), 5);
    ui.update(|a| {
        a.invoke_send("wb-space-slot".into(), 4., 0., 0., 0.);
        a.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
        a.invoke_send("wb-space-pad".into(), 0., 0.5, 0., 0.);
    });
    let data = ui.component().get_work_data();
    assert_eq!(data.mix.center, "Idle");
    assert_eq!(data.mix.side, "Travel");
    assert_eq!(data.mix.layers.snapshot()[0].clip, "Cast");
    assert!((data.mix.layers.snapshot()[0].weight - 0.375).abs() < 1e-6);
    assert!(!ui.component().get_dirty());
    ui.click("space-drive");
    ui.click("apply-space");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    ui.click("redo");
    ui.click("save");
    drop((ui, scope));
    let (mut a, _second_scope) = studio::open_project(&dir, false)?;
    a.invoke_action("play".into());
    a.invoke_action("step".into());
    let marker = a.get_points()[0].clone();
    assert_eq!(marker.target_clip, "Travel", "{}", a.get_notice());
    let layers = marker.mix.layers.snapshot();
    assert_eq!(layers[0].clip, "Cast");
    assert!(layers[0].time > 0.);
    studio::check_project(&dir, 5)?;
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
fn shared_reimport_rejects_stale_reviews_and_publishes_complete_batch()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("impact-tools-{}", std::process::id()));
    projects::create(&dir, "patrol")?;
    let file = dir.join("assets.json");
    let second = dir.join("assets/paired.obj");
    let original = dir.join("assets/beacon.obj");
    std::fs::copy(&original, &second)?;
    let text=std::fs::read_to_string(&file)?.replacen(r#""assets": {"#,r#""assets": {"paired.obj":{"file":"assets/paired.obj","inputs":["assets/paired.obj","assets/beacon.mtl"],"revision":1},"#,1);
    std::fs::write(&file, &text)?;
    let (mut app, owner) = studio::open_project(&dir, false)?;
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("impact-view");
    let review = ui.component().get_work_data();
    assert!(
        review.review_import && review.info.contains("2 models"),
        "{} {}",
        review.info,
        ui.component().get_notice()
    );
    std::fs::write(&second, b"broken mesh")?;
    ui.click("impact-apply");
    assert!(ui.component().get_failed() && !ui.component().get_import_busy());
    ui.click("impact-view");
    ui.click("impact-apply");
    assert!(ui.component().get_import_busy());
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_unsaved(), 0);
    assert_eq!(std::fs::read_to_string(&file)?, text);
    std::fs::copy(&original, &second)?;
    ui.click("impact-view");
    ui.click("impact-apply");
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_dirty());
    ui.click("work-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let after = std::fs::read_to_string(&file)?;
    assert_eq!(after.matches("\"revision\": 2").count(), 2, "{after}");
    drop((ui, owner));
    studio::check_project(&dir, 5)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn registered_panels_render_values_and_route_only_declared_commands()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::{EditorPlugin, PanelItem, PluginPanel};
    use xrack_game::map::WorldMap;
    struct Inspector(bool);
    const PANEL: PluginPanel = PluginPanel {
        key: "info",
        title: "Actor Info",
    };
    impl EditorPlugin for Inspector {
        fn title(&self) -> &str {
            "Actor Tools"
        }
        fn describe(&self, _: &WorldMap, _: &[u32]) -> String {
            "actor command".into()
        }
        fn panels(&self) -> &'static [PluginPanel] {
            if self.0 { &[PANEL, PANEL] } else { &[PANEL] }
        }
        fn panel_items(&self, _: &str, _: &WorldMap, ids: &[u32]) -> Vec<PanelItem> {
            vec![
                PanelItem::Heading("Actor".into()),
                PanelItem::Value {
                    label: "Actor ID".into(),
                    value: format!("{ids:?}"),
                },
                PanelItem::Meter {
                    label: "Ratio".into(),
                    value: 0.5,
                    maximum: 1.,
                },
                PanelItem::Meter {
                    label: "Invalid".into(),
                    value: f64::NAN,
                    maximum: 1.,
                },
                PanelItem::Command {
                    key: "hidden".into(),
                    label: "Missing".into(),
                },
                PanelItem::Command {
                    key: "apply".into(),
                    label: "Apply".into(),
                },
            ]
        }
    }
    let dir = std::env::temp_dir().join(format!("panel-tools-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    assert!(studio::open_project_with_plugins(&dir, vec![Box::new(Inspector(true))]).is_err());
    let (mut app, _scope) =
        studio::open_project_with_plugins(&dir, vec![Box::new(Inspector(false))])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("tools-open".into());
    let windows = app.secondary_windows().unwrap();
    let mut child = UiDriver::headless(windows[0].mount().unwrap(), Size::new(598., 568.));
    child.click("show-extensions");
    assert_eq!(app.get_tools_tab(), 2);
    let items = app.get_extension_items();
    assert_eq!(items[1].value, "[1]");
    assert_eq!(items[2].ratio, 0.5);
    assert_eq!(items[3].value, "—");
    assert_eq!(items[4].action, -1);
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    assert_eq!(app.get_extension_items()[1].value, "[2]");
    app.invoke_send("ext-command".into(), 1., 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_send("ext-command".into(), items[5].action as f64, 0., 0., 0.);
    assert_eq!(app.get_panel(), 8, "{}", app.get_notice());
    assert_eq!(app.get_plugin_info(), "actor command");
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn asset_tabs_preserve_staged_edits_and_protect_pinned_or_dirty_documents()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 9., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("fx-increase");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        89.
    );
    assert!(ui.component().get_work_tabs()[0].label.contains('●'));
    ui.click("work-materials");
    ui.click("document-menu");
    ui.click("doc-pin");
    assert!(ui.component().get_work_tabs()[1].label.contains('★'));
    for index in [0, 1] {
        ui.update(|u| u.invoke_send("wb-drop".into(), index as f64, 0., 0., 0.));
        assert!(ui.component().get_failed());
    }
    ui.click("document-menu");
    ui.click("doc-prev");
    assert_eq!(ui.component().get_work_mode(), 9);
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        89.
    );
    ui.click("document-menu");
    ui.click("doc-discard");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        84.
    );
    ui.update(|u| u.invoke_send("wb-drop".into(), 0., 0., 0., 0.));
    assert_eq!(ui.component().get_work_tabs().len(), 1);
    ui.click("document-menu");
    ui.click("doc-reopen");
    assert_eq!(ui.component().get_work_mode(), 9);
    assert!(!ui.component().get_dirty());
    Ok(())
}

#[test]
fn tree_canvas_addresses_branches_and_uses_bone_subtree_in_play()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tree-toggle");
    ui.click("tree-canvas");
    let d = ui.component().get_work_data();
    assert_eq!(d.tree_nodes.len(), 3);
    assert_eq!(d.tree_path.matches("M").count(), 2);
    ui.update(|u| u.invoke_send("wb-space-exchange".into(), 2., 0., 0., 0.));
    assert!(ui.component().get_failed(), "ancestor cannot be exchanged");
    ui.update(|a| {
        a.invoke_send("wb-space-slot".into(), 1., 0., 0., 0.);
        a.invoke_send("wb-space-exchange".into(), 2., 0., 0., 0.);
        a.invoke_send("wb-space-position".into(), 0., 21., 15., 0.);
    });
    assert_eq!(
        ui.component().get_work_data().tree_nodes.snapshot()[1].label,
        "Travel"
    );
    assert_eq!(
        ui.component().get_work_data().tree_nodes.snapshot()[0].x,
        d.tree_nodes.snapshot()[0].x + 21.
    );
    ui.click("tree-arrange");
    assert_eq!(
        ui.component().get_work_data().tree_nodes.snapshot()[0].x,
        d.tree_nodes.snapshot()[0].x
    );
    ui.click("tree-mask");
    ui.click("tree-return");
    ui.update(|a| a.invoke_send("wb-space-pad".into(), 0., 0.5, 0., 0.));
    let mix = ui.component().get_work_data().mix;
    assert_eq!(mix.layers.len(), 2);
    let mask = mix.layers.snapshot()[0].root_node.clone();
    assert!(mask.starts_with('#'));
    assert!(
        mix.layers
            .snapshot()
            .iter()
            .all(|l| l.root_node == mask && l.mode == "override")
    );
    ui.click("space-drive");
    ui.click("apply-space");
    ui.click("work-close");
    ui.click("save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let (mut app, _again) = studio::open_project(&root, false)?;
    app.invoke_action("play".into());
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[0].mix.layers.snapshot()[0].root_node, mask);
    studio::check_project(&root, 4)?;
    Ok(())
}

#[test]
fn linked_materials_publish_across_scenes_and_do_not_clobber_local_edits()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let select = |app: &mut Studio, level: f64| {
        app.invoke_action("close-panel".into());
        app.invoke_send("open-scene".into(), level, 0., 0., 0.);
        app.invoke_send("select".into(), 1., 0., 0., 0.);
        app.invoke_action("graph-material".into());
    };
    let open = |app: &mut Studio| {
        app.set_function_open(true);
        app.invoke_send("mf-select".into(), 0., 0., 0., 0.);
    };
    select(&mut app, 1.);
    app.invoke_action("graph-example".into());
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.set_function_name("Tint".into());
    app.invoke_action("mf-store".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    select(&mut app, 0.);
    app.invoke_action("graph-example".into());
    app.invoke_send("graph-node".into(), 3., 0., 0., 0.);
    open(&mut app);
    app.invoke_action("mf-link-wrap".into());
    let output = app.get_material_node();
    assert_eq!(app.get_graph_nodes().len(), 6, "{}", app.get_notice());
    let first = app.get_program_text();
    select(&mut app, 1.);
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.invoke_send("graph-value".into(), 2., 0., 17., 0.);
    open(&mut app);
    app.invoke_action("mf-publish".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_function_version().contains("v2"));
    select(&mut app, 0.);
    assert_ne!(app.get_program_text(), first);
    app.invoke_action("undo".into());
    assert_eq!(app.get_program_text(), first);
    open(&mut app);
    app.invoke_action("mf-sync".into());
    assert_ne!(app.get_program_text(), first);
    app.invoke_action("mf-revert".into());
    assert_eq!(app.get_program_text(), first);
    app.invoke_send("graph-node".into(), output as f64, 0., 0., 0.);
    app.invoke_send("graph-value".into(), output as f64, 0., 11., 0.);
    let local = app.get_program_text();
    select(&mut app, 1.);
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    open(&mut app);
    app.invoke_action("mf-publish".into());
    assert!(app.get_failed(), "{}", app.get_notice());
    select(&mut app, 0.);
    assert_eq!(app.get_program_text(), local);
    app.invoke_send("graph-node".into(), output as f64, 0., 0., 0.);
    open(&mut app);
    app.invoke_action("mf-detach".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("save-all".into());
    studio::check_project(&root, 4)?;
    Ok(())
}

#[test]
fn layers_hide_in_viewport_and_sublevels_refresh_and_undo() -> Result<(), Box<dyn std::error::Error>>
{
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut a, _scope) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_action("layer-open".into());
    let n = a.get_points().len();
    a.set_layer_name("Heroes".into());
    let wins = a.secondary_windows().unwrap();
    let mut ui = UiDriver::headless(wins[0].mount().unwrap(), Size::new(812., 554.));
    ui.click("layer-new");
    assert_eq!(a.get_layer_members().len(), 1, "{}", a.get_notice());
    ui.click("layer-eye");
    assert_eq!(a.get_points().len(), n - 1);
    ui.click("layer-solo");
    assert_eq!(a.get_points().len(), 1);
    ui.click("layers-all");
    assert_eq!(a.get_points().len(), n);
    a.set_layer_name("Props".into());
    a.invoke_send("layer-choose".into(), 0., 0., 0., 0.);
    ui.update(|_| {});
    ui.click("compose-layer");
    assert!(!a.get_failed(), "{}", a.get_notice());
    let size = a.get_layer_members().len();
    assert!(size > 0);
    let key = a.get_layer_members()[0].key;
    ui.click("refresh-layer");
    assert_eq!(a.get_layer_members()[0].key, key);
    ui.click("layer-detach");
    assert!(a.get_layer_source().is_empty());
    a.invoke_action("undo".into());
    assert!(!a.get_layer_source().is_empty());
    a.invoke_action("save-all".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let (mut again, _owner) = studio::open_project(&root, false)?;
    again.invoke_action("layer-open".into());
    assert_eq!(again.get_layer_rows().len(), 2);
    assert_eq!(again.get_points().len(), n + size);
    studio::check_project(&root, 2)?;
    Ok(())
}

#[test]
fn property_inspector_filters_pins_and_commits_only_valid_drafts()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Appearance.yaw".into());
    app.invoke_action("details-open".into());
    assert!(app.get_details_active(), "{}", app.get_notice());
    assert_eq!(app.get_details_kind(), 1);
    let old = app.get_details_value();
    let windows = app.secondary_windows().unwrap();
    let mut ui = UiDriver::headless(windows[0].mount().unwrap(), Size::new(744., 517.));
    ui.click("detail-star");
    assert!(app.get_details_starred());
    app.invoke_send("details-number".into(), 72., 0., 0., 0.);
    assert_eq!(app.get_details_value(), "72", "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 72.);
    app.invoke_send("details-number".into(), 999., 0., 0., 0.);
    assert!(app.get_failed());
    assert_eq!(app.get_details_value(), "72");
    app.invoke_action("undo".into());
    assert_eq!(app.get_details_value(), old);
    app.set_details_search("Appearance.scale".into());
    app.invoke_action("details-filter".into());
    assert_eq!(app.get_details_choices().len(), 4);
    app.invoke_send("details-option".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_details_value(), "100");
    app.set_details_search(String::new());
    app.invoke_action("details-stars".into());
    assert_eq!(app.get_details_rows().len(), 1);
    app.invoke_action("play".into());
    assert!(app.get_details_lock());
    app.invoke_send("details-number".into(), 20., 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_action("stop".into());
    assert_eq!(app.get_details_value(), old);
    Ok(())
}

#[test]
fn loopback_play_instances_recover_missed_steps_and_keep_source_untouched()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let original = std::fs::read(root.join("arena.xrscene"))?;
    app.invoke_action("lab-open".into());
    let windows = app.secondary_windows().unwrap();
    let mut ui = UiDriver::headless(windows[0].mount().unwrap(), Size::new(982., 750.));
    ui.click("lab-start");
    assert!(app.get_lab_active(), "{}", app.get_lab_message());
    assert_eq!(app.get_lab_instances().len(), 3);
    app.invoke_send("lab-instance".into(), 1., 0., 0., 0.);
    assert!(app.get_lab_instances()[1].chosen);
    let actor = app.get_lab_actors()[0].key;
    app.invoke_send("lab-actor".into(), actor as f64, 0., 0., 0.);
    assert!(!app.get_lab_fields().is_empty());
    ui.update(|_| {});
    ui.click("lab-right");
    ui.click("lab-lag");
    assert_eq!(app.get_lab_lag(), 2);
    ui.click("lab-step");
    assert_eq!(app.get_lab_frame(), 1, "{}", app.get_lab_message());
    assert_eq!(app.get_lab_bars()[0].age, 1);
    app.set_lab_loss(40);
    for _ in 0..30 {
        app.invoke_action("lab-step".into());
        assert!(!app.get_lab_failed(), "{}", app.get_lab_message());
    }
    assert!(app.get_lab_dropped() > 0 && app.get_lab_bytes() > 0);
    app.set_lab_loss(0);
    app.set_lab_lag(0);
    for _ in 0..3 {
        app.invoke_action("lab-step".into());
    }
    let frame = app.get_lab_frame();
    for _ in 0..100 {
        if !app.get_lab_waiting() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        app.invoke_action("lab-poll".into());
    }
    assert_eq!(app.get_lab_frame(), frame);
    assert_eq!(app.get_lab_bars().last().unwrap().age, 0);
    assert!(
        app.get_lab_network().ends_with("0.0000"),
        "{}",
        app.get_lab_network()
    );
    app.invoke_action("lab-stop".into());
    assert!(!app.get_lab_active());
    assert!(!app.get_dirty() && !app.get_playing());
    assert_eq!(std::fs::read(root.join("arena.xrscene"))?, original);
    Ok(())
}

#[test]
fn two_collaborators_respect_authoritative_cell_locks() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        collaboration::{Collaborator, DocumentServer},
        map::{MapFile, WorldMap},
    };
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("map.xrscene");
    let mut map = WorldMap::new([16, 16], [32, 32])?;
    let a = map.place("a", [33, 32])?;
    let b = map.place("b", [256, 256])?;
    MapFile::new(&path).save(&map)?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?
        .block_on(async {
            let reg = xrack_ecs::Registry::default();
            let mut host =
                DocumentServer::open("127.0.0.1:0".parse().unwrap(), 4, &path, &reg).await?;
            let addr = host.address()?;
            let connect = tokio::spawn(async move {
                Ok::<_, std::io::Error>((
                    Collaborator::connect(addr).await?,
                    Collaborator::connect(addr).await?,
                ))
            });
            let wait = || tokio::time::sleep(std::time::Duration::from_millis(2));
            for _ in 0..200 {
                host.poll(&reg, |_| Ok(()))?;
                if connect.is_finished() {
                    break;
                }
                wait().await;
            }
            assert!(connect.is_finished());
            let (mut owner, mut other) = connect.await??;
            assert!(owner.reserve_cells((0..65).map(|x| [x, 0])).is_err());
            use xrack_game::collaboration::CellLeaseStatus;
            owner.reserve_cells([[0, 0], [1, 0], [1, 0]])?;
            assert_eq!(owner.cell_lease_status(), CellLeaseStatus::Pending);
            for _ in 0..100 {
                host.poll(&reg, |_| Ok(()))?;
                owner.sync(&map, &reg)?;
                other.sync(&map, &reg)?;
                if other.reserved_cells().count() == 2 && owner.reserved_cells().count() == 2 {
                    break;
                }
                wait().await;
            }
            assert!(owner.reserved_cells().any(|(_, _, own)| own));
            assert!(other.reserved_cells().any(|(_, _, own)| !own));
            assert_eq!(other.reserved_cells().count(), 2);
            other.reserve_cells([[1, 0], [2, 0]])?;
            for _ in 0..100 {
                host.poll(&reg, |_| Ok(()))?;
                owner.sync(&map, &reg)?;
                other.sync(&map, &reg)?;
                if other.cell_lease_status() == CellLeaseStatus::Occupied {
                    break;
                }
                wait().await;
            }
            assert_eq!(owner.cell_lease_status(), CellLeaseStatus::Held);
            assert_eq!(other.cell_lease_status(), CellLeaseStatus::Occupied);
            let mut edit = map.clone();
            edit.get_mut(b).unwrap().at = [140, 35];
            for _ in 0..100 {
                other.sync(&edit, &reg)?;
                host.poll(&reg, |_| Ok(()))?;
                if other.conflicted() {
                    break;
                }
                wait().await;
            }
            assert!(other.conflicted());
            assert_eq!(other.reserved_cells().count(), 2);
            assert!(!other.reserved_cells().any(|(_, _, own)| own));
            assert_eq!(host.document(), &map);
            let mut unlocked = other.accept_remote()?;
            owner.reserve_cell(None)?;
            for _ in 0..100 {
                host.poll(&reg, |_| Ok(()))?;
                other.sync(&unlocked, &reg)?;
                if other.reserved_cells().next().is_none() {
                    break;
                }
                wait().await;
            }
            assert!(other.reserved_cells().next().is_none());
            let baseline = host.revision();
            unlocked.get_mut(a).unwrap().at = [61, 42];
            for _ in 0..100 {
                other.sync(&unlocked, &reg)?;
                host.poll(&reg, |_| Ok(()))?;
                if host.revision() > baseline {
                    break;
                }
                wait().await;
            }
            assert_eq!(host.document(), &unlocked);
            Ok::<_, std::io::Error>(())
        })?;
    Ok(())
}

#[test]
fn skeletal_subtree_mask_leaves_opposite_wing_on_base_clip()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::{MeshAnimationBlend, MeshAnimationLayer, MeshAsset, MeshPlayback};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-space-tree".into());
    for _ in 0..8 {
        app.invoke_action("wb-space-mask".into());
        if app.get_work_data().mask == "Left" {
            break;
        }
    }
    assert_eq!(app.get_work_data().mask, "Left");
    app.invoke_send("wb-space-pad".into(), 0., 1., 0., 0.);
    let preview = app.get_work_data();
    let layer = &preview.mix.layers.snapshot()[0];
    let mesh = &preview.model;
    let Some(MeshAsset::Animated(rig)) = mesh.asset() else {
        panic!("expected animated model")
    };
    let index = |name: &str| {
        rig.nodes()
            .iter()
            .position(|n| mesh.node_at(n.source_node.into()).name == name)
            .unwrap()
    };
    let (left, right) = (index("Left"), index("Right"));
    let clip = |name: &str| MeshPlayback {
        clip: name.to_owned(),
        time: 0.2,
        looping: true,
    };
    let mut base = MeshAnimationBlend {
        from: clip(&preview.mix.center),
        ..Default::default()
    };
    let rest = rig.sampled_transforms(&base);
    base.layers = vec![
        MeshAnimationLayer::new(
            clip(&layer.clip),
            layer.root_node.clone(),
            layer.weight,
            &layer.mode,
        )
        .unwrap(),
    ]
    .into();
    let pose = rig.sampled_transforms(&base);
    assert_ne!(pose[left], rest[left]);
    assert_eq!(pose[right], rest[right]);
    Ok(())
}

#[test]
fn plugin_controls_validate_registration_and_live_widget_limits()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::{EditorPlugin, PropertyControl, PropertyEditor};
    struct Controls(bool);
    impl EditorPlugin for Controls {
        fn title(&self) -> &str {
            "Custom Properties"
        }
        fn describe(&self, _: &xrack_game::map::WorldMap, _: &[u32]) -> String {
            String::new()
        }
        fn property_editors(&self) -> &'static [PropertyEditor] {
            if self.0 {
                &[PropertyEditor {
                    component: "Appearance",
                    path: "yaw",
                    title: "Invalid",
                    control: PropertyControl::Slider {
                        min: 120,
                        max: -30,
                        step: 1,
                    },
                }]
            } else {
                &[
                    PropertyEditor {
                        component: "Appearance",
                        path: "yaw",
                        title: "Compass",
                        control: PropertyControl::Slider {
                            min: -180,
                            max: 180,
                            step: 10,
                        },
                    },
                    PropertyEditor {
                        component: "Appearance",
                        path: "scale",
                        title: "Gauge",
                        control: PropertyControl::Meter { min: 25, max: 300 },
                    },
                ]
            }
        }
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    assert!(studio::open_project_with_plugins(&root, vec![Box::new(Controls(true))]).is_err());
    let (mut app, _scope) =
        studio::open_project_with_plugins(&root, vec![Box::new(Controls(false))])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Compass".into());
    app.invoke_action("details-open".into());
    assert_eq!(app.get_details_step(), 10);
    assert_eq!(app.get_details_max(), 180);
    app.invoke_send("details-number".into(), 17., 0., 0., 0.);
    assert!(app.get_failed() && !app.get_dirty());
    app.invoke_send("details-number".into(), 30., 0., 0., 0.);
    assert_eq!(app.get_details_value(), "30");
    app.set_details_search("Gauge".into());
    app.invoke_action("details-filter".into());
    assert_eq!(app.get_details_kind(), 2);
    assert!(app.get_details_lock());
    app.set_details_draft("150".into());
    app.invoke_action("details-commit".into());
    assert!(app.get_failed());
    Ok(())
}

#[test]
fn project_material_history_survives_migration_export_install_and_stale_writers()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("source");
    projects::create(&root, "arena")?;
    let open = |dir: &std::path::Path| -> std::io::Result<_> {
        let (mut app, scope) = studio::open_project(dir, false)?;
        app.invoke_send("select".into(), 1., 0., 0., 0.);
        app.invoke_action("graph-material".into());
        if !app.get_graph_attached() {
            app.invoke_action("graph-example".into());
        }
        app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
        app.set_function_open(true);
        app.set_function_name("Panels".into());
        Ok((app, scope))
    };
    let (mut a, scope) = open(&root)?;
    let (mut stale, other) = open(&root)?;
    a.invoke_action("mf-store".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let catalog = root.join("materials.json");
    let v1 = std::fs::read(&catalog)?;
    stale.set_function_name("Stale".into());
    stale.invoke_action("mf-store".into());
    assert!(stale.get_failed());
    assert_eq!(std::fs::read(&catalog)?, v1);
    for n in [12., 18.] {
        a.invoke_send("graph-value".into(), 2., 0., n, 0.);
        a.invoke_action("mf-publish".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    }
    assert_eq!(a.get_function_revision(), 2);
    a.invoke_action("mf-previous".into());
    assert_eq!(a.get_function_revision(), 1);
    a.invoke_action("mf-revert".into());
    assert!(
        a.get_function_version().starts_with("v4"),
        "{}",
        a.get_notice()
    );
    a.invoke_action("save-all".into());
    let exchange = temp.path().join("library.json");
    a.set_function_path(exchange.to_string_lossy().into_owned());
    a.invoke_action("mf-export".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let saved = std::fs::read(&exchange)?;
    a.invoke_action("mf-export".into());
    assert!(a.get_failed());
    assert_eq!(std::fs::read(&exchange)?, saved);
    let imported = temp.path().join("imported");
    projects::create(&imported, "arena")?;
    let (mut target, _target) = open(&imported)?;
    target.set_function_path(exchange.to_string_lossy().into_owned());
    target.invoke_action("mf-import".into());
    assert!(
        !target.get_failed() && target.get_function_version().starts_with("v4"),
        "{}",
        target.get_notice()
    );
    target.invoke_action("mf-import".into());
    assert!(target.get_failed());
    assert_eq!(target.get_function_list().len(), 1);
    drop((a, scope, stale, other));
    let output = temp.path().join("output");
    studio::build_project(&root, &output, false)?;
    let package = temp.path().join("package");
    let installed = temp.path().join("installed");
    studio::cook(&root, "desktop", None, &package)?;
    studio::install(&package, None, &installed)?;
    for dir in [&output, &installed] {
        assert!(!dir.join(".xrack-recovery.layout").exists());
        let (mut app, _scope) = open(dir)?;
        app.invoke_send("mf-select".into(), 0., 0., 0., 0.);
        assert_eq!(app.get_function_name(), "Panels");
        assert!(app.get_function_version().starts_with("v4"));
        app.invoke_send("graph-node".into(), 3., 0., 0., 0.);
        app.invoke_action("mf-link-wrap".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
        assert_eq!(app.get_graph_nodes().len(), 6);
    }
    // A private layout cannot repopulate a deleted shared catalog.
    let encoded = String::from_utf8(v1)?;
    let start = encoded.find("\"library\": ").unwrap() + "\"library\": ".len();
    std::fs::write(
        root.join(".xrack-recovery.layout"),
        &encoded[start..encoded.rfind('}').unwrap()],
    )?;
    std::fs::remove_file(&catalog)?;
    let (mut isolated, _scope) = open(&root)?;
    isolated.invoke_action("save".into());
    assert!(!catalog.exists());
    std::fs::write(&catalog, b"{\"version\":2,\"library\":{}}")?;
    assert!(studio::open_project(&root, false).is_err());
    Ok(())
}

#[test]
fn nested_layer_plan_rejects_cycles_stale_review_and_preserves_offsets()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "empty")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let switch = |a: &mut Studio, scene: f64| {
        a.invoke_send("open-scene".into(), scene, 0., 0., 0.);
        a.invoke_action("layer-open".into());
    };
    let add = |a: &mut Studio, name: &str, source: f64| {
        a.set_layer_name(name.to_owned());
        a.invoke_send("layer-choose".into(), source, 0., 0., 0.);
        a.invoke_action("layer-compose".into());
    };
    app.invoke_action("new-scene".into());
    app.invoke_action("new-scene".into());
    switch(&mut app, 1.);
    add(&mut app, "Nested", 2.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    switch(&mut app, 0.);
    add(&mut app, "Root", 1.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_layer_members().len(), 2);
    let leaf = app.get_layer_members()[1].key;
    app.invoke_send("select".into(), leaf as f64, 0., 0., 0.);
    app.invoke_edit_transform(leaf, "x".into(), "530".into());
    assert_eq!(app.get_layer_moved(), 1, "{}", app.get_notice());
    switch(&mut app, 2.);
    add(&mut app, "Cycle", 0.);
    assert!(
        app.get_failed() && app.get_notice().contains("sublevel cycle"),
        "{}",
        app.get_notice()
    );
    app.invoke_edit_transform(1, "x".into(), "546".into());
    switch(&mut app, 0.);
    app.invoke_action("layer-preview".into());
    assert!(
        app.get_layer_review().contains("2 updates"),
        "{} {}",
        app.get_layer_review(),
        app.get_notice()
    );
    app.invoke_edit_transform(leaf, "x".into(), "523".into());
    app.invoke_action("layer-update".into());
    assert!(app.get_failed());
    app.invoke_action("layer-preview".into());
    app.invoke_action("layer-update".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(
        app.get_layer_members()[1].label.contains("1069.000"),
        "{}",
        app.get_layer_members()[1].label
    );
    app.invoke_action("layer-restore".into());
    assert_eq!(app.get_layer_moved(), 0);
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    studio::check_project(&root, 2)?;
    Ok(())
}

#[test]
fn pinned_tabs_restore_camera_and_draft_undo_stays_in_document()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("game");
    projects::create(&dir, "arena")?;
    let (mut app, owner) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-doc-pin".into());
    app.set_work_yaw(0.76);
    app.invoke_action("wb-space-tree".into());
    app.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.);
    app.invoke_action("wb-space-split".into());
    assert_eq!(app.get_work_lines().len(), 5);
    app.invoke_send("wb-tab".into(), 4., 0., 0., 0.);
    app.invoke_send("wb-focus".into(), 0., 0., 0., 0.);
    app.invoke_action("wb-tree-undo".into());
    assert_eq!(app.get_work_lines().len(), 3);
    app.invoke_action("wb-tree-redo".into());
    assert_eq!(app.get_work_lines().len(), 5);
    app.invoke_action("wb-close".into());
    assert!(!app.get_dirty());
    drop((app, owner));
    let (mut app, _owner) = studio::open_project(&dir, false)?;
    app.invoke_open_workbench();
    assert_eq!(app.get_work_tabs().len(), 1);
    assert!(app.get_work_tabs()[0].label.contains('★'));
    app.invoke_send("wb-focus".into(), 0., 0., 0., 0.);
    assert_eq!(app.get_work_mode(), 7);
    assert_eq!(app.get_work_yaw(), 0.76);
    assert!(!app.get_work_data().tree);
    Ok(())
}

#[test]
fn details_clipboard_and_reset_are_atomic_on_a_mixed_selection()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("game");
    projects::create(&dir, "arena")?;
    let (mut app, _owner) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Appearance.yaw".into());
    app.invoke_action("details-open".into());
    app.invoke_send("details-number".into(), 72., 0., 0., 0.);
    app.invoke_action("details-copy".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    assert!(app.get_details_pasteable());
    app.invoke_action("details-paste".into());
    assert_eq!(app.get_details_value(), "72");
    app.invoke_send("details-number".into(), 32., 0., 0., 0.);
    app.invoke_action("multi".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    assert!(app.get_details_mixed());
    app.invoke_action("details-copy".into());
    assert!(app.get_failed());
    app.invoke_action("details-reset".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, 0.);
    assert_eq!(app.get_points()[1].yaw, 0.);
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].yaw, 72.);
    assert_eq!(app.get_points()[1].yaw, 32.);
    Ok(())
}

#[test]
fn play_lab_retries_delayed_inputs_and_rejoins_after_history_eviction()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("game");
    projects::create(&dir, "arena")?;
    let (mut a, _scope) = studio::open_project(&dir, false)?;
    a.invoke_action("lab-open".into());
    a.invoke_action("lab-start".into());
    a.invoke_send("lab-instance".into(), 1., 0., 0., 0.);
    a.invoke_send("lab-actor".into(), 2., 0., 0., 0.);
    a.invoke_action("lab-possess".into());
    assert_eq!(a.get_lab_control(), 2);
    a.invoke_send("lab-instance".into(), 2., 0., 0., 0.);
    a.invoke_action("lab-possess".into());
    assert!(a.get_lab_failed());
    a.invoke_send("lab-instance".into(), 1., 0., 0., 0.);
    a.set_lab_input_lag(2);
    a.set_lab_uplink_loss(80);
    a.set_lab_jitter(4);
    a.invoke_send("lab-input".into(), 1., 0., 0., 0.);
    let step = |a: &mut Studio| {
        a.invoke_action("lab-step".into());
        assert!(!a.get_lab_failed(), "{}", a.get_lab_message());
    };
    step(&mut a);
    step(&mut a);
    assert_eq!(a.get_lab_up_dropped(), 0);
    for _ in 0..18 {
        step(&mut a);
    }
    assert!(a.get_lab_up_dropped() > 0 && a.get_lab_retries() > 0);
    a.set_lab_uplink_loss(0);
    for _ in 0..8 {
        step(&mut a);
    }
    a.invoke_action("lab-connect".into());
    assert!(!a.get_lab_connected());
    a.invoke_send("lab-input".into(), 0., 0., 0., 0.);
    assert!(a.get_lab_failed());
    for _ in 0..75 {
        step(&mut a);
    }
    assert!(a.get_lab_instances()[1].label.contains("Disconnect"));
    a.invoke_action("lab-connect".into());
    assert!(a.get_lab_connected(), "{}", a.get_lab_message());
    assert_eq!(a.get_lab_rejoins(), 1);
    a.set_lab_jitter(0);
    for _ in 0..5 {
        step(&mut a);
    }
    assert_eq!(a.get_lab_frame(), 108);
    a.invoke_action("lab-export".into());
    let csv = std::fs::read_to_string(a.get_lab_capture())?;
    assert_eq!(csv.lines().count(), 1 + 108 * 2);
    let last = csv
        .lines()
        .rev()
        .nth(1)
        .unwrap()
        .split(',')
        .collect::<Vec<_>>();
    assert_eq!(last.len(), 17);
    assert_eq!(last[14], "1");
    assert!(csv.lines().any(|r| r.contains(",false,")));
    assert!(
        a.get_lab_network().ends_with("0.0000"),
        "{}",
        a.get_lab_network()
    );
    a.invoke_action("lab-stop".into());
    assert!(!a.get_dirty());
    Ok(())
}

#[test]
fn sequencer_batch_edit_is_atomic_and_loop_respects_both_markers()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-sequencer-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("model".into());
    app.invoke_action("film-open".into());
    app.invoke_action("film-record".into());
    app.invoke_action("film-add".into());
    app.invoke_send("film-select".into(), 1., 3., 0., 0.);
    app.set_film_code("7".into());
    app.invoke_action("film-record".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("film-batch");
    ui.click("range-all");
    assert_eq!(ui.component().get_film_lane_count(), 4);
    ui.update(|a| {
        a.invoke_send("film-range-mark".into(), 0., 0., 0., 0.);
        a.set_film_delta("30".into());
    });
    ui.click("range-copy");
    let lanes = ui.component().get_film_lanes();
    assert_eq!(lanes[0].count, 2, "{}", ui.component().get_notice());
    assert_eq!(lanes[1].count, 2);
    assert_eq!(lanes[3].count, 2);
    ui.update(|a| a.invoke_send("film-range-mark".into(), 0., 0., 0., 0.));
    ui.click("range-copy");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_film_lanes()[3].count, 2);
    ui.update(|a| a.invoke_action("undo".into()));
    assert_eq!(ui.component().get_film_lanes()[0].count, 1);
    ui.update(|a| a.invoke_send("film-range-mark".into(), 24., 10., 0., 0.));
    ui.click("range-loop");
    assert!(ui.component().get_film_range_loop());
    assert_eq!(
        (
            ui.component().get_film_first(),
            ui.component().get_film_last()
        ),
        (10, 24)
    );
    ui.update(|a| {
        a.invoke_send("film-seek".into(), 23., 0., 0., 0.);
        a.invoke_action("film-play".into());
        a.invoke_action("film-step".into());
        assert_eq!(a.get_film_frame(), 24);
        a.invoke_action("film-step".into());
        assert_eq!(a.get_film_frame(), 10);
        assert!(a.get_film_running());
    });
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn effect_module_order_and_state_trees_survive_reopen() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-modules-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("quick-fx");
    ui.click("fx-graph-toggle");
    ui.click("fx-node-add");
    ui.click("fx-cycle");
    ui.click("fx-node-add");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        163.
    );
    ui.click("fx-node-up");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        151.
    );
    ui.click("fx-node-toggle");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        109.
    );
    ui.click("fx-apply");
    assert_eq!(ui.component().get_effects()[0].rate, 109.);
    ui.click("work-close");
    ui.update(|a| {
        a.invoke_action("animation-view".into());
        a.invoke_action("graph-open".into());
        a.invoke_action("graph-enable".into());
        a.invoke_action("wb-state-open".into());
        assert!(a.get_work_data().state_bound, "{}", a.get_notice());
        a.invoke_action("wb-space-tree".into());
        a.invoke_action("wb-space-apply".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert!(a.get_work_data().state_label.starts_with('●'));
        a.invoke_action("wb-space-state".into());
        assert!(!a.get_work_data().state_label.starts_with('●'));
        a.invoke_action("wb-space-load".into());
        assert!(!a.get_work_data().tree);
        a.invoke_action("wb-close".into());
        a.invoke_action("save".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    });
    let (mut reopened, _scope) = studio::open_project(&root, false)?;
    assert_eq!(reopened.get_effects()[0].rate, 109.);
    reopened.invoke_action("play".into());
    reopened.invoke_action("tick".into());
    assert!(!reopened.get_failed(), "{}", reopened.get_notice());
    assert!(!reopened.get_points()[0].mix.center.is_empty());
    // Force a transition from a mixed Idle state to a plain Travel clip.
    reopened.invoke_send("canvas".into(), 0., 0., 400., 240.);
    assert!(!reopened.get_failed(), "{}", reopened.get_notice());
    let mut transition = false;
    for _ in 0..12 {
        reopened.invoke_action("tick".into());
        let layers = reopened.get_points()[0].mix.layers.snapshot();
        transition |= layers
            .iter()
            .any(|l| l.clip == "Travel" && l.weight > 0. && l.weight < 1.);
    }
    assert!(
        transition,
        "expected a partial Travel layer during the transition"
    );
    assert!(reopened.get_points()[0].mix.center.is_empty());
    studio::check_project(&root, 5)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn painted_masks_and_model_batch_keep_separate_undo_history()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-batch-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_action("model".into());
    a.invoke_toggle_landscape();
    a.set_paint_stack(true);
    a.invoke_send("paint-layer-new".into(), 4., 0., 0., 0.);
    a.invoke_send("paint-ground".into(), 123., 160., 185., 143.);
    assert!(!a.get_failed(), "{}", a.get_notice());
    let painted = a.get_paint_rows()[0].label.clone();
    assert!(!painted.contains("  0 cells"), "{painted}");
    a.invoke_action("paint-layer-lock".into());
    a.invoke_send("paint-ground".into(), 123., 160., 185., 143.);
    assert!(a.get_failed() && a.get_paint_locked());
    a.invoke_action("undo".into());
    assert_eq!(a.get_paint_rows()[0].label, painted);
    a.invoke_toggle_landscape();
    let count = a.get_points().len();
    a.invoke_open_drawer();
    let mut ui = UiDriver::headless(a, Size::new(1200., 740.));
    ui.click("batch-toggle");
    ui.click("batch-select");
    let selected = ui.component().get_batch_count();
    assert!(selected >= 2, "{}", ui.component().get_notice());
    ui.click("batch-star");
    assert!(
        ui.component()
            .get_content_items()
            .iter()
            .all(|item| item.favorite && item.marked)
    );
    ui.update(|a| {
        a.set_content_search("prism".into());
        a.invoke_action("content-search".into());
    });
    assert_eq!(ui.component().get_content_items().len(), 1);
    assert_eq!(ui.component().get_batch_count(), selected);
    ui.click("batch-place");
    assert_eq!(
        ui.component().get_points().len(),
        count + selected as usize,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|a| a.invoke_action("undo".into()));
    assert_eq!(ui.component().get_points().len(), count);
    ui.update(|a| a.invoke_action("save".into()));
    let (mut b, _scope) = studio::open_project(&root, false)?;
    b.invoke_action("model".into());
    b.invoke_toggle_landscape();
    b.set_paint_stack(true);
    b.invoke_action("paint-layer-open".into());
    assert_eq!(b.get_paint_rows()[0].label, painted);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn authoritative_preview_assigns_seats_replays_input_and_checks_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let p = root.path().join("local");
    let other = root.path().join("different");
    projects::create(&p, "empty")?;
    projects::create(&other, "empty")?;
    let path = p.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.place("spawn", [420, 320])?;
    std::fs::write(path, map.to_scene()?)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&rt, async {
        assert!(
            studio::PlayServer::bind(&p, "0.0.0.0:0".parse()?, None)
                .await
                .is_err()
        );
        let host = studio::PlayServer::bind(&p, "127.0.0.1:0".parse()?, None).await?;
        let addr = host.address()?;
        let service = tokio::task::spawn_local(host.run());
        let (mut a, _owner) = studio::join_play(&p, addr, None, None).await?;
        let (mut b, _other) = studio::join_play(&p, addr, None, None).await?;
        assert!(
            a.get_remote_info().contains("#1"),
            "{}",
            a.get_remote_info()
        );
        assert!(b.get_remote_info().contains("#2"));
        assert!(studio::join_play(&other, addr, None, None).await.is_err());
        let (mut spectator, _watch) = studio::join_play(&p, addr, None, None).await?;
        assert!(spectator.get_remote_info().contains("Spectate"));
        spectator.invoke_send("canvas".into(), 0., 0., 440., 240.);
        assert!(spectator.get_failed());
        let initial = a.get_points()[0].x;
        a.invoke_send("canvas".into(), 0., 0., 440., 240.);
        assert_eq!(a.get_input_pending(), 1);
        assert!(a.get_prediction_steps() > 0);
        assert_ne!(a.get_points()[0].x, initial);
        a.invoke_action("remote-predict".into());
        assert_eq!(a.get_points()[0].x, initial);
        a.invoke_action("remote-predict".into());
        a.invoke_send("canvas".into(), 0., 0., 470., 240.);
        assert_eq!(a.get_input_pending(), 2);
        for _ in 0..20 {
            tokio::time::sleep(std::time::Duration::from_millis(16)).await;
            for client in [&mut a, &mut b, &mut spectator] {
                client.invoke_action("tick".into());
            }
        }
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert!(!b.get_failed(), "{}", b.get_notice());
        assert!((a.get_points()[0].x - initial).abs() > 0.01);
        assert!((b.get_points()[0].x - initial).abs() > 0.01);
        assert_eq!(a.get_input_pending(), 0);
        assert_eq!(a.get_input_ack(), 2);
        assert_eq!(
            b.get_prediction_steps(),
            0,
            "a peer must not replay another seat's inputs"
        );
        assert_eq!(spectator.get_prediction_steps(), 0);
        assert!(b.get_remote_info().contains("Corrections 0"));
        b.set_remote_panel(true);
        b.invoke_action("tick".into());
        assert!(
            b.get_remote_stats().contains("P95") && !b.get_remote_stats().contains("Sampling"),
            "{}",
            b.get_remote_stats()
        );
        b.invoke_action("remote-export".into());
        let csv = std::fs::read_to_string(b.get_remote_report())?;
        assert!(csv.starts_with("frame,rtt_us,rx_bytes,checked_actors,mismatch_actor"));
        assert!(csv.lines().skip(1).any(|l| l.ends_with(",2,0")));
        b.invoke_action("remote-sync".into());
        for _ in 0..40 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            b.invoke_action("tick".into());
            if b.get_remote_info().contains("Corrections 1") {
                break;
            }
        }
        assert!(
            b.get_remote_info().contains("Corrections 1"),
            "{}",
            b.get_notice()
        );
        b.invoke_send("canvas".into(), 0., 0., 414., 250.);
        b.invoke_action("remote-rollback".into());
        for _ in 0..75 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            b.invoke_action("tick".into());
            if b.get_verified_rollbacks() != 0 || b.get_replay_fallbacks() != 0 {
                break;
            }
        }
        assert_eq!(
            b.get_verified_rollbacks(),
            1,
            "{} {}",
            b.get_notice(),
            b.get_remote_stats()
        );
        assert!((1..=32).contains(&b.get_replayed_frames()));
        assert_eq!(b.get_input_pending(), 0);
        assert_eq!(b.get_replay_fallbacks(), 0);
        b.invoke_action("remote-tape".into());
        let path = std::path::PathBuf::from(b.get_remote_report());
        assert!(path.is_file(), "{}", b.get_notice());
        assert!(studio::verify_replay(&p, &path)? > 0);
        assert!(studio::verify_replay(&other, &path).is_err());
        service.abort();
        let _ = service.await;
        for _ in 0..50 {
            a.invoke_action("tick".into());
            if a.get_failed() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(a.get_failed());
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn state_blends_use_stable_node_ids_and_reject_dangling_references() {
    use xrack_game::{
        animation::{StateBlend, StateBlends},
        graph::MotionGraph,
    };
    let mut graph = MotionGraph::default();
    let mut states = StateBlends {
        entries: vec![StateBlend {
            node: graph.graph.entry,
            ..Default::default()
        }],
    };
    graph.graph.nodes.reverse();
    assert!(states.validate(&graph).is_ok());
    states.entries.push(states.entries[0].clone());
    assert!(states.validate(&graph).is_err());
    states.entries.pop();
    graph.graph.nodes.retain(|n| n.id != graph.graph.entry);
    assert!(states.validate(&graph).is_err());
}

#[test]
fn tool_bindings_search_across_levels_and_reopen_with_dock_position()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("tools");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_open_workbench();
    a.invoke_send("wb-bind-tool".into(), 0., 0., 0., 0.);
    a.invoke_send("wb-bind-side".into(), 0., 0., 0., 0.);
    a.invoke_send("wb-bind-side".into(), 0., 0., 0., 0.);
    assert_eq!(
        a.get_work_data().shortcuts.snapshot()[0].key,
        4,
        "{}",
        a.get_notice()
    );
    for (query, needle) in [
        ("@prism", "Model"),
        (".Animator", "Animator"),
        ("/scene", "Scene"),
        ("#scene 1", "scene"),
    ] {
        a.set_work_query(query.into());
        a.invoke_action("wb-search".into());
        assert!(
            a.get_work_rows().iter().any(|r| r.label.contains(needle)),
            "{query} {}",
            a.get_notice()
        );
    }
    a.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    assert!(!a.get_failed(), "{}", a.get_notice());
    assert_eq!(a.get_work_mode(), 0);
    assert!(!a.get_dirty());
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let mut event = xrack_runtime::KeyEvent {
        key: "F1".into(),
        ..Default::default()
    };
    event.modifiers.shift = true;
    ui.dispatch_focus_key(&event, true);
    ui.dispatch_focus_key(&event, false);
    assert_eq!(
        ui.component().get_work_mode(),
        4,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_work_side(), 1);
    Ok(())
}

#[test]
fn rig_bakes_clip_and_extracts_root_translation_transactionally()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("root-motion");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    let tip = a
        .get_work_bones()
        .iter()
        .find(|n| n.label == "Left tip")
        .unwrap()
        .node;
    a.invoke_send("wb-rig-length".into(), 2., 0., 0., 0.);
    a.invoke_send("wb-bone".into(), tip as f64, 0., 0., 0.);
    a.invoke_action("wb-control-foot".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    a.invoke_action("wb-control-pole".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    assert_eq!(a.get_work_data().pole_axis, 1);
    a.invoke_action("wb-control-sequence".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    assert!(!a.get_work_data().live_rig);
    a.invoke_action("save".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    studio::check_project(&root, 5)?;
    let data = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let saved = &data.scene.components(1).unwrap()["ClipEdits"];
    assert!(saved["pages.len"].parse::<usize>()? > 1);
    a.invoke_action("wb-undo".into());
    a.invoke_action("wb-control-root".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    a.invoke_action("wb-control-root".into());
    assert!(a.get_failed());
    a.invoke_action("wb-close".into());
    a.invoke_action("save".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let track = &map.scene.cinematic.as_ref().unwrap().actors[&1];
    assert!(track.poses.len() > 3 && track.poses.values().any(|v| v.mm != track.poses[&0].mm));
    assert_eq!(track.clips[&0].name, "Idle");
    studio::check_project(&root, 10)?;
    a.invoke_action("undo".into());
    a.invoke_action("film-open".into());
    assert_eq!(a.get_film_lanes().len(), 1);
    Ok(())
}

#[test]
fn pbr_inputs_compile_independent_of_order_and_diagnose_unused_nodes()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("packed");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_action("graph-material".into());
    a.invoke_action("graph-example".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    for k in [9., 10., 11., 12.] {
        a.invoke_send("graph-new".into(), k, 0., 0., 0.);
        assert!(!a.get_failed(), "{}", a.get_notice());
    }
    for (from, to) in [(1., 6.), (6., 7.), (1., 5.), (5., 3.)] {
        a.invoke_send("graph-connect".into(), from, to, 0., 0.);
        assert!(!a.get_failed(), "{from} -> {to} {}", a.get_notice());
    }
    let code = a.get_program_text();
    assert!(
        code.contains("result.roughness = clamp")
            && code.contains("input.view_direction")
            && code.contains("result.emissive = v")
    );
    a.invoke_send("graph-connect".into(), 8., 5., 0., 0.);
    assert!(a.get_failed());
    assert_eq!(a.get_program_text(), code);
    a.set_show_program(true);
    a.invoke_action("material-log".into());
    let issues = a.get_material_diagnostics();
    assert!(
        issues
            .iter()
            .any(|e| e.key == 8 && e.label.contains("Unused"))
    );
    assert!(issues.iter().any(|e| e.key == 7 && e.label.contains("L")));
    a.invoke_action("save".into());
    studio::check_project(&root, 2)?;
    Ok(())
}

#[test]
fn scene_stream_profile_roundtrips_and_is_undoable() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("lod");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_action("model".into());
    a.invoke_toggle_landscape();
    a.set_ground_mode(2);
    a.invoke_action("world-all".into());
    assert!(a.get_stream_quality().contains("5 × 5"));
    a.invoke_action("world-quality".into());
    assert!(
        a.get_stream_quality().contains("7 × 7"),
        "{}",
        a.get_notice()
    );
    a.invoke_action("undo".into());
    assert!(a.get_stream_quality().contains("5 × 5"));
    a.invoke_action("world-quality".into());
    a.invoke_action("world-quality".into());
    a.invoke_action("save".into());
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    assert_eq!(map.scene.stream_quality.radius(), 1);
    assert_eq!(map.scene.stream_quality.far_stride(), 8);
    a.invoke_action("world-budget".into());
    a.invoke_action("world-light".into());
    assert_eq!(a.get_indirect_mode(), 1);
    assert_eq!(a.get_budget_name(), "512 KiB");
    a.invoke_action("world-preview".into());
    assert!(a.get_playing(), "{}", a.get_notice());
    drain_cells(&mut a)?;
    assert!(a.get_resident_kib() <= 512);
    assert_eq!(a.get_scenery_pending(), 0);
    a.invoke_action("stop".into());
    a.invoke_action("save".into());
    let (b, _scope) = studio::open_project(&root, true)?;
    assert_eq!(b.get_indirect_mode(), 1);
    Ok(())
}

#[test]
fn floating_group_preserves_identity_drag_resize_and_layout()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("floating");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_preferences("tabs".into(), 0);
    a.invoke_dock(1, 4, 1.);
    a.invoke_dock(3, 4, 1.);
    a.invoke_dock(1, -1, 0.);
    assert_eq!(a.get_float_active(), 1, "{}", a.get_notice());
    assert_eq!(a.get_float_tabs().len(), 2);
    assert!(!a.get_content_items().is_empty());
    let mut ui = UiDriver::headless(a, Size::new(1200., 740.));
    let pane = ui.bounds("shelf-body");
    assert!(pane.x > 240. && pane.x + pane.width < 970.);
    let grip = ui.bounds("float-move");
    drag(
        &mut ui,
        [grip.x + 14., grip.y + 12.],
        [grip.x + 84., grip.y + 40.],
    )?;
    let moved = ui.bounds("shelf-body");
    assert!(
        moved.x > pane.x + 45. && moved.y > pane.y + 12.,
        "{moved:?}"
    );
    let grip = ui.bounds("float-size");
    drag(
        &mut ui,
        [grip.x + grip.width - 12., grip.y + 3.],
        [grip.x + grip.width + 28., grip.y + 28.],
    )?;
    assert!(ui.bounds("shelf-body").width > moved.width + 20.);
    let (mut r, _scope) = studio::open_project(&root, false)?;
    assert_eq!(r.get_float_active(), 1);
    assert!((r.get_float_width() - ui.component().get_float_width()).abs() < 1.);
    r.invoke_dock(1, 1, 1.);
    assert_eq!(r.get_right_active(), 1);
    assert_eq!(r.get_float_active(), 3);
    r.invoke_dock(3, 0, 1.);
    assert!(r.get_float_tabs().is_empty());
    assert!(!r.get_dirty());
    Ok(())
}

#[test]
fn multiplayer_conflicts_keep_other_edits_and_create_a_recovery_copy()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("review");
    projects::create(&root, "empty")?;
    let path = root.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.place("oak", [200, 205])?;
    std::fs::write(&path, map.to_scene()?)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    tokio::task::LocalSet::new().block_on(&rt, async {
        let mut host = studio::Authority::open("127.0.0.1:0".parse()?, &path).await?;
        let address = host.address()?;
        let task = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        let (mut a, _s1) = studio::join(address, root.join("first.xrscene"), &[]).await?;
        let (mut b, _s2) = studio::join(address, root.join("second.xrscene"), &[]).await?;
        let old = b.get_points()[0].x;
        a.invoke_send("move".into(), 1., 0., 0., 0.);
        a.invoke_send("select".into(), 2., 0., 0., 0.);
        a.invoke_send("move".into(), 0., 1., 0., 0.);
        let y = a.get_points()[1].z;
        b.invoke_send("move".into(), -1., 0., 0., 0.);
        let local = b.get_points()[0].x;
        assert!(local < old);
        for _ in 0..100 {
            a.invoke_action("sync-tick".into());
            if !a.get_dirty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        for _ in 0..100 {
            b.invoke_action("sync-tick".into());
            if b.get_conflict() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        assert!(b.get_conflict(), "{}", b.get_notice());
        b.invoke_action("resolve-open".into());
        assert!(b.get_resolve_open(), "{}", b.get_notice());
        assert_ne!(b.get_resolve_local(), b.get_resolve_remote());
        b.invoke_action("resolve-apply".into());
        assert!(b.get_failed() && b.get_conflict());
        b.invoke_action("resolve-local".into());
        b.invoke_action("resolve-apply".into());
        assert!(!b.get_failed() && !b.get_conflict(), "{}", b.get_notice());
        assert_eq!(b.get_points()[0].x, local);
        assert_eq!(b.get_points()[1].z, y);
        assert!(
            std::fs::read_dir(&root)?
                .flatten()
                .any(|f| f.file_name().to_string_lossy().starts_with("second.r"))
        );
        for _ in 0..100 {
            b.invoke_action("sync-tick".into());
            a.invoke_action("sync-tick".into());
            if a.get_points()[0].x == local && !b.get_dirty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        assert_eq!(a.get_points()[0].x, local);
        assert_eq!(a.get_points()[1].z, y);
        task.abort();
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn root_motor_uses_collision_and_matching_uses_actual_displacement()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("locomotion");
    projects::create(&root, "arena")?;
    let path = root.join("arena.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.scene.terrain = None;
    let mut data = map.scene.components(1).unwrap().clone();
    data.get_mut("Appearance")
        .unwrap()
        .insert("yaw".into(), "0".into());
    map.set_components(1, data)?;
    let wall = map.place("gate", [328, 334])?;
    map.set_components(
        wall,
        [(
            "Collider".to_string(),
            [
                ("$version".into(), "2".into()),
                ("shape".into(), "box".into()),
                ("radius".into(), "60".into()),
                ("bounce".into(), "0".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    std::fs::write(path, map.to_scene()?)?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_action("model".into());
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    a.invoke_send("wb-control-match".into(), 0., 0., 0., 0.);
    assert_eq!(a.get_work_data().gait_count, 1, "{}", a.get_notice());
    a.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
    a.invoke_send("wb-control-match".into(), 600., 0., 0., 0.);
    assert_eq!(a.get_work_data().gait_count, 2, "{}", a.get_notice());
    a.invoke_action("wb-control-contacts".into());
    assert!(a.get_failed());
    for label in ["Left tip", "Right tip"] {
        let n = a
            .get_work_bones()
            .iter()
            .find(|b| b.label == label)
            .unwrap()
            .node;
        a.invoke_send("wb-bone".into(), n as f64, 0., 0., 0.);
        a.invoke_action("wb-control-foot".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    }
    a.invoke_action("wb-control-contacts".into());
    assert_eq!(a.get_work_data().foot_count, 2, "{}", a.get_notice());
    assert!(a.get_work_data().live_rig);
    a.invoke_action("wb-control-balance".into());
    assert_eq!(a.get_work_data().balance_cm, 10, "{}", a.get_notice());
    a.invoke_action("wb-close".into());
    a.invoke_action("play".into());
    a.invoke_action("tick".into());
    assert_eq!(a.get_points()[0].mix.center, "Idle", "{}", a.get_notice());
    a.invoke_send("canvas".into(), 0., 0., 470., 220.);
    for _ in 0..6 {
        a.invoke_action("tick".into());
    }
    assert_eq!(a.get_points()[0].mix.center, "Travel", "{}", a.get_notice());
    a.invoke_action("stop".into());
    a.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    let track = a
        .get_work_lines()
        .iter()
        .find(|row| row.label.contains("Translation"))
        .unwrap()
        .key;
    a.invoke_send("wb-channel".into(), track as f64, 0., 0., 0.);
    a.invoke_send("wb-axis".into(), 0., 0., 0., 0.);
    a.set_work_seconds(0.4);
    a.set_work_text("3".into());
    a.invoke_action("wb-key-set".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    a.invoke_action("wb-control-drive".into());
    assert!(a.get_work_data().driving, "{}", a.get_notice());
    a.invoke_action("wb-close".into());
    a.invoke_action("save".into());
    let (mut b, _scope) = studio::open_project(&root, true)?;
    let start = b.get_points()[0].x;
    let mut far = start;
    for _ in 0..35 {
        b.invoke_action("tick".into());
        assert!(!b.get_failed(), "{}", b.get_notice());
        far = far.max(b.get_points()[0].x);
    }
    assert!(
        far > start + 0.45 && far < start + 1.8,
        "expected the capsule to stop before the wall, travelled {}",
        far - start
    );
    let path = root.join("arena.xrscene");
    let mut slope = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    slope.scene.terrain = Some(xrack_game::terrain::Terrain::sample(
        [36, 20],
        100,
        |[x, _]| (x * 12.).round() as i16,
        |_| xrack_game::terrain::Surface::Grass,
    )?);
    std::fs::write(&path, slope.to_scene()?)?;
    let (mut uphill, _s) = studio::open_project(&root, true)?;
    let initial = uphill.get_points()[0].base_y;
    let mut peak = initial;
    for _ in 0..35 {
        uphill.invoke_action("tick".into());
        assert!(!uphill.get_failed(), "{}", uphill.get_notice());
        let points = uphill.get_points();
        let row = &points[0];
        let ground = slope
            .scene
            .terrain
            .as_ref()
            .unwrap()
            .elevation([row.x, row.z * 20. / 22.5]);
        assert!(
            (row.base_y - ground).abs() < 0.025,
            "x={} y={} surface={ground}",
            row.x,
            row.base_y
        );
        peak = peak.max(row.base_y);
    }
    assert!(
        initial < -0.5 && peak > initial + 0.05 && peak < initial + 0.5,
        "{initial} -> {peak}"
    );
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(path)?)?;
    let library = &saved.scene.components(1).unwrap()["MotionMatching"];
    assert_eq!(library["feet.len"], "2");
    assert_ne!(library["clips[0].support[0]"], "0");
    Ok(())
}

#[test]
fn catalog_counts_unplaced_assets_and_reviews_unrelated_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("catalog");
    projects::create(&root, "arena")?;
    let path = root.join("assets.json");
    std::fs::copy(
        root.join("assets/prism.gltf"),
        root.join("assets/unassigned.gltf"),
    )?;
    let manifest=std::fs::read_to_string(&path)?.replacen(r#""assets": {"#,r#""assets": {"unassigned.gltf":{"file":"assets/unassigned.gltf","inputs":["assets/unassigned.gltf"],"revision":1},"#,1);
    std::fs::write(path, manifest)?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_open_workbench();
    app.set_work_query("!shift".into());
    app.invoke_action("wb-search".into());
    assert!(!app.get_work_rows().is_empty());
    app.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    assert_eq!(app.get_panel(), 8, "{}", app.get_notice());
    assert!(!app.get_plugin_staged() && !app.get_dirty());
    app.invoke_action("close-panel".into());
    app.invoke_open_drawer();
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("batch-toggle");
    assert_eq!(ui.component().get_unused_count(), 1);
    ui.click("batch-unused-only");
    assert_eq!(ui.component().get_content_items().len(), 1);
    assert_eq!(
        ui.component().get_content_items()[0].name,
        "unassigned.gltf"
    );
    ui.click("batch-unused-only");
    ui.click("batch-select");
    assert_eq!(ui.component().get_batch_count(), 3);
    ui.click("batch-review");
    let review = ui.component().get_work_data();
    assert!(
        review.review_import && review.info.contains("3 models"),
        "{} {}",
        review.info,
        ui.component().get_notice()
    );
    ui.click("impact-apply");
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_dirty());
    Ok(())
}

#[test]
fn restrictive_budget_defers_expensive_pages_without_stalling()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        authoring::DetailBudget,
        map::WorldMap,
        terrain::{Surface, Terrain},
    };
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("budget");
    projects::create(&root, "empty")?;
    let path = root.join("scene.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.scene.terrain = Some(Terrain::sample([128, 96], 40, |_| 0, |_| Surface::Grass)?);
    map.scene.detail_budget = DetailBudget::Small;
    std::fs::write(path, map.to_scene()?)?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_toggle_landscape();
    app.set_ground_mode(2);
    app.invoke_action("world-preview".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    drain_cells(&mut app)?;
    assert!(app.get_high_tiles() > 0 && app.get_deferred_cells() > 0);
    assert!(app.get_resident_kib() <= 512 && app.get_middle_tiles() > 0);
    assert!(app.get_terrain_tiles().len() > app.get_high_tiles() as usize);
    assert!(app.get_scenery_error().is_empty());
    Ok(())
}

#[test]
fn geometry_preflight_uses_real_static_pages_without_replacing_the_source()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("geometry");
    projects::create(&root, "arena")?;
    let file = root.join("assets/beacon.obj");
    let mut grid = String::new();
    const N: usize = 20;
    for i in 0..=N {
        for j in 0..=N {
            writeln!(grid, "v {i} 0 {j}")?;
        }
    }
    for i in 0..N {
        for j in 0..N {
            let k = i * (N + 1) + j + 1;
            writeln!(grid, "f {k} {} {}", k + 1, k + N + 1)?;
            writeln!(grid, "f {} {} {}", k + 1, k + N + 2, k + N + 1)?;
        }
    }
    std::fs::write(&file, &grid)?;
    let (mut a, _scope) = studio::open_project(&root, false)?;
    a.invoke_open_workbench();
    a.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    a.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    a.invoke_action("wb-geometry".into());
    assert!(a.get_work_data().study_pending, "{}", a.get_notice());
    for _ in 0..1000 {
        if !a.get_work_data().study_pending {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        a.invoke_action("wb-geometry-poll".into());
    }
    let rows = a.get_work_data().study_rows.snapshot();
    assert_eq!(rows.len(), 4, "{}", a.get_notice());
    assert!(rows[3].label.contains("Full resident"), "{}", rows[3].label);
    assert!(
        !rows[0].label.contains("Full resident"),
        "{}",
        rows[0].label
    );
    a.invoke_action("wb-geometry-close".into());
    assert!(!a.get_work_data().study_open);
    a.invoke_action("wb-geometry".into());
    a.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
    assert!(!a.get_work_data().study_open);
    a.invoke_action("wb-geometry".into());
    assert!(a.get_failed());
    assert_eq!(std::fs::read_to_string(&file)?, grid);
    assert!(!a.get_dirty());
    Ok(())
}

#[test]
fn nested_float_groups_collapse_and_preserve_single_ownership()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("tiles");
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_preferences("tabs".into(), 0);
    for i in [1, 3, 0] {
        app.invoke_dock(i, 4, 1.);
    }
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("float-split-x");
    assert!(
        ui.component().get_tiled_float(),
        "{}",
        ui.component().get_notice()
    );
    ui.update(|a| a.invoke_dock(3, -1, 0.));
    ui.click("float-split-y");
    assert!(ui.component().get_tile_material().shown);
    assert!(ui.component().get_tile_content().shown);
    assert!(ui.component().get_tile_tree().shown);
    let a = ui.bounds("tree-body");
    let b = ui.bounds("shelf-body");
    let c = ui.bounds("swatch-body");
    assert!(a.x > b.x && c.x == b.x && b.y < c.y);
    assert!(a.height > b.height && b.width >= 224.);
    let old = c.height;
    ui.click("float-grow");
    assert!(ui.bounds("swatch-body").height > old);
    let (mut reopened, _s) = studio::open_project(&dir, false)?;
    assert_eq!(
        reopened.get_tile_material(),
        ui.component().get_tile_material()
    );
    reopened.invoke_dock(1, 1, 0.);
    assert!(!reopened.get_tile_content().shown);
    assert_eq!(reopened.get_right_active(), 1);
    reopened.invoke_dock(3, -4, 0.);
    assert!(!reopened.get_tiled_float());
    assert_eq!(reopened.get_float_tabs().len(), 2);
    assert!(!reopened.get_dirty());
    Ok(())
}

#[test]
fn package_versions_validate_inertly_and_never_install_native_code()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("packages");
    let file = temp.path().join("tools.json");
    projects::create(&root, "arena")?;
    let (mut a, _s) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_action("plugin".into());
    a.invoke_action("package-open".into());
    a.set_package_path(file.to_string_lossy().into_owned());
    let package = |version: i32, value: i32, source: &str| {
        format!(
            r#"{{"format":1,"id":"xrack.example","version":[1,{version},0],"title":"Scene tools","entries":[{{"type":"tool","title":"Shift along X","host":"xrack.align","command":"shift","values":{{"value":{value}}}}},{{"type":"blueprint","title":"Actor logic","source":"{source}"}}]}}"#
        )
    };
    let source = include_str!("samples/functions.xr").replace('\n', "\\n");
    std::fs::write(&file, package(0, 12, "broken"))?;
    a.invoke_action("package-check".into());
    assert!(a.get_failed() && !a.get_package_pending());
    std::fs::write(&file, package(0, 2048, &source))?;
    a.invoke_action("package-check".into());
    assert!(a.get_failed());
    for (n, value) in [(0, 33), (1, 44)] {
        std::fs::write(&file, package(n, value, &source))?;
        a.invoke_action("package-check".into());
        assert!(a.get_package_pending(), "{}", a.get_notice());
        a.invoke_action("package-install".into());
        assert!(!a.get_failed() && !a.get_dirty(), "{}", a.get_notice());
        assert_eq!(a.get_package_entries().len(), 2);
    }
    a.invoke_action("package-check".into());
    assert!(a.get_failed());
    a.invoke_action("package-toggle".into());
    a.invoke_send("package-use".into(), 0., 0., 0., 0.);
    assert!(a.get_failed());
    let (mut b, _owner) = studio::open_project(&root, false)?;
    b.invoke_send("select".into(), 1., 0., 0., 0.);
    b.invoke_action("plugin".into());
    b.invoke_action("package-open".into());
    assert!(!b.get_package_enabled() && b.get_package_rollback());
    b.invoke_action("package-rollback".into());
    assert!(b.get_package_name().contains("1.0.0"));
    b.invoke_action("package-toggle".into());
    b.invoke_send("package-use".into(), 0., 0., 0., 0.);
    assert!(!b.get_dirty() && !b.get_plugin_staged());
    assert_eq!(b.get_plugin_value(), 33);
    b.invoke_action("package-open".into());
    b.invoke_send("package-use".into(), 1., 0., 0., 0.);
    assert_eq!(b.get_panel(), 10);
    assert_eq!(b.get_xr_buffer(), include_str!("samples/functions.xr"));
    assert!(!b.get_dirty());
    b.invoke_action("xr-apply".into());
    assert!(!b.get_failed() && b.get_dirty(), "{}", b.get_notice());
    Ok(())
}

#[test]
fn distant_models_keep_material_identity_until_near_instances_replace_them()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::{MapFile, WorldMap};
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("materials");
    projects::create(&project, "patrol")?;
    let path = project.join("scene.xrscene");
    let mut m = WorldMap::new([32, 20], [32, 32])?;
    m.place("spawn", [512, 320])?;
    let a = m.place("beacon.obj", [30, 310])?;
    let b = m.place("beacon.obj", [44, 310])?;
    m.set_components(
        b,
        [(
            "Appearance".into(),
            [("yaw".into(), "32".into()), ("scale".into(), "135".into())].into(),
        )]
        .into(),
    )?;
    std::fs::write(path, m.to_scene()?)?;
    let out = tmp.path().join("packed");
    studio::build_project(&project, &out, true)?;
    let packed = out.join("content.xrgame");
    let mut disk = MapFile::new(packed.join("scene.xrscene"));
    let map = disk.load_streaming(|_| Ok(()))?;
    let page = map
        .scene
        .scenery
        .as_ref()
        .unwrap()
        .pages()
        .iter()
        .find(|p| p.models.contains_key(&a))
        .unwrap();
    assert_eq!(page.models[&b].euler[1], 32);
    let (mut player, _scope) = studio::open_project(&packed, true)?;
    drain_cells(&mut player)?;
    assert_eq!(player.get_material_proxies(), 2);
    assert!(
        player
            .get_distant_batches()
            .iter()
            .any(|v| v.kind == 3 && v.table.count() == 2 && v.model.bounds().valid())
    );
    player.invoke_send("canvas".into(), 71., 234., 71., 234.);
    for _ in 0..220 {
        player.invoke_action("tick".into());
    }
    drain_cells(&mut player)?;
    assert_eq!(player.get_material_proxies(), 0);
    assert!(
        player.get_static_ids().contains(&(a as i64))
            && player.get_static_ids().contains(&(b as i64))
    );
    Ok(())
}

#[test]
fn workspace_dependencies_guard_install_rollback_and_uninstall()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("extensions");
    projects::create(&root, "empty")?;
    let file = temp.path().join("ext.json");
    let package = |id: &str, n: u32, deps: &str| {
        format!(
            r#"{{"format":1,"api":1,"id":"{id}","title":"{id}","version":[1,{n},0],"requires":{deps},"entries":[{{"type":"tool","host":"xrack.align","command":"shift","title":"Shift","values":{{"value":1}}}}]}}"#
        )
    };
    let a = package("a", 0, "{}");
    let b = package("b", 1, r#"{"a":{"min":[1,1,0],"before":[2,0,0]}}"#);
    std::fs::write(&file, &b)?;
    assert!(studio::inspect_extension(&root, &file).is_err());
    assert!(studio::extension_catalog()?.contains("xrack.align"));
    let (mut ui, _guard) = studio::open_project(&root, false)?;
    ui.invoke_action("plugin".into());
    ui.invoke_action("package-open".into());
    ui.set_package_path(file.to_string_lossy().into_owned());
    for body in [a, package("a", 1, "{}"), b.clone()] {
        std::fs::write(&file, &body)?;
        studio::inspect_extension(&root, &file)?;
        ui.invoke_action("package-check".into());
        assert!(ui.get_package_pending(), "{}", ui.get_notice());
        ui.invoke_action("package-install".into());
        assert!(!ui.get_failed(), "{}", ui.get_notice());
    }
    ui.invoke_send("package-pick".into(), 0., 0., 0., 0.);
    assert!(ui.get_package_dependencies().contains("by b Use"));
    for action in [
        "package-toggle",
        "package-rollback",
        "package-remove",
        "package-remove",
    ] {
        ui.invoke_action(action.into());
        assert!(ui.get_package_enabled());
        assert!(ui.get_package_name().contains("1.1.0"));
    }
    assert!(ui.get_failed());
    let cyclic = package("a", 2, r#"{"b":{"min":[1,0,0],"before":[2,0,0]}}"#);
    for body in [
        cyclic,
        b.replace(r#""api":1"#, r#""api":9"#),
        package("a", 2, "{}").replace("[1,2,0]", "[2,0,0]"),
    ] {
        std::fs::write(&file, body)?;
        assert!(studio::inspect_extension(&root, &file).is_err());
        ui.invoke_action("package-check".into());
        assert!(ui.get_failed() && !ui.get_package_pending());
    }
    assert_eq!(ui.get_packages().len(), 2);
    assert!(!ui.get_dirty());
    Ok(())
}
#[test]
fn physical_replay_rebuilds_gravity_and_reports_first_divergence()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("physical");
    let tape = temp.path().join("flight.xrreplay");
    projects::create(&root, "empty")?;
    let file = root.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let id = map.place("box", [200, 200])?;
    map.set_components(
        id,
        [(
            "Motion".into(),
            [
                ("gravity".into(), "true".into()),
                ("height".into(), "5".into()),
                ("speed".into(), "0".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    std::fs::write(file, map.to_scene()?)?;
    studio::record_replay(&root, &tape, 110)?;
    assert!(studio::record_replay(&root, &tape, 8).is_err());
    assert_eq!(studio::verify_replay(&root, &tape)?, 110);
    let mut data: serde_json::Value = serde_json::from_slice(&std::fs::read(&tape)?)?;
    let byte = data["checks"][0][0].as_u64().unwrap();
    data["checks"][0][0] = (byte ^ 1).into();
    let raw = serde_json::to_vec(&data)?;
    std::fs::write(&tape, raw)?;
    assert!(
        studio::verify_replay(&root, &tape)
            .unwrap_err()
            .to_string()
            .contains("frame 1")
    );
    Ok(())
}

#[test]
fn authoritative_tapes_replay_after_animated_properties_and_falling_bodies()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async {
        for physical in [false, true] {
            let project = tmp.path().join(format!("world-{physical}"));
            projects::create(&project, "arena")?;
            let file = project.join("arena.xrscene");
            let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
            let mut data = map.scene.components(1).unwrap().clone();
            data.insert(
                "XRack".into(),
                [("source".into(), include_str!("samples/functions.xr").into())].into(),
            );
            map.set_components(1, data)?;
            if physical {
                let id = map.place("crate", [376, 257])?;
                map.set_components(
                    id,
                    [(
                        "Motion".into(),
                        [
                            ("height".into(), "8".into()),
                            ("speed".into(), "0".into()),
                            ("gravity".into(), "true".into()),
                        ]
                        .into(),
                    )]
                    .into(),
                )?;
            }
            std::fs::write(file, map.to_scene()?)?;
            let server = studio::PlayServer::bind(&project, "127.0.0.1:0".parse()?, None).await?;
            let addr = server.address()?;
            let server = tokio::task::spawn_local(server.run());
            let tape = project.join("audit.xrreplay");
            let report =
                studio::check_play_recording(&project, addr, None, None, 46, Some(&tape)).await;
            server.abort();
            report?;
            let tick = studio::verify_replay(&project, &tape)?;
            assert!(tick >= 46);
            let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&tape)?)?;
            let base = data["base"]["tick"].as_u64().unwrap();
            assert_eq!(base == 0, physical);
            assert_eq!(tick - base, data["checks"].as_array().unwrap().len() as u64);
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn graph_duplicate_and_guard_are_checked_source_edits() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("test.xrscene");
    let (mut app, _scope) = studio::open(&path, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    let template = app.get_xr_source();
    app.invoke_action("xr-duplicate".into());
    assert!(app.get_failed());
    app.invoke_send("xr-select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-guard".into());
    assert!(
        app.get_failed(),
        "a live local cannot move out of the scope of its users"
    );
    assert_eq!(app.get_xr_source(), template);
    app.invoke_action("xr-duplicate".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(
        app.get_xr_source()
            .contains("let value1 = frame * 2 % 360;")
    );
    assert_eq!(app.get_xr_key(), 2);
    app.invoke_action("undo".into());
    assert_eq!(app.get_xr_source(), template);
    app.invoke_send("xr-select".into(), 2., 0., 0., 0.);
    app.invoke_action("xr-duplicate".into());
    assert_eq!(app.get_xr_source().matches("if hp < 50").count(), 2);
    assert_eq!(app.get_xr_key(), 5);
    app.invoke_action("undo".into());
    app.invoke_send("xr-select".into(), 3., 0., 0., 0.);
    app.invoke_action("xr-guard".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_xr_source().contains("if true {"));
    app.invoke_action("xr-preview".into());
    assert!(app.get_xr_result().contains("125%"));
    app.invoke_action("save".into());
    let (mut next, _owner) = studio::open(&path, &[])?;
    next.invoke_send("select".into(), 1., 0., 0., 0.);
    next.invoke_action("xr-open".into());
    assert_eq!(next.get_xr_source(), app.get_xr_source());
    Ok(())
}

#[test]
fn language_switch_preserves_draft_and_follows_user_between_projects()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    let settings = temp.path().join("user-settings");
    projects::create(&first, "arena")?;
    projects::create(&second, "empty")?;
    let scene = first.join("arena.xrscene");
    let saved = std::fs::read(&scene)?;
    let (mut app, _scope) = studio::open_project(&first, false)?;
    studio::configure_language(&mut app, Some(&settings));
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert_eq!(ui.component().get_ui_language(), "en-US");
    let before = ui.component().get_points()[0].x;
    ui.update(|app| app.invoke_send("move".into(), 1., 0., 0., 0.));
    let moved = ui.component().get_points()[0].x;
    assert_ne!(moved, before);
    assert!(ui.component().get_dirty());
    ui.click("language-zh");
    assert_eq!(ui.node("undo").text("text"), Some("撤销"));
    assert!(display_status(ui.component()).contains("个模型"));
    assert_eq!(ui.component().get_focus_id(), 1);
    assert_eq!(ui.component().get_points()[0].x, moved);
    assert!(ui.component().get_dirty());
    assert_eq!(std::fs::read(&scene)?, saved);
    assert_eq!(
        std::fs::read_to_string(settings.join("language.txt"))?.trim(),
        "zh-CN"
    );
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, before);
    ui.click("play");
    assert!(display_status(ui.component()).contains("试玩中"));
    assert!(ui.component().get_hint().contains("点击移动"));
    ui.click("language-en");
    assert!(ui.component().get_playing());
    assert_eq!(ui.node("stop").text("text"), Some("Stop"));
    ui.click("stop");
    ui.update(|u| u.invoke_toggle_library_window());
    let windows = ui.component().secondary_windows().unwrap();
    let mut library = UiDriver::headless(windows[0].mount().unwrap(), Size::new(720., 460.));
    assert_eq!(
        library.node("place-here").text("text"),
        Some("Place in main view")
    );
    ui.click("files");
    ui.click("hub-zh");
    library.update(|_| {});
    assert_eq!(
        library.node("place-here").text("text"),
        Some("在主视图放置")
    );
    assert!(ui.component().get_hub());
    assert_eq!(ui.component().get_ui_language(), "zh-CN");
    let (mut other, _guard) = studio::open_project(&second, false)?;
    studio::configure_language(&mut other, Some(&settings));
    assert_eq!(other.get_ui_language(), "zh-CN");
    assert!(!other.get_dirty());
    other.invoke_select_language("xx-XX".into());
    assert_eq!(other.get_ui_language(), "zh-CN");
    assert_eq!(
        std::fs::read_to_string(settings.join("language.txt"))?.trim(),
        "zh-CN"
    );
    Ok(())
}

#[test]
fn invalid_preferences_do_not_prevent_session_language_changes()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let preference = temp.path().join("language.txt");
    std::fs::write(&preference, "unsupported")?;
    let mut editor = Studio::new();
    studio::configure_language(&mut editor, Some(temp.path()));
    assert_eq!(editor.get_ui_language(), "en-US");
    editor.invoke_select_language("zh-CN".into());
    assert_eq!(editor.get_ui_language(), "zh-CN");
    assert_eq!(std::fs::read_to_string(&preference)?.trim(), "zh-CN");

    // A regular file cannot be used as a settings directory.
    studio::configure_language(&mut editor, Some(&preference));
    editor.invoke_select_language("zh-CN".into());
    assert!(editor.get_failed());
    assert_eq!(editor.get_ui_language(), "zh-CN");
    assert_eq!(std::fs::read_to_string(preference)?.trim(), "zh-CN");
    Ok(())
}

#[test]
fn linked_sources_guard_conflicts_and_reload_live_world() -> Result<(), Box<dyn std::error::Error>>
{
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("project");
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    let run = |a: &mut Studio, command: &str| {
        a.invoke_action(command.into());
        assert!(!a.get_failed(), "{command} · {}", a.get_notice());
    };
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    run(&mut app, "xr-open");
    run(&mut app, "xr-create");
    let original = app.get_xr_source();
    app.set_xr_file("scripts/../Bad.xr".into());
    app.invoke_action("xr-file-link".into());
    assert!(app.get_failed());
    assert!(!dir.join("Bad.xr").exists());
    let name = "scripts/Spin.xr";
    let file = dir.join(name);
    app.set_xr_file(name.into());
    run(&mut app, "xr-file-link");
    assert_eq!(std::fs::read_to_string(&file)?, original);
    assert!(app.get_xr_watch_files());
    assert_eq!(app.get_xr_linked_file(), name);
    run(&mut app, "save");
    let fast = original.replace("frame * 2", "frame * 5");
    let slow = original.replace("frame * 2", "frame * 3");
    std::fs::write(&file, &fast)?;
    run(&mut app, "xr-file-tick");
    assert_eq!(app.get_xr_buffer(), fast);
    run(&mut app, "undo");
    assert_eq!(app.get_xr_source(), original);
    run(&mut app, "xr-file-tick");
    assert_eq!(app.get_xr_source(), original);
    run(&mut app, "redo");
    app.set_xr_buffer(slow.clone());
    std::fs::write(&file, &original)?;
    app.invoke_action("xr-file-tick".into());
    assert!(app.get_failed());
    assert_eq!(app.get_xr_buffer(), slow);
    run(&mut app, "xr-apply");
    assert!(app.get_xr_file_dirty());
    for cmd in ["xr-file-write", "save"] {
        app.invoke_action(cmd.into());
        assert!(app.get_failed(), "{cmd}");
        assert_eq!(std::fs::read_to_string(&file)?, original);
    }
    run(&mut app, "xr-file-reload");
    assert_eq!(app.get_xr_source(), original);
    app.set_xr_buffer(slow.clone());
    run(&mut app, "xr-apply");
    run(&mut app, "xr-file-write");
    assert_eq!(std::fs::read_to_string(&file)?, slow);
    run(&mut app, "save");
    run(&mut app, "play");
    run(&mut app, "pause");
    run(&mut app, "step");
    assert_eq!(app.get_points()[0].yaw, 3.);
    run(&mut app, "spawn");
    std::fs::write(&file, "invalid")?;
    app.invoke_action("xr-file-tick".into());
    assert!(app.get_failed());
    run(&mut app, "step");
    assert_eq!(app.get_points()[0].yaw, 6.);
    std::fs::write(&file, &fast)?;
    run(&mut app, "xr-file-tick");
    run(&mut app, "step");
    assert_eq!(app.get_points()[0].yaw, 15.);
    assert_eq!(app.get_points().last().unwrap().yaw, 15.);
    run(&mut app, "stop");
    let output = tmp.path().join("snapshot");
    studio::build_project(&dir, &output, false)?;
    assert_eq!(std::fs::read_to_string(output.join(name))?, fast);
    std::fs::remove_file(&file)?;
    assert_eq!(studio::check_project(&output, 4)?, 4);
    assert!(studio::check_project(&dir, 0).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(output.join(name), &file)?;
        assert!(studio::check_project(&dir, 0).is_err());
    }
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

#[test]
fn paused_spawn_becomes_an_undoable_registered_prefab() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("project");
    projects::create(&dir, "empty")?;
    let profile = studio::GameProfile::new()?.with::<rotor::RotorModule>()?;
    let path = dir.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut data = Default::default();
    profile.attach_data(&mut data, "Rotor")?;
    map.set_components(1, data)?;
    std::fs::write(&path, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project_with_profile(&dir, true, profile.clone())?;
    app.invoke_action("keep-spawn".into());
    assert!(app.get_failed() && app.get_playing());
    app.invoke_action("spawn".into());
    assert!(app.get_can_keep_spawn());
    app.invoke_action("keep-spawn".into());
    assert!(app.get_failed() && app.get_playing());
    app.invoke_action("pause".into());
    app.invoke_action("step".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("keep-spawn");
    assert!(
        !ui.component().get_playing(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_linked_prefab());
    ui.click("undo");
    assert_eq!(ui.component().get_points().len(), 1);
    ui.click("redo");
    assert_eq!(ui.component().get_points().len(), 2);
    ui.click("save");
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert_eq!(map.scene.prefabs().len(), 1);
    let fields = map.scene.components(map.objects[1].id).unwrap();
    assert_eq!(fields["Rotor"]["angle"], "7");
    assert!(!fields.keys().any(|name| name.starts_with("studio.")));
    assert_eq!(studio::check_project_with_profile(&dir, 2, profile)?, 2);
    Ok(())
}

#[test]
fn native_review_keeps_local_overrides_until_selected_and_rejects_stale_data()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{EditChoice, WorldMap},
        scenes::SceneCatalog,
    };
    let root = tempfile::tempdir()?;
    let dir = root.path().join("native");
    projects::create(&dir, "empty")?;
    let profile = studio::GameProfile::new()?.with::<rotor::RotorModule>()?;
    let mut catalog = SceneCatalog::default();
    catalog.set_modules(profile.modules())?;
    std::fs::write(dir.join("scenes.json"), catalog.encode()?)?;
    std::fs::create_dir(dir.join("scripts"))?;
    std::fs::write(dir.join(rotor::NAME), rotor::SCRIPT)?;
    let mut defaults = profile.declarations("scene")?;
    let r = defaults[0].components.get_mut("Rotor").unwrap();
    r.insert("angle".into(), "10".into());
    r.insert("step".into(), "3".into());
    let initial = WorldMap::new([32, 20], [32, 32])?;
    let plan = initial.regenerate(defaults, &profile, |_| Ok(EditChoice::Local))?;
    let mut map = plan.preview().clone();
    let id = map.generated_id("rotor.main").unwrap();
    let mut data = map.scene.components(id).unwrap().clone();
    data.get_mut("Rotor")
        .unwrap()
        .insert("angle".into(), "90".into());
    map.set_components(id, data)?;
    map.set_label(id, "Edited")?;
    let path = dir.join("scene.xrscene");
    std::fs::write(&path, map.to_scene()?)?;
    let allowed = studio::GameProfile::new()?.allow::<rotor::RotorModule>()?;
    let (app, _scope) = studio::open_project_with_profile(&dir, false, allowed)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("files");
    ui.click("sync-native");
    assert_eq!(
        ui.component().get_review_mode(),
        4,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_review_options().len(), 1);
    assert!(!ui.component().get_review_options()[0].chosen);
    ui.click("review-commit");
    ui.click("save");
    let merged = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let values = &merged.scene.components(id).unwrap()["Rotor"];
    assert_eq!(values["angle"], "90");
    assert_eq!(values["step"], "7");
    assert_eq!(merged.label(id), Some("Edited"));
    ui.click("undo");
    ui.click("files");
    ui.click("sync-native");
    ui.update(|app| app.invoke_send("review-native-toggle".into(), 0., 0., 0., 0.));
    assert!(
        ui.component().get_review_options()[0].chosen,
        "{}",
        ui.component().get_notice()
    );
    ui.click("review-commit");
    ui.click("save");
    let accepted = WorldMap::from_scene(&std::fs::read(&path)?)?;
    assert_eq!(
        accepted.scene.components(id).unwrap()["Rotor"]["angle"],
        "0"
    );
    assert_eq!(accepted.generated_id("rotor.main"), Some(id));
    Ok(())
}

#[test]
fn project_readers_share_file_checks_and_preserve_distinct_version_policies() -> std::io::Result<()>
{
    use std::fs;
    use studio::{GameProject, ProjectDocument};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    let game = GameProject {
        game: "sample",
        validate: xrack_game::map::WorldMap::validate,
    };
    let map = xrack_game::map::WorldMap::new([16, 16], [32, 32])?;
    game.create(&root, &[("Start", map.clone())])?;
    let file = root.join("game.json");
    let original = fs::read(&file)?;
    let path = game.level(&root, None)?;
    assert_eq!(ProjectDocument::load(&root, None)?.path, path);
    let rejected = || {
        assert!(game.level(&root, None).is_err());
        assert!(ProjectDocument::load(&root, None).is_err());
    };
    for levels in [
        vec!["Start", "Start"],
        vec!["Start", "../Other"],
        vec!["Other"],
    ] {
        fs::write(
            &file,
            serde_json::to_vec(
                &serde_json::json!({"version":1,"game":"sample","entry":"Start","levels":levels}),
            )?,
        )?;
        rejected();
    }
    fs::write(&file, [original.as_slice(), &vec![b' '; 16384]].concat())?;
    rejected();
    let mut extra: serde_json::Value = serde_json::from_slice(&original)?;
    extra["requires"] = serde_json::json!(["simulation"]);
    extra["scene_schema"] = 2.into();
    fs::write(&file, serde_json::to_vec(&extra)?)?;
    assert!(game.level(&root, None).is_err());
    let linked = ProjectDocument::load(&root, None)?;
    let copy = linked.save_copy(&linked.bytes, None)?;
    let reopened = ProjectDocument::load(copy.parent().unwrap(), None)?;
    assert_eq!(reopened.requires, ["simulation"]);
    assert_eq!(reopened.schema, 2);
    assert_eq!(reopened.bytes, linked.bytes);
    #[cfg(unix)]
    {
        let real = root.join("original.json");
        fs::write(&real, original)?;
        fs::remove_file(&file)?;
        std::os::unix::fs::symlink(real, file)?;
        rejected();
    }
    Ok(())
}

#[test]
fn project_center_keeps_pins_and_recovers_without_changing_the_saved_scene()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let config = tmp.path().join("settings");
    let first = tmp.path().join("Harbor.xrgame");
    let second = tmp.path().join("Summit.xrgame");
    let third = tmp.path().join("Orchard.xrgame");
    for root in [&first, &second, &third] {
        projects::create(root, "empty")?;
    }
    let settings = config.to_string_lossy().into_owned();
    let scene = first.join("scene.xrscene");
    let saved = std::fs::read(&scene)?;
    let changed;
    {
        let (mut ui, _scope) = studio::open_project(&first, false)?;
        ui.invoke_request_file("history-init".into(), settings.clone());
        assert!(!ui.get_history_warning());
        let mut app = UiDriver::headless(ui, Size::new(1200., 740.));
        app.update(|ui| ui.invoke_send("move".into(), 1., 0., 0., 0.));
        changed = app.component().get_points()[0].x;
        app.click("files");
        app.click("hub-checkpoint");
        assert!(
            !app.component().get_failed(),
            "{}",
            app.component().get_notice()
        );
        assert!(first.join(".xrack-recovery").exists());
    }
    assert_eq!(saved, std::fs::read(&scene)?);
    let (mut a, _scope_a) = studio::open_project(&second, false)?;
    a.invoke_request_file("history-init".into(), settings.clone());
    assert!(a.get_recent_files()[0].recovery);
    let (mut b, _scope_b) = studio::open_project(&third, false)?;
    b.invoke_request_file("history-init".into(), settings.clone());
    // Window A pins the first project while B's insertion is still absent
    // from A's view. The stale index must never pin a different file.
    a.invoke_request_file("history-pin".into(), "0".into());
    assert_eq!(a.get_recent_files().len(), 2);
    assert!(a.get_recent_files()[0].pinned);
    b.invoke_request_file("history-refresh".into(), String::new());
    assert_eq!(b.get_recent_files()[0].label, "Harbor.xrgame");
    assert!(b.get_recent_files()[0].pinned);
    b.invoke_request_file("history-search".into(), "sUmMiT".into());
    assert_eq!(b.get_recent_files().len(), 1);
    assert_eq!(b.get_recent_files()[0].label, "Summit.xrgame");
    let key = b.get_recent_files()[0].key.to_string();
    b.invoke_request_file("history-remove".into(), key);
    assert!(b.get_recent_files().is_empty());
    assert!(second.join("scene.xrscene").is_file());
    b.invoke_request_file("history-search".into(), String::new());
    b.invoke_request_file("recent".into(), "0".into());
    assert!(b.get_recoverable());
    b.set_hub(true);
    let mut app = UiDriver::headless(b, Size::new(1200., 740.));
    app.click("hub-restore");
    assert!(!app.component().get_hub());
    assert_eq!(app.component().get_points()[0].x, changed);
    assert_eq!(saved, std::fs::read(&scene)?);
    assert!(app.component().get_dirty());
    let (mut fresh, _scope) = studio::open_project(&second, false)?;
    fresh.invoke_request_file("history-init".into(), settings);
    assert!(fresh.get_recent_files()[0].pinned);
    assert_eq!(fresh.get_recent_files()[0].label, "Harbor.xrgame");
    Ok(())
}

#[test]
fn project_history_rejects_bad_metadata_and_keeps_the_current_workspace()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let a = tmp.path().join("A.xrgame");
    let b = tmp.path().join("B.xrgame");
    for p in [&a, &b] {
        projects::create(p, "empty")?;
    }
    let (mut app, _scope) = studio::open_project(&a, false)?;
    let config = tmp.path().to_string_lossy().into_owned();
    app.invoke_request_file("history-init".into(), config.clone());
    app.invoke_request_file("project".into(), b.to_string_lossy().into_owned());
    std::fs::rename(&a, tmp.path().join("renamed"))?;
    app.invoke_request_file("history-refresh".into(), String::new());
    assert!(!app.get_recent_files()[0].available);
    let history = tmp.path().join("recent-v1.json");
    std::fs::write(&history, b"broken")?;
    app.invoke_request_file("history-init".into(), config);
    assert!(app.get_history_warning());
    let id = app.get_focus_id();
    app.invoke_request_file("recent".into(), "0".into());
    assert!(app.get_failed());
    assert_eq!(app.get_focus_id(), id);
    assert_eq!(std::fs::read(&history)?, b"broken");
    Ok(())
}

#[test]
fn game_manifest_requests_explicit_host_without_leaving_the_draft()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("workspace");
    let game = tmp.path().join("game");
    projects::create(&project, "empty")?;
    let map =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(project.join("scene.xrscene"))?)?;
    studio::GameProject {
        game: "editor-demo",
        validate: |_| Ok(()),
    }
    .create(&game, &[("Entry", map)])?;
    let (mut ui, _scope) = studio::open_project(&project, false)?;
    ui.set_can_connect_host(true);
    ui.invoke_send("move".into(), 1., 0., 0., 0.);
    let before = ui.get_points()[0].x;
    ui.invoke_request_file("project".into(), game.to_string_lossy().into_owned());
    assert!(ui.get_hub(), "{}", ui.get_notice());
    assert_eq!(ui.get_game_folder(), game.canonicalize()?.to_string_lossy());
    let mut app = UiDriver::headless(ui, Size::new(1200., 740.));
    app.click("host-cancel");
    assert!(app.component().get_game_folder().is_empty());
    assert!(app.component().get_dirty());
    assert_eq!(app.component().get_points()[0].x, before);
    Ok(())
}

#[test]
fn studio_tool_search_uses_page_ids_across_languages() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("tools");
    projects::create(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    studio::configure_language(&mut ui, None);
    ui.invoke_select_language("zh-CN".into());
    ui.set_hub(true);
    let mut app = UiDriver::headless(ui, Size::new(1200., 740.));
    app.click("hub-tools");
    assert!(!app.component().get_hub());
    assert_eq!(app.component().get_work_query(), ">");
    assert_eq!(app.component().get_work_rows().len(), 9);
    for query in [">collision", ">physics", ">关节"] {
        app.update(|ui| {
            ui.set_work_query(query.into());
            ui.invoke_action("wb-search".into());
        });
        let rows = app.component().get_work_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, -6);
        assert!(rows[0].label.contains("物理"));
    }
    app.update(|ui| ui.invoke_send("wb-pick".into(), 0., 0., 0., 0.));
    assert_eq!(
        app.component().get_work_mode(),
        6,
        "{}",
        app.component().get_notice()
    );
    Ok(())
}

#[test]
fn stale_recovery_prompt_cannot_discard_a_more_recent_checkpoint()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("workspace");
    projects::create(&folder, "empty")?;
    let (mut writer, _writer) = studio::open_project(&folder, false)?;
    writer.invoke_send("move".into(), 1., 0., 0., 0.);
    writer.invoke_action("checkpoint".into());
    let (mut reader, _reader) = studio::open_project(&folder, false)?;
    assert!(reader.get_recoverable());
    writer.invoke_send("move".into(), 1., 0., 0., 0.);
    writer.invoke_action("checkpoint".into());
    assert!(!writer.get_failed(), "{}", writer.get_notice());
    let draft = folder.join(".xrack-recovery");
    let latest = std::fs::read(&draft)?;
    for action in ["recover", "discard-recovery"] {
        reader.invoke_action(action.into());
        assert!(reader.get_failed(), "{}", reader.get_notice());
        assert!(reader.get_recoverable());
        assert_eq!(std::fs::read(&draft)?, latest);
    }
    let (mut current, _current) = studio::open_project(&folder, false)?;
    current.invoke_action("recover".into());
    assert_eq!(current.get_points()[0].x, writer.get_points()[0].x);
    Ok(())
}

#[test]
fn quick_find_at_scene_capacity_selects_last_object_and_updates_after_undo()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::{MapFile, WorldMap};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("search.xrscene");
    let mut map = WorldMap::new([256, 128], [16, 16])?;
    for z in 0..64 {
        for x in 0..128 {
            map.place("oak", [8 + 32 * x, 8 + 32 * z])?;
        }
    }
    MapFile::new(&path).save(&map)?;
    let (mut ui, _scope) = studio::open(&path, &[])?;
    ui.invoke_action("cell-focus".into());
    let start = std::time::Instant::now();
    ui.invoke_open_workbench();
    let cold = start.elapsed();
    let mut samples = Vec::new();
    for term in ["#819", "8192", "#8192", "8191", "8189", "8190", "#8192"] {
        let now = std::time::Instant::now();
        ui.set_work_query(term.to_owned());
        ui.invoke_action("wb-search".into());
        samples.push(now.elapsed().as_micros());
        assert!(!ui.get_failed(), "{}", ui.get_notice());
        assert!(!ui.get_work_rows().is_empty(), "{term}");
    }
    eprintln!("Quick Find initial {cold:?}, query times in microseconds {samples:?}");
    ui.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    assert_eq!(ui.get_focus_id(), 8192, "{}", ui.get_notice());
    ui.invoke_edit_transform(8192, "label".into(), "North Watch".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    for (step, found) in [("", true), ("undo", false), ("redo", true)] {
        if !step.is_empty() {
            ui.invoke_action(step.into());
        }
        ui.invoke_open_workbench();
        ui.set_work_query("#north watch".into());
        ui.invoke_action("wb-search".into());
        assert_eq!(
            ui.get_work_rows()
                .iter()
                .any(|row| row.label.contains("North Watch")),
            found
        );
        ui.invoke_action("wb-close".into());
    }
    Ok(())
}

#[test]
fn named_workspace_preserves_panel_ownership_and_supports_a_temporary_return()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("layouts");
    projects::create(&root, "arena")?;
    let original = std::fs::read(root.join("arena.xrscene"))?;
    {
        let (mut app, _scope) = studio::open_project(&root, false)?;
        app.invoke_preferences("tabs".into(), 0);
        app.invoke_dock(1, 4, 1.);
        app.invoke_dock(3, 4, 1.);
        app.invoke_dock(1, -1, 0.);
        app.set_detached(true);
        app.invoke_action("details-open".into());
        app.set_float_width(407.);
        app.set_float_height(490.);
        app.set_layout_name("  Look development  ".into());
        app.invoke_preferences("create-layout".into(), 0);
        assert!(!app.get_failed(), "{}", app.get_notice());
        assert_eq!(app.get_profiles()[0].label, "Look development");
        assert!(app.get_profiles()[0].floating);
        assert!(app.get_profiles()[0].docked);
        for name in ["look DEVELOPMENT", " ", &"W".repeat(49)] {
            app.set_layout_name(name.into());
            app.invoke_preferences("create-layout".into(), 0);
            assert!(app.get_failed());
            assert_eq!(app.get_profiles().len(), 1);
        }
        app.set_detached(false);
        app.set_details_open(false);
        app.invoke_preset(1);
        app.set_layout_name("Blocking".into());
        app.invoke_preferences("create-layout".into(), 0);
        assert!(app.get_profiles()[1].quad);
        assert!(!app.get_dirty());
    }
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert_eq!(app.get_profiles().len(), 2);
    app.invoke_preferences("restore".into(), 0);
    assert!(app.get_tabbed() && app.get_detached());
    assert_eq!(app.get_float_active(), 1);
    assert_eq!(app.get_float_tabs().len(), 2);
    assert_eq!(app.get_float_width(), 407.);
    assert!(app.get_details_open());
    assert!(app.get_can_return_layout());
    app.invoke_preferences("previous-layout".into(), 0);
    assert!(app.get_quad());
    assert!(!app.get_tabbed() && !app.get_detached());
    assert!(!app.get_details_open());
    app.invoke_preferences("previous-layout".into(), 0);
    assert!(app.get_tabbed());
    assert_eq!(app.get_float_active(), 1);
    app.invoke_preferences("reset".into(), 0);
    assert!(!app.get_tabbed() && !app.get_detached());
    assert_eq!(app.get_profiles().len(), 2);
    assert_eq!(app.get_unsaved(), 0);
    assert_eq!(original, std::fs::read(root.join("arena.xrscene"))?);
    Ok(())
}

#[test]
fn workspace_picker_can_cancel_destructive_edits_and_reuse_free_slots()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("profiles");
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut driver = UiDriver::headless(app, Size::new(1200., 740.));
    driver.click("layouts");
    driver.click("layout-name-input");
    driver.fill_focused("Review");
    driver.click("layout-save");
    assert_eq!(driver.component().get_profiles()[0].label, "Review");
    driver.click("rename-profile");
    driver.fill_focused("Modeling");
    driver.click("layout-save");
    assert_eq!(driver.component().get_profiles()[0].label, "Modeling");
    driver.click("panel-outline");
    driver.click("update-profile");
    assert!(!driver.component().get_profiles()[0].wide);
    driver.click("confirm-profile-change");
    assert!(driver.component().get_profiles()[0].wide);
    driver.click("remove-profile");
    driver.click("cancel-profile-change");
    assert_eq!(driver.component().get_profiles().len(), 1);
    driver.click("remove-profile");
    driver.click("confirm-profile-change");
    assert!(driver.component().get_profiles().is_empty());
    for n in 0..12 {
        driver.update(|app| {
            app.set_layout_name(format!("Layout {n}"));
            app.invoke_preferences("create-layout".into(), 0);
        });
        assert!(
            !driver.component().get_failed(),
            "{}",
            driver.component().get_notice()
        );
    }
    driver.update(|app| {
        app.set_layout_name("One more".into());
        app.invoke_preferences("create-layout".into(), 0);
    });
    assert!(driver.component().get_failed());
    assert_eq!(driver.component().get_profiles().len(), 12);
    driver.update(|app| {
        app.invoke_preferences("delete-layout".into(), 4);
        app.set_layout_name("Reused".into());
        app.invoke_preferences("create-layout".into(), 0);
    });
    assert_eq!(driver.component().get_profiles()[4].label, "Reused");
    assert_eq!(driver.component().get_profiles()[5].label, "Layout 5");
    assert_eq!(driver.component().get_unsaved(), 0);
    Ok(())
}

#[test]
fn inline_inspector_marks_mixed_values_filters_and_resets_one_transaction()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("inspector");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_edit_transform(1, "yaw".into(), "72".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_edit_transform(2, "yaw".into(), "32".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Appearance")?;
    ui.click("multi");
    ui.update(|u| u.invoke_send("select".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_selected_count(), 2);
    ui.click("changed-fields");
    ui.click("find-field");
    ui.fill_focused("yaw");
    let fields = ui.component().get_fields();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].key, "yaw");
    assert!(fields[0].mixed && fields[0].modified);
    assert_eq!(ui.node("value-input").text("text").unwrap_or_default(), "");
    field(&mut ui, 0, "field-reset");
    assert!(ui.component().get_fields().is_empty());
    assert_eq!(ui.component().get_points()[0].yaw, 0.);
    assert_eq!(ui.component().get_points()[1].yaw, 0.);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].yaw, 72.);
    assert_eq!(ui.component().get_points()[1].yaw, 32.);
    assert!(ui.component().get_fields()[0].mixed);
    ui.click("expand-fields");
    assert!(ui.component().get_details_open());
    ui.click("show-quick-add");
    assert!(ui.can_hit("find-asset"));
    ui.click("close-quick-add");
    assert!(!ui.can_hit("find-asset"));
    Ok(())
}

#[test]
fn mixed_switch_resolves_to_one_value_and_reset_detects_secondary_edits()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Component, Reflect};
    #[derive(Default, Clone, Component, Reflect)]
    struct Visibility {
        active: bool,
    }
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("switch.xrscene");
    let (app, _scope) = studio::open_with(&path, &[], |r| r.register::<Visibility>("Visibility"))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    lookup(&mut ui, "Visibility")?;
    ui.click("toggle-component");
    ui.update(|app| app.invoke_send("select".into(), 2., 0., 0., 0.));
    field(&mut ui, 0, "field-switch");
    ui.click("multi");
    ui.update(|app| app.invoke_send("select".into(), 1., 0., 0., 0.));
    let state = ui.component().get_fields()[0].clone();
    assert!(state.mixed && state.modified);
    assert_eq!(state.value, "false");
    field(&mut ui, 0, "field-switch");
    assert!(!ui.component().get_fields()[0].mixed);
    assert_eq!(ui.component().get_fields()[0].value, "true");
    ui.click("undo");
    assert!(ui.component().get_fields()[0].mixed);
    field(&mut ui, 0, "field-reset");
    assert!(!ui.component().get_fields()[0].mixed);
    assert!(!ui.component().get_fields()[0].modified);
    Ok(())
}

#[test]
fn search_follows_parked_scenes_and_replaces_a_discarded_redo_branch()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("search");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let matches = |ui: &mut Studio, term: &str| {
        ui.invoke_open_workbench();
        ui.set_work_query(format!("#{term}"));
        ui.invoke_action("wb-search".into());
        let hits = ui.get_work_rows();
        ui.invoke_action("wb-close".into());
        hits
    };
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_edit_transform(1, "label".into(), "Beacon North".into());
    assert_eq!(matches(&mut app, "beacon north").len(), 1);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(app.get_scene_label().starts_with("scene"));
    assert_eq!(matches(&mut app, "beacon north").len(), 1);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_action("undo".into());
    assert!(matches(&mut app, "beacon north").is_empty());
    app.invoke_edit_transform(1, "label".into(), "Beacon Ridge".into());
    assert_eq!(matches(&mut app, "beacon ridge").len(), 1);
    assert!(matches(&mut app, "beacon north").is_empty());
    Ok(())
}

#[test]
fn partial_scene_edits_use_real_studio_history_and_incremental_saves()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        scene::SceneTransform,
    };
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("level.xrscene");
    let mut map = WorldMap::new_scene()?;
    map.place_many_3d((0..4300).map(|i| {
        (
            "unit",
            None,
            SceneTransform::at([f64::from(i) * 4., 0., 0.]),
        )
    }))?;
    MapFile::new(&file).save(&map)?;
    let old = std::fs::read(&file)?;
    let (mut ui, _scope) = studio::open_cells(&file, &[[0, 0]], studio::GameProfile::new()?)?;
    assert_eq!(ui.get_tree().len(), 32);
    ui.invoke_edit_transform(1, "x".into(), "-4.5".into());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let changed = std::fs::read(&file)?;
    assert!(changed.starts_with(&old));
    assert!(changed.len() - old.len() < old.len() / 20);
    assert_eq!(
        WorldMap::from_scene(&changed)?.world_pose(1)?.origin().x,
        -4.5
    );
    ui.invoke_action("undo".into());
    ui.invoke_action("save".into());
    assert_eq!(WorldMap::from_scene(&std::fs::read(file)?)?, map);
    Ok(())
}

#[test]
fn independently_built_plugin_runs_in_a_transaction() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("Workspace.xrgame");
    projects::create(&project, "empty")?;
    let plugin =
        studio::ProcessPlugin::new(std::path::Path::new(&std::env::var("XRACK_TEST_LIFT")?))?;
    let (mut ui, _scope) = studio::open_project_with_plugins(&project, vec![Box::new(plugin)])?;
    ui.invoke_action("plugin".into());
    ui.invoke_action("plugin-run".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!((ui.get_points()[0].base_y - 1.25).abs() < 1e-6);
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].base_y, 0.);
    Ok(())
}

#[test]
fn prefab_watch_merges_inherited_fields_and_requires_a_current_conflict_decision()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{map::WorldMap, scene::SceneTransform};
    let root = tempfile::tempdir()?;
    let dir = root.path().join("Workspace.xrgame");
    projects::create(&dir, "empty")?;
    let file = dir.join("Column.xrprefab");
    let publish = |height: f64| -> std::io::Result<()> {
        let mut source = WorldMap::new_scene()?;
        let id = source.place_3d(
            "camp",
            None,
            SceneTransform {
                scale_y: height,
                ..Default::default()
            },
        )?;
        let index = source.capture_prefab("Column".into(), &[id])?;
        std::fs::write(&file, source.export_prefab(index)?)
    };
    publish(1.)?;
    let (mut ui, _scope) = studio::open_project(&dir, false)?;
    ui.invoke_action("tools-open".into());
    ui.set_prefab_path(file.display().to_string());
    ui.invoke_action("gizmo-prefab-import".into());
    ui.invoke_send("canvas".into(), 360., 240., 410., 240.);
    assert_eq!(ui.get_linked_sources(), 1, "{}", ui.get_notice());
    let id = ui.get_focus_id();
    ui.invoke_edit_transform(id, "scale_x".into(), "1.25".into());
    publish(2.)?;
    ui.invoke_action("watch-tick".into());
    assert_eq!(ui.get_axes_input()[7].value, "2", "{}", ui.get_notice());
    assert_eq!(ui.get_axes_input()[6].value, "1.25");
    ui.invoke_edit_transform(id, "scale_y".into(), "3".into());
    ui.invoke_action("apply".into());
    ui.invoke_action("tools-open".into());
    publish(4.)?;
    ui.invoke_action("gizmo-prefab-refresh".into());
    assert!(
        ui.get_prefab_conflict().contains("scale_y"),
        "{}",
        ui.get_notice()
    );
    assert_eq!(ui.get_axes_input()[7].value, "3");
    publish(5.)?;
    ui.invoke_action("gizmo-prefab-incoming".into());
    assert!(ui.get_failed());
    ui.invoke_action("gizmo-prefab-refresh".into());
    ui.invoke_action("gizmo-prefab-incoming".into());
    assert_eq!(ui.get_axes_input()[7].value, "5", "{}", ui.get_notice());
    assert_eq!(ui.get_axes_input()[6].value, "1.25");
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_axes_input()[7].value, "3");
    ui.invoke_action("gizmo-prefab-refresh".into());
    ui.invoke_action("gizmo-prefab-local".into());
    assert_eq!(ui.get_axes_input()[7].value, "3");
    assert!(ui.get_prefab_conflict().is_empty());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let stored = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert_eq!(stored.scene.prefab_sources().count(), 1);
    publish(1.75)?;
    let (mut reopened, _second) = studio::open_project(&dir, false)?;
    reopened.invoke_action("watch-tick".into());
    reopened.invoke_send("select".into(), id as f64, 0., 0., 0.);
    assert!(reopened.get_prefab_conflict().contains("scale_y"));
    reopened.invoke_action("tools-open".into());
    reopened.invoke_action("gizmo-prefab-incoming".into());
    reopened.invoke_action("save".into());
    assert!(!reopened.get_failed(), "{}", reopened.get_notice());
    assert_eq!(reopened.get_axes_input()[7].value, "1.75");
    if let Some(out) = std::env::var_os("IRONWOOD_CAPTURE") {
        let dest = std::path::Path::new(&out).join("Linked.xrgame");
        std::fs::create_dir_all(&dest)?;
        for name in [
            "assets.json",
            "scenes.json",
            "scene.xrscene",
            "Column.xrprefab",
        ] {
            std::fs::copy(dir.join(name), dest.join(name))?;
        }
    }
    Ok(())
}

#[test]
fn projected_rotation_ring_has_a_real_hit_arc_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("Ring.xrgame");
    projects::create(&dir, "empty")?;
    let (mut ui, _scope) = studio::open_project(&dir, false)?;
    ui.invoke_send("tool".into(), 1., 0., 0., 0.);
    assert!(ui.get_rotation_rings() && ui.get_axis_visible());
    let ring = &ui.get_axes()[1].line;
    let coords: Vec<_> = ring
        .split_whitespace()
        .filter_map(|s| s.trim_start_matches(['M', 'L']).parse::<f64>().ok())
        .collect();
    assert_eq!(coords.len(), 192);
    ui.invoke_send(
        "canvas".into(),
        coords[12],
        coords[13],
        coords[60],
        coords[61],
    );
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!((ui.get_points()[0].yaw.abs() - 90.).abs() < 0.2);
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].yaw, 0.);
    Ok(())
}

#[test]
fn mesh_picking_ignores_empty_triangle_space_and_snaps_vertices()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        scene::SceneTransform,
        view::OrbitRig,
    };
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("mesh.xrscene");
    let mesh = temp.path().join("panel.obj");
    std::fs::write(&mesh, "v -1 0 0\nv 1 0 0\nv -1 2 0\nf 1 2 3\n")?;
    let mut map = WorldMap::new_scene()?;
    map.place_3d("panel.obj", None, SceneTransform::default())?;
    map.place_3d("panel.obj", None, SceneTransform::at([4., 0., 0.]))?;
    MapFile::new(&path).save(&map)?;
    let (mut app, _scope) = studio::open(&path, &[mesh])?;
    assert!(app.get_points().iter().all(|row| row.file));
    app.invoke_action("tools-open".into());
    app.invoke_action("gizmo-vertices".into());
    assert!(app.get_vertex_snap());
    let camera = OrbitRig::default();
    let miss = camera.project([0.60, 1.2, 0.]);
    app.invoke_send("canvas".into(), miss[0], miss[1], miss[0], miss[1]);
    assert!(app.get_failed(), "An empty corner must not hit a triangle");
    let start = camera.project([-0.72, 0.02, 0.]);
    let end = camera.project([3.25, 0., 0.]);
    app.invoke_send("canvas".into(), start[0], start[1], end[0], end[1]);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(
        (app.get_points()[0].x - 4.).abs() < 1e-6,
        "{}",
        app.get_points()[0].x
    );
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].x, 0.);
    Ok(())
}

#[cfg(unix)]
#[test]
fn external_plugin_cannot_publish_an_unselected_object_edit()
-> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    use studio::EditorPlugin;
    use xrack_game::{map::WorldMap, scene::SceneTransform};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("invalid-plugin");
    std::fs::write(
        &path,
        r#"#!/bin/sh
printf '%s' '{"version":VERSION,"changes":[{"op":"rename","id":1,"label":"First"},{"op":"rename","id":2,"label":"Other"}]}'
"#.replace("VERSION",&studio::plugin_api::VERSION.to_string()),
    )?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
    let plugin = studio::ProcessPlugin::new(&path)?;
    let mut map = WorldMap::new_scene()?;
    map.place_3d("first", None, SceneTransform::default())?;
    map.place_3d("second", None, SceneTransform::default())?;
    let before = map.clone();
    let err = plugin.apply(&mut map, &[1]).unwrap_err();
    assert!(err.to_string().contains("outside"), "{err}");
    assert_eq!(map, before);
    Ok(())
}

#[test]
fn independent_resources_apply_to_selected_actor_as_one_undo_step_each()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("Assets.xrgame");
    projects::create(&dir, "empty")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("tools-open".into());
    for (name, action) in [
        ("Water.xrmaterial", "material"),
        ("Walk.xranim", "animation"),
        ("Cloud.xreffect", "effect"),
        ("Sounds.xrmix", "mix"),
    ] {
        let path = dir.join(name);
        let _asset = studio::resources::AssetDocument::open(&path, true)?;
        app.set_prefab_path(path.display().to_string());
        app.invoke_action(format!("gizmo-prefab-{action}"));
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    app.invoke_action("save".into());
    let map = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    let data = map.scene.components(1).unwrap();
    assert!(
        [
            "MaterialGraph",
            "Animator",
            "ParticleEffect",
            "AudioMix",
            "Transform3D"
        ]
        .iter()
        .all(|key| data.contains_key(*key))
    );
    for _ in 0..4 {
        app.invoke_action("undo".into());
    }
    app.invoke_action("save".into());
    let map = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert_eq!(map.scene.components(1).unwrap().len(), 1);
    Ok(())
}

#[test]
fn clip_curves_reach_pose_queries_and_scene_history() -> Result<(), Box<dyn std::error::Error>> {
    use studio::resources::{
        AssetDocument,
        timeline::{KeyEdit, track_view},
    };
    use xrack_game::map::WorldMap;
    use xrack_runtime::scene3d::{MeshAnimationBlend, MeshPlayback};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Curve.xrgame");
    projects::create(&root, "arena")?;
    let source = studio::preview_asset_mesh(&root.join("assets/prism.gltf"))?;
    let path = root.join("Lift.xranim");
    let mut doc = AssetDocument::open(&path, true)?;
    let track = track_view(&source, "Idle", 0)?;
    assert_eq!(track.channel, "translation");
    let mut value = track.sample(0.27)?;
    value[1] += 0.4;
    doc.key_edit(&source, "Idle", 0, KeyEdit::Put { time: 0.27, value })?;
    doc.key_edit(&source, "Idle", 0, KeyEdit::Interpolation("smooth"))?;
    doc.save()?;
    let baked = AssetDocument::open(&path, false)?.baked(&source)?;
    let pose = MeshAnimationBlend {
        from: MeshPlayback {
            clip: "Idle".into(),
            time: 0.27,
            looping: false,
        },
        ..Default::default()
    };
    let triangles = |mesh: &xrack_runtime::MeshAsset3D| {
        let mut points = vec![];
        studio::motion::rig(mesh)
            .unwrap()
            .visit_sampled_triangles(&pose, |tri| points.push(tri));
        points
    };
    let original = triangles(&source);
    let edited = triangles(&baked);
    assert!(!original.is_empty());
    assert_eq!(original.len(), edited.len());
    assert!(edited.iter().flatten().flatten().all(|v| v.is_finite()));
    assert_ne!(original, edited);
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("tools-open".into());
    app.set_prefab_path(path.display().to_string());
    app.invoke_action("gizmo-prefab-animation".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let save = |app: &mut Studio| -> std::io::Result<_> {
        app.invoke_action("save".into());
        WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)
    };
    let map = save(&mut app)?;
    assert!(map.scene.components(1).unwrap().contains_key("ClipEdits"));
    studio::check_project(&root, 30)?;
    app.invoke_action("undo".into());
    assert!(
        !save(&mut app)?
            .scene
            .components(1)
            .unwrap()
            .contains_key("ClipEdits")
    );
    app.invoke_action("redo".into());
    assert_eq!(save(&mut app)?, map);
    Ok(())
}

#[test]
fn failed_frame_readback_blocks_publication_for_the_whole_project() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("arena.xrgame");
    let output = temp.path().join("release");
    projects::create(&project, "arena")?;
    let report = studio::preflight_with_frames(
        &project,
        studio::GameProfile::new()?,
        studio::Preflight {
            target: "content",
            ticks: 2,
            host: None,
            output: Some(&output),
            patch: None,
        },
        |_, _, _| panic!("An authored project should not launch a connected host"),
        Some(&mut |_| Err(std::io::Error::other("GPU unavailable"))),
        None,
    );
    assert!(!report.ready());
    assert!(!output.exists());
    let result: serde_json::Value = serde_json::from_str(&report.json()?)?;
    assert_eq!(result["published"], false);
    assert_eq!(result["replay"].as_array().unwrap().len(), 2);
    for name in result["levels"].as_array().unwrap() {
        assert!(
            result["checks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|check| check["level"] == *name
                    && check["stage"] == "studio_frame"
                    && check["error"] == "GPU unavailable"),
            "{result}"
        );
    }
    Ok(())
}

#[test]
fn vector_motor_ports_match_native_callbacks_and_restore() -> std::io::Result<()> {
    use std::{cell::Cell, rc::Rc, time::Duration};
    use xrack_ecs::Inspection;
    use xrack_game::{map::WorldMap, physics::CharacterMotor};
    use xrack_runtime::Vector3D;

    let mut native = motor_ui::ActorLogic::new();
    let velocity = Rc::new(Cell::new(Vector3D::default()));
    let output = velocity.clone();
    native.on_set_velocity(move |v| output.set(v));
    let input = velocity.clone();
    native.on_read_velocity(move || input.get());
    native.invoke_tick(0, 100);
    let v = velocity.get();
    assert_eq!(v, Vector3D::new(2., 0., -1.));

    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let id = map.place("actor", [1500, 1200])?;
    let actor = studio::logic::ActorSource {
        source: include_str!("samples/motor.xr").into(),
        ..Default::default()
    };
    map.set_components(
        id,
        [
            (
                studio::logic::NAME.into(),
                Inspection::collect(&actor).stored,
            ),
            (
                "CharacterMotor".into(),
                Inspection::collect(&CharacterMotor::default()).stored,
            ),
        ]
        .into(),
    )?;
    let mut simulation = studio::Simulation::new(map, Default::default(), false)?;
    simulation.advance_to(Duration::from_millis(40))?;
    let loaded = simulation.restored(&simulation.checkpoint()?)?;
    for game in [&simulation, &loaded] {
        let entity = game.session.entity(id).unwrap();
        let motor = game
            .session
            .runtime
            .app
            .world
            .get::<CharacterMotor>(entity)
            .unwrap();
        assert_eq!(motor.velocity, [v.x, v.y, v.z]);
    }
    Ok(())
}

#[test]
fn trial_input_checks_the_entire_clock_and_every_event() -> std::io::Result<()> {
    use std::fs;
    use studio::TrialBatch;
    let file = tempfile::NamedTempFile::new()?;
    let path = file.path();
    fs::write(
        path,
        r#"[{"steps":3,"events":[{"type":"order","x":90,"y":30,"queued":false}]}]"#,
    )?;
    assert_eq!(TrialBatch::read(Some(path), 3)?[0].events.len(), 1);
    assert!(TrialBatch::read(Some(path), 4).is_err());
    for contents in [
        r#"[]"#,
        r#"[{"steps":3,"events":[{"type":"pointer","phase":4,"x":1,"y":0}]}]"#,
        r#"[{"steps":3,"events":[]},{"steps":0,"events":[]}]"#,
        r#"[{"steps":4294967295,"events":[]},{"steps":4,"events":[]}]"#,
    ] {
        fs::write(path, contents)?;
        assert!(TrialBatch::read(Some(path), 3).is_err());
    }
    let full = TrialBatch::read(None, 7200)?;
    assert_eq!(full.len(), 60);
    assert_eq!(full.iter().map(|b| b.steps).sum::<u32>(), 7200);
    let tail = TrialBatch::read(None, 123)?;
    assert_eq!(tail[1].steps, 3);
    assert!(TrialBatch::write_new(path, &tail, 123).is_err());
    assert!(TrialBatch::read(None, 7201).is_err());
    Ok(())
}

#[test]
fn flat_tiles_use_saved_gameplay_terrain_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::terrain::Surface;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("flat");
    projects::create(&root, "empty")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tile-mode");
    ui.click("tile-kind");
    ui.click("tile-box-tool");
    drag(&mut ui, [566., 350.], [639., 395.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_has_terrain());
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    ui.click("redo");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    let terrain = saved.scene.terrain.as_ref().unwrap();
    assert_eq!(terrain.surface([0., 0.]), Surface::Water);
    assert_eq!(terrain.surfaces()[0], Surface::Grass);
    drop((ui, scope));
    let (mut fresh, _scope) = studio::open_project(&root, false)?;
    fresh.invoke_action("flat".into());
    assert!(fresh.get_has_terrain());
    assert_eq!(fresh.get_tile_columns(), i64::from(saved.tiles[0]));
    Ok(())
}

#[test]
fn atlas_edits_survive_undo_play_and_relocated_package() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{atlas::Flipbook, map::WorldMap};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([24, 16], [16; 2])?;
    let id = map.place("spawn", [192, 128])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let png = tmp.path().join("sheet.png");
    let colors = [
        [55, 135, 105, 255],
        [101, 82, 60, 255],
        [85, 92, 120, 255],
        [195, 165, 89, 255],
        [45, 107, 155, 255],
        [164, 102, 57, 255],
        [250, 171, 48, 255],
        [206, 90, 47, 255],
    ];
    let mut pixels = vec![];
    for y in 0..32 {
        for x in 0..64 {
            pixels.extend(colors[(y / 16) * 4 + x / 16]);
        }
    }
    xrack_assets::write_rgba_png(std::fs::File::create(&png)?, [64, 32], &pixels)?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tile-mode");
    ui.click("atlas-launch");
    assert!(
        ui.component().get_atlas_open(),
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.invoke_load_textures(vec![png.display().to_string()]));
    wait_for_import(&mut ui)?;
    let form = ui.component().get_atlas_form();
    assert_eq!(
        (form.w, form.h),
        (64, 32),
        "{}",
        ui.component().get_notice()
    );
    let cmd = |driver: &mut UiDriver<Studio>, verb: &str, a: f64, b: f64| {
        driver.update(|s| s.invoke_send(verb.into(), a, b, 0., 0.));
    };
    cmd(&mut ui, "atlas-cols", 3., 0.);
    cmd(&mut ui, "atlas-apply", 0., 0.);
    assert!(ui.component().get_failed());
    assert!(!ui.component().get_has_terrain());
    cmd(&mut ui, "atlas-cols", 4., 0.);
    cmd(&mut ui, "atlas-rows", 2., 0.);
    let atlas = ui.bounds("atlas-pick");
    let cell = [
        atlas.x + atlas.width * 0.844,
        atlas.y + atlas.height * 0.218,
    ];
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact: 44,
            button: ContactButton::Primary,
            phase,
            at: cell,
        })?;
    }
    assert_eq!(ui.component().get_atlas_form().first, 3);
    ui.click("atlas-apply");
    assert!(
        ui.component().get_has_art(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("atlas-e");
    ui.click("atlas-w");
    cmd(&mut ui, "atlas-pick", 23., 27.);
    ui.click("atlas-apply");
    assert!(
        ui.component().get_atlas_form().assigned,
        "{}",
        ui.component().get_notice()
    );
    let rules = tmp.path().join("water.xratlas");
    let preset = |driver: &mut UiDriver<Studio>, save: bool, path: &std::path::Path| {
        driver.update(|s| s.emit_artwork_file(save, path.display().to_string()))
    };
    preset(&mut ui, true, &rules);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let bytes = std::fs::read(&rules)?;
    preset(&mut ui, true, &rules);
    assert!(ui.component().get_failed());
    assert_eq!(std::fs::read(&rules)?, bytes);
    ui.click("atlas-remove");
    assert!(!ui.component().get_atlas_form().assigned);
    preset(&mut ui, false, &rules);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("atlas-e");
    ui.click("atlas-w");
    assert!(ui.component().get_atlas_form().assigned);
    ui.click("atlas-sprite");
    preset(&mut ui, false, &rules);
    assert!(ui.component().get_failed());
    cmd(&mut ui, "atlas-pick", 37., 23.);
    cmd(&mut ui, "atlas-frames", 2., 0.);
    cmd(&mut ui, "atlas-ticks", 2., 0.);
    ui.click("atlas-flip");
    ui.click("atlas-follow");
    cmd(&mut ui, "atlas-zoom", 175., 0.);
    ui.click("atlas-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let clip = tmp.path().join("runner.xratlas");
    preset(&mut ui, true, &clip);
    assert!(clip.is_file(), "{}", ui.component().get_notice());
    ui.click("atlas-close");
    let stamp = |driver: &UiDriver<Studio>| driver.component().get_stamps()[0].clone();
    assert_eq!(stamp(&ui).actor, i64::from(id));
    assert_eq!(stamp(&ui).frame, 6);
    assert!(stamp(&ui).mirror);
    ui.click("undo");
    assert_eq!(stamp(&ui).frame, -1);
    ui.click("redo");
    assert_eq!(stamp(&ui).frame, 6);
    drag(&mut ui, [451., 385.], [750., 385.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let cells = ui.component().get_floor_cells();
    assert_eq!(cells.len(), 24 * 16);
    assert_eq!(cells[8 * 24 + 12], 5);
    assert_eq!(cells[0], 0);
    ui.click("content-drawer");
    ui.update(|s| {
        s.set_content_filter(5);
        s.invoke_action("content-search".into());
    });
    let cards = ui.component().get_content_items();
    assert_eq!(cards.len(), 1);
    assert_eq!((cards[0].pixel_w, cards[0].pixel_h), (64, 32));
    assert_eq!(ui.component().get_use_count(), 1);
    ui.click("view-references");
    let refs = ui.component().get_usage_rows();
    assert_eq!(
        refs.iter().map(|r| r.object).collect::<Vec<_>>(),
        [0, i64::from(id)]
    );
    ui.update(|s| s.invoke_follow_reference(0));
    assert!(!ui.component().get_preview());
    assert!(!ui.component().get_drawer());
    ui.click("content-drawer");
    drag_payload(&mut ui, [230., 518.], [600., 370.]);
    assert!(
        ui.component().get_atlas_open(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_atlas_form().sprite);
    assert_eq!(ui.component().get_atlas_form().actor, i64::from(id));
    let before = ui.component().model_stamps().row_key(0);
    ui.click("atlas-flip");
    ui.click("atlas-apply");
    assert!(!stamp(&ui).mirror);
    preset(&mut ui, false, &clip);
    assert!(stamp(&ui).mirror);
    assert!(ui.component().get_atlas_form().follow);
    assert_eq!(ui.component().model_stamps().row_key(0), before);
    ui.click("atlas-close");
    ui.click("content-drawer");
    ui.click("image-tiles");
    assert!(ui.component().get_atlas_open());
    assert!(!ui.component().get_atlas_form().sprite);
    ui.click("atlas-close");
    let old = std::fs::read(&png)?;
    xrack_assets::write_rgba_png(std::fs::File::create(&png)?, [7, 2], &[0; 56])?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(ui.component().get_failed());
    assert_eq!(stamp(&ui).frame, 6);
    std::fs::write(&png, old)?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let packed = tmp.path().join("packed");
    studio::build_project(&root, &packed, false)?;
    let relocated = tmp.path().join("relocated");
    std::fs::rename(packed, &relocated)?;
    std::fs::remove_file(png)?;
    std::fs::rename(root, tmp.path().join("old"))?;
    let (mut playing, _scope) = studio::open_project(&relocated, true)?;
    assert!(playing.get_playing() && !playing.get_preview());
    assert_eq!(playing.get_board_zoom(), 1.75);
    assert_eq!(playing.get_floor_cells(), cells);
    assert_eq!(playing.get_stamps()[0].frame, 6);
    for _ in 0..2 {
        playing.invoke_action("step".into());
    }
    assert_eq!(playing.get_stamps()[0].frame, 7);
    let release =
        studio::player::PlayerProject::open_streaming(&relocated, studio::GameProfile::new()?)?;
    std::fs::create_dir(tmp.path().join("saves"))?;
    let staged = release.start(0, &tmp.path().join("saves"))?;
    assert!(staged.assets().images.contains_key("sheet.png.xrtex"));
    let session = &staged.simulation.session;
    let visual = session
        .runtime
        .app
        .world
        .get::<Flipbook>(session.entity(id).unwrap())
        .unwrap();
    assert_eq!(visual.frame(), 6);
    assert!(visual.mirror);
    if let Some(path) = std::env::var_os("XRACK_ATLAS_CAPTURE") {
        studio::build_project(
            &relocated,
            &std::path::PathBuf::from(path).join("atlas.xrgame"),
            false,
        )?;
    }
    Ok(())
}

#[test]
fn sprite_actor_nested_reads_and_lazy_calls_match_native_and_interpreted_execution()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    use studio::logic::source::Projection;
    let source = include_str!("samples/flipbook.xr");
    let projection = Projection::parse(source)?;
    assert_eq!(projection.requests.len(), 1);
    assert_eq!(projection.requests[0].full_name(), "Appearance.scale");
    let angle = &projection.nodes[3];
    assert_eq!(
        &source[angle.inputs[0].text.clone()],
        "frame > 5 ? root.turn-by(5) : root.turn-by(root.sprite-frame())"
    );
    assert_eq!(angle.inputs[0].links, vec![(0, 0)]);
    assert!(projection.extract(3, "invalid-pure").is_err());
    let edit = projection.replace(3, &[(0, "root.turn-by(Math.max(1, frame))")])?;
    assert_eq!(Projection::parse(&edit)?.requests.len(), 1);
    for bad in [
        "root.drive.emit(2, 0)",
        "root.play-sprite(0, 1)",
        "root.not-declared(0)",
        "root.read-int(frame, \"scale\")",
        "@image-url(\"hidden.png\")",
    ] {
        assert!(
            Projection::parse(&source.replace("root.sprite-frame()", bad)).is_err(),
            "{bad}"
        );
    }
    let doc = xrack_compiler::parse_document(source, "actor.xr", None)?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "actor.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = flipbook_ui::ActorLogic::new();
    let first = Rc::new(RefCell::new(vec![]));
    let second = Rc::new(RefCell::new(vec![]));
    let a = first.clone();
    native.on_sprite_frame(move || {
        a.borrow_mut().push("frame".to_owned());
        3
    });
    let a = first.clone();
    native.on_read_int(move |owner, path| {
        a.borrow_mut().push(format!("{owner}.{path}"));
        325
    });
    let a = first.clone();
    native.on_turn_by(move |n| {
        a.borrow_mut().push(format!("turn {n}"));
        n + 1
    });
    let a = first.clone();
    native.on_play_sprite(move |n, m| a.borrow_mut().push(format!("play {n} {m}")));
    let a = first.clone();
    let _a = native
        .pose()
        .connect(move |(angle, scale)| a.borrow_mut().push(format!("pose {angle} {scale}")));
    let b = second.clone();
    live.on_mut("sprite-frame", move |_| {
        b.borrow_mut().push("frame".to_owned());
        Ok(Some(Value::Int(3)))
    })?;
    let b = second.clone();
    live.on_mut("read-int", move |args| {
        let [Value::String(owner), Value::String(path)] = args else {
            panic!("Unexpected read")
        };
        b.borrow_mut().push(format!("{owner}.{path}"));
        Ok(Some(Value::Int(325)))
    })?;
    let b = second.clone();
    live.on_mut("turn-by", move |args| {
        let [Value::Int(n)] = args else {
            panic!("Unexpected turn")
        };
        b.borrow_mut().push(format!("turn {n}"));
        Ok(Some(Value::Int(n + 1)))
    })?;
    let b = second.clone();
    live.on_mut("play-sprite", move |args| {
        let [Value::Int(n), Value::Int(m)] = args else {
            panic!("Unexpected sprite")
        };
        b.borrow_mut().push(format!("play {n} {m}"));
        Ok(None)
    })?;
    let b = second.clone();
    let _b = live.connect("pose", move |args| {
        let [Value::Int(angle), Value::Int(scale)] = args else {
            panic!("Unexpected pose")
        };
        b.borrow_mut().push(format!("pose {angle} {scale}"));
    })?;
    for (frame, hp) in [(1, 0), (2, 1), (6, 1)] {
        native.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    native.emit_sprite_finished(3);
    live.emit_signal("sprite-finished", &[Value::Int(3)])?;
    assert_eq!(*first.borrow(), *second.borrow());
    assert_eq!(
        *first.borrow(),
        [
            "frame",
            "Appearance.scale",
            "frame",
            "turn 3",
            "pose 4 300",
            "frame",
            "Appearance.scale",
            "turn 5",
            "pose 6 300",
            "play 0 2"
        ]
    );
    Ok(())
}

#[test]
fn gameplay_table_batches_visible_fields_and_casts_only_in_a_copy()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("game");
    projects::create(&root, "arena")?;
    let path = root.join("arena.xrscene");
    let before = std::fs::read(&path)?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("open-data");
    assert!(
        ui.component().get_tuning_open(),
        "{}",
        ui.component().get_notice()
    );
    let table = ui.component().get_tuning();
    assert_eq!(table.component_name, "Attributes");
    assert_eq!(table.actor, 1);
    assert_eq!(table.field, "health");
    assert_eq!(table.batch, 3);
    let cmd = |u: &mut UiDriver<Studio>, name: &str, index: i64, text: &str| {
        u.update(|s| s.invoke_data_action(name.into(), index, text.into()))
    };
    let values = |u: &UiDriver<Studio>| {
        u.component()
            .get_tuning()
            .cells
            .snapshot()
            .into_iter()
            .filter(|c| c.path == "health")
            .map(|c| c.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(values(&ui), ["180", "180", "85"]);
    ui.click("data-skill");
    let sim = ui.component().get_tuning();
    assert!(sim.reading, "{}", ui.component().get_notice());
    assert_eq!(sim.target, 2);
    assert!(sim.damage > 0 && sim.casts > 0 && sim.health < 180);
    assert!(!ui.component().get_dirty());
    assert!(!ui.component().get_playing());
    ui.click("data-dismiss");
    cmd(&mut ui, "filter", 0, "ward");
    assert_eq!(ui.component().get_tuning().batch, 1);
    cmd(&mut ui, "set", 0, "99");
    assert_eq!(values(&ui), ["99"]);
    cmd(&mut ui, "filter", 0, "");
    cmd(&mut ui, "fill", 0, "230");
    assert_eq!(values(&ui), ["230", "230", "230"]);
    cmd(&mut ui, "fill", 0, "100001");
    assert!(ui.component().get_failed());
    assert_eq!(values(&ui), ["230", "230", "230"]);
    ui.click("data-undo");
    assert_eq!(values(&ui), ["180", "180", "99"]);
    ui.click("data-redo");
    assert_eq!(values(&ui), ["230", "230", "230"]);
    cmd(&mut ui, "sort", 2, "");
    assert_eq!(ui.component().get_tuning().actors.snapshot()[0].key, 3);
    let skill = ui
        .component()
        .get_tuning()
        .types
        .snapshot()
        .iter()
        .find(|i| i.label == "Skill")
        .unwrap()
        .key;
    cmd(&mut ui, "type", skill, "");
    assert_eq!(ui.component().get_tuning().field, "strength");
    cmd(&mut ui, "set", 0, "57");
    assert_eq!(std::fs::read(&path)?, before);
    ui.click("data-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(path)?)?;
    for id in 1..=3 {
        assert_eq!(
            saved.scene.components(id).unwrap()["Attributes"]["health"],
            "230"
        );
    }
    assert_eq!(
        saved.scene.components(1).unwrap()["Skill"]["strength"],
        "57"
    );
    Ok(())
}

#[test]
fn dialogue_branch_editor_preview_and_player_follow_the_same_outcomes()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("story");
    projects::create(&dir, "arena")?;
    let (app, guard) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("open-data");
    ui.click("data-story");
    assert!(
        ui.component().get_story_open(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("story-branch");
    ui.update(|s| {
        s.set_story_line("Which trail should we take?".into());
        s.set_story_accept("River".into());
        s.set_story_decline("Ridge".into());
    });
    ui.click("story-apply");
    assert_eq!(
        ui.component().get_story().beats.len(),
        3,
        "{}",
        ui.component().get_notice()
    );
    let first = ui.component().get_story().beats.snapshot()[0].clone();
    assert_eq!((first.next, first.other), (2, 3));
    ui.update(|s| s.set_story_jump(3));
    ui.click("story-apply");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_story().beats.snapshot()[0].next, 2);
    for (index, line) in [
        (1, "The river crossing is clear."),
        (2, "There is a trail above the fog."),
    ] {
        ui.update(|s| s.invoke_data_action("story-pick".into(), index, String::new()));
        ui.update(|s| {
            s.set_story_line(line.into());
            s.set_story_delay(5);
        });
        ui.click("story-apply");
        assert!(
            !ui.component().get_failed(),
            "{}",
            ui.component().get_notice()
        );
    }
    ui.click("story-undo");
    assert_eq!(
        ui.component().get_story().beats.snapshot()[2].label,
        "Ridge"
    );
    ui.click("story-redo");
    let mut previews = vec![];
    for action in ["story-accept", "story-decline"] {
        ui.click("story-preview");
        assert_eq!(
            ui.component().get_story().playing,
            "Which trail should we take?"
        );
        ui.click(action);
        let actual = ui.component().get_story().playing;
        previews.push(actual.clone());
        ui.update(|s| s.invoke_data_action("story-yes".into(), 0, String::new()));
        assert!(ui.component().get_failed());
        assert_eq!(ui.component().get_story().playing, actual);
        ui.click("story-continue");
        assert!(ui.component().get_story().ended);
        ui.click("story-preview");
    }
    assert_eq!(
        previews,
        [
            "The river crossing is clear.",
            "There is a trail above the fog."
        ]
    );
    ui.click("story-back");
    ui.click("data-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, guard));
    let packed = tmp.path().join("release");
    studio::build_project(&dir, &packed, false)?;
    for (verb, line) in ["choice-yes", "choice-no"].into_iter().zip(previews) {
        let (mut game, _scope) = studio::open_project(&packed, true)?;
        game.invoke_action("tick".into());
        assert_eq!(game.get_dialogue_text(), "Which trail should we take?");
        assert_eq!(game.get_dialogue_yes(), "River");
        game.invoke_send(verb.into(), 1., 0., 0., 0.);
        game.invoke_action("tick".into());
        assert_eq!(game.get_dialogue_text(), line);
        assert!(game.get_dialogue_no().is_empty());
        for _ in 0..5 {
            game.invoke_action("tick".into());
        }
        assert!(game.get_dialogue_text().is_empty());
    }
    if let Some(out) = std::env::var_os("XRACK_STORY_CAPTURE") {
        studio::build_project(
            &dir,
            &std::path::PathBuf::from(out).join("Story.xrgame"),
            false,
        )?;
    }
    Ok(())
}

#[test]
fn external_numeric_plugin_previews_then_applies_one_selected_value()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("Arena.xrgame");
    projects::create(&project, "arena")?;
    let plugin =
        studio::ProcessPlugin::new(std::path::Path::new(&std::env::var("XRACK_TEST_TUNE")?))?;
    let (mut ui, _scope) = studio::open_project_with_plugins(&project, vec![Box::new(plugin)])?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    ui.invoke_action("plugin".into());
    ui.invoke_action("plugin-preview".into());
    assert!(ui.get_plugin_staged(), "{}", ui.get_notice());
    assert!(!ui.get_dirty());
    ui.invoke_action("plugin-run".into());
    assert!(ui.get_dirty(), "{}", ui.get_notice());
    ui.invoke_data_action("open".into(), 0, "Attributes".into());
    assert_eq!(ui.get_tuning().value, "205");
    ui.invoke_data_action("pick".into(), 5, String::new());
    assert_eq!(ui.get_tuning().value, "180");
    ui.invoke_data_action("close".into(), 0, String::new());
    ui.invoke_action("undo".into());
    assert!(!ui.get_dirty());
    Ok(())
}

#[test]
fn sound_controls_and_completion_match_both_actor_hosts() -> Result<(), Box<dyn std::error::Error>>
{
    use std::{cell::RefCell, rc::Rc};
    let source = include_str!("samples/sound.xr");
    studio::logic::source::Projection::parse(source)?;
    let doc = xrack_compiler::parse_document(source, "sound.xr", None)?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "sound.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = sound_actor_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::<i64>::new()));
    let b = Rc::new(RefCell::new(Vec::<i64>::new()));
    let out = a.clone();
    native.on_play_sound(move || out.borrow_mut().push(1));
    let out = a.clone();
    native.on_stop_sound(move || out.borrow_mut().push(4));
    let out = a.clone();
    native.on_sound_frame(move || {
        out.borrow_mut().push(10);
        960
    });
    let out = a.clone();
    native.on_pause_sound(move |paused| out.borrow_mut().push(if paused { 2 } else { 3 }));
    let out = a.clone();
    native.on_turn_by(move |angle| {
        out.borrow_mut().push(angle);
        angle
    });
    let out = b.clone();
    live.on_mut("play-sound", move |_| {
        out.borrow_mut().push(1);
        Ok(None)
    })?;
    let out = b.clone();
    live.on_mut("stop-sound", move |_| {
        out.borrow_mut().push(4);
        Ok(None)
    })?;
    let out = b.clone();
    live.on_mut("sound-frame", move |_| {
        out.borrow_mut().push(10);
        Ok(Some(Value::Int(960)))
    })?;
    let out = b.clone();
    live.on_mut("pause-sound", move |args| {
        let [Value::Bool(paused)] = args else {
            panic!("Expected pause flag")
        };
        out.borrow_mut().push(if *paused { 2 } else { 3 });
        Ok(None)
    })?;
    let out = b.clone();
    live.on_mut("turn-by", move |args| {
        let [Value::Int(angle)] = args else {
            panic!("Expected rotation")
        };
        out.borrow_mut().push(*angle);
        Ok(Some(Value::Int(*angle)))
    })?;
    for (frame, hp) in [(0, 100), (1, 100), (2, 100), (3, 100), (4, 100), (5, 0)] {
        native.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    native.emit_sound_finished();
    live.emit_signal("sound-finished", &[])?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(*a.borrow(), [1, 10, 2, 3, 4, 15]);
    Ok(())
}

#[test]
fn sound_assets_attach_undo_relocate_and_restore_on_the_sample_clock()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::play::AudioMode;
    use xrack_game::{audio::SoundSource, content::mix::Mixer, map::WorldMap};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([24, 16], [16; 2])?;
    let id = map.place("spawn", [192, 128])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let wave = tmp.path().join("beep.wav");
    let bad = tmp.path().join("broken.wav");
    let frames = vec![[0.5, 0.25]; 2400];
    let bytes = Mixer::new(48000, 4, 4)?.wave(&frames)?;
    std::fs::write(&wave, &bytes)?;
    std::fs::write(&bad, b"missing waveform")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    ui.update(|s| {
        s.set_content_filter(6);
        s.invoke_action("content-search".into());
    });
    let input = wave.display().to_string();
    ui.update(|s| s.invoke_load_sounds(vec![input.clone(), bad.display().to_string()]));
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    assert!(ui.component().get_content_items().is_empty());
    ui.update(|s| s.invoke_load_sounds(vec![input]));
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_content_is_sound());
    assert_eq!(ui.component().get_content_duration(), 50);
    assert_eq!(ui.component().get_content_wave().matches('M').count(), 80);
    assert_eq!(ui.component().get_content_items().len(), 1);
    assert_eq!(ui.component().get_use_count(), 0);
    ui.click("sound-attach");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_drawer());
    ui.click("undo");
    ui.click("content-drawer");
    assert_eq!(ui.component().get_use_count(), 0);
    drag_payload(&mut ui, [230., 518.], [600., 370.]);
    assert!(
        !ui.component().get_drawer(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("content-drawer");
    assert_eq!(ui.component().get_use_count(), 1);
    ui.click("view-references");
    let uses = ui.component().get_usage_rows();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].object, i64::from(id));
    ui.update(|s| s.invoke_follow_reference(0));
    std::fs::write(&wave, b"truncated")?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(ui.component().get_failed());
    ui.click("content-drawer");
    assert_eq!(ui.component().get_content_duration(), 50);
    ui.click("close-drawer");
    std::fs::write(&wave, bytes)?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let packed = tmp.path().join("packed");
    studio::build_project(&root, &packed, false)?;
    std::fs::remove_file(wave)?;
    std::fs::rename(root, tmp.path().join("old"))?;
    let relocated = tmp.path().join("relocated");
    std::fs::rename(packed, &relocated)?;
    let release =
        studio::player::PlayerProject::open_streaming(&relocated, studio::GameProfile::new()?)?;
    let saves = tmp.path().join("saves");
    std::fs::create_dir(&saves)?;
    let mut game = release.start(0, &saves)?;
    assert_eq!(game.assets().sounds.len(), 1);
    assert!(game.assets().meshes.is_empty());
    let cursor = |s: &studio::play::Session| {
        s.runtime
            .app
            .world
            .get::<SoundSource>(s.entity(id).unwrap())
            .unwrap()
            .cursor
    };
    game.simulation.session.audio_mode(AudioMode::Capture);
    game.simulation.session.step()?;
    assert_eq!(cursor(&game.simulation.session), 960);
    let signal = game.simulation.session.audio_frames();
    assert_eq!(signal.len(), 960);
    assert!(signal.iter().all(|[l, r]| *l > 0.2 && l == r));
    game.suspend()?;
    assert!(game.simulation.session.audio_frames().is_empty());
    let mut replay = release.start(0, &saves)?;
    assert_eq!(cursor(&replay.simulation.session), 960);
    game.resume();
    replay.simulation.session.audio_mode(AudioMode::Capture);
    for expected in [1920, 2400, 2400] {
        for sample in [&mut game, &mut replay] {
            sample.simulation.session.step()?;
            assert_eq!(cursor(&sample.simulation.session), expected);
        }
        assert_eq!(
            game.simulation.session.audio_frames(),
            replay.simulation.session.audio_frames()
        );
    }
    assert!(
        game.simulation
            .session
            .audio_frames()
            .iter()
            .all(|pair| *pair == [0.; 2])
    );
    Ok(())
}

#[test]
fn folder_filters_commit_selected_media_as_one_transaction()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::content::mix::Mixer;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    projects::create(&root, "empty")?;
    let folder = tmp.path().join("media");
    std::fs::create_dir_all(folder.join("nested"))?;
    let wave = folder.join("nested/ready.WAV");
    let texture = folder.join("water.png");
    let model = folder.join("prop.obj");
    let samples = Mixer::new(48000, 4, 4)?.wave(&[[0.1, 0.]; 96])?;
    std::fs::write(&wave, b"invalid audio")?;
    xrack_assets::write_rgba_png(
        std::fs::File::create(&texture)?,
        [1; 2],
        &[0, 150, 127, 255],
    )?;
    std::fs::write(&model, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    let request = |ui: &mut UiDriver<Studio>, filter: i64| -> Result<(), String> {
        ui.update(|s| {
            s.set_content_filter(filter);
            s.invoke_import_folder(folder.display().to_string());
        });
        wait_for_import(ui)
    };
    request(&mut ui, 0)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_unsaved(), 0);
    assert!(
        !ui.component()
            .get_content_items()
            .iter()
            .any(|item| matches!(item.kind, 1 | 5 | 6))
    );
    request(&mut ui, 5)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_content_caption(), "water.png");
    std::fs::write(&wave, samples)?;
    request(&mut ui, 0)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        ui.component()
            .get_content_items()
            .iter()
            .filter(|item| matches!(item.kind, 1 | 5 | 6))
            .count(),
        3
    );
    ui.update(|s| {
        s.set_content_filter(6);
        s.invoke_action("content-search".into());
    });
    assert_eq!(ui.component().get_content_caption(), "ready.WAV");
    assert_eq!(ui.component().get_content_title(), "ready.WAV.xrsound");
    assert_eq!(ui.component().get_content_duration(), 2);
    assert_eq!(
        ui.component().get_hint(),
        "Drag a sound onto an actor to attach it."
    );
    ui.click("close-drawer");
    ui.click("all-save");
    drop((ui, scope));
    std::fs::remove_dir_all(folder)?;
    let assets = studio::assets::Assets::load(&root)?;
    assert_eq!(
        (
            assets.meshes.len(),
            assets.images.len(),
            assets.sounds.len()
        ),
        (1, 1, 1)
    );
    Ok(())
}

#[test]
fn art_planes_transform_paint_and_stay_separate_from_gameplay_terrain()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{map::WorldMap, terrain::Surface};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("studio");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([24, 16], [16; 2])?;
    map.place("spawn", [192, 128])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let path = tmp.path().join("paint.png");
    xrack_assets::write_rgba_png(std::fs::File::create(&path)?, [4, 2], &[250; 32])?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let edit = |ui: &mut UiDriver<Studio>, action: &str, n: i32| {
        ui.update(|s| s.invoke_send(action.into(), n.into(), 0., 0., 0.));
        assert!(
            !ui.component().get_failed(),
            "{} · {action}",
            ui.component().get_notice()
        );
    };
    ui.click("tile-mode");
    ui.click("art-manager");
    assert!(
        ui.component().get_atlas_form().art,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.invoke_load_textures(vec![path.display().to_string()]));
    wait_for_import(&mut ui)?;
    edit(&mut ui, "atlas-cols", 2);
    edit(&mut ui, "atlas-first", 1);
    ui.update(|s| s.set_art_name("Leaves".into()));
    ui.click("art-turn");
    ui.click("art-plane");
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_art_target(),
        "Leaves",
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_art_bits(), 6);
    assert!(ui.component().get_under_art().is_empty());
    assert_eq!(ui.component().get_over_art().len(), 1);
    ui.click("tile-box-tool");
    drag(&mut ui, [580., 350.], [640., 410.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let cell = 8 * 24 + 12;
    let layer = ui.component().get_over_art()[0].clone();
    assert_eq!(layer.cells.snapshot()[cell], 1);
    assert_eq!(layer.transforms.snapshot()[cell], 6);
    let key = layer.cells.row_key(0);
    ui.click("undo");
    assert_eq!(ui.component().get_over_art()[0].cells.snapshot()[cell], -1);
    ui.click("redo");
    assert_eq!(ui.component().get_over_art()[0].cells.row_key(0), key);
    assert_eq!(ui.component().get_over_art()[0].cells.snapshot()[cell], 1);
    ui.click("art-rotate");
    assert_eq!(ui.component().get_art_bits(), 3);
    ui.click("art-eraser");
    ui.click("tile-stroke-tool");
    drag(&mut ui, [612., 385.], [613., 385.])?;
    assert_eq!(ui.component().get_over_art()[0].cells.snapshot()[cell], -1);
    ui.click("undo");
    ui.click("art-manager");
    ui.click("art-lock");
    ui.click("atlas-apply");
    assert!(ui.component().get_art_readonly());
    edit(&mut ui, "atlas-open", 0);
    ui.click("art-new");
    ui.update(|s| s.set_art_name("Leaves".into()));
    ui.click("atlas-apply");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_art_count(), 1);
    ui.update(|s| s.set_art_name("Path".into()));
    edit(&mut ui, "atlas-layer-order", 1);
    edit(&mut ui, "atlas-cols", 2);
    edit(&mut ui, "atlas-layer-opacity", 55);
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_art_count(),
        2,
        "{}",
        ui.component().get_notice()
    );
    assert!((ui.component().get_under_art()[0].alpha - 0.55).abs() < 1e-6);
    ui.click("tile-fill-tool");
    drag(&mut ui, [612., 384.], [613., 385.])?;
    assert!(
        ui.component().get_under_art()[0]
            .cells
            .snapshot()
            .iter()
            .all(|&v| v == 0)
    );
    ui.click("art-manager");
    ui.click("art-show");
    ui.click("atlas-apply");
    assert!(ui.component().get_under_art().is_empty());
    ui.click("undo");
    assert_eq!(ui.component().get_under_art().len(), 1);
    ui.click("content-drawer");
    ui.update(|s| {
        s.set_content_filter(5);
        s.invoke_action("content-search".into());
    });
    ui.click("view-references");
    let rows = ui.component().get_usage_rows();
    assert_eq!(
        rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
        ["Path", "Leaves"]
    );
    ui.update(|s| s.invoke_follow_reference(1));
    assert_eq!(ui.component().get_art_target(), "Leaves");
    assert!(ui.component().get_art_readonly());
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let map = WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    assert!(
        map.scene
            .terrain
            .as_ref()
            .unwrap()
            .surfaces()
            .iter()
            .all(|&s| s == Surface::Grass)
    );
    assert_eq!(map.scene.tile_layers[0].id(), "Path");
    assert!(map.scene.tile_layers[1].locked);
    let export = tmp.path().join("relocated");
    studio::build_project(&root, &export, false)?;
    std::fs::remove_file(&path)?;
    let (player, _scope) = studio::open_project(&export, true)?;
    assert!(player.get_playing() && !player.get_preview());
    assert_eq!(player.get_over_art()[0].transforms.snapshot()[cell], 6);
    assert_eq!(player.get_under_art()[0].cells.snapshot().len(), 24 * 16);
    Ok(())
}

#[test]
fn named_sprite_actor_runs_the_same_callbacks_and_events_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    use studio::play::Appearance;
    use xrack_ecs::Inspection;
    use xrack_game::{
        atlas::{Flipbook, Grid, Playback, SpriteClip, Strip},
        map::WorldMap,
    };
    let source = include_str!("samples/clips.xr");
    let projection = studio::logic::source::Projection::parse(source)?;
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(&projection, &profile)?;
    let ast = xrack_compiler::parse_document(source, "clips.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "clips.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = clips_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let trace = a.clone();
    native.on_play_clip(move |name, restart| trace.borrow_mut().push(format!("{name} {restart}")));
    native.on_active_clip(|| "Cast".into());
    native.on_has_clip(|name| matches!(name.as_str(), "Idle" | "Cast"));
    let trace = a.clone();
    native.on_turn_by(move |degree| {
        trace.borrow_mut().push(format!("turn {degree}"));
        degree
    });
    let trace = b.clone();
    live.on_mut("play-clip", move |args| {
        let [Value::String(name), Value::Bool(restart)] = args else {
            panic!("Missing clip arguments")
        };
        trace.borrow_mut().push(format!("{name} {restart}"));
        Ok(None)
    })?;
    live.on_mut("active-clip", move |_| {
        Ok(Some(Value::String("Cast".into())))
    })?;
    live.on_mut("has-clip", |args| {
        let [Value::String(name)] = args else {
            panic!("Missing clip name")
        };
        Ok(Some(Value::Bool(matches!(name.as_str(), "Idle" | "Cast"))))
    })?;
    let trace = b.clone();
    live.on_mut("turn-by", move |args| {
        let [Value::Int(degree)] = args else {
            panic!("Missing degrees")
        };
        trace.borrow_mut().push(format!("turn {degree}"));
        Ok(Some(Value::Int(*degree)))
    })?;
    for (frame, hp) in [(0, 0), (0, 100), (2, 90)] {
        native.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    for name in ["Idle", "Cast"] {
        native.emit_clip_finished(name.into(), 3);
        live.emit_signal(
            "clip-finished",
            &[Value::String(name.into()), Value::Int(3)],
        )?;
    }
    native.emit_clip_looped("Idle".into(), 2);
    live.emit_signal(
        "clip-looped",
        &[Value::String("Idle".into()), Value::Int(2)],
    )?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(*a.borrow(), ["Cast true", "Idle true", "turn 30"]);

    // Dispatch the same code through the reflected host, including save and
    // resume between starting and finishing an attack.
    let mut map = WorldMap::new([6, 4], [16; 2])?;
    let id = map.place("spawn", [40, 16])?;
    let mut sprite = Flipbook {
        grid: Grid {
            columns: 4,
            ..Default::default()
        },
        ..Default::default()
    };
    for (name, first, mode) in [("Idle", 0, Playback::Loop), ("Cast", 2, Playback::Once)] {
        sprite.define(
            None,
            SpriteClip {
                keys: vec![],
                name: name.into(),
                strip: Strip {
                    first,
                    frames: 2,
                    ticks: 1,
                },
                mode,
            },
        )?;
    }
    let script = studio::logic::ActorSource {
        source: source.into(),
        ..Default::default()
    };
    map.set_components(
        id,
        [
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("Flipbook".into(), Inspection::collect(&sprite).stored),
            ("XRack".into(), Inspection::collect(&script).stored),
        ]
        .into(),
    )?;
    let state = |s: &studio::play::Session| {
        let e = s.entity(id).unwrap();
        let w = &s.runtime.app.world;
        let sprite = w.get::<Flipbook>(e).unwrap();
        (
            sprite.active.clone(),
            sprite.frame(),
            w.get::<Appearance>(e).unwrap().yaw,
        )
    };
    let mut session = profile.start(&map, Default::default())?;
    assert_eq!(state(&session), ("Cast".into(), 2, 0));
    session.step()?;
    assert_eq!(state(&session), ("Cast".into(), 3, 0));
    let mut restored = session.fork(&map)?;
    for expected in [("Idle", 0, 0), ("Idle", 1, 0), ("Idle", 0, 15)] {
        session.step()?;
        restored.step()?;
        assert_eq!(state(&session), state(&restored));
        assert_eq!(state(&session), (expected.0.into(), expected.1, expected.2));
    }
    Ok(())
}

#[test]
fn studio_clip_editor_renames_active_strips_without_changing_actor_camera()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("studio");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([16, 8], [16; 2])?;
    let id = map.place("spawn", [96, 72])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let path = tmp.path().join("sheet.png");
    xrack_assets::write_rgba_png(std::fs::File::create(&path)?, [8, 2], &[255; 64])?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let edit = |ui: &mut UiDriver<Studio>, verb: &str, n: i32| {
        ui.update(|s| s.invoke_send(verb.into(), n.into(), 0., 0., 0.));
        assert!(
            !ui.component().get_failed(),
            "{} · {verb}",
            ui.component().get_notice()
        );
    };
    ui.click("tile-mode");
    ui.click("atlas-launch");
    ui.click("atlas-sprite");
    ui.update(|s| s.invoke_load_textures(vec![path.display().to_string()]));
    wait_for_import(&mut ui)?;
    edit(&mut ui, "atlas-cols", 4);
    edit(&mut ui, "atlas-frames", 2);
    edit(&mut ui, "atlas-zoom", 190);
    ui.click("atlas-apply");
    ui.click("clip-open");
    assert!(
        ui.component().get_atlas_form().library,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_sprite_clip_name(), "Idle");
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_atlas_form().clip_count,
        1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("clip-new");
    ui.update(|s| s.set_sprite_clip_name("Swing".into()));
    edit(&mut ui, "atlas-first", 2);
    edit(&mut ui, "atlas-ticks", 1);
    ui.click("clip-mode");
    ui.click("clip-primary");
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_atlas_form().clip_count,
        2,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.set_sprite_clip_name("Idle".into()));
    ui.click("atlas-apply");
    assert!(ui.component().get_failed());
    ui.update(|s| s.set_sprite_clip_name("Cast".into()));
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_atlas_form().original,
        "Cast",
        "{}",
        ui.component().get_notice()
    );
    ui.click("clip-back");
    assert_eq!(ui.component().get_sprite_clip_name(), "Idle");
    assert!(!ui.component().get_atlas_form().primary);
    ui.click("clip-next");
    assert_eq!(ui.component().get_sprite_clip_name(), "Cast");
    assert!(ui.component().get_atlas_form().primary);
    ui.click("atlas-close");
    ui.click("all-save");
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let saved = WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    assert_eq!(
        saved.scene.components(id).unwrap()["Flipbook"]["active"],
        "Cast"
    );
    let (mut play, _scope) = studio::open_project(&root, true)?;
    assert_eq!(
        saved.scene.components(id).unwrap()["CameraTarget2D"]["zoom"],
        "190"
    );
    assert!((play.get_board_zoom() - 1.9).abs() < 1.0e-12);
    assert_eq!(play.get_stamps()[0].frame, 2);
    play.invoke_action("step".into());
    assert_eq!(play.get_stamps()[0].frame, 3);
    Ok(())
}

#[test]
fn action_bindings_capture_preview_conflict_and_live_save() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_game::activity::{InputActions, PadButton};
    use xrack_runtime::{EventResult, GamepadEvent, KeyEvent, Vector3D, WindowStatus};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("controls");
    projects::create(&root, "arena")?;
    let (app, guard) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let key = |ui: &mut UiDriver<Studio>, key: &str, pressed: bool| {
        ui.dispatch_focus_key(
            &KeyEvent {
                key: key.into(),
                ..Default::default()
            },
            pressed,
        )
    };
    let rows = |ui: &UiDriver<Studio>| ui.component().get_input_form().rows.snapshot();
    ui.update(|w| {
        w.publish_window_status(WindowStatus {
            active: true,
            ..Default::default()
        })
    });
    ui.click("open-data");
    ui.click("data-inputs");
    assert!(
        ui.component().get_input_open(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_input_form().attached);
    ui.click("action-next-actor");
    assert_eq!(ui.component().get_input_form().actor, 2);
    ui.click("action-previous-actor");
    assert_eq!(ui.component().get_input_form().actor, 1);
    ui.click("action-test");
    assert_eq!(key(&mut ui, "w", true), EventResult::Accept);
    assert_eq!(ui.component().get_input_form().move_z, -1.);
    assert!(rows(&ui)[2].held);
    ui.update(|w| w.publish_window_status(WindowStatus::default()));
    assert!(!rows(&ui)[2].held);
    ui.update(|w| {
        w.publish_window_status(WindowStatus {
            active: true,
            ..Default::default()
        })
    });
    let pad = GamepadEvent {
        device: 2,
        connected: true,
        left_stick: Vector3D::new(0.59, 0., 0.),
        buttons: 1,
        ..Default::default()
    };
    ui.update(|w| w.gamepad_changed(pad));
    assert!((ui.component().get_input_form().move_x - 0.5).abs() < 1e-8);
    assert!(rows(&ui)[4].held);
    ui.update(|w| w.gamepad_changed(GamepadEvent::disconnected(2)));
    assert!(!rows(&ui)[4].held);
    ui.click("action-test");
    assert!(!ui.component().get_dirty());
    ui.click("action-attach");
    assert!(
        ui.component().get_input_form().attached,
        "{}",
        ui.component().get_notice()
    );
    ui.click("action-primary");
    assert_eq!(key(&mut ui, "D", true), EventResult::Accept);
    assert!(ui.component().get_failed());
    assert_eq!(rows(&ui)[0].primary, "a");
    ui.click("action-swap");
    ui.click("action-primary");
    assert_eq!(key(&mut ui, "D", true), EventResult::Accept);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(rows(&ui)[0].primary, "d");
    assert_eq!(rows(&ui)[1].primary, "a");
    ui.click("action-undo");
    assert_eq!(rows(&ui)[0].primary, "a");
    ui.click("action-redo");
    assert_eq!(rows(&ui)[0].primary, "d");
    ui.click("action-alternate");
    key(&mut ui, "Escape", true);
    assert_eq!(ui.component().get_input_capture(), 0);
    assert_eq!(rows(&ui)[0].alternate, "ArrowLeft");
    ui.update(|s| s.set_input_name("dash".into()));
    ui.click("action-add");
    assert_eq!(rows(&ui)[5].name, "dash");
    ui.click("action-primary");
    key(&mut ui, "j", true);
    ui.click("action-listen");
    ui.update(|w| w.gamepad_changed(GamepadEvent { buttons: 2, ..pad }));
    assert_eq!(rows(&ui)[5].pad, 2);
    ui.click("action-direct");
    assert!(
        ui.component().get_input_form().direct,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.invoke_data_action("input-speed".into(), 310, String::new()));
    assert_eq!(ui.component().get_input_form().speed, 310);
    ui.update(|s| s.invoke_data_action("input-radius".into(), -1, String::new()));
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_input_form().radius, 24);
    ui.click("action-undo");
    assert_eq!(ui.component().get_input_form().speed, 500);
    ui.click("action-redo");
    assert_eq!(ui.component().get_input_form().speed, 310);
    ui.click("action-back");
    ui.click("data-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, guard));
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let table = studio::play::read::<InputActions>(&saved, 1, "InputActions").unwrap();
    assert_eq!(table.bindings()[0].key, "d");
    assert_eq!(table.bindings()[5].button, PadButton::East);
    assert_eq!(
        studio::play::read::<xrack_game::navigation::TopDownController>(
            &saved,
            1,
            "TopDownController"
        )
        .unwrap()
        .speed,
        310
    );
    let (app, _guard) = studio::open_project(&root, true)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert_eq!(ui.component().get_movement_keys(), "W D S A");
    assert!(ui.component().get_control_guide().contains("W D S A"));
    assert_eq!(key(&mut ui, "j", true), EventResult::Accept);
    assert_eq!(key(&mut ui, "j", false), EventResult::Accept);
    Ok(())
}

#[test]
fn input_scripts_accept_named_actions_and_vectors_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::Vector3D;
    let source = include_str!("samples/actions.xr");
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
fn local_play_recording_survives_scene_switch_and_rejects_bad_input_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    use xrack_runtime::{EventResult, KeyEvent};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("actions");
    projects::create(&root, "arena")?;
    let path = root.join("arena.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut data = map.scene.components(1).unwrap().clone();
    data.insert("InputActions".into(), Default::default());
    data.insert("TopDownController".into(), Default::default());
    map.set_components(1, data)?;
    std::fs::write(&path, map.to_scene()?)?;
    let before = std::fs::read(&path)?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let advance = |ui: &mut UiDriver<Studio>, n: usize| {
        for _ in 0..n {
            ui.update(|s| s.invoke_action("tick".into()));
            assert!(
                !ui.component().get_failed(),
                "{}",
                ui.component().get_notice()
            );
        }
    };
    let key = |ui: &mut UiDriver<Studio>, pressed| {
        ui.dispatch_focus_key(
            &KeyEvent {
                key: "a".into(),
                ..Default::default()
            },
            pressed,
        )
    };
    ui.update(|s| s.invoke_action("play".into()));
    ui.click("take-record");
    assert!(
        ui.component().get_action_recording(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(key(&mut ui, true), EventResult::Accept);
    advance(&mut ui, 7);
    assert_eq!(key(&mut ui, false), EventResult::Accept);
    advance(&mut ui, 2);
    ui.update(|s| s.invoke_send("open-scene".into(), 0., 0., 0., 0.));
    assert!(!ui.component().get_action_replay());
    ui.update(|s| s.invoke_send("open-scene".into(), 1., 0., 0., 0.));
    assert_eq!(
        ui.component().get_action_length(),
        9,
        "{}",
        ui.component().get_notice()
    );
    let file = tmp.path().join("walk.xrreplay");
    ui.update(|s| s.emit_recording_file(true, file.display().to_string()));
    assert_eq!(studio::verify_replay(&root, &file)?, 9);
    let json = std::fs::read(&file)?;
    ui.update(|s| s.emit_recording_file(true, file.display().to_string()));
    assert!(ui.component().get_failed());
    assert_eq!(std::fs::read(&file)?, json);
    ui.click("take-play");
    advance(&mut ui, 4);
    assert_eq!(ui.component().get_play_tick(), 4);
    let guide = ui.component().get_control_guide();
    assert!(
        guide.contains('4') && guide.contains('9') && !guide.contains("W A S D"),
        "{guide}"
    );
    ui.click("take-record");
    assert!(!ui.component().get_action_replaying());
    assert!(ui.component().get_playing());
    assert_eq!(key(&mut ui, true), EventResult::Accept);
    advance(&mut ui, 2);
    let mut data: serde_json::Value = serde_json::from_slice(&json)?;
    data["channels"][0]["input"]["names"][0] = "unavailable".into();
    let bad = tmp.path().join("wrong.xrreplay");
    std::fs::write(&bad, serde_json::to_vec(&data)?)?;
    ui.update(|s| s.emit_recording_file(false, bad.display().to_string()));
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_play_tick(), 6);
    assert!(!ui.component().get_action_replaying());
    assert!(studio::verify_replay(&root, &bad).is_err());
    ui.update(|s| s.emit_recording_file(false, file.display().to_string()));
    assert!(ui.component().get_action_replaying());
    advance(&mut ui, 9);
    assert_eq!(ui.component().get_play_tick(), 9);
    assert!(ui.component().get_paused());
    assert!(!ui.component().get_action_replaying());
    assert!(!ui.component().get_dirty());
    assert_eq!(std::fs::read(&path)?, before);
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
    let text = include_str!("samples/stateful.xr");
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
fn external_extension_supplies_inspector_cancellable_import_and_export_gate()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::EditorPlugin;
    let root = tempfile::tempdir()?;
    let project = root.path().join("Actors.xrgame");
    projects::create(&project, "arena")?;
    let plugin =
        studio::ProcessPlugin::extension(std::path::Path::new(&std::env::var("XRACK_TEST_LIFT")?))?;
    let mut map = xrack_game::map::WorldMap::new_scene()?;
    assert!(plugin.check_export(&map).is_err());
    map.place("actor", [1, 1])?;
    plugin.check_export(&map)?;
    let import = plugin.model_converter().unwrap();
    let input = root.path().join("sources");
    std::fs::create_dir(&input)?;
    let path = input.join("marker.stl");
    let mut bytes = vec![0; 80];
    bytes.extend_from_slice(&1u32.to_le_bytes());
    for value in [0f32, 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0.] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0]);
    std::fs::write(&path, &bytes)?;
    assert!(import.accepts(&path));
    let (mut app, _scope) = studio::open_project_with_plugins(&project, vec![Box::new(plugin)])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Bearing".into());
    app.invoke_action("details-open".into());
    assert_eq!(app.get_details_step(), 15);
    assert!(!app.get_sensor_shapes().iter().any(|s| s.guide));
    app.invoke_action("model".into());
    assert!(app.get_preview());
    let guides = app
        .get_sensor_shapes()
        .into_iter()
        .filter(|s| s.guide)
        .collect::<Vec<_>>();
    assert_eq!(guides.len(), 2);
    assert_eq!(guides[0].mesh, "primitive:box");
    assert_eq!(guides[0].extent.z, 2.5);
    assert_eq!(guides[1].mesh, "primitive:sphere");
    app.invoke_action("details-close".into());
    assert!(!app.get_sensor_shapes().iter().any(|s| s.guide));
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let begin = |ui: &mut Studio| ui.invoke_import_folder(input.to_string_lossy().into_owned());
    ui.update(begin);
    ui.click("cancel-import");
    assert!(!ui.component().get_import_busy());
    assert!(
        !ui.component()
            .get_library()
            .iter()
            .any(|e| e.label.ends_with("marker.glb"))
    );
    ui.update(begin);
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(
        ui.component()
            .get_library()
            .iter()
            .any(|e| e.label.ends_with("marker.glb"))
    );
    ui.update(|app| app.invoke_action("save".into()));
    assert!(std::fs::read_to_string(project.join("assets.json"))?.contains("marker.glb"));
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
fn organize_current_scene_from_project_panel_and_keep_save_identity()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::scenes::SceneCatalog;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Scenes.xrgame");
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("project-tab");
    ui.click("organize-level");
    assert!(
        ui.component().get_organizing_scene(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_scene_destination(), "arena.xrscene");
    ui.update(|app| app.set_scene_destination("../escape.xrscene".into()));
    ui.click("scene-rename");
    assert!(ui.component().get_failed());
    assert!(root.join("arena.xrscene").is_file());
    ui.update(|app| app.set_scene_destination("acts/forest.xrscene".into()));
    ui.click("scene-rename");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(root.join("acts/forest.xrscene").is_file());
    ui.click("scene-up");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let catalog = SceneCatalog::decode(&std::fs::read(root.join("scenes.json"))?)?;
    assert_eq!(catalog.names()[0], "arena");
    assert_eq!(catalog.entry(), 0);
    assert_eq!(catalog.file(0)?, "acts/forest.xrscene");
    ui.click("scene-file-dismiss");
    ui.click("project-tab");
    ui.click("right");
    ui.update(|app| app.invoke_action("save".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!root.join("arena.xrscene").exists());
    assert!(studio::open_project(&root, false).is_ok());
    Ok(())
}

#[test]
fn motion_library_actions_are_undoable_and_export_an_independent_graph()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::graph::motion::MotionSet;
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("Actions.xrgame");
    projects::create(&project, "arena")?;
    let (mut ui, _scope) = studio::open_project(&project, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    let asset = tmp.path().join("Movement.xrmotion");
    ui.set_motion_file(asset.to_string_lossy().into_owned());
    ui.invoke_action("motion-library-export".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let mut library = MotionSet::decode(&std::fs::read(&asset)?)?;
    assert!(!ui.get_dirty());
    library.group("main", "move", 1, &[1, 2])?;
    library.regions.get_mut("move").unwrap().links[0].guard = xrack_game::graph::Guard::After(3);
    std::fs::write(&asset, library.encode()?)?;
    ui.invoke_action("motion-library-import".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!(ui.get_dirty());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    ui.invoke_action("motion-library-detach".into());
    assert!(ui.get_dirty());
    ui.invoke_action("undo".into());
    assert!(!ui.get_dirty());
    let map =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(project.join("arena.xrscene"))?)?;
    assert_eq!(&map.scene.motion_sets["Movement"], &library);
    let source =
        studio::play::read::<xrack_game::graph::motion::MotionSource>(&map, 1, "MotionSource")
            .unwrap();
    assert_eq!(source.key, "Movement");
    ui.invoke_send("select".into(), 2., 0., 0., 0.);
    ui.invoke_action("motion-library-import".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let mut broken = library.clone();
    broken.regions.get_mut("move").unwrap().states[0].clip = "Unavailable".into();
    std::fs::write(&asset, broken.encode()?)?;
    ui.invoke_action("motion-library-import".into());
    assert!(
        ui.get_failed() && ui.get_notice().contains("Unavailable"),
        "{}",
        ui.get_notice()
    );
    assert!(!ui.get_dirty());
    drop((ui, _scope));
    std::fs::remove_file(&asset)?;
    let game = tmp.path().join("game");
    let report = studio::preflight_project(
        &project,
        studio::GameProfile::new()?,
        studio::Preflight {
            target: "content",
            ticks: 145,
            output: Some(&game),
            patch: None,
            host: None,
        },
        |_, _, _| unreachable!(),
    );
    assert!(report.ready(), "{}", report.json()?);
    let data: serde_json::Value = serde_json::from_str(&report.json()?)?;
    let trace = &data["replay"]
        .as_array()
        .unwrap()
        .iter()
        .find(|level| level["level"] == "arena")
        .unwrap()["motion"];
    assert_eq!(trace["actors"], 2);
    assert_eq!(trace["steps"], 145);
    assert_eq!(trace["poses"], 290);
    assert!(trace["events"].as_u64().unwrap() > 4);
    assert!(trace["joint_samples"].as_u64().unwrap() > 290);
    let installed =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(game.join("arena.xrscene"))?)?;
    assert_eq!(&installed.scene.motion_sets["Movement"], &library);

    // Load the documented asset via the editor, without a generated skeleton
    // or an alternate description of its transitions.
    let (mut ui, _scope) = studio::open_project(&project, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    std::fs::write(&asset, include_bytes!("samples/hero.xrmotion"))?;
    ui.set_motion_file(asset.to_string_lossy().into_owned());
    ui.invoke_action("motion-library-import".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    ui.invoke_action("motion-region-open".into());
    assert_eq!(ui.get_motion_region_rows().len(), 3);
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let hero =
        xrack_game::map::WorldMap::from_scene(&std::fs::read(project.join("arena.xrscene"))?)?;
    let graph = hero.scene.motion_sets["Hero"].compile()?.graph;
    use xrack_game::animation::Pose;
    assert_eq!(graph.transition(2, Pose::Hurt, 0).unwrap().to, 4);
    assert_eq!(graph.transition(1, Pose::Cast, 0).unwrap().to, 3);
    assert_eq!(graph.transition(3, Pose::Idle, 20).unwrap().to, 1);
    studio::check_project(&project, 24)?;
    Ok(())
}

#[test]
fn region_window_groups_actor_states_and_replaces_branches_with_undo_and_reopen()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::EditorPlugin;
    use xrack_game::graph::{MotionGraph, NodeKind, motion::MotionSet};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("Shared.xrgame");
    projects::create(&root, "arena")?;
    let (mut ui, scope) = studio::open_project(&root, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    ui.invoke_action("motion-region-open".into());
    assert!(ui.get_motion_regions_open(), "{}", ui.get_notice());
    assert_eq!(ui.get_motion_region_rows().len(), 1);
    assert_eq!(ui.get_motion_state_rows().len(), 5);
    for id in [2, 1] {
        ui.invoke_send("motion-region-toggle".into(), f64::from(id), 0., 0., 0.);
    }
    assert_eq!(ui.get_motion_group_entry(), 2);
    ui.set_motion_group_name("travel".into());
    let mut window = UiDriver::headless(
        ui.secondary_windows().unwrap()[0].mount().unwrap(),
        Size::new(772., 510.),
    );
    window.click("motion-group");
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_eq!(ui.get_motion_region_rows().len(), 2);
    assert_eq!(ui.get_motion_state_rows().len(), 2);
    let path = tmp.path().join("travel.xrmotion");
    ui.set_motion_file(path.to_string_lossy().into_owned());
    ui.invoke_action("motion-region-save".into());
    let mut saved = MotionSet::decode(&std::fs::read(&path)?)?;
    assert_eq!(saved.root, "travel");
    assert_eq!(saved.regions.len(), 1);
    assert_eq!(saved.regions["travel"].entry, 2);
    assert_eq!(saved.regions["travel"].states[1].clip, "Travel");
    saved.regions.get_mut("travel").unwrap().states[1].clip = "Cast".into();
    std::fs::write(&path, saved.encode()?)?;
    ui.invoke_action("motion-region-replace".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!(ui.get_motion_state_rows()[1].label.contains("Cast"));
    ui.invoke_action("undo".into());
    assert!(ui.get_motion_state_rows()[1].label.contains("Travel"));
    ui.invoke_action("redo".into());
    assert!(ui.get_motion_state_rows()[1].label.contains("Cast"));
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    drop((window, ui, scope));
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    ui.invoke_action("motion-region-open".into());
    ui.invoke_send("motion-region-pick".into(), 1., 0., 0., 0.);
    assert!(ui.get_motion_region_path().ends_with("travel"));
    ui.invoke_action("animation-view".into());
    assert_eq!(
        ui.get_clips()[1],
        "Cast",
        "The panel must use the resolved state"
    );
    ui.invoke_send("tune".into(), 4., 1., 0., 0.);
    assert_eq!(ui.get_panel(), 6);
    assert_eq!(ui.get_state_clip(), "Cast");
    ui.invoke_action("graph-clip".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_ne!(ui.get_state_clip(), "Cast");
    assert!(ui.get_motion_state_rows()[1].label.ends_with(" *"));
    ui.invoke_action("undo".into());
    assert!(!ui.get_motion_state_rows()[1].label.ends_with(" *"));
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let graph = studio::play::read::<MotionGraph>(&map, 1, "MotionGraph").unwrap();
    assert!(
        matches!(&graph.graph.node(2).unwrap().kind, NodeKind::State {clip,..} if clip == "Cast")
    );
    assert_eq!(graph.graph.wires.len(), 20);
    drop((ui, _scope));
    let plugin =
        studio::ProcessPlugin::extension(std::path::Path::new(&std::env::var("XRACK_TEST_LIFT")?))?;
    let model = tmp.path().join("static.stl");
    let mut stl = vec![0; 80];
    stl.extend_from_slice(&1u32.to_le_bytes());
    for value in [0f32, 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0.] {
        stl.extend_from_slice(&value.to_le_bytes());
    }
    stl.extend_from_slice(&[0, 0]);
    std::fs::write(&model, stl)?;
    let manifest = std::fs::read(root.join("assets.json"))?;
    let error = plugin
        .model_converter()
        .unwrap()
        .import_project(
            &root,
            &model,
            "prism.gltf",
            true,
            studio::GameProfile::new()?,
        )
        .unwrap_err();
    assert!(error.to_string().contains("missing clip"), "{error}");
    assert_eq!(std::fs::read(root.join("assets.json"))?, manifest);
    studio::check_project(&root, 8)?;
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
