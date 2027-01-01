use crate::*;

#[test]
fn named_dispatch_matches_static_instance_routes_and_hidden_handlers() {
    let mut actual = direct_dispatch_fixture();
    let mut generated = expressions_ui::DirectDispatchScene::new();
    for (id, event, expected) in [
        ("hidden-root-button", "clicked", true),
        ("middle/leaf/hidden-button", "clicked", true),
        ("middle/leaf/hidden-switch", "clicked", true),
        ("middle/leaf/hidden-switch", "clicked", true),
        ("middle/missing/hidden-switch", "clicked", false),
        ("middle/leaf/hidden-switch", "accepted", false),
        ("range", "changed", false),
    ] {
        assert_eq!(generated.dispatch(id, event), expected, "{id} {event}");
        assert_eq!(actual.dispatch(id, event), expected, "{id} {event}");
    }
    assert_eq!(actual.get("calls").unwrap(), Value::Int(21));
    assert_eq!(actual.get("endings").unwrap(), Value::Int(10));
    assert_eq!(actual.get("checked").unwrap(), Value::Bool(false));
    assert_same_scene(&actual.render(), &generated.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn action_presentation_samples_bindings_in_the_same_order() {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ActionPresentationParity")
        .unwrap();
    let mut generated = expressions_ui::ActionPresentationParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));
    let read = |gate: &Cell<bool>, tag| {
        if tag == 1 {
            gate.set(true);
        }
        tag != 2 || gate.get()
    };
    interpreted
        .on("read-flag", {
            let calls = actual_calls.clone();
            let gate = Cell::new(false);
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*tag);
                Ok(Some(read(&gate, *tag).into()))
            })
        })
        .unwrap();
    interpreted
        .on("read-label", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.borrow_mut().push(4);
                Ok(Some(Value::String("Run".into())))
            })
        })
        .unwrap();
    generated.on_read_flag({
        let calls = expected_calls.clone();
        let gate = Cell::new(false);
        move |tag| {
            calls.borrow_mut().push(tag);
            read(&gate, tag)
        }
    });
    generated.on_read_label({
        let calls = expected_calls.clone();
        move || {
            calls.borrow_mut().push(4);
            "Run".into()
        }
    });

    let actual = interpreted.try_render().unwrap();
    let expected = generated.render_shared();
    assert_same_scene(&actual, &expected);
    let button = actual.find("button").unwrap();
    assert!(button.boolean("enabled", false));
    assert!(button.boolean("checkable", false));
    assert!(button.boolean("checked", false));
    assert_eq!(button.text("text"), Some("Run"));
    assert_eq!(expected_calls.take(), [1, 2, 3, 4]);
    assert_eq!(actual_calls.take(), [1, 2, 3, 4]);

    assert_same_scene(
        &interpreted.try_render().unwrap(),
        &generated.render_shared(),
    );
    assert!(actual_calls.take().is_empty());
    assert!(expected_calls.take().is_empty());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn disabled_actions_skip_stateful_button_enabled_bindings() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ActionStateParity")
        .unwrap();
    let mut generated = expressions_ui::ActionStateParity::new();
    let interpreted_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("allow-button", {
            let calls = interpreted_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*tag);
                Ok(Some((*tag == 1).into()))
            })
        })
        .unwrap();
    generated.on_allow_button({
        let calls = generated_calls.clone();
        move |tag| {
            calls.borrow_mut().push(tag);
            tag == 1
        }
    });

    for (command, alternate, enabled, expected_calls) in [
        (false, true, false, &[][..]),
        (false, false, false, &[][..]),
        (true, false, false, &[2][..]),
        (true, true, true, &[1][..]),
        (false, true, false, &[][..]),
    ] {
        interpreted.set("command-enabled", command.into()).unwrap();
        generated.set_command_enabled(command);
        interpreted.set("alternate", alternate.into()).unwrap();
        generated.set_alternate(alternate);

        let scene = interpreted.try_render().unwrap();
        let generated_scene = generated.render();
        assert_same_scene(&scene, &generated_scene);
        assert_eq!(
            scene.find("button").unwrap().boolean("enabled", true),
            enabled
        );
        assert_eq!(generated_calls.take(), expected_calls);
        assert_eq!(interpreted_calls.take(), expected_calls);
        assert_eq!(interpreted.dispatch_at(&scene, &[0], "clicked"), enabled);
        assert_eq!(
            generated.dispatch_at(&generated_scene, &[0], "clicked"),
            enabled
        );
    }
    assert_eq!(generated.get_activations(), 1);
    assert_eq!(interpreted.get("activations"), Ok(1_i64.into()));

    interpreted.set("command-enabled", true.into()).unwrap();
    generated.set_command_enabled(true);
    let stale = interpreted.render_shared();
    let compiled_stale = generated.render_shared();
    interpreted_calls.take();
    generated_calls.take();
    interpreted.set("alternate", false.into()).unwrap();
    generated.set_alternate(false);
    assert!(!interpreted.dispatch_at(&stale, &[0], "clicked"));
    assert!(!generated.dispatch_at(&compiled_stale, &[0], "clicked"));
    assert!(interpreted_calls.take().is_empty());
    assert!(generated_calls.take().is_empty());
    assert_same_scene(&interpreted.render_shared(), &generated.render_shared());
    assert!(interpreted_calls.take().is_empty());
    assert!(generated_calls.take().is_empty());
    assert_eq!(generated.get_activations(), 1);
    assert_eq!(interpreted.get("activations"), Ok(1_i64.into()));

    interpreted.set("alternate", true.into()).unwrap();
    generated.set_alternate(true);
    assert!(interpreted.dispatch_at(&stale, &[0], "clicked"));
    assert!(generated.dispatch_at(&compiled_stale, &[0], "clicked"));
    assert_eq!(interpreted_calls.take(), [1]);
    assert_eq!(generated_calls.take(), [1]);
    assert_same_scene(&interpreted.render_shared(), &generated.render_shared());
    assert!(interpreted_calls.take().is_empty());
    assert!(generated_calls.take().is_empty());
    assert_eq!(generated.get_activations(), 2);
    assert_eq!(interpreted.get("activations"), Ok(2_i64.into()));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn standalone_mlir_routes_anonymous_handlers_by_scene_path() {
    let source = r#"
        export component App inherits Window {
            out property <string> events;
            first := Button { clicked => { root.events += "first;"; } }
            second := Button { clicked => { root.events += "second;"; } }
            toggle := CheckBox { toggled => { root.events += "toggle;"; } }
            left := LineEdit { edited => { root.events += "left;"; } }
            right := LineEdit {
                edited => { root.events += "right;"; }
                accepted => { root.events += "accept;"; }
            }
            collision := LineEdit { text <- "reserved"; }
        }
    "#;
    let raw =
        xrack_compiler::mlir::lower(&xrack_compiler::parse(source).unwrap(), "events.xr").unwrap();
    let anonymous = ["first", "second", "toggle", "left", "right"]
        .into_iter()
        .fold(raw, |text, id| {
            text.replace(&format!("id = \"{id}\", key = \"{id}\""), "id = \"\"")
        });
    let anonymous = anonymous.replace("key = \"collision\"", "key = \"__xr_anon_0\"");
    let module = xrack_compiler::mlir::process(&anonymous).unwrap();
    let mut ui = Program::from_module(&module)
        .unwrap()
        .create("App")
        .unwrap();
    assert!(ui.dispatch("", "clicked"));
    assert!(ui.dispatch_at(&ui.render_shared(), &[1], "clicked"));
    assert!(ui.dispatch_at(&ui.render_shared(), &[2], "clicked"));
    assert!(ui.edit_at(&ui.render_shared(), &[4], "draft".into()));
    let scene = ui.render_shared();
    assert_eq!(scene.at_path(&[3]).unwrap().text("text"), Some(""));
    assert_eq!(scene.at_path(&[4]).unwrap().text("text"), Some("draft"));
    assert_eq!(scene.at_path(&[5]).unwrap().text("text"), Some("reserved"));
    assert!(!ui.dispatch_at(&ui.render_shared(), &[3], "accepted"));
    assert!(ui.dispatch_at(&ui.render_shared(), &[4], "accepted"));
    assert_eq!(
        ui.get("events"),
        Ok("first;second;toggle;right;accept;".to_owned().into())
    );

    let rust = xrack_compiler::codegen::generate(&module)
        .unwrap()
        .to_string();
    for (slot, event) in [
        (0, "clicked"),
        (1, "clicked"),
        (2, "toggled"),
        (3, "edited"),
        (4, "edited"),
        (4, "accepted"),
    ] {
        assert!(
            rust.contains(&format!("([{}usize] , \"{event}\") =>", slot)),
            "missing {event} handler for scene slot {slot}"
        );
    }
}

#[test]
fn anchors_use_page_body_and_scroll_content_in_both_backends() {
    use layout_ui::AnchoredContainersDemo;
    use xrack_layout::{Rect, Size};

    let source = include_str!("../../../../examples/layout/layout.xr");
    let module = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("AnchoredContainersDemo")
        .unwrap();
    let size = Size::new(300.0, 180.0);
    let interpreted = ui_driver::UiDriver::headless(instance, size);
    let generated = ui_driver::UiDriver::headless(AnchoredContainersDemo::new(), size);
    for (id, bounds) in [
        ("page", Rect::new(0.0, 24.0, 300.0, 156.0)),
        ("viewport", Rect::new(0.0, 40.0, 300.0, 140.0)),
        ("edge", Rect::new(240.0, 260.0, 60.0, 30.0)),
    ] {
        assert_eq!(interpreted.bounds(id), bounds, "{id}");
        assert_eq!(generated.bounds(id), bounds, "{id}");
    }
}

#[test]
fn direct_scroll_commands_preserve_operand_and_queue_order() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{Length, ScrollAction, ScrollAlignment, ScrollRequests};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ScrollCommandParity")
        .unwrap();
    let mut compiled = expressions_ui::ScrollCommandParity::new();
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let compiled_reads = Rc::new(RefCell::new(Vec::new()));
    let offset = |reads: &RefCell<Vec<i64>>, tag| {
        reads.borrow_mut().push(tag);
        Length(tag as f64 * 10.0)
    };
    actual
        .on("offset", {
            let reads = actual_reads.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                Ok(Some(offset(&reads, *tag).into()))
            })
        })
        .unwrap();
    compiled.on_offset({
        let reads = compiled_reads.clone();
        move |tag| offset(&reads, tag)
    });

    let queue = ScrollRequests::default();
    let _context = queue.enter();
    actual.invoke("issue", &[]).unwrap();
    let interpreted = queue.drain();
    compiled.invoke_issue();
    let generated = queue.drain();
    let expected = [
        ScrollAction::CancelFlick,
        ScrollAction::To {
            x: Length(10.0),
            y: Length(20.0),
        },
        ScrollAction::ReturnToBounds,
        ScrollAction::ToIndex {
            index: 1,
            alignment: ScrollAlignment::Beginning,
        },
        ScrollAction::ToColumn {
            column: 0,
            alignment: ScrollAlignment::End,
        },
        ScrollAction::ToCell {
            row: 1,
            column: 0,
            horizontal: ScrollAlignment::Center,
            vertical: ScrollAlignment::Contain,
        },
    ];
    for (commands, scene) in [
        (interpreted, actual.render_shared()),
        (generated, compiled.render_shared()),
    ] {
        assert_eq!(commands.len(), expected.len());
        for (index, (command, action)) in commands.iter().zip(expected).enumerate() {
            assert_eq!(command.action, action);
            assert_eq!(
                Some(&command.target),
                scene.children[usize::from(index >= 3)]
                    .viewport_handle()
                    .as_ref()
            );
        }
    }
    assert_eq!(actual_reads.take(), [1, 2]);
    assert_eq!(compiled_reads.take(), [1, 2]);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn instance_visibility_overrides_apply_to_root_control_actions() {
    use expressions_ui::InstanceControlVisibilityParity;
    use xrack_runtime::{
        ControlAction::{DelayButton, Select, SubmitSearch},
        Tumbler,
    };

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut actual = program.create("InstanceControlVisibilityParity").unwrap();
    let mut expected = InstanceControlVisibilityParity::new();
    assert_same_scene(&actual.render_shared(), &expected.render_shared());
    let wheel_action = |scene: &Node, index| {
        Tumbler::from_node(scene.at_path(&[4]).unwrap())
            .select(index)
            .unwrap()
    };
    for (slot, action) in [
        Select(1),
        SubmitSearch,
        Select(1),
        DelayButton(true),
        wheel_action(&actual.render_shared(), 1),
        Select(1),
        Select(1),
        Select(0),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            expected.control_at(&expected.render_shared(), &[slot], action),
            "{slot} {action:?}"
        );
        assert!(
            actual.control_at(&actual.render_shared(), &[slot], action),
            "{slot} {action:?}"
        );
    }
    let assert_values = |actual: &Instance, expected: &InstanceControlVisibilityParity| {
        for (property, value) in [
            ("combo-index", expected.get_combo_index()),
            ("submissions", expected.get_submissions()),
            ("list-index", expected.get_list_index()),
            ("tumbler-index", expected.get_tumbler_index()),
            ("indicator-index", expected.get_indicator_index()),
            ("table-index", expected.get_table_index()),
            ("tree-key", expected.get_tree_key()),
        ] {
            assert_eq!(value, 1, "{property}");
            assert_eq!(actual.get(property), Ok(value.into()), "{property}");
        }
        assert!(expected.get_confirmed());
        assert_eq!(actual.get("confirmed"), Ok(true.into()));
    };
    assert_values(&actual, &expected);

    let old_actual = actual.render_shared();
    let old_expected = expected.render_shared();
    actual.set("shown", false.into()).unwrap();
    expected.set_shown(false);
    for (slot, action) in [
        Select(0),
        SubmitSearch,
        Select(0),
        DelayButton(false),
        wheel_action(&old_actual, 0),
        Select(0),
        Select(0),
        Select(0),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            !actual.control_at(&old_actual, &[slot], action),
            "{slot} {action:?}"
        );
        assert!(
            !expected.control_at(&old_expected, &[slot], action),
            "{slot} {action:?}"
        );
    }
    assert_values(&actual, &expected);
    assert_same_scene(&actual.render_shared(), &expected.render_shared());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn invalid_live_rows_report_event_errors_and_repaired_rows_keep_their_routes() {
    use xrack_layout::{Interaction, Size};

    let input = Interaction::default();
    let mut list = interpret_list_fixture("ListVisibilityDemo");
    let mut compiled_list = list_ui::ListVisibilityDemo::new();
    let Value::RecordList(records) = list.get("records").unwrap() else {
        panic!("expected list records");
    };
    let rows = records.model();
    let valid = rows.row(2).unwrap();
    let key = rows.row_key(2);
    let size = Size::new(660.0, 320.0);
    let (scene, _) = prepare_list(&list, &input, size);
    let (expected, _) = prepare_list(&compiled_list, &input, size);
    let require_error = |ui: &Instance, path: &str| {
        let error = ui
            .take_error()
            .expect("invalid event data must report an error");
        assert!(error.to_string().contains(path), "{error}");
    };
    let click = [2, 1, 0];
    assert!(rows.set_row(
        2,
        valid.with_field(&["height".into()], true.into()).unwrap()
    ));
    assert!(!list.dispatch_at(&scene, &click, "clicked"));
    require_error(&list, "model ListVisibilityRecord[2].height");
    assert_eq!(list.get("last-source-index"), Ok(Value::Int(-1)));
    assert!(list.list_rows(&[2], 0..2).is_empty());
    require_error(&list, "model ListVisibilityRecord[2].height");
    assert!(rows.set_row(2, valid));
    assert_eq!(rows.row_key(2), key);
    assert!(list.dispatch_at(&scene, &click, "clicked"));
    assert!(compiled_list.dispatch_at(&expected, &click, "clicked"));
    assert_eq!(
        list.get("last-source-index"),
        Ok(compiled_list.get_last_source_index().into())
    );
    assert_eq!(list.take_error(), None);

    let mut tree = interpret_tree_fixture("VisibilityTreeDemo");
    let mut compiled_tree = tree_ui::VisibilityTreeDemo::new();
    tree.invoke("initialize", &[]).unwrap();
    compiled_tree.invoke_initialize();
    let Value::RecordList(records) = tree.get("records").unwrap() else {
        panic!("expected tree records");
    };
    let rows = records.model();
    let valid = rows.row(2).unwrap();
    let size = Size::new(540.0, 312.0);
    let (scene, _) = prepare_list(&tree, &input, size);
    let (expected, _) = prepare_list(&compiled_tree, &input, size);
    let cell = [1, 2, 0, 0];
    assert!(rows.set_row(2, valid.with_field(&["label".into()], true.into()).unwrap()));
    assert!(!tree.commit_table_cell(&scene, &cell, "Plan document", "Repair check".into()));
    require_error(&tree, "model VisibilityBranch[2].label");
    assert!(rows.set_row(2, valid));
    assert!(tree.commit_table_cell(&scene, &cell, "Plan document", "Repair check".into()));
    assert!(compiled_tree.commit_table_cell(
        &expected,
        &cell,
        "Plan document",
        "Repair check".into()
    ));
    assert_eq!(
        rows.row(2).unwrap().field("label"),
        Some(&Value::String(compiled_tree.get_records()[2].label.clone()))
    );
    assert_eq!(tree.take_error(), None);
}

