use super::*;

#[test]
fn embedded_game_frames_are_independent_of_simulation_in_both_hosts()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc, time::Duration};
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
        include_str!("../../../crates/xrack-game-editor/ui/studio.xr"),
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
    let source = include_str!("../samples/events.xr");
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
        a.click("camera-tools");
        b.click("camera-tools");
        for level in [1, 2, 3, 4, 0] {
            a.click("viewport-quality");
            b.click("viewport-quality");
            assert_eq!(a.component().get_preview_quality(), level);
            assert_eq!(live.get("preview-quality")?, Value::Int(level));
        }
        a.click("camera-tools");
        b.click("camera-tools");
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
    a.update(|ui| ui.set_film_lane(1));
    b.update(|ui| ui.set("film-lane", Value::Int(1)).unwrap());
    a.click("film-bind");
    b.click("film-bind");
    assert_eq!(a.component().get_command(), "film-bind");
    assert_eq!(live.get("command")?, Value::String("film-bind".into()));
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
            matches!(root.properties.get("model"), Some(xrack_runtime::PropertyRef::SceneObjects(data))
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
    a.click("atlas-pattern-open");
    b.click("atlas-pattern-open");
    assert_eq!(a.component().get_command(), "atlas-pattern-open");
    assert_eq!(
        live.get("command")?,
        Value::String("atlas-pattern-open".into())
    );
    let Value::Record(data) = live.get("atlas-form")? else {
        panic!("missing atlas form")
    };
    let mut fields = data
        .fields()
        .map(|(k, v)| (k.to_owned(), v.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    fields.insert("advanced".into(), Value::Bool(true));
    a.update(|app| {
        app.set_atlas_form(studio_ui::AtlasForm {
            advanced: true,
            ..Default::default()
        })
    });
    b.update(|app| {
        app.set(
            "atlas-form",
            Value::Record(xrack_runtime::RecordValue::new("AtlasForm", fields)),
        )
        .unwrap()
    });
    for (button, action) in [
        ("pattern-ne", "atlas-pattern-side"),
        ("variant-add", "atlas-pattern-add"),
        ("pattern-up", "atlas-pattern-order"),
        ("pattern-apply", "atlas-pattern-apply"),
        ("pattern-back", "atlas-pattern-back"),
    ] {
        a.click(button);
        b.click(button);
        assert_eq!(a.component().get_command(), action);
        assert_eq!(live.get("command")?, Value::String(action.into()));
    }
    a.update(|app| app.set_atlas_form(Default::default()));
    b.update(|app| app.set("atlas-form", Value::Record(data)).unwrap());
    for (id, command) in [
        ("atlas-n", "atlas-edge"),
        ("atlas-ne", "atlas-edge"),
        ("atlas-se", "atlas-edge"),
        ("atlas-sw", "atlas-edge"),
        ("atlas-nw", "atlas-edge"),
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