#[test]
fn radio_group_focus_is_reactive_and_targets_the_available_selection_in_both_backends() {
    use selection_ui::MixedRadioOptionsDemo;
    use std::time::Instant;
    use xrack_layout::{FocusObservers, Interaction, NavigationKey, ShortcutOutcome, Size};
    use xrack_runtime::{FocusRequests, radio_value};

    fn exercise<C: Component>(mut ui: C, read: impl Fn(&C) -> bool, set_target: impl Fn(&mut C)) {
        let mut input = Interaction::default();
        let mut observers = FocusObservers::default();
        let queue = FocusRequests::default();
        let _context = queue.enter();
        let size = Size::new(425.0, 435.0);
        let (scene, layout) = prepare_list(&ui, &input, size);
        assert!(!read(&ui));
        assert!(ui.dispatch("focus-targets", "clicked"));
        input.apply_focus_requests(&scene, &layout, queue.drain());
        let focused = |input: &Interaction, scene: &Node| {
            radio_value(
                scene
                    .at_path(&input.focused.as_ref().unwrap().path)
                    .unwrap(),
            )
            .to_owned()
        };
        assert_eq!(focused(&input, &scene), "desktop");
        observers.sync(&input, &scene, &layout, true);
        assert!(read(&ui));
        let next = input
            .group_key(&scene, &layout, NavigationKey::Down)
            .unwrap();
        assert!(ui.control_at(&scene, &next.path, next.action));
        assert_eq!(focused(&input, &scene), "mobile");
        assert!(observers.sync(&input, &scene, &layout, true).is_empty());
        assert!(read(&ui));
        observers.sync(&input, &scene, &layout, false);
        assert!(!read(&ui));
        observers.sync(&input, &scene, &layout, true);
        assert!(read(&ui));

        let (scene, layout) = prepare_list(&ui, &input, size);
        let ShortcutOutcome::Activate(activation) = input.shortcut_press(
            &scene,
            &layout,
            "F3".parse().unwrap(),
            false,
            Instant::now(),
        ) else {
            panic!("expected clear-focus shortcut");
        };
        assert!(ui.control_at(&scene, &activation.path, activation.action));
        input.apply_focus_requests(&scene, &layout, queue.drain());
        observers.sync(&input, &scene, &layout, true);
        assert!(input.focused.is_none());
        assert!(!read(&ui));

        set_target(&mut ui); // "remote" is disabled. Focus should enter on "auto".
        let (scene, layout) = prepare_list(&ui, &input, size);
        assert!(ui.dispatch("focus-targets", "clicked"));
        input.apply_focus_requests(&scene, &layout, queue.drain());
        assert_eq!(focused(&input, &scene), "auto");
        assert_eq!(
            scene.find("targets").unwrap().text("current-value"),
            Some("remote")
        );
        observers.sync(&input, &scene, &layout, true);
        assert!(read(&ui));
    }

    exercise(
        MixedRadioOptionsDemo::new(),
        MixedRadioOptionsDemo::get_group_focused,
        |ui| ui.set_target("remote".into()),
    );
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    exercise(
        Program::from_module(&preview.module)
            .unwrap()
            .create("MixedRadioOptionsDemo")
            .unwrap(),
        |ui| ui.get("group-focused") == Ok(true.into()),
        |ui| ui.set("target", Value::String("remote".into())).unwrap(),
    );
}

#[test]
fn focus_scope_requests_publish_state_and_dispatch_shortcuts_in_both_modes() {
    use layout_ui::FocusScopesDemo;
    use std::time::Instant;
    use xrack_layout::{FocusObservers, Interaction, ShortcutOutcome, Size};
    use xrack_runtime::{FocusReason, FocusRequests};

    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("FocusScopesDemo")
        .unwrap();
    let mut expected = FocusScopesDemo::new();

    fn exercise(ui: &mut impl Component) -> (Node, Node, String) {
        let mut input = Interaction::default();
        let mut observers = FocusObservers::default();
        let queue = FocusRequests::default();
        let _context = queue.enter();
        let size = Size::new(492.0, 272.0);
        let (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);
        assert!(observers.sync(&input, &scene, &layout, true).is_empty());

        assert!(ui.dispatch_at(&scene, &[3], "clicked"));
        input.apply_focus_requests(&scene, &layout, queue.drain());
        let target = input.focused.as_ref().unwrap();
        let name = scene
            .at_path(&target.path)
            .unwrap()
            .text("accessible-name")
            .unwrap()
            .to_owned();
        for event in observers.sync(&input, &scene, &layout, true) {
            event.apply(ui, &scene);
        }
        let focused = ui.render();
        let (scene, layout) = prepare_list(ui, &input, size);
        let ShortcutOutcome::Activate(activation) = input.shortcut_press(
            &scene,
            &layout,
            "Escape".parse().unwrap(),
            false,
            Instant::now(),
        ) else {
            panic!("expected the shortcut belonging to the focused scope");
        };
        assert!(ui.control_at(&scene, &activation.path, activation.action));
        input.apply_focus_requests(&scene, &layout, queue.drain());
        assert!(input.focused.is_none());
        for event in observers.sync(&input, &scene, &layout, true) {
            event.apply(ui, &scene);
        }
        (focused, ui.render(), name)
    }

    let (focused, cleared, name) = exercise(&mut actual);
    let (expected_focused, expected_cleared, expected_name) = exercise(&mut expected);
    assert_eq!(name, "Right Query");
    assert_eq!(name, expected_name);
    assert_same_scene(&focused, &expected_focused);
    assert_same_scene(&cleared, &expected_cleared);
    assert_eq!(actual.get("right-active").unwrap(), Value::Bool(false));
    assert_eq!(
        actual.get("right-visits").unwrap(),
        Value::Int(expected.get_right_visits())
    );
    assert_eq!(
        actual.get("right-focus-reason").unwrap(),
        Value::FocusReason(FocusReason::Programmatic)
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn focus_handlers_report_empty_callbacks_and_preserve_event_order() {
    use xrack_runtime::{FocusEvent, FocusReason};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("FocusHandlerParity")
        .unwrap();
    let mut compiled = expressions_ui::FocusHandlerParity::new();
    let reason = FocusReason::PointerClick;
    for ui in [&mut actual as &mut dyn Component, &mut compiled] {
        let scene = ui.render_shared();
        assert!(ui.focus_event_at(&scene, &[0], FocusEvent::Gained(reason)));
        assert!(!ui.focus_event_at(&scene, &[0], FocusEvent::Lost(reason)));
        for focused in [true, false] {
            let event = FocusEvent::Within { focused, reason };
            assert!(ui.focus_event_at(&scene, &[0], event));
            assert!(ui.focus_event_at(&scene, &[1], event));
        }
        assert!(ui.focus_event_at(&scene, &[1], FocusEvent::Gained(reason)));
        assert!(ui.focus_event_at(&scene, &[1], FocusEvent::Lost(reason)));
    }
    let expected = "within:true;within:false;gain;change;loss;change;";
    assert_eq!(actual.get("events"), Ok(expected.to_owned().into()));
    assert_eq!(compiled.get_events(), expected);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn focus_commands_queue_operands_in_source_order() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{FocusAction, FocusRequests, TextCommand};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("FocusCommandOrderParity")
        .unwrap();
    let mut generated = expressions_ui::FocusCommandOrderParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("offset", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*tag);
                Ok(Some((tag + 1).into()))
            })
        })
        .unwrap();
    generated.on_offset({
        let calls = generated_calls.clone();
        move |tag| {
            calls.borrow_mut().push(tag);
            tag + 1
        }
    });

    let queue = FocusRequests::default();
    let _context = queue.enter();
    actual.invoke("select-range", &[]).unwrap();
    let interpreted = queue.drain();
    generated.invoke_select_range();
    let compiled = queue.drain();
    let actions = [
        FocusAction::Focus,
        FocusAction::Text(TextCommand::SetSelection {
            anchor: 2,
            focus: 3,
        }),
        FocusAction::Clear,
    ];
    for (commands, scene) in [
        (interpreted, actual.render_shared()),
        (compiled, generated.render_shared()),
    ] {
        let target = scene.children[0].focus_handle().unwrap();
        assert_eq!(commands.len(), actions.len());
        for (request, action) in commands.iter().zip(actions) {
            assert_eq!(request.target, target);
            assert_eq!(request.action, action);
        }
    }
    assert_eq!(*actual_calls.borrow(), [1, 2]);
    assert_eq!(*generated_calls.borrow(), [1, 2]);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn shared_action_updates_menu_tool_button_and_shortcut_in_both_modes() {
    use menu_ui::MenuDemo;
    use std::time::Instant;
    use xrack_layout::{Interaction, ShortcutOutcome, Size};
    use xrack_runtime::ControlAction;

    let mut actual = interpret_menu_fixture("MenuDemo");
    let mut expected = MenuDemo::new();
    let mut actual_input = Interaction::default();
    let mut expected_input = Interaction::default();
    let size = Size::new(620.0, 366.0);
    let grid_item = [0, 0, 1, 0];
    let grid_button = [0, 2, 0];
    let (scene, _) = prepare_list(&actual, &actual_input, size);
    let (expected_scene, _) = prepare_list(&expected, &expected_input, size);
    assert_eq!(
        expected_scene.at_path(&grid_item).unwrap().element_id(),
        Some("grid-item")
    );
    assert_eq!(
        expected_scene.at_path(&grid_button).unwrap().element_id(),
        Some("grid-button")
    );
    let identity = scene
        .at_path(&grid_item)
        .unwrap()
        .button_view()
        .action
        .unwrap();
    assert_eq!(
        scene.at_path(&grid_button).unwrap().button_view().action,
        Some(identity)
    );
    let second = interpret_menu_fixture("MenuDemo");
    assert_ne!(
        second
            .render()
            .at_path(&grid_item)
            .unwrap()
            .button_view()
            .action,
        Some(identity)
    );
    assert_same_scene(&scene, &expected_scene);

    assert!(actual.dispatch_at(&scene, &grid_button, "clicked"));
    assert!(expected.dispatch_at(&expected_scene, &grid_button, "clicked"));
    assert_eq!(actual.get("show-grid").unwrap(), Value::Bool(true));
    let (scene, _) = prepare_list(&actual, &actual_input, size);
    let (expected_scene, _) = prepare_list(&expected, &expected_input, size);
    assert!(actual.control_at(&scene, &grid_item, ControlAction::ActivateMenuItem));
    assert!(expected.control_at(&expected_scene, &grid_item, ControlAction::ActivateMenuItem));
    assert_eq!(actual.get("show-grid").unwrap(), Value::Bool(false));

    let now = Instant::now();
    assert_eq!(
        deliver_shortcut(
            &mut actual,
            &mut actual_input,
            "Primary+G",
            false,
            size,
            now
        ),
        deliver_shortcut(
            &mut expected,
            &mut expected_input,
            "Primary+G",
            false,
            size,
            now
        )
    );
    assert_eq!(actual.get("grid-activations").unwrap(), Value::Int(3));
    assert_eq!(
        actual.get("command").unwrap(),
        Value::String(expected.get_command())
    );
    actual.set("grid-enabled", Value::Bool(false)).unwrap();
    expected.set_grid_enabled(false);
    assert_eq!(
        deliver_shortcut(
            &mut actual,
            &mut actual_input,
            "Primary+G",
            false,
            size,
            now
        ),
        ShortcutOutcome::Unmatched
    );
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn filtered_item_actions_reject_a_changed_projection_in_both_backends() {
    use expressions_ui::FilteredItemActionRouteParity;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::ControlAction::ActivateAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let size = Size::new(300.0, 120.0);
    let path = [0, 1, 0];
    for (row, field, accepted) in [
        (0, "allowed", false),
        (1, "allowed", false),
        (2, "label", true),
    ] {
        let mut actual = program.create("FilteredItemActionRouteParity").unwrap();
        let mut expected = FilteredItemActionRouteParity::new();
        let input = Interaction::default();
        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled, _) = prepare_list(&expected, &input, size);
        assert_eq!(scene.at_path(&path).unwrap().text("text"), Some("Target"));
        assert_eq!(
            compiled.at_path(&path).unwrap().text("text"),
            Some("Target")
        );
        let dynamic = actual.record_model("rows").unwrap().model().clone();
        let updated = dynamic
            .row(row)
            .unwrap()
            .with_field(
                &[field.into()],
                if field == "allowed" {
                    false.into()
                } else {
                    "Edited".to_owned().into()
                },
            )
            .unwrap();
        actual
            .on(
                "prepare-action",
                Rc::new(move |_| {
                    assert!(dynamic.set_row(row, updated.clone()));
                    Ok(Some(true.into()))
                }),
            )
            .unwrap();
        let model = expected.model_rows();
        let mut updated = model.row(row).unwrap();
        if field == "allowed" {
            updated.allowed = false;
        } else {
            updated.label = "Edited".into();
        }
        expected.on_prepare_action(move || {
            assert!(model.set_row(row, updated.clone()));
            true
        });

        assert_eq!(actual.control_at(&scene, &path, ActivateAction), accepted);
        assert_eq!(
            expected.control_at(&compiled, &path, ActivateAction),
            accepted
        );
        assert_eq!(actual.get("activations"), Ok(i64::from(accepted).into()));
        assert_eq!(expected.get_activations(), i64::from(accepted));
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn action_activation_rechecks_availability_and_menu_checkability() {
    use expressions_ui::LiveActionActivationParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("LiveActionActivationParity")
        .unwrap();
    let mut generated = LiveActionActivationParity::new();
    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    let button = [0];
    let item = [1, 0, 0];
    assert_eq!(scene.at_path(&item).unwrap().kind, ItemKind::MenuItem);
    assert_eq!(
        compiled_scene.at_path(&item).unwrap().kind,
        ItemKind::MenuItem
    );
    actual
        .on("check-action", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.set("command-enabled", false.into()).unwrap();
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_check_action({
        let owner = generated.as_weak();
        move || {
            owner.upgrade().unwrap().set_command_enabled(false);
            true
        }
    });
    assert!(!actual.dispatch_at(&scene, &button, "clicked"));
    assert!(!generated.dispatch_at(&compiled_scene, &button, "clicked"));
    assert_eq!(actual.get("command-enabled"), Ok(false.into()));
    assert!(!generated.get_command_enabled());
    assert_eq!(actual.get("action-checked"), Ok(false.into()));
    assert!(!generated.get_action_checked());
    assert_eq!(actual.get("action-activations"), Ok(0_i64.into()));
    assert_eq!(generated.get_action_activations(), 0);

    actual.set("command-enabled", true.into()).unwrap();
    generated.set_command_enabled(true);
    actual
        .on("check-action", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    generated.on_check_action(|| true);
    assert!(actual.dispatch_at(&actual.render_shared(), &button, "clicked"));
    assert!(generated.dispatch_at(&generated.render_shared(), &button, "clicked"));
    assert_eq!(actual.get("action-checked"), Ok(true.into()));
    assert!(generated.get_action_checked());
    assert_eq!(actual.get("action-activations"), Ok(1_i64.into()));
    assert_eq!(generated.get_action_activations(), 1);

    let activate = ControlAction::ActivateMenuItem;
    let linked_item = [1, 0, 1];
    actual.set("menu-enabled", false.into()).unwrap();
    generated.set_menu_enabled(false);
    assert!(!actual.control_at(&scene, &item, activate));
    assert!(!generated.control_at(&compiled_scene, &item, activate));
    assert!(!actual.control_at(&scene, &linked_item, activate));
    assert!(!generated.control_at(&compiled_scene, &linked_item, activate));
    assert_eq!(actual.get("action-activations"), Ok(1_i64.into()));
    assert_eq!(generated.get_action_activations(), 1);
    actual.set("menu-enabled", true.into()).unwrap();
    generated.set_menu_enabled(true);
    actual.set("menu-checkable", false.into()).unwrap();
    generated.set_menu_checkable(false);
    assert!(actual.control_at(&scene, &item, activate));
    assert!(generated.control_at(&compiled_scene, &item, activate));
    assert_eq!(actual.get("menu-checked"), Ok(false.into()));
    assert!(!generated.get_menu_checked());
    assert_eq!(actual.get("menu-activations"), Ok(1_i64.into()));
    assert_eq!(generated.get_menu_activations(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn menu_activation_aborts_when_checkability_disables_its_parent() {
    use expressions_ui::LiveActionActivationParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("LiveActionActivationParity")
        .unwrap();
    let mut generated = LiveActionActivationParity::new();
    let scene = interpreted.render_shared();
    let generated_scene = generated.render_shared();
    interpreted
        .on("check-menu-item", {
            let owner = Cell::new(Some(interpreted.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.set("menu-parent-enabled", false.into()).unwrap();
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_check_menu_item({
        let owner = generated.as_weak();
        move || {
            owner.upgrade().unwrap().set_menu_parent_enabled(false);
            true
        }
    });

    let path = [1, 0, 0];
    let activate = ControlAction::ActivateMenuItem;
    assert!(!interpreted.control_at(&scene, &path, activate));
    assert!(!generated.control_at(&generated_scene, &path, activate));
    assert_eq!(interpreted.get("menu-parent-enabled"), Ok(false.into()));
    assert!(!generated.get_menu_parent_enabled());
    assert_eq!(interpreted.get("menu-checked"), Ok(false.into()));
    assert!(!generated.get_menu_checked());
    assert_eq!(interpreted.get("menu-activations"), Ok(0_i64.into()));
    assert_eq!(generated.get_menu_activations(), 0);

    interpreted.set("menu-parent-enabled", true.into()).unwrap();
    generated.set_menu_parent_enabled(true);
    assert!(interpreted.control_at(&scene, &path, activate));
    assert!(generated.control_at(&generated_scene, &path, activate));
    assert_eq!(interpreted.get("menu-checked"), Ok(true.into()));
    assert!(generated.get_menu_checked());
    assert_eq!(interpreted.get("menu-activations"), Ok(1_i64.into()));
    assert_eq!(generated.get_menu_activations(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn action_group_selection_precedes_callbacks_and_respects_group_enabled_state() {
    use menu_ui::ActionGroupDemo;
    use std::time::Instant;
    use xrack_layout::{Interaction, Size};

    let mut actual = interpret_menu_fixture("ActionGroupDemo");
    let mut expected = ActionGroupDemo::new();
    let mut actual_input = Interaction::default();
    let mut expected_input = Interaction::default();
    let size = Size::new(620.0, 300.0);
    let now = Instant::now();
    assert_same_scene(&actual.render(), &expected.render());

    assert_eq!(
        deliver_shortcut(
            &mut actual,
            &mut actual_input,
            "Primary+2",
            false,
            size,
            now
        ),
        deliver_shortcut(
            &mut expected,
            &mut expected_input,
            "Primary+2",
            false,
            size,
            now
        )
    );
    for name in ["mode", "mode-at-action", "last-command"] {
        assert_eq!(actual.get(name).unwrap(), Value::String("compact".into()));
    }
    assert_eq!(actual.get("mode-activations").unwrap(), Value::Int(1));

    for path in [[0, 3, 0], [0, 3, 1], [0, 3, 0]] {
        let scene = actual.render();
        let expected_scene = expected.render();
        assert!(actual.dispatch_at(&scene, &path, "clicked"));
        assert!(expected.dispatch_at(&expected_scene, &path, "clicked"));
    }
    assert_eq!(actual.get("show-grid").unwrap(), Value::Bool(false));
    assert_eq!(actual.get("show-guides").unwrap(), Value::Bool(true));
    assert_eq!(actual.get("overlay-activations").unwrap(), Value::Int(3));

    actual.set("modes-enabled", Value::Bool(false)).unwrap();
    expected.set_modes_enabled(false);
    let path = [0, 2, 1];
    let scene = actual.render();
    let expected_scene = expected.render();
    assert_eq!(
        expected_scene.at_path(&path).unwrap().element_id(),
        Some("compact-button")
    );
    assert!(!scene.at_path(&path).unwrap().boolean("enabled", true));
    assert!(!actual.dispatch_at(&scene, &path, "clicked"));
    assert_same_scene(&scene, &expected_scene);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn dialog_button_commands_and_drawer_opening_match_compiled_mode() {
    use dialog_ui::{DialogDemo, StandardDialogDemo};
    use xrack_runtime::{ControlAction, DialogCommand, DrawerEdge};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/dialog/dialog.xr"),
        "dialog.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();

    let mut actual = program.create("StandardDialogDemo").unwrap();
    let mut expected = StandardDialogDemo::new();
    assert_same_scene(&actual.render(), &expected.render());
    assert!(actual.dispatch_at(&actual.render(), &[2], "clicked"));
    assert!(expected.dispatch_at(&expected.render(), &[2], "clicked"));
    assert_same_scene(&actual.render(), &expected.render());
    for width in [620., 350., 300.] {
        let size = xrack_layout::Size::new(width, 380.);
        let live = xrack_layout::layout(&actual.render(), size, &mut FixedText);
        let aot = xrack_layout::layout(&expected.render(), size, &mut FixedText);
        let actions = live.at_path(&[3, 2]).unwrap();
        let compiled = aot.at_path(&[3, 2]).unwrap();
        assert_eq!(actions.bounds, compiled.bounds);
        assert_eq!(actions.children.len(), 6);
        for (index, button) in actions.children.iter().enumerate() {
            assert_eq!(button.bounds, compiled.children[index].bounds);
            assert!(
                button.bounds.y + button.bounds.height
                    <= actions.bounds.y + actions.bounds.height + 0.01,
                "button {index} overflows its row at {width}px"
            );
        }
    }
    actual.set("draft", Value::String("新名称".into())).unwrap();
    expected.set_draft("新名称".into());
    for command in [
        DialogCommand::Apply,
        DialogCommand::Help,
        DialogCommand::Discard,
    ] {
        let action = ControlAction::DialogCommand(command);
        assert!(actual.control_at(&actual.render(), &[3], action));
        assert!(expected.control_at(&expected.render(), &[3], action));
        assert_same_scene(&actual.render(), &expected.render());
    }
    assert_eq!(actual.get("saved").unwrap(), Value::String("新名称".into()));
    for name in ["applies", "helps", "discards"] {
        assert_eq!(actual.get(name).unwrap(), Value::Int(1));
    }
    assert_eq!(actual.get("settings-open").unwrap(), Value::Bool(false));

    let mut actual = program.create("DialogDemo").unwrap();
    let mut expected = DialogDemo::new();
    actual
        .set("drawer-edge", Value::DrawerEdge(DrawerEdge::Right))
        .unwrap();
    expected.set_drawer_edge(DrawerEdge::Right);
    for open in [true, false] {
        let path = [0, 4];
        let action = ControlAction::Drawer(open);
        assert_eq!(
            expected.render().at_path(&path).unwrap().element_id(),
            Some("drawer")
        );
        assert!(actual.control_at(&actual.render(), &path, action));
        assert!(expected.control_at(&expected.render(), &path, action));
        assert_same_scene(&actual.render(), &expected.render());
    }
    assert_eq!(actual.get("drawer-opens").unwrap(), Value::Int(1));
    assert_eq!(actual.get("drawer-closes").unwrap(), Value::Int(1));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn window_status_reactivity_and_command_order_match_compiled_mode() {
    use layout_ui::FramelessDemo;
    use xrack_runtime::{WindowCommand, WindowStatus};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/layout/layout.xr"),
        "layout.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("FramelessDemo")
        .unwrap();
    let mut expected = FramelessDemo::new();
    assert_same_scene(&actual.render(), &expected.render());

    for status in [
        WindowStatus {
            active: true,
            minimized: Some(false),
            maximized: true,
            full_screen: false,
        },
        WindowStatus {
            full_screen: true,
            ..WindowStatus::default()
        },
    ] {
        actual.publish_window_status(status);
        expected.publish_window_status(status);
        assert_same_scene(&actual.render(), &expected.render());
    }
    for (id, path) in [
        ("minimize-window", [0, 1, 2]),
        ("maximize-window", [0, 1, 3]),
        ("toggle-full-screen", [1, 2, 1]),
        ("restore-window", [1, 2, 2]),
        ("close-window", [0, 1, 4]),
    ] {
        assert_eq!(
            expected.render().at_path(&path).unwrap().element_id(),
            Some(id)
        );
        assert!(actual.dispatch_at(&actual.render(), &path, "clicked"));
        assert!(expected.dispatch(id, "clicked"));
    }
    assert_eq!(
        actual.take_window_commands(),
        [
            WindowCommand::Minimize,
            WindowCommand::ToggleMaximized,
            WindowCommand::ToggleFullScreen,
            WindowCommand::Restore
        ]
    );
    assert_eq!(
        expected.take_window_commands(),
        [
            WindowCommand::Minimize,
            WindowCommand::ToggleMaximized,
            WindowCommand::ToggleFullScreen,
            WindowCommand::Restore
        ]
    );
    assert!(actual.take_window_close_request() && expected.take_window_close_request());
    assert!(!actual.has_window_commands() && !expected.has_window_commands());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn window_commands_sample_only_their_required_bindings() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::WindowCommand;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("WindowCommandParity")
        .unwrap();
    let mut generated = expressions_ui::WindowCommandParity::new();
    let actual_reads = Rc::new(Cell::new(0));
    let generated_reads = Rc::new(Cell::new(0));
    let read = |reads: &Cell<i32>| {
        reads.set(reads.get() + 1);
        true
    };
    for callback in ["initial-visible", "full-screen-argument"] {
        let reads = actual_reads.clone();
        actual
            .on(callback, Rc::new(move |_| Ok(Some(read(&reads).into()))))
            .unwrap();
    }
    generated.on_initial_visible({
        let reads = generated_reads.clone();
        move || read(&reads)
    });
    generated.on_full_screen_argument({
        let reads = generated_reads.clone();
        move || read(&reads)
    });

    actual.invoke("hide-child", &[]).unwrap();
    generated.invoke_hide_child();
    assert_eq!((actual_reads.get(), generated_reads.get()), (0, 0));
    actual.invoke("close-child", &[]).unwrap();
    generated.invoke_close_child();
    assert!(actual.secondary_windows().unwrap().is_empty());
    assert!(generated.secondary_windows().unwrap().is_empty());
    assert_eq!((actual_reads.get(), generated_reads.get()), (0, 0));
    actual.set("shown", true.into()).unwrap();
    generated.set_shown(true);
    actual.invoke("close-child", &[]).unwrap();
    generated.invoke_close_child();
    assert_eq!((actual_reads.get(), generated_reads.get()), (0, 0));
    for registrations in [
        actual.secondary_windows().unwrap(),
        generated.secondary_windows().unwrap(),
    ] {
        assert_eq!(registrations.len(), 1);
        assert!(
            registrations[0]
                .mount()
                .unwrap()
                .take_window_close_request()
        );
    }
    actual.invoke("window-commands", &[]).unwrap();
    generated.invoke_window_commands();
    let expected = [
        WindowCommand::Maximize,
        WindowCommand::SetFullScreen(true),
        WindowCommand::Restore,
    ];
    assert_eq!(actual.take_window_commands(), expected);
    assert_eq!(generated.take_window_commands(), expected);
    assert_eq!((actual_reads.get(), generated_reads.get()), (1, 1));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn search_actions_recheck_query_suggestion_and_live_flags() {
    use xrack_runtime::ControlAction::{ClearSearch, Select, SubmitSearch};

    let (mut actual, mut expected) = search_input_fixture();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let path = [0];

    actual.set("allowed", false.into()).unwrap();
    expected.set_allowed(false);
    for action in [Select(0), ClearSearch, SubmitSearch] {
        assert!(!actual.control_at(&actual_scene, &path, action));
        assert!(!expected.control_at(&expected_scene, &path, action));
    }
    actual.set("allowed", true.into()).unwrap();
    expected.set_allowed(true);
    actual.set("locked", true.into()).unwrap();
    expected.set_locked(true);
    for action in [Select(0), ClearSearch] {
        assert!(!actual.control_at(&actual_scene, &path, action));
        assert!(!expected.control_at(&expected_scene, &path, action));
    }
    actual.set("locked", false.into()).unwrap();
    expected.set_locked(false);

    actual.set("query", Value::String("other".into())).unwrap();
    expected.set_query("other".into());
    for action in [Select(0), ClearSearch, SubmitSearch] {
        assert!(!actual.control_at(&actual_scene, &path, action));
        assert!(!expected.control_at(&expected_scene, &path, action));
    }
    actual.set("query", Value::String("a".into())).unwrap();
    expected.set_query("a".into());
    actual
        .set("result-query", Value::String("old".into()))
        .unwrap();
    expected.set_result_query("old".into());
    assert!(!actual.control_at(&actual_scene, &path, Select(0)));
    assert!(!expected.control_at(&expected_scene, &path, Select(0)));
    actual
        .set("result-query", Value::String("a".into()))
        .unwrap();
    expected.set_result_query("a".into());
    assert!(
        actual
            .string_model("suggestions")
            .unwrap()
            .set_row(0, "alpine".into())
    );
    assert!(expected.model_suggestions().set_row(0, "alpine".into()));
    assert!(!actual.control_at(&actual_scene, &path, Select(0)));
    assert!(!expected.control_at(&expected_scene, &path, Select(0)));

    assert!(actual.control_at(&actual.render_shared(), &path, Select(0)));
    assert!(expected.control_at(&expected.render_shared(), &path, Select(0)));
    actual.set("locked", true.into()).unwrap();
    expected.set_locked(true);
    assert!(actual.control_at(&actual.render_shared(), &path, SubmitSearch));
    assert!(expected.control_at(&expected.render_shared(), &path, SubmitSearch));
    actual.set("locked", false.into()).unwrap();
    expected.set_locked(false);
    assert!(actual.control_at(&actual.render_shared(), &path, ClearSearch));
    assert!(expected.control_at(&expected.render_shared(), &path, ClearSearch));
    assert!(actual.control_at(&actual.render_shared(), &path, SubmitSearch));
    assert!(expected.control_at(&expected.render_shared(), &path, SubmitSearch));
    let events = "edit:alpine;select:alpine;search:alpine;accept:alpine;search:alpine;edit:;search:;accept:;search:;";
    assert_eq!(actual.get("events"), Ok(Value::String(events.into())));
    assert_eq!(expected.get_events(), events);
    assert_eq!(actual.get("query"), Ok(Value::String(String::new())));
    assert!(expected.get_query().is_empty());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tab_close_requests_preserve_background_focus_and_reject_stale_input() {
    use navigation_ui::ModelTabsDemo;
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::group_index;

    fn exercise(ui: &mut impl Component) {
        let size = Size::new(560.0, 334.0);
        let mut input = Interaction::default();
        let (scene, _) = prepare_list(ui, &input, size);
        assert!(ui.dispatch_at(&scene, &[0, 1, 0, 1], "clicked"));
        let (scene, layout) = prepare_list(ui, &input, size);
        let draft = input
            .accessibility_target(&scene, &layout, &[0, 1, 0, 1])
            .unwrap();
        input.focus_target(&scene, &layout, draft);
        assert!(layout.at_path(&[0, 0]).unwrap().tab_close.is_none());
        let close = layout.at_path(&[0, 2]).unwrap().tab_close.unwrap();
        let at = Point {
            x: close.x + close.width / 2.0,
            y: close.y + close.height / 2.0,
        };
        input.pointer_move(&scene, &layout, at);
        assert!(input.tab_close_hovered(&[0, 2]));
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert!(input.is_focused(&[0, 1, 0, 1]));
        let request = input.select_group_option(&scene, &layout, &target).unwrap();
        assert!(ui.control_at(&scene, &request.path, request.action));
        assert!(!ui.control_at(&scene, &request.path, request.action));
        let (after, layout) = prepare_list(ui, &input, size);
        input.reconcile(&after, &layout);
        assert_eq!(group_index(&after.children[0]), Some(1));
        assert_eq!(after.children[0].children.len(), 2);
        assert!(input.is_focused(&[0, 1, 0, 1]));
        assert_eq!(
            after.find("editor-title").unwrap().text("text"),
            Some("Draft · Edit 1 times")
        );
    }

    let mut actual = interpret_navigation_fixture("ModelTabsDemo");
    let mut expected = ModelTabsDemo::new();
    exercise(&mut actual);
    exercise(&mut expected);
    assert_eq!(actual.get("last-close"), Ok("notes".to_owned().into()));
    assert_eq!(expected.get_last_close(), "notes");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn stack_layout_regular_items_keep_state_and_route_only_the_current_page() {
    use navigation_ui::StackLayoutDemo;
    use xrack_layout::{Interaction, Size};
    let mut actual = interpret_navigation_fixture("StackLayoutDemo");
    let mut generated = StackLayoutDemo::new();
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        let first = ui.render();
        assert!(ui.dispatch_at(&first, &[2, 0, 1], "clicked"));
        assert!(!ui.dispatch_at(&first, &[2, 1, 0, 1], "clicked"));
        assert!(ui.dispatch("advanced-page", "clicked"));
        assert!(!ui.dispatch_at(&first, &[2, 0, 1], "clicked"));
        let second = ui.render();
        assert!(ui.dispatch_at(&second, &[2, 1, 0, 1], "clicked"));
        assert!(ui.dispatch("ordinary", "clicked"));
        let scene = ui.render();
        let frame = xrack_layout::layout(&scene, Size::new(520.0, 244.0), &mut FixedText);
        let input = Interaction::default();
        assert!(
            input
                .accessibility_target(&scene, &frame, &[2, 0, 1])
                .is_some()
        );
        assert!(
            input
                .accessibility_target(&scene, &frame, &[2, 1, 0, 1])
                .is_none()
        );
        assert_eq!(
            scene.at_path(&[2, 0, 0]).unwrap().text("text"),
            Some("General · Edit 1 times")
        );
    }
    actual.set("page", 9_i64.into()).unwrap();
    generated.set_page(9);
    assert_eq!(actual.get("active-index"), Ok((-1_i64).into()));
    assert_eq!(generated.get_active_index(), -1);
    assert_eq!(actual.get("page-count"), Ok(2_i64.into()));
    assert_eq!(generated.get_page_count(), 2);
    assert_eq!(actual.get("advanced-active"), Ok(false.into()));
    assert!(!generated.get_advanced_active());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn stack_layout_remembers_each_page_focus_without_stealing_external_focus() {
    use navigation_ui::StackLayoutDemo;
    use xrack_layout::{Interaction, Point, Size};

    let mut actual = interpret_navigation_fixture("StackLayoutDemo");
    let mut generated = StackLayoutDemo::new();
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        let mut input = Interaction::default();
        let size = Size::new(520.0, 244.0);
        let prepare = |ui: &dyn Component, input: &mut Interaction| {
            let scene = ui.render();
            let frame = xrack_layout::layout_with_input(&scene, size, &mut FixedText, input);
            input.reconcile(&scene, &frame);
            (scene, frame)
        };
        let (scene, frame) = prepare(ui, &mut input);
        let details = input
            .accessibility_target(&scene, &frame, &[2, 0, 2])
            .unwrap();
        input.focus_target(&scene, &frame, details);

        navigation_fixture_shortcut(ui, &mut input, &scene, &frame, "F6");
        let (scene, frame) = prepare(ui, &mut input);
        assert!(input.is_focused(&[2, 1, 0, 1]));
        assert!(
            input
                .accessibility_target(&scene, &frame, &[2, 0, 2])
                .is_none()
        );
        let details = input
            .accessibility_target(&scene, &frame, &[2, 1, 0, 2])
            .unwrap();
        input.focus_target(&scene, &frame, details);

        navigation_fixture_shortcut(ui, &mut input, &scene, &frame, "F6");
        let (scene, frame) = prepare(ui, &mut input);
        assert!(input.is_focused(&[2, 0, 2]));

        navigation_fixture_shortcut(ui, &mut input, &scene, &frame, "F6");
        let (scene, frame) = prepare(ui, &mut input);
        assert!(input.is_focused(&[2, 1, 0, 2]));

        input.pointer_move(&scene, &frame, Point { x: 25.0, y: 22.0 });
        input.pointer_press_in_scene(&scene, &frame);
        let ordinary = input.pointer_release_target().unwrap();
        assert_eq!(ordinary.element_id(), Some("ordinary"));
        assert!(ui.dispatch_at(&scene, &ordinary.path, "clicked"));
        prepare(ui, &mut input);
        assert!(input.is_focused(&[0]));
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn navigation_move_item_is_immediate_and_preserves_shared_page_instances() {
    use navigation_ui::ModelSwipeDemo;
    use xrack_runtime::group_index;

    let mut interpreted = interpret_navigation_fixture("ModelSwipeDemo");
    let mut generated = ModelSwipeDemo::new();
    // The command works before a layout or a scene has been prepared.
    interpreted
        .invoke("move-tab", &[1_i64.into(), 2_i64.into()])
        .unwrap();
    generated.invoke_move_tab(1, 2);
    assert_eq!(interpreted.get("index-after-move"), Ok(2_i64.into()));
    assert_eq!(generated.get_index_after_move(), 2);
    assert_eq!(interpreted.get("move-from"), Ok(1_i64.into()));
    assert_eq!(interpreted.get("move-to"), Ok(2_i64.into()));
    assert_eq!((generated.get_move_from(), generated.get_move_to()), (1, 2));
    assert_eq!(interpreted.get("tab-moves"), Ok(1_i64.into()));
    assert_eq!(generated.get_tab_moves(), 1);

    let check = |ui: &dyn Component, index, edits| {
        let scene = ui.render();
        assert_eq!(group_index(&scene.children[0]), Some(index));
        assert_eq!(group_index(&scene.children[1]), Some(index));
        assert_eq!(
            scene.find("editor-title").unwrap().text("text").unwrap(),
            format!("Draft · Edit {edits} times")
        );
        scene
    };
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        let scene = check(ui, 2, 0);
        assert!(ui.dispatch_at(&scene, &[1, 2, 0, 1], "clicked"));
        check(ui, 2, 1);
    }

    interpreted
        .invoke("move-page", &[0_i64.into(), 2_i64.into()])
        .unwrap();
    generated.invoke_move_page(0, 2);
    check(&interpreted, 1, 1);
    check(&generated, 1, 1);
    assert_eq!(interpreted.get("index-after-move"), Ok(1_i64.into()));
    assert_eq!(generated.get_index_after_move(), 1);
    for (from, to) in [(-1, 0), (0, 4), (1, 1)] {
        interpreted
            .invoke("move-page", &[from.into(), to.into()])
            .unwrap();
        generated.invoke_move_page(from, to);
    }
    check(&interpreted, 1, 1);
    check(&generated, 1, 1);
    assert_eq!(interpreted.get("page-moves"), Ok(1_i64.into()));
    assert_eq!(generated.get_page_moves(), 1);
    assert_eq!(interpreted.get("tab-moves"), Ok(1_i64.into()));
    assert_eq!(generated.get_tab_moves(), 1);
    assert_eq!(interpreted.get("page-changes"), Ok(0_i64.into()));
    assert_eq!(generated.get_page_changes(), 0);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn moving_tab_widget_items_remaps_a_bound_numeric_selection_before_the_event() {
    use navigation_ui::IndexTabCommandsDemo;
    use xrack_runtime::group_index;

    let mut interpreted = interpret_navigation_fixture("IndexTabCommandsDemo");
    let mut generated = IndexTabCommandsDemo::new();
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        let scene = ui.render();
        assert!(ui.dispatch_at(&scene, &[0, 1, 0, 1], "clicked"));
    }

    for (from, to, current) in [(0, 2, 0), (0, 1, 1), (2, 0, 2), (1, 0, 2)] {
        interpreted
            .invoke("move-tab", &[from.into(), to.into()])
            .unwrap();
        generated.invoke_move_tab(from, to);
        assert_eq!(interpreted.get("selected"), Ok(current.into()));
        assert_eq!(generated.get_selected(), current);
        assert_eq!(interpreted.get("index-after-move"), Ok(current.into()));
        assert_eq!(generated.get_index_after_move(), current);
        for ui in [&interpreted as &dyn Component, &generated] {
            let scene = ui.render();
            assert_eq!(group_index(&scene.children[0]), Some(current as usize));
            assert_eq!(
                scene.find("editor-title").unwrap().text("text"),
                Some("B · Edit 1 times")
            );
        }
    }
    assert_eq!(interpreted.get("moves"), Ok(4_i64.into()));
    assert_eq!(generated.get_moves(), 4);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn stack_commands_keep_page_state_and_reject_stale_back_requests() {
    use navigation_ui::StackDemo;
    use xrack_runtime::{ControlAction, StackNavigation};

    let mut actual = interpret_navigation_fixture("StackDemo");
    let mut expected = StackDemo::new();
    let stack = [0, 2];
    let compare = |actual: &Instance, expected: &StackDemo| {
        let snapshot = actual.stack_snapshot("navigation").unwrap();
        let expected_snapshot = expected.stack_snapshot("navigation").unwrap();
        assert_eq!(snapshot.routes(), expected_snapshot.routes());
        assert_same_scene(&actual.render(), &expected.render());
    };
    compare(&actual, &expected);
    assert_eq!(
        actual.stack_snapshot("navigation").unwrap().routes(),
        ["overview"]
    );
    assert!(
        actual
            .navigate_stack("navigation", StackNavigation::Push("details"))
            .unwrap()
    );
    assert!(expected.navigate_stack("navigation", StackNavigation::Push("details")));
    let counter = [0, 2, 1, 0, 0, 1];
    assert!(actual.dispatch_at(&actual.render(), &counter, "clicked"));
    assert!(expected.dispatch_at(&expected.render(), &counter, "clicked"));
    let stale = actual.render();
    let expected_stale = expected.render();
    let old_back = |scene: &Node| ControlAction::StackBack {
        revision: scene
            .at_path(&stack)
            .unwrap()
            .stack_view()
            .snapshot
            .as_ref()
            .unwrap()
            .revision(),
    };
    assert!(
        actual
            .navigate_stack("navigation", StackNavigation::Push("review"))
            .unwrap()
    );
    assert!(expected.navigate_stack("navigation", StackNavigation::Push("review")));
    assert!(!actual.control_at(&stale, &stack, old_back(&stale)));
    assert!(!expected.control_at(&expected_stale, &stack, old_back(&expected_stale)));
    assert!(
        actual
            .render()
            .at_path(&[0, 2, 1])
            .unwrap()
            .children
            .is_empty()
    );
    compare(&actual, &expected);

    assert!(
        actual
            .navigate_stack("navigation", StackNavigation::Replace("summary"))
            .unwrap()
    );
    assert!(expected.navigate_stack("navigation", StackNavigation::Replace("summary")));
    let scene = actual.render();
    let expected_scene = expected.render();
    assert!(actual.control_at(&scene, &stack, old_back(&scene)));
    assert!(expected.control_at(&expected_scene, &stack, old_back(&expected_scene)));
    assert_eq!(
        actual
            .render()
            .at_path(&[0, 2, 1, 0, 0, 0])
            .unwrap()
            .text("text"),
        Some("Page count:1")
    );
    compare(&actual, &expected);

    let tail = ["review".to_owned(), "summary".to_owned()];
    let deep = [
        "overview".to_owned(),
        "details".to_owned(),
        "review".to_owned(),
    ];
    for (action, result) in [
        (StackNavigation::PushPages(&tail), true),
        (StackNavigation::PopTo("overview"), true),
        (
            StackNavigation::PushPages(&["details".into(), "missing".into()]),
            false,
        ),
        (StackNavigation::ResetTo(&deep), true),
        (StackNavigation::Reset("overview"), true),
        (StackNavigation::Pop, false),
    ] {
        assert_eq!(actual.navigate_stack("navigation", action).unwrap(), result);
        assert_eq!(expected.navigate_stack("navigation", action), result);
        compare(&actual, &expected);
    }
    assert_eq!(
        actual.get("navigations").unwrap(),
        Value::Int(expected.get_navigations())
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn covered_stack_entry_guards_use_their_own_cached_arguments_before_commit() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("StackHistoryParity")
        .unwrap();
    let mut compiled = expressions_ui::StackHistoryParity::new();
    let check =
        |ui: &expressions_ui::StackHistoryParity, top: &str, history: &str, ids: &[&str]| {
            assert_eq!(ui.get_selected(), top);
            assert_eq!(ui.get_history(), history);
            assert_eq!(ui.get_ids(), ids);
            assert_eq!(actual.get("selected").unwrap(), Value::String(top.into()));
            assert_eq!(
                actual.get("history").unwrap(),
                Value::String(history.into())
            );
            assert_eq!(actual.get("ids").unwrap(), Value::StringList(ui.get_ids()));
        };
    actual.invoke("begin", &[]).unwrap();
    compiled.invoke_begin();
    check(&compiled, "81", "", &["57", "81"]);
    let previous = actual.stack_snapshot("nav").unwrap();
    let before = compiled.stack_snapshot("nav").unwrap();
    actual.invoke("clear-orders", &[]).unwrap();
    compiled.invoke_clear_orders();
    check(&compiled, "81", "81/1/2;57/0/1;", &["57", "81"]);
    assert_eq!(
        actual.stack_snapshot("nav").unwrap().revision(),
        previous.revision()
    );
    assert_eq!(
        compiled.stack_snapshot("nav").unwrap().revision(),
        before.revision()
    );
    actual.invoke("back-to-first", &[]).unwrap();
    compiled.invoke_back_to_first();
    check(
        &compiled,
        "57",
        "81/1/2;57/0/1;81/1/2;removed;active=57;",
        &["57"],
    );
    actual.invoke("reopen", &[]).unwrap();
    compiled.invoke_reopen();
    check(
        &compiled,
        "81",
        "81/1/2;57/0/1;81/1/2;removed;active=57;57/0/1;active=81;",
        &["57", "81"],
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn stack_path_commands_sample_once_and_notify_in_lifecycle_order() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("StackPathCommandParity")
        .unwrap();
    let mut compiled = expressions_ui::StackPathCommandParity::new();
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let compiled_reads = Rc::new(RefCell::new(Vec::new()));
    let path = |reads: &RefCell<Vec<i64>>, tag| {
        reads.borrow_mut().push(tag);
        match tag {
            1 => vec!["detail".to_owned(), "review".to_owned()],
            3 => vec!["Order 57".to_owned(), "未审核".to_owned()],
            _ => vec!["home".to_owned()],
        }
    };
    actual
        .on("path", {
            let reads = actual_reads.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                Ok(Some(Value::StringList(path(&reads, *tag))))
            })
        })
        .unwrap();
    compiled.on_path({
        let reads = compiled_reads.clone();
        move |tag| path(&reads, tag)
    });
    let check_path = |compiled: &expressions_ui::StackPathCommandParity, expected: &[&str]| {
        let routes = compiled.get_routes();
        assert_eq!(routes, expected);
        assert_eq!(actual.get("routes").unwrap(), Value::StringList(routes));
    };
    check_path(&compiled, &["home"]);
    actual.invoke("append-path", &[]).unwrap();
    compiled.invoke_append_path();
    check_path(&compiled, &["home", "detail", "review"]);
    actual.invoke("capture-and-trim", &[]).unwrap();
    compiled.invoke_capture_and_trim();
    assert_eq!(compiled.get_captured(), ["detail", "review"]);
    assert_eq!(
        actual.get("captured").unwrap(),
        Value::StringList(compiled.get_captured())
    );
    check_path(&compiled, &["home", "detail", "review"]);
    assert_eq!(
        actual.stack_snapshot("pages").unwrap().routes(),
        ["home", "detail", "review"]
    );
    assert_eq!(
        compiled.stack_snapshot("pages").unwrap().routes(),
        ["home", "detail", "review"]
    );

    actual.invoke("replace-path", &[]).unwrap();
    compiled.invoke_replace_path();
    check_path(&compiled, &["home"]);
    assert_eq!(compiled.get_captured(), ["detail", "review"]);
    assert_eq!(
        actual.get("captured").unwrap(),
        Value::StringList(compiled.get_captured())
    );
    assert_eq!(actual.stack_snapshot("pages").unwrap().routes(), ["home"]);
    assert_eq!(compiled.stack_snapshot("pages").unwrap().routes(), ["home"]);
    let events = "-home;+review;review:3;-review;remove-review;remove-detail;+home;home:1;";
    assert_eq!(actual.get("events"), Ok(events.to_owned().into()));
    assert_eq!(compiled.get_events(), events);
    assert_eq!(actual_reads.take(), [1, 2]);
    assert_eq!(compiled_reads.take(), [1, 2]);

    actual.invoke("append-entries", &[]).unwrap();
    compiled.invoke_append_entries();
    assert_eq!(actual_reads.take(), [1, 3]);
    assert_eq!(compiled_reads.take(), [1, 3]);
    actual.invoke("capture-and-trim", &[]).unwrap();
    compiled.invoke_capture_and_trim();
    assert_eq!(compiled.get_arguments(), ["", "Order 57", "未审核"]);
    assert_eq!(compiled.get_copied_values(), ["Order 57", "未审核"]);
    assert_eq!(
        actual.get("arguments").unwrap(),
        Value::StringList(compiled.get_arguments())
    );
    assert_eq!(
        actual.get("copied-values").unwrap(),
        Value::StringList(compiled.get_copied_values())
    );
    assert_eq!(compiled.get_covered(), "Order 57");
    assert_eq!(
        actual.get("covered").unwrap(),
        Value::String(compiled.get_covered())
    );
    for _ in 0..2 {
        actual
            .invoke("retarget", &[Value::String("已审核".into())])
            .unwrap();
        compiled.invoke_retarget("已审核".into());
    }
    check_path(&compiled, &["home", "detail", "review"]);
    assert_eq!(compiled.get_selected(), "已审核");
    assert_eq!(
        actual.get("selected").unwrap(),
        Value::String(compiled.get_selected())
    );
    assert_eq!(compiled.get_copied_values(), ["Order 57", "未审核"]);
    let expected =
        format!("{events}-home;+review;review:3;-review;remove-review;+review;review:3;");
    assert_eq!(compiled.get_events(), expected);
    assert_eq!(actual.get("events").unwrap(), Value::String(expected));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn standalone_mlir_stack_queries_match_compiled_navigation() {
    use navigation_ui::StackGuardDemo;
    use xrack_runtime::StackNavigation;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/navigation/navigation.xr"),
        "navigation.xr",
        Default::default(),
    )
    .unwrap();
    let text = rename_mlir_view_key(
        &preview.module.to_mlir(),
        "StackGuardDemo",
        "navigation",
        "stack-key",
    );
    let mut actual = xrack_interpreter::load_mlir(&text)
        .unwrap()
        .create("StackGuardDemo")
        .unwrap();
    let mut expected = StackGuardDemo::new();
    assert!(actual.stack_snapshot("stack-key").is_err());
    assert!(expected.stack_snapshot("stack-key").is_none());
    let check = |actual: &Instance, expected: &StackGuardDemo, active, index| {
        assert_eq!(actual.get("editor-active"), Ok(Value::Bool(active)));
        assert_eq!(expected.get_editor_active(), active);
        assert_eq!(actual.get("editor-index"), Ok(Value::Int(index)));
        assert_eq!(expected.get_editor_index(), index);
        assert_same_scene(&actual.try_render().unwrap(), &expected.render_shared());
    };
    check(&actual, &expected, false, -1);
    for (action, active, index) in [
        (StackNavigation::Push("editor"), true, 1),
        (StackNavigation::Push("preview"), false, 1),
        (StackNavigation::Pop, true, 1),
        (StackNavigation::Reset("home"), false, -1),
    ] {
        assert!(actual.navigate_stack("navigation", action).unwrap());
        assert!(expected.navigate_stack("navigation", action));
        check(&actual, &expected, active, index);
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn stack_guards_share_alias_callbacks_and_lifecycle_order() {
    use navigation_ui::StackGuardDemo;
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{ControlAction, DialogRole, StackNavigation};

    let mut actual = interpret_navigation_fixture("StackGuardDemo");
    let mut expected = StackGuardDemo::new();
    let compare = |actual: &Instance, expected: &StackGuardDemo| {
        assert_same_scene(&actual.render(), &expected.render());
        assert_eq!(
            actual.get("lifecycle").unwrap(),
            Value::String(expected.get_lifecycle())
        );
        assert_eq!(
            actual.get("changes").unwrap(),
            Value::Int(expected.get_changes())
        );
        assert_eq!(
            actual.get("editor-index").unwrap(),
            Value::Int(expected.get_editor_index())
        );
        assert_eq!(
            actual.get("editor-active").unwrap(),
            Value::Bool(expected.get_editor_active())
        );
    };
    assert!(
        actual
            .navigate_stack("navigation", StackNavigation::Push("editor"))
            .unwrap()
    );
    assert!(expected.navigate_stack("navigation", StackNavigation::Push("editor")));
    let editor = [2, 1, 0, 1];
    assert!(actual.edit_at(&actual.render(), &editor, "Unsaved".into()));
    assert!(expected.edit_at(&expected.render(), &editor, "Unsaved".into()));
    assert!(
        !actual
            .navigate_stack("navigation", StackNavigation::Pop)
            .unwrap()
    );
    assert!(!expected.navigate_stack("navigation", StackNavigation::Pop));
    let dialog = [4];
    assert!(
        actual
            .render()
            .at_path(&dialog)
            .unwrap()
            .boolean("open", false)
    );
    compare(&actual, &expected);
    let cancel = ControlAction::Dialog(DialogRole::Reject);
    assert!(actual.control_at(&actual.render(), &dialog, cancel));
    assert!(expected.control_at(&expected.render(), &dialog, cancel));
    assert_eq!(
        actual.get("draft").unwrap(),
        Value::String("Unsaved".into())
    );

    assert!(
        actual
            .navigate_stack("navigation", StackNavigation::Push("preview"))
            .unwrap()
    );
    assert!(expected.navigate_stack("navigation", StackNavigation::Push("preview")));
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));
    let calls = actual_calls.clone();
    actual
        .on(
            "can-leave-preview",
            Rc::new(move |args| {
                let [Value::String(destination), Value::Bool(removing)] = args else {
                    return Err("invalid guard arguments".into());
                };
                calls.borrow_mut().push((destination.clone(), *removing));
                Ok(Some(Value::Bool(false)))
            }),
        )
        .unwrap();
    let calls = expected_calls.clone();
    expected.on_can_leave_preview(move |destination, removing| {
        calls.borrow_mut().push((destination, removing));
        false
    });
    let reset = StackNavigation::Reset("home");
    assert!(!actual.navigate_stack("navigation", reset).unwrap());
    assert!(!expected.navigate_stack("navigation", reset));
    assert_eq!(*actual_calls.borrow(), [("home".into(), true)]);
    assert_eq!(*actual_calls.borrow(), *expected_calls.borrow());
    assert_eq!(
        actual.stack_snapshot("navigation").unwrap().current(),
        Some("preview")
    );
    compare(&actual, &expected);

    actual
        .on(
            "can-leave-preview",
            Rc::new(|_| Ok(Some(Value::Bool(true)))),
        )
        .unwrap();
    expected.on_can_leave_preview(|_, _| true);
    assert!(!actual.navigate_stack("navigation", reset).unwrap());
    assert!(!expected.navigate_stack("navigation", reset));
    assert!(
        actual
            .render()
            .at_path(&dialog)
            .unwrap()
            .boolean("open", false)
    );
    let accept = ControlAction::Dialog(DialogRole::Accept);
    assert!(actual.control_at(&actual.render(), &dialog, accept));
    assert!(expected.control_at(&expected.render(), &dialog, accept));
    assert_eq!(
        actual.stack_snapshot("navigation").unwrap().current(),
        Some("home")
    );
    assert_eq!(actual.get("draft").unwrap(), actual.get("saved").unwrap());
    assert_eq!(actual.get("changes").unwrap(), Value::Int(3));
    assert!(expected.get_lifecycle().ends_with(
        "preview deactivated preview removed editor removed home activated changed home 1"
    ));
    compare(&actual, &expected);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn typed_input_rechecks_overlay_group_and_swipe_scope() {
    use xrack_runtime::{EventResult, FocusEvent, FocusReason, KeyEvent, KeyPhase, SwipeSide};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TypedInputScopeParity")
        .unwrap();
    let mut expected = expressions_ui::TypedInputScopeParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let key = KeyEvent {
        key: "x".into(),
        ..Default::default()
    };
    let paths: [&[usize]; 5] = [&[0, 0], &[1, 0], &[2, 0], &[3, 0, 0], &[4, 0, 0]];
    let content = [4, 1, 0];
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        for path in paths {
            assert_eq!(
                ui.key_event_at(scene, path, KeyPhase::Pressed, &key),
                EventResult::Accept,
                "{path:?}"
            );
        }
    }
    for property in ["checked", "dialog-open", "drawer-open", "popup-open"] {
        actual.set(property, false.into()).unwrap();
    }
    actual.set("side", SwipeSide::Right.into()).unwrap();
    expected.set_checked(false);
    expected.set_dialog_open(false);
    expected.set_drawer_open(false);
    expected.set_popup_open(false);
    expected.set_side(SwipeSide::Right);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        for path in paths {
            assert_eq!(
                ui.key_event_at(scene, path, KeyPhase::Pressed, &key),
                EventResult::Reject,
                "{path:?}"
            );
        }
        assert_eq!(
            ui.key_event_at(scene, &content, KeyPhase::Pressed, &key),
            EventResult::Accept
        );
        assert!(ui.focus_event_at(scene, paths[3], FocusEvent::Lost(FocusReason::LayoutChange)));
    }
    actual.set("checkable", false.into()).unwrap();
    expected.set_checkable(false);
    assert_eq!(
        actual.key_event_at(&actual_scene, paths[0], KeyPhase::Pressed, &key),
        EventResult::Accept
    );
    assert_eq!(
        expected.key_event_at(&expected_scene, paths[0], KeyPhase::Pressed, &key),
        EventResult::Accept
    );
    let right = [4, 2, 0];
    assert_eq!(
        actual.key_event_at(&actual.render_shared(), &right, KeyPhase::Pressed, &key),
        EventResult::Accept
    );
    assert_eq!(
        expected.key_event_at(&expected.render_shared(), &right, KeyPhase::Pressed, &key),
        EventResult::Accept
    );
    let events = "group;dialog;drawer;popup;left;content;lost-popup;group;right;";
    assert_eq!(actual.get("events"), Ok(Value::String(events.into())));
    assert_eq!(expected.get_events(), events);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn swipe_metrics_and_cancellation_match_generated_ui() {
    use std::time::Instant;
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size};
    use xrack_runtime::Length;

    fn swipe(
        ui: &mut impl Component,
        input: &mut Interaction,
        finish: bool,
    ) -> (std::rc::Rc<Node>, xrack_layout::LayoutNode) {
        let (scene, layout) = prepare_list(ui, input, Size::new(360.0, 280.0));
        let start = Point { x: 120.0, y: 105.0 };
        let end = Point { x: 180.0, ..start };
        let now = Instant::now();
        assert!(input.begin_scroll_gesture(
            &scene,
            &layout,
            start,
            now,
            ScrollGestureKind::MouseControl
        ));
        input.move_scroll_gesture(&scene, &layout, end, now);
        for event in input.take_swipe_events() {
            event.apply(ui, &scene);
        }
        if finish {
            let outcome = input.end_scroll_gesture(&scene, &layout, end, now);
            assert!(!outcome.tap);
            for event in input.take_swipe_events() {
                event.apply(ui, &scene);
            }
        }
        (scene, layout)
    }

    let mut actual = interpret_layout_fixture("SwipeGestureDemo");
    let mut expected = layout_ui::SwipeGestureDemo::new();
    let mut input = Interaction::default();
    let mut other = Interaction::default();
    swipe(&mut actual, &mut input, true);
    swipe(&mut expected, &mut other, true);
    assert_eq!(actual.get("swipes").unwrap(), Value::Int(1));
    assert_eq!(actual.get("shift").unwrap(), Value::Length(Length(60.0)));
    assert_eq!(expected.get_shift(), Length(60.0));
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());

    let (scene, layout) = swipe(&mut actual, &mut input, false);
    let (generated, generated_layout) = swipe(&mut expected, &mut other, false);
    assert_eq!(actual.get("swiping").unwrap(), Value::Bool(true));
    assert!(expected.get_swiping());
    actual.invoke("cancel-swipe", &[]).unwrap();
    expected.invoke_cancel_swipe();
    input.reconcile_swipe(&scene, &layout);
    other.reconcile_swipe(&generated, &generated_layout);
    for event in input.take_swipe_events() {
        event.apply(&mut actual, &scene);
    }
    for event in other.take_swipe_events() {
        event.apply(&mut expected, &generated);
    }
    assert_eq!(actual.get("swiping").unwrap(), Value::Bool(false));
    assert_eq!(actual.get("cancellations").unwrap(), Value::Int(1));
    assert_eq!(expected.get_cancellations(), 1);
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());
}

#[test]
fn swipe_reveal_rechecks_live_panel_visibility_and_keeps_close_available() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction::SwipeDelegate, SwipeSide};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = xrack_interpreter::load_mlir(&preview.module.to_mlir()).unwrap();
    let open = SwipeDelegate(SwipeSide::Right);
    let close = SwipeDelegate(SwipeSide::Closed);
    for change_during_dispatch in [false, true] {
        let mut actual = program.create("SwipePanelAvailabilityParity").unwrap();
        let mut expected = expressions_ui::SwipePanelAvailabilityParity::new();
        let left = actual.render_shared();
        let right = expected.render_shared();
        assert!(left.children[0].swipe_panel(SwipeSide::Right).is_some());
        assert!(right.children[0].swipe_panel(SwipeSide::Right).is_some());
        if change_during_dispatch {
            let weak = actual.as_weak();
            actual
                .on(
                    "panel-shown",
                    Rc::new(move |_| {
                        weak.upgrade()
                            .unwrap()
                            .set("enabled", false.into())
                            .unwrap();
                        Ok(Some(true.into()))
                    }),
                )
                .unwrap();
            let weak = expected.as_weak();
            expected.on_panel_shown(move |_| {
                weak.upgrade().unwrap().set_enabled(false);
                true
            });
        } else {
            actual.set("panel-visible", false.into()).unwrap();
            expected.set_panel_visible(false);
        }
        for (ui, scene) in [
            (&mut actual as &mut dyn Component, &left),
            (&mut expected as &mut dyn Component, &right),
        ] {
            assert!(!ui.control_at(scene, &[0], open));
            assert_eq!(
                ui.render_shared().children[0].swipe_side(),
                SwipeSide::Closed
            );
        }
        assert_eq!(actual.get("changes"), Ok(0_i64.into()));
        assert_eq!(expected.get_changes(), 0);
        assert_eq!(actual.take_error(), None);
    }

    let mut actual = program.create("SwipePanelAvailabilityParity").unwrap();
    let mut expected = expressions_ui::SwipePanelAvailabilityParity::new();
    let actual_reads = Rc::new(Cell::new(0));
    let expected_reads = Rc::new(Cell::new(0));
    let left = actual.render_shared();
    let right = expected.render_shared();
    assert!(actual.control_at(&left, &[0], open));
    assert!(expected.control_at(&right, &[0], open));
    let left = actual.render_shared();
    let right = expected.render_shared();
    actual
        .on("panel-shown", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(false.into()))
            })
        })
        .unwrap();
    expected.on_panel_shown({
        let reads = expected_reads.clone();
        move |_| {
            reads.set(reads.get() + 1);
            false
        }
    });
    assert!(actual.control_at(&left, &[0], close));
    assert!(expected.control_at(&right, &[0], close));
    assert_eq!([actual_reads.get(), expected_reads.get()], [0, 0]);
    assert_eq!(actual.get("changes"), Ok(2_i64.into()));
    assert_eq!(expected.get_changes(), 2);
    assert_same_scene(&actual.render_shared(), &expected.render_shared());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn swipe_reveal_keeps_the_side_written_while_checking_panel_visibility() {
    use expressions_ui::SwipePanelAvailabilityParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, SwipeSide};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("SwipePanelAvailabilityParity")
        .unwrap();
    let mut compiled = SwipePanelAvailabilityParity::new();
    let scenes = [interpreted.render_shared(), compiled.render_shared()];
    interpreted
        .on("panel-shown", {
            let owner = interpreted.as_weak();
            let pending = Cell::new(true);
            Rc::new(move |args| {
                if pending.replace(false) {
                    owner
                        .upgrade()
                        .unwrap()
                        .set("side", SwipeSide::Left.into())
                        .unwrap();
                }
                Ok(args.first().cloned())
            })
        })
        .unwrap();
    compiled.on_panel_shown({
        let owner = compiled.as_weak();
        let pending = Cell::new(true);
        move |shown| {
            if pending.replace(false) {
                owner.upgrade().unwrap().set_side(SwipeSide::Left);
            }
            shown
        }
    });
    for (ui, old) in [&mut interpreted as &mut dyn Component, &mut compiled]
        .into_iter()
        .zip(scenes)
    {
        let reveal = ControlAction::SwipeDelegate(SwipeSide::Right);
        assert!(!ui.control_at(&old, &[0], reveal));
        assert!(!ui.control_at(&old, &[0], reveal));
        assert_eq!(ui.render_shared().children[0].swipe_side(), SwipeSide::Left);
    }
    assert_eq!(interpreted.get("changes"), Ok(0_i64.into()));
    assert_eq!(compiled.get_changes(), 0);

    for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
        let close = ControlAction::SwipeDelegate(SwipeSide::Closed);
        assert!(ui.control_at(&ui.render_shared(), &[0], close));
    }
    assert_eq!(interpreted.get("side"), Ok(SwipeSide::Closed.into()));
    assert_eq!(compiled.get_side(), SwipeSide::Closed);
    assert_eq!(interpreted.get("changes"), Ok(1_i64.into()));
    assert_eq!(compiled.get_changes(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn empty_state_parts_share_view_layout_and_route_actions_in_both_backends() {
    use crate::ui_driver::UiDriver;
    use xrack_layout::{Interaction, Size};

    fn exercise<C: Component>(ui: C, counts: impl Fn(&C) -> (i64, i64)) {
        let viewport = Size::new(780.0, 422.0);
        let mut driver = UiDriver::new(ui, FixedText, viewport);
        driver.click("hide");

        let (empty_scene, layout) = prepare_list(driver.component(), driver.input(), viewport);
        for name in ["entries", "tiles", "summary", "table", "search", "folders"] {
            let index = empty_scene
                .children
                .iter()
                .position(|node| node.element_id() == Some(name))
                .unwrap();
            let view = &empty_scene.children[index];
            assert_eq!(view.list_view().metrics.unwrap().row_count, 0);
            assert_eq!(view.children.len(), 1);
            assert_eq!(view.children[0].kind, ItemKind::EmptyState);

            let view_layout = layout.at_path(&[index]).unwrap();
            if matches!(name, "table" | "search") {
                let table = view_layout
                    .table
                    .as_ref()
                    .expect("empty tables retain their header");
                assert!(table.body.y > view_layout.bounds.y);
            }
            let body = view_layout
                .table
                .as_ref()
                .map_or(view_layout.bounds, |table| table.body);
            assert_eq!(view_layout.child_at(0).unwrap().bounds, body);
        }
        let retry_is_focused = |driver: &UiDriver<C, FixedText>| {
            driver
                .input()
                .focused
                .as_ref()
                .and_then(|target| target.element_id())
                == Some("retry-list")
        };
        for _ in 0..16 {
            driver.tab();
            if retry_is_focused(&driver) {
                break;
            }
        }
        assert!(retry_is_focused(&driver));
        driver.click("retry-list");
        assert_eq!(counts(driver.component()), (1, 0));
        assert!(!retry_is_focused(&driver));

        // The first virtual delegate occupies the same position as the empty
        // action, but gets the event through its own row identity.
        driver.click_at_path(&[1, 0, 0]);
        assert_eq!(counts(driver.component()), (1, 1));

        driver.click("hide");
        driver.click("retry-table");
        assert_eq!(counts(driver.component()), (2, 1));
        driver.update(|ui| {
            let view = empty_scene
                .children
                .iter()
                .position(|node| node.element_id() == Some("entries"))
                .unwrap();
            assert!(!ui.dispatch_at(&empty_scene, &[view, 0, 0], "clicked"));
        });
        assert_eq!(counts(driver.component()), (2, 1));

        let (populated, _) = prepare_list(driver.component(), &Interaction::default(), viewport);
        assert!(populated.find("retry-list").is_none());
        assert!(populated.find("retry-table").is_none());
    }

    exercise(list_ui::ViewCountsDemo::new(), |ui| {
        (ui.get_retry_count(), ui.get_row_activations())
    });
    exercise(interpret_list_fixture("ViewCountsDemo"), |ui| {
        let value = |name| match ui.get(name).unwrap() {
            Value::Int(value) => value,
            other => panic!("expected count, got {other:?}"),
        };
        assert_eq!(ui.take_error(), None);
        (value("retry-count"), value("row-activations"))
    });
}

#[test]
fn inherited_layout_direction_mirrors_positions_and_grid_navigation_in_both_backends() {
    use crate::ui_driver::UiDriver;
    use xrack_layout::{Interaction, LayoutNode, NavigationKey, Rect, Size};
    use xrack_runtime::{ControlAction, LayoutDirection};

    fn path_to(node: &Node, id: &str) -> Vec<usize> {
        if node.element_id() == Some(id) {
            return vec![];
        }
        for (index, child) in node.materialized_children() {
            if child.find(id).is_some() {
                let mut path = vec![index];
                path.extend(path_to(child, id));
                return path;
            }
        }
        panic!("missing {id}");
    }

    fn exercise<C: Component>(mut ui: C, presses: impl Fn(&C) -> i64) {
        let size = Size::new(560.0, 380.0);
        for rtl in [true, false] {
            let input = Interaction::default();
            let (scene, layout) = prepare_list(&ui, &input, size);
            let geometry = |id| layout.at_path(&path_to(&scene, id)).unwrap().bounds;
            let direction = if rtl {
                LayoutDirection::RightToLeft
            } else {
                LayoutDirection::LeftToRight
            };
            assert_eq!(layout.layout_direction, direction);
            assert_eq!(geometry("first").x, if rtl { 147.0 } else { 29.0 });
            assert_eq!(geometry("item").x, if rtl { 317.0 } else { 251.0 });
            assert_eq!(geometry("toggle-direction").x, 18.0);
            assert!(geometry("physical-first").x < geometry("physical-second").x);
            assert_eq!(geometry("col-zero").x > geometry("col-one").x, rtl);
            assert_eq!(geometry("flow-one").x > geometry("flow-two").x, rtl);
            assert!(geometry("flow-three").y > geometry("flow-one").y);
            assert_eq!(geometry("flex-one").x < geometry("flex-two").x, rtl);

            let path = path_to(&scene, "grid");
            let grid = layout.at_path(&path).unwrap();
            let x = |layout: &LayoutNode, slot| -> Rect { layout.child_at(slot).unwrap().bounds };
            assert_eq!(x(grid, 0).x > x(grid, 1).x, rtl);
            let mut input = Interaction::default();
            let target = input.accessibility_target(&scene, &layout, &path).unwrap();
            input.accessibility_focus(target);
            let arrow = if rtl {
                NavigationKey::Left
            } else {
                NavigationKey::Right
            };
            let next = input.list_key(&scene, &layout, arrow).unwrap();
            assert_eq!(next.action, ControlAction::Select(1));

            if rtl {
                assert!(ui.dispatch("toggle-direction", "clicked"));
            }
        }

        let mut driver = UiDriver::new(ui, FixedText, size);
        driver.click("first");
        assert_eq!(presses(driver.component()), 1);
        driver.click("toggle-direction");
        driver.click("first");
        assert_eq!(presses(driver.component()), 2);
    }

    exercise(layout_ui::LayoutDirectionDemo::new(), |ui| ui.get_presses());
    exercise(interpret_layout_fixture("LayoutDirectionDemo"), |ui| {
        let Value::Int(presses) = ui.get("presses").unwrap() else {
            panic!("expected click count");
        };
        assert_eq!(ui.take_error(), None);
        presses
    });
}

#[test]
fn mirrored_tabs_and_swipes_preserve_logical_selection_in_both_backends() {
    use crate::ui_driver::UiDriver;
    use std::time::{Duration, Instant};
    use xrack_layout::{NavigationKey, Point, ScrollGestureKind, Size};
    use xrack_runtime::{ControlAction, Orientation};

    fn exercise<C: Component>(
        ui: C,
        state: impl Fn(&C) -> (i64, i64),
        select_page: impl Fn(&mut C, i64),
    ) {
        let size = Size::new(624.0, 264.0);
        let mut driver = UiDriver::new(ui, FixedText, size);
        let forward = NavigationKey::Left;
        for control in ["flip", "turn", "first-tab"] {
            driver.tab();
            assert_eq!(driver.focused(), Some(control));
        }
        assert!(driver.navigate(forward));
        assert_eq!(state(driver.component()), (3, 0));
        assert!(driver.can_hit("records-tab"));
        assert!(driver.navigate(NavigationKey::End));
        assert_eq!(state(driver.component()), (5, 0));
        assert!(driver.can_hit("last-tab"));
        assert!(driver.navigate(NavigationKey::Home));
        assert_eq!(state(driver.component()), (0, 0));
        assert!(driver.can_hit("first-tab"));

        let (scene, frame) = prepare_list(driver.component(), driver.input(), size);
        let bar = frame.at_path(&[2]).unwrap();
        let scroll = bar.scroll_on(Orientation::Horizontal).unwrap();
        assert_eq!(scroll.offset, scroll.max_offset);
        let scrollbar = bar
            .scroll_bars(scene.at_path(&[2]).unwrap())
            .next()
            .unwrap();
        assert!(
            (scrollbar.thumb.x + scrollbar.thumb.width - scrollbar.track.x - scrollbar.track.width)
                .abs()
                < 0.01
        );
        assert!(driver.scroll("tabs", Point { x: -50.0, y: 0.0 }));
        let (scene, frame) = prepare_list(driver.component(), driver.input(), size);
        let bar = frame.at_path(&[2]).unwrap();
        assert_eq!(
            bar.scroll_on(Orientation::Horizontal).unwrap().offset,
            scroll.max_offset - 50.0
        );
        assert_eq!(state(driver.component()), (0, 0));
        assert!(!scene.at_path(&[3, 0]).unwrap().children.is_empty());

        driver.update(|ui| select_page(ui, 5));
        assert!(driver.can_hit("last-tab"));
        driver.click("history-tab");
        assert_eq!(state(driver.component()), (4, 0));

        // The same pages are reached by their physical arrow or touch direction.
        driver.update(|ui| select_page(ui, 0));
        driver.tab();
        assert_eq!(driver.focused(), Some("workspace"));
        let (scene, frame) = prepare_list(driver.component(), driver.input(), size);
        let mut input = driver.input().clone();
        let key = input.swipe_key(&scene, &frame, forward).unwrap();
        assert_eq!(key.action, ControlAction::Select(3));
        let now = Instant::now();
        let start = Point { x: 100.0, y: 175.0 };
        let end = Point { x: 200.0, y: 175.0 };
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        input.move_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(60));
        let swipe = input
            .end_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(120))
            .control
            .unwrap();
        assert_eq!(swipe, key);
        driver.update(|ui| assert!(ui.control_at(&scene, &swipe.path, swipe.action)));
        assert_eq!(state(driver.component()), (3, 0));

        driver.tab();
        assert_eq!(driver.focused(), Some("general"));
        assert!(driver.navigate(forward));
        assert_eq!(state(driver.component()), (3, 1));
        driver.click("turn");
        let (_, frame) = prepare_list(driver.component(), driver.input(), size);
        let widget = frame.at_path(&[4]).unwrap();
        let page = widget.child_at(1).unwrap();
        assert!(page.tab_header.unwrap().x > page.bounds.x);
        driver.click("flip");
        let (_, frame) = prepare_list(driver.component(), driver.input(), size);
        let widget = frame.at_path(&[4]).unwrap();
        let page = widget.child_at(1).unwrap();
        assert!(page.tab_header.unwrap().x < page.bounds.x);
        assert_eq!(state(driver.component()), (3, 1));
    }

    exercise(
        navigation_ui::DirectionalTabsDemo::new(),
        |ui| (ui.get_page(), ui.get_detail()),
        |ui, page| ui.set_page(page),
    );
    exercise(
        interpret_navigation_fixture("DirectionalTabsDemo"),
        |ui| {
            let integer = |name| {
                let Value::Int(value) = ui.get(name).unwrap() else {
                    panic!("expected tab index {name}");
                };
                value
            };
            assert_eq!(ui.take_error(), None);
            (integer("page"), integer("detail"))
        },
        |ui, page| ui.set("page", page.into()).unwrap(),
    );
}

#[test]
fn menu_bar_and_cascades_follow_the_layout_direction_in_both_backends() {
    use crate::ui_driver::UiDriver;
    use xrack_layout::{MenuKey, Size};
    use xrack_runtime::LayoutDirection;

    fn exercise<C: Component>(mut ui: C, rtl: bool) {
        if rtl {
            assert!(ui.dispatch("direction", "clicked"));
        }
        let size = Size::new(620.0, 366.0);
        let mut driver = UiDriver::new(ui, FixedText, size);
        let (next, back) = if rtl {
            (MenuKey::Left, MenuKey::Right)
        } else {
            (MenuKey::Right, MenuKey::Left)
        };
        let (_, frame) = prepare_list(driver.component(), driver.input(), size);
        let bar = frame.at_path(&[0, 0]).unwrap();
        let file = bar.child_at(0).unwrap().bounds;
        let view = bar.child_at(1).unwrap().bounds;
        assert_eq!(file.x > view.x, rtl);
        driver.tab();
        assert_eq!(driver.focused(), Some("file-menu"));
        driver.menu_key(next);
        assert_eq!(driver.focused(), Some("view-menu"));
        driver.menu_key(back);
        assert_eq!(driver.focused(), Some("file-menu"));
        driver.menu_key(MenuKey::Down);

        let panel = &driver.menus()[0];
        assert_eq!(panel.layout_direction == LayoutDirection::RightToLeft, rtl);
        if rtl {
            assert_eq!(panel.bounds.x + panel.bounds.width, file.x + file.width);
        } else {
            assert_eq!(panel.bounds.x, file.x);
        }
        driver.menu_key(MenuKey::Down);
        driver.menu_key(next);
        let panels = driver.menus();
        assert_eq!(panels.len(), 2);
        if rtl {
            assert_eq!(
                panels[1].bounds.x + panels[1].bounds.width,
                panels[0].bounds.x
            );
        } else {
            assert_eq!(
                panels[1].bounds.x,
                panels[0].bounds.x + panels[0].bounds.width
            );
        }
        driver.menu_key(back);
        assert_eq!(driver.menus().len(), 1);
        driver.click_menu_row("Export as");
        assert!(driver.click_menu_row("Image"));
        assert_eq!(driver.node("status").text("text"), Some("Image exported"));
        assert!(driver.menus().is_empty());

        let (_, frame) = prepare_list(driver.component(), driver.input(), size);
        let workspace = frame.at_path(&[0, 1]).unwrap().bounds;
        driver.tab();
        driver.tab();
        assert_eq!(driver.focused(), Some("workspace"));
        assert!(driver.keyboard_context_menu());
        let keyboard_panel = driver.menus()[0].bounds;
        if rtl {
            assert_eq!(
                keyboard_panel.x + keyboard_panel.width,
                workspace.x + workspace.width
            );
        } else {
            assert_eq!(keyboard_panel.x, workspace.x);
        }
        driver.menu_key(MenuKey::Escape);
        assert!(driver.context_menu("workspace"));
        let panel = &driver.menus()[0];
        assert_eq!(panel.layout_direction == LayoutDirection::RightToLeft, rtl);
        let point = workspace.x + workspace.width * 0.5;
        assert_eq!(
            if rtl {
                panel.bounds.x + panel.bounds.width
            } else {
                panel.bounds.x
            },
            point
        );
        assert!(driver.click_menu_row("Refresh"));
        assert_eq!(
            driver.node("status").text("text"),
            Some("Workspace refreshed")
        );
    }

    for rtl in [false, true] {
        exercise(menu_ui::MenuDemo::new(), rtl);
        exercise(interpret_menu_fixture("MenuDemo"), rtl);
    }
}

#[test]
fn rtl_calendars_share_geometry_and_date_actions_in_both_backends() {
    use crate::ui_driver::UiDriver;
    use xrack_layout::{
        CalendarGeometry, Interaction, LayoutNode, NavigationKey, Point, Rect, Size,
    };
    use xrack_runtime::{CalendarAction, ControlAction, Date};

    fn calendar(scene: &Node, frame: &LayoutNode, path: &[usize]) -> CalendarGeometry {
        CalendarGeometry::for_layout(scene.at_path(path).unwrap(), frame.at_path(path).unwrap())
    }

    fn click(
        ui: &mut impl Component,
        input: &mut Interaction,
        scene: &Node,
        frame: &LayoutNode,
        rect: Rect,
        expected: CalendarAction,
    ) {
        let point = Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        };
        input.pointer_move(scene, frame, point);
        input.pointer_press_in_scene(scene, frame);
        let selected = input.control_part_release(scene, frame).unwrap();
        assert_eq!(selected.action, ControlAction::Calendar(expected));
        assert!(ui.control_at(scene, &selected.path, selected.action));
    }

    fn exercise<C: Component>(mut ui: C, state: impl Fn(&C) -> ([Date; 3], i64), rtl: bool) {
        if !rtl {
            assert!(ui.dispatch("flip", "clicked"));
        }
        let size = Size::new(724.0, 362.0);
        let mut input = Interaction::default();
        let inline = [1, 0];
        let header = [1, 1, 0, 1];
        let weeks = [1, 1, 1, 0];
        let grid = [1, 1, 1, 1];
        let (scene, frame) = prepare_list(&ui, &input, size);
        let strip = frame.at_path(&header).unwrap().bounds;
        let week_column = frame.at_path(&weeks).unwrap().bounds;
        let grid_item = frame.at_path(&grid).unwrap();
        assert_eq!(
            (strip.x, strip.width),
            (grid_item.bounds.x, grid_item.bounds.width)
        );
        assert_eq!(
            (week_column.y, week_column.height),
            (grid_item.bounds.y, grid_item.bounds.height)
        );
        assert_eq!(week_column.x > grid_item.bounds.x, rtl);
        assert_eq!(
            calendar(&scene, &frame, &weeks)
                .weeks()
                .map(|week| (week.year, week.number))
                .next(),
            Some((2020, 53))
        );
        let weekday = calendar(&scene, &frame, &header);
        let (sunday, name) = weekday
            .weekdays(scene.at_path(&header).unwrap())
            .next()
            .unwrap();
        let dates = calendar(&scene, &frame, &grid);
        let first = dates.days().next().unwrap();
        assert_eq!(name, "Sun");
        assert_eq!(sunday.x, first.bounds.x);
        assert_eq!(
            first.bounds.x > grid_item.bounds.x + grid_item.bounds.width * 0.5,
            rtl
        );
        for day in dates.days() {
            assert_eq!(
                grid_item.at_path(&[0, day.slot]).unwrap().bounds,
                day.bounds
            );
        }

        let next = if rtl {
            NavigationKey::Left
        } else {
            NavigationKey::Right
        };
        let target = input.accessibility_target(&scene, &frame, &inline).unwrap();
        input.accessibility_focus(target);
        let day = input.focused_item_key(&scene, &frame, next).unwrap();
        let leap_day = Date::new(2024, 2, 29).unwrap();
        assert_eq!(
            day.action,
            ControlAction::Calendar(CalendarAction::Select(leap_day))
        );
        assert!(ui.control_at(&scene, &day.path, day.action));
        assert_eq!(state(&ui).0[0], leap_day);

        let (scene, frame) = prepare_list(&ui, &input, size);
        let [previous, next_month] = calendar(&scene, &frame, &inline).navigation();
        assert_eq!(previous.0.x > next_month.0.x, rtl);
        click(
            &mut ui,
            &mut input,
            &scene,
            &frame,
            previous.0,
            CalendarAction::Browse(Date::new(2024, 1, 1).unwrap()),
        );
        assert_eq!(state(&ui).0[0], leap_day);

        let (scene, frame) = prepare_list(&ui, &input, size);
        let adjacent = Date::new(2020, 12, 28).unwrap();
        let day = CalendarAction::Activate(adjacent);
        let rect = calendar(&scene, &frame, &grid).action_bounds(day).unwrap();
        click(&mut ui, &mut input, &scene, &frame, rect, day);
        assert_eq!(
            state(&ui),
            ([leap_day, adjacent, Date::new(2021, 1, 1).unwrap()], 1)
        );

        let mut driver = UiDriver::new(ui, FixedText, size);
        driver.click("open-picker");
        let mut input = driver.input().clone();
        let (scene, frame) = prepare_list(driver.component(), &input, size);
        let popup = [1, 3, 0];
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&popup));
        let [previous, following] = calendar(&scene, &frame, &popup).navigation();
        assert_eq!(previous.0.x > following.0.x, rtl);
        let change = input.focused_item_key(&scene, &frame, next).unwrap();
        driver.update(|ui| assert!(ui.control_at(&scene, &change.path, change.action)));
        assert_eq!(state(driver.component()).0[0], leap_day);
        driver.click_at_path(&[1, 3, 1, 1]);
        assert_eq!(
            state(driver.component()).0[0],
            Date::new(2024, 3, 1).unwrap()
        );
    }

    for rtl in [true, false] {
        exercise(
            controls_ui::DirectionalCalendarDemo::new(),
            |ui| {
                (
                    [ui.get_selected(), ui.get_grid_date(), ui.get_grid_month()],
                    ui.get_activations(),
                )
            },
            rtl,
        );
        exercise(
            interpret_controls_fixture("DirectionalCalendarDemo"),
            |ui| {
                let dates = ["selected", "grid-date", "grid-month"].map(|name| {
                    let Value::Date(value) = ui.get(name).unwrap() else {
                        panic!("expected {name}");
                    };
                    value
                });
                let Value::Int(activations) = ui.get("activations").unwrap() else {
                    panic!("expected activations");
                };
                assert_eq!(ui.take_error(), None);
                (dates, activations)
            },
            rtl,
        );
    }
}

#[test]
fn tab_focus_reveals_nested_scroll_views_and_writes_both_linked_axes() {
    use xrack_layout::Size;
    use xrack_runtime::Length;

    fn exercise<C: Component>(ui: C, offsets: impl Fn(&C) -> [Length; 4]) {
        let mut driver = ui_driver::UiDriver::new(ui, FixedText, Size::new(380.0, 224.0));
        for target in ["jump", "first-field", "last-field"] {
            driver.tab();
            assert_eq!(driver.focused(), Some(target));
        }
        assert_eq!(
            offsets(driver.component()),
            [Length(-60.0), Length(-190.0), Length(-60.0), Length(-94.0)]
        );
        driver.tab();
        assert_eq!(driver.focused(), Some("after"));
        driver.tab_with_direction(true);
        assert_eq!(driver.focused(), Some("last-field"));
        driver.tab_with_direction(true);
        assert_eq!(driver.focused(), Some("first-field"));
        assert_eq!(
            offsets(driver.component()),
            [Length(-12.0), Length(-10.0), Length(-60.0), Length(-94.0)]
        );
    }
    exercise(list_ui::ScrollFocusDemo::new(), |ui| {
        [
            ui.get_outer_x(),
            ui.get_outer_y(),
            ui.get_inner_x(),
            ui.get_inner_y(),
        ]
    });
    exercise(interpret_list_fixture("ScrollFocusDemo"), |ui| {
        ["outer-x", "outer-y", "inner-x", "inner-y"].map(|property| {
            let Value::Length(value) = ui.get(property).unwrap() else {
                panic!("expected length");
            };
            value
        })
    });
}

#[test]
fn native_item_range_actions_use_the_live_instance_and_clamp_before_dispatch() {
    use xrack_runtime::{
        CustomItem, CustomItemContext, CustomItemData, CustomItemEvent, CustomItemRole,
        CustomItemUpdate, EventResult, RangeAction, SliderRange, register_custom_item_factory,
    };

    struct Volume(f64);
    impl CustomItem for Volume {
        fn role(&self, _: CustomItemData<'_>) -> CustomItemRole {
            CustomItemRole::Slider(SliderRange::linear(1.0, 5.0, self.0, 0.5))
        }
        fn event_mut(
            &mut self,
            cx: CustomItemContext<'_>,
            event: CustomItemEvent<'_>,
        ) -> EventResult {
            let CustomItemEvent::SetValue(next) = event else {
                return EventResult::Reject;
            };
            self.0 = next;
            cx.request_update(CustomItemUpdate::Paint);
            EventResult::Accept
        }
    }
    let _registration = register_custom_item_factory("level-meter", || Volume(2.0)).unwrap();
    fn exercise<C: Component>(ui: &mut ui_driver::UiDriver<C>) {
        let path = ui.path("meter");
        let scene = ui.scene().clone();
        let adjust = |ui: &mut ui_driver::UiDriver<C>, action| {
            ui.batch(|batch| batch.update(|c| c.adjust_range_at(&scene, &path, action)))
        };
        assert_eq!(ui.node("meter").custom_range().unwrap().value(), 2.0);
        assert!(adjust(ui, RangeAction::Increase));
        assert_eq!(ui.node("meter").custom_range().unwrap().value(), 2.5);
        assert!(adjust(ui, RangeAction::SetValue(18.0)));
        assert_eq!(ui.node("meter").custom_range().unwrap().value(), 5.0);
        assert!(!adjust(ui, RangeAction::Increase));
        assert!(!adjust(ui, RangeAction::SetValue(f64::NAN)));
        let mut disabled = scene.clone();
        disabled.write_input("enabled", false);
        assert!(!ui.batch(|batch| batch.update(|c| c.adjust_range_at(
            &disabled,
            &path,
            RangeAction::Decrease
        ))));
        assert!(adjust(ui, RangeAction::Decrease));
        assert_eq!(ui.node("meter").custom_range().unwrap().value(), 4.5);
    }
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/layout/layout.xr"),
        "layout.xr",
        Default::default(),
    )
    .unwrap();
    let size = xrack_layout::Size::new(280.0, 170.0);
    let mut aot = ui_driver::UiDriver::headless(layout_ui::NativeControlDemo::new(), size);
    let mut interpreted = ui_driver::UiDriver::headless(
        Program::from_module(&preview.module)
            .unwrap()
            .create("NativeControlDemo")
            .unwrap(),
        size,
    );
    exercise(&mut aot);
    exercise(&mut interpreted);
}
