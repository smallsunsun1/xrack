use crate::*;

#[test]
fn controlled_properties_share_rendered_defaults_aliases_and_editor_state() {
    use xrack_runtime::{CheckState, ControlAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ControlStorageParity")
        .unwrap();
    let mut generated = expressions_ui::ControlStorageParity::new();
    let compare = |actual: &Instance, generated: &expressions_ui::ControlStorageParity| {
        assert_eq!(actual.get("level"), Ok(generated.get_level().into()));
        assert_eq!(actual.get("amount"), Ok(generated.get_amount().into()));
        assert_same_scene(&actual.try_render().unwrap(), &generated.render());
    };
    compare(&actual, &generated);
    assert_eq!(actual.get("level"), Ok(4.5.into()));
    assert_eq!(actual.get("amount"), Ok(6.into()));
    assert_eq!(
        actual.render_shared().children[2]
            .properties
            .get("check-state"),
        Some(xrack_runtime::PropertyRef::CheckState(
            &CheckState::Unchecked
        ))
    );
    assert_eq!(actual.render_shared().children[3].text("edit-text"), None);

    actual.set("level", 12.0.into()).unwrap();
    generated.set_level(12.0);
    actual.set("minimum-value", 8.5.into()).unwrap();
    generated.set_minimum_value(8.5);
    compare(&actual, &generated);
    assert_eq!(actual.get("level"), Ok(12.0.into()));
    actual.reset("level").unwrap();
    generated.reset_level();
    compare(&actual, &generated);
    assert_eq!(actual.get("level"), Ok(8.5.into()));

    assert!(actual.dispatch("check", "clicked"));
    assert!(generated.dispatch("check", "clicked"));
    assert_eq!(
        actual.get("last-state"),
        Ok(Value::CheckState(CheckState::PartiallyChecked))
    );
    assert!(actual.edit_at(&actual.render_shared(), &[3], "draft".into()));
    assert!(generated.edit_at(&generated.render(), &[3], "draft".into()));
    compare(&actual, &generated);
    assert!(actual.control_at(&actual.render_shared(), &[3], ControlAction::Select(1)));
    assert!(generated.control_at(&generated.render(), &[3], ControlAction::Select(1)));
    compare(&actual, &generated);
    assert_eq!(actual.render_shared().children[3].text("edit-text"), None);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn scoped_keyboard_capture_bubble_and_release_match_compiled_handlers() {
    use layout_ui::ScopedKeysDemo;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{EventResult, KeyEvent, KeyModifiers, KeyPhase};

    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ScopedKeysDemo")
        .unwrap();
    let mut expected = ScopedKeysDemo::new();

    fn exercise(ui: &mut impl Component) -> Vec<Option<EventResult>> {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(512.0, 254.0));
        input.focus_next(&scene, &layout, false);
        let route = input.key_route(&scene, &layout).unwrap();
        let key = |key: &str, text: &str| KeyEvent {
            key: key.into(),
            text: text.into(),
            ..Default::default()
        };
        [
            (KeyPhase::CapturePressed, key("x", "x")),
            (KeyPhase::CaptureReleased, key("x", "")),
            (KeyPhase::CapturePressed, key("F2", "")),
            (KeyPhase::Pressed, key("F2", "")),
            (KeyPhase::Released, key("F2", "")),
            (
                KeyPhase::CapturePressed,
                KeyEvent {
                    modifiers: KeyModifiers {
                        primary: true,
                        ..Default::default()
                    },
                    ..key("k", "")
                },
            ),
        ]
        .into_iter()
        .map(|(phase, event)| route.dispatch(ui, &scene, &layout, phase, &event))
        .collect()
    }

    let actual_events = exercise(&mut actual);
    assert_eq!(actual_events, exercise(&mut expected));
    assert_eq!(
        actual_events
            .iter()
            .filter(|event| **event == Some(EventResult::Accept))
            .count(),
        5
    );
    assert_eq!(
        actual.get("trace").unwrap(),
        Value::String(expected.get_trace())
    );
    assert_eq!(actual.get("accepted-releases").unwrap(), Value::Int(1));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn interpreted_text_commands_use_the_same_selection_and_undo_history() {
    use form_ui::EditorCommandsDemo;
    use std::time::Instant;
    use xrack_layout::{EditAction, EditSource, FocusObservers, Interaction, Size};
    use xrack_runtime::{FocusRequests, TextCommand};

    fn buttons(ui: &impl Component) -> [bool; 4] {
        let scene = ui.render_shared();
        ["undo-tool", "redo-tool", "cut-selection", "copy-selection"]
            .map(|id| scene.find(id).unwrap().boolean("enabled", true))
    }

    fn exercise<T: Component>(
        ui: &mut T,
        select: impl FnOnce(&mut T),
        undo: impl FnOnce(&mut T),
        paste: impl FnOnce(&mut T),
        lock: impl Fn(&mut T, bool),
        replace: impl FnOnce(&mut T),
    ) {
        let queue = FocusRequests::default();
        let _context = queue.enter();
        let mut input = Interaction::default();
        let mut observations = FocusObservers::default();
        let size = Size::new(620.0, 240.0);
        let (scene, layout) = prepare_list(ui, &input, size);
        assert_eq!(buttons(ui), [false; 4]);
        select(ui);
        input.apply_focus_requests(&scene, &layout, queue.drain());
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [false, false, true, true]);
        let target = input.focused.clone().unwrap();
        let original = scene.at_path(&target.path).unwrap().text("text").unwrap();
        assert_eq!(input.editor.as_ref().unwrap().selection(original), 0..9);
        paste(ui);
        let request = queue.drain().pop().unwrap();
        assert_eq!(
            input.apply_focus_request(&scene, &layout, request),
            Some(TextCommand::Paste)
        );
        assert!(input.edit_text(
            ui,
            &scene,
            EditAction::Insert("新："),
            EditSource::Atomic,
            Instant::now(),
        ));
        let (scene, layout) = prepare_list(ui, &input, size);
        assert_eq!(
            scene.at_path(&target.path).unwrap().text("text").unwrap(),
            "新：✎ Edit text here"
        );
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [true, false, false, false]);
        undo(ui);
        let request = queue.drain().pop().unwrap();
        assert_eq!(
            input.apply_focus_request(&scene, &layout, request),
            Some(TextCommand::Undo)
        );
        assert!(input.replay_text_edit(ui, &scene, false));
        let (scene, layout) = prepare_list(ui, &input, size);
        assert_eq!(
            scene.at_path(&target.path).unwrap().text("text").unwrap(),
            original
        );
        assert_eq!(input.editor.as_ref().unwrap().selection(original), 0..9);
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [false, true, true, true]);

        assert!(input.begin_text_composition(&scene, 42));
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [false; 4]);
        assert!(!input.replay_text_edit(ui, &scene, true));
        input.cancel_text_composition(Some(42));
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [false, true, true, true]);

        lock(ui, true);
        let (scene, layout) = prepare_list(ui, &input, size);
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [false, false, false, true]);
        assert!(!input.replay_text_edit(ui, &scene, true));
        lock(ui, false);
        let (scene, layout) = prepare_list(ui, &input, size);
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [false, true, true, true]);

        assert!(input.replay_text_edit(ui, &scene, true));
        let (scene, layout) = prepare_list(ui, &input, size);
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [true, false, false, false]);

        replace(ui);
        let (scene, layout) = prepare_list(ui, &input, size);
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(buttons(ui), [false; 4]);
        assert!(!input.replay_text_edit(ui, &scene, false));
    }

    let mut actual = interpret_form_fixture("EditorCommandsDemo");
    let mut expected = EditorCommandsDemo::new();
    exercise(
        &mut actual,
        |ui| {
            ui.invoke("select-prefix", &[]).unwrap();
        },
        |ui| {
            ui.invoke("undo-edit", &[]).unwrap();
        },
        |ui| {
            ui.invoke("paste-selected", &[]).unwrap();
        },
        |ui, locked| {
            ui.set("locked", locked.into()).unwrap();
        },
        |ui| {
            ui.set("document", "新文档".to_owned().into()).unwrap();
        },
    );
    exercise(
        &mut expected,
        EditorCommandsDemo::invoke_select_prefix,
        EditorCommandsDemo::invoke_undo_edit,
        EditorCommandsDemo::invoke_paste_selected,
        |ui, locked| ui.set_locked(locked),
        |ui| ui.set_document("新文档".into()),
    );
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn direct_integer_spin_actions_preserve_i64_and_emit_one_edit_in_both_backends() {
    use xrack_runtime::{ControlAction, SpinAction};
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("SpinOptionsParity")
        .unwrap();
    let mut generated = expressions_ui::SpinOptionsParity::new();
    generated.set_integer_limit(i64::MAX);
    actual.set("integer-limit", i64::MAX.into()).unwrap();
    let precise = 9_007_199_254_740_993_i64;
    for (step, value, edits) in [
        (SpinAction::Commit(precise), precise, 1_i64),
        (SpinAction::Commit(precise), precise, 1),
        (SpinAction::Increase, precise + 1, 2),
        (SpinAction::Commit(i64::MAX), i64::MAX, 3),
        (SpinAction::Increase, i64::MAX, 3),
    ] {
        let action = ControlAction::Spin(step);
        let old = actual.render_shared();
        let compiled = generated.render_shared();
        assert_eq!(
            actual.control_at(&old, &[0], action),
            generated.control_at(&compiled, &[0], action)
        );
        assert_eq!(actual.get("amount"), Ok(Value::Int(value)));
        assert_eq!(generated.get_amount(), value);
        assert_eq!(actual.get("edits"), Ok(Value::Int(edits)));
        assert_eq!(generated.get_edits(), edits);
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn spin_commits_reject_stale_limits_precision_and_editability() {
    use expressions_ui::SpinOptionsParity;
    use xrack_runtime::{ControlAction, SpinAction, SpinDecimal};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("SpinOptionsParity")
        .unwrap();
    let mut generated = SpinOptionsParity::new();
    let integer = [0];
    let decimal = [1];
    let draft = |original, value| {
        ControlAction::Spin(SpinAction::CommitDecimalIfCurrent {
            original: SpinDecimal::new(original),
            value: SpinDecimal::new(value).unwrap(),
        })
    };
    let integer_commit = ControlAction::Spin(SpinAction::CommitIfCurrent {
        original: 10,
        value: 75,
    });
    let decimal_commit = draft(10.0, 75.0);
    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    actual.set("integer-limit", 20_i64.into()).unwrap();
    actual.set("decimal-limit", 20.0.into()).unwrap();
    generated.set_integer_limit(20);
    generated.set_decimal_limit(20.0);
    for (ui, old_scene) in [
        (&mut actual as &mut dyn Component, &*scene),
        (&mut generated, &*compiled_scene),
    ] {
        assert!(!ui.control_at(old_scene, &integer, integer_commit));
        assert!(!ui.control_at(old_scene, &decimal, decimal_commit));
        let current = ui.render_shared();
        assert!(ui.control_at(&current, &integer, integer_commit));
        assert!(ui.control_at(&current, &decimal, decimal_commit));
    }
    assert_eq!(actual.get("amount"), Ok(20_i64.into()));
    assert_eq!(generated.get_amount(), 20);
    assert_eq!(actual.get("level"), Ok(20.0.into()));
    assert_eq!(generated.get_level(), 20.0);

    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    actual.set("precision", 1_i64.into()).unwrap();
    generated.set_precision(1);
    let commit = draft(20.0, 12.345);
    for (ui, old_scene) in [
        (&mut actual as &mut dyn Component, &*scene),
        (&mut generated, &*compiled_scene),
    ] {
        assert!(!ui.control_at(old_scene, &decimal, commit));
        assert!(ui.control_at(&ui.render_shared(), &decimal, commit));
    }
    assert_eq!(actual.get("level"), Ok(12.3.into()));
    assert_eq!(generated.get_level(), 12.3);

    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    actual.set("unlocked", false.into()).unwrap();
    generated.set_unlocked(false);
    let step = ControlAction::Spin(SpinAction::Decrease);
    for (ui, old_scene) in [
        (&mut actual as &mut dyn Component, &*scene),
        (&mut generated, &*compiled_scene),
    ] {
        assert!(!ui.control_at(old_scene, &integer, step));
        assert!(!ui.control_at(old_scene, &decimal, step));
    }
    assert_eq!(actual.get("edits"), Ok(3_i64.into()));
    assert_eq!(generated.get_edits(), 3);
    assert_same_scene(&actual.render_shared(), &generated.render_shared());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn search_edit_reuses_the_rendered_live_binding() {
    use std::{cell::Cell, rc::Rc};

    let (mut actual, mut expected) = search_input_fixture();
    let actual_reads = Rc::new(Cell::new(0));
    let expected_reads = Rc::new(Cell::new(0));
    actual
        .on("live-search", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                let count = reads.get();
                reads.set(count + 1);
                Ok(Some((count == 0).into()))
            })
        })
        .unwrap();
    expected.on_live_search({
        let reads = expected_reads.clone();
        move || {
            let count = reads.get();
            reads.set(count + 1);
            count == 0
        }
    });
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    assert!(actual.edit_at(&actual_scene, &[0], "b".into()));
    assert!(expected.edit_at(&expected_scene, &[0], "b".into()));
    assert_eq!(actual_reads.get(), 1);
    assert_eq!(expected_reads.get(), 1);
    assert_eq!(
        actual.get("events"),
        Ok(Value::String("edit:b;search:b;".into()))
    );
    assert_eq!(expected.get_events(), "edit:b;search:b;");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn live_search_dispatches_edits_and_suggestions_once_in_both_modes() {
    use async_ui::AsyncDemo;
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/async_demo/async.xr"),
        "async.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("AsyncDemo")
        .unwrap();
    let mut expected = AsyncDemo::new();
    let actual_events = Rc::new(RefCell::new(Vec::new()));
    let expected_events = Rc::new(RefCell::new(Vec::new()));
    let events = actual_events.clone();
    actual
        .on(
            "search",
            Rc::new(move |args| {
                let [Value::String(query)] = args else {
                    return Err("expected search text".into());
                };
                events.borrow_mut().push(query.clone());
                Ok(None)
            }),
        )
        .unwrap();
    let events = expected_events.clone();
    expected.on_search(move |query| events.borrow_mut().push(query));
    let field = [0, 1, 0];
    assert!(actual.edit_at(&actual.render(), &field, "cloud".into()));
    assert!(expected.edit_at(&expected.render(), &field, "cloud".into()));
    assert!(!actual.edit_at(&actual.render(), &field, "cloud".into()));
    actual
        .set("suggestions", Value::StringList(vec!["cloud files".into()]))
        .unwrap();
    expected.set_suggestions(vec!["cloud files".into()]);
    assert!(!actual.control_at(&actual.render(), &field, ControlAction::Select(0)));
    actual
        .set("result-query", Value::String("cloud".into()))
        .unwrap();
    expected.set_result_query("cloud".into());
    assert!(actual.control_at(&actual.render(), &field, ControlAction::Select(0)));
    assert!(expected.control_at(&expected.render(), &field, ControlAction::Select(0)));
    assert!(actual.control_at(&actual.render(), &field, ControlAction::ClearSearch));
    assert!(expected.control_at(&expected.render(), &field, ControlAction::ClearSearch));
    assert_eq!(*actual_events.borrow(), ["cloud", "cloud files", ""]);
    assert_eq!(*actual_events.borrow(), *expected_events.borrow());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn single_line_editor_validation_and_untyped_callbacks_match_compiled_mode() {
    use form_ui::{PasswordDemo, ValidationDemo};

    let mut actual = interpret_form_fixture("ValidationDemo");
    let mut expected = ValidationDemo::new();
    for (path, value, accepted) in [
        ([1], "12x", false),
        ([1], "12345", false),
        ([1], "0123", true),
        ([2], "1.25", false),
        ([2], "1,25", true),
        ([2], "1,25", false),
    ] {
        assert_eq!(
            actual.edit_at(&actual.render(), &path, value.into()),
            accepted
        );
        assert_eq!(
            expected.edit_at(&expected.render(), &path, value.into()),
            accepted
        );
        assert_same_scene(&actual.render(), &expected.render());
    }
    assert_eq!(actual.get("amount-edits").unwrap(), Value::Int(1));
    assert!(actual.dispatch_at(&actual.render(), &[2], "accepted"));
    assert!(expected.dispatch_at(&expected.render(), &[2], "accepted"));
    assert_eq!(
        actual.get("submitted-amount").unwrap(),
        Value::String("1,25".into())
    );
    assert!(actual.edit_at(&actual.render(), &[2], "-,".into()));
    assert!(expected.edit_at(&expected.render(), &[2], "-,".into()));
    assert!(!actual.dispatch_at(&actual.render(), &[2], "accepted"));
    assert!(!expected.dispatch_at(&expected.render(), &[2], "accepted"));

    let mut actual = interpret_form_fixture("PasswordDemo");
    let mut expected = PasswordDemo::new();
    assert!(actual.edit_at(&actual.render(), &[1], "秘密".into()));
    assert!(expected.edit_at(&expected.render(), &[1], "秘密".into()));
    assert!(actual.render().at_path(&[1]).unwrap().password_masked());
    assert!(actual.dispatch_at(&actual.render(), &[2], "clicked"));
    assert!(expected.dispatch_at(&expected.render(), &[2], "clicked"));
    assert!(!actual.render().at_path(&[1]).unwrap().password_masked());
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn time_picker_wheels_and_popup_commit_preserve_hidden_seconds() {
    use controls_ui::TimeDemo;
    use xrack_runtime::{ControlAction, DialogRole, Time, Tumbler};

    let mut actual = interpret_controls_fixture("TimeDemo");
    let mut expected = TimeDemo::new();
    let pick = |ui: &mut dyn Component, path: &[usize], index| {
        let scene = ui.render();
        let action = Tumbler::from_node(scene.at_path(path).unwrap())
            .select(index)
            .unwrap();
        ui.control_at(&scene, path, action)
    };
    assert_same_scene(&actual.render(), &expected.render());
    assert!(pick(&mut actual, &[1, 0], 0));
    assert!(pick(&mut expected, &[1, 0], 0));
    let stale = actual.render();
    let expected_stale = expected.render();
    actual.set("use-24", false.into()).unwrap();
    expected.set_use_24(false);
    let action = Tumbler::from_node(stale.at_path(&[1, 0]).unwrap())
        .select(1)
        .unwrap();
    assert!(!actual.control_at(&stale, &[1, 0], action));
    assert!(!expected.control_at(&expected_stale, &[1, 0], action));
    assert!(pick(&mut actual, &[1, 3], 1));
    assert!(pick(&mut expected, &[1, 3], 1));
    let noon = Time::new(12, 58, 41).unwrap();
    assert_eq!(actual.get("selected").unwrap(), Value::Time(noon));

    for role in [DialogRole::Reject, DialogRole::Accept] {
        actual.set("picker-open", true.into()).unwrap();
        expected.set_picker_open(true);
        assert!(pick(&mut actual, &[5, 0, 1], 7));
        assert!(pick(&mut expected, &[5, 0, 1], 7));
        assert_eq!(actual.get("selected").unwrap(), Value::Time(noon));
        assert_same_scene(&actual.render(), &expected.render());
        let action = ControlAction::Dialog(role);
        assert!(actual.control_at(&actual.render(), &[5], action));
        assert!(expected.control_at(&expected.render(), &[5], action));
    }
    assert_eq!(
        actual.get("selected").unwrap(),
        Value::Time(Time::new(12, 7, 41).unwrap())
    );
    assert_eq!(actual.get("accepted-minute").unwrap(), Value::Int(7));
    assert_eq!(actual.get("changes").unwrap(), Value::Int(2));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn time_picker_popup_accept_requires_the_visible_draft_but_cancel_only_requires_the_session() {
    use controls_ui::TimeDemo;
    use xrack_runtime::{ControlAction, DialogRole, Time, Tumbler};

    let mut interpreted = interpret_controls_fixture("TimeDemo");
    let mut generated = TimeDemo::new();
    let dialog = [5];
    let minute = [5, 0, 1];
    let hour = [5, 0, 0];
    let accept = ControlAction::Dialog(DialogRole::Accept);
    let cancel = ControlAction::Dialog(DialogRole::Reject);
    let select = |scene: &Node, path: &[usize], index| {
        Tumbler::from_node(scene.at_path(path).unwrap())
            .select(index)
            .unwrap()
    };
    for role in [DialogRole::Reject, DialogRole::Accept] {
        interpreted.set("picker-open", true.into()).unwrap();
        generated.set_picker_open(true);
        for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
            let old = ui.render_shared();
            assert!(ui.control_at(&old, &minute, select(&old, &minute, 7)));
            assert!(!ui.control_at(&old, &dialog, accept));

            // The minute edit does not invalidate the unchanged hour wheel.
            assert!(ui.control_at(&old, &hour, select(&old, &hour, 22)));
            if role == DialogRole::Reject {
                assert!(ui.control_at(&old, &dialog, cancel));
            } else {
                assert!(ui.control_at(&ui.render_shared(), &dialog, accept));
            }
        }
        let expected = if role == DialogRole::Reject {
            Time::new(23, 58, 41).unwrap()
        } else {
            Time::new(22, 7, 41).unwrap()
        };
        assert_eq!(interpreted.get("selected"), Ok(expected.into()));
        assert_eq!(generated.get_selected(), expected);
        assert_same_scene(&interpreted.render(), &generated.render());
    }
    assert_eq!(interpreted.get("cancels"), Ok(1_i64.into()));
    assert_eq!(generated.get_cancels(), 1);
    assert_eq!(interpreted.get("accepts"), Ok(1_i64.into()));
    assert_eq!(generated.get_accepts(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn time_picker_popup_rejects_accept_after_its_display_options_change() {
    use controls_ui::TimeDemo;
    use xrack_runtime::{ControlAction, DialogRole, Time, Tumbler};

    let mut interpreted = interpret_controls_fixture("TimeDemo");
    let mut generated = TimeDemo::new();
    let dialog = [5];
    let minute = [5, 0, 1];
    let accept = ControlAction::Dialog(DialogRole::Accept);
    let cancel = ControlAction::Dialog(DialogRole::Reject);
    interpreted.set("picker-open", true.into()).unwrap();
    generated.set_picker_open(true);

    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        let scene = ui.render_shared();
        let action = Tumbler::from_node(scene.at_path(&minute).unwrap())
            .select(7)
            .unwrap();
        assert!(ui.control_at(&scene, &minute, action));
    }

    let before_format = interpreted.render_shared();
    let compiled_before_format = generated.render_shared();
    interpreted.set("use-24", false.into()).unwrap();
    generated.set_use_24(false);
    assert_eq!(
        [
            interpreted.control_at(&before_format, &dialog, accept),
            generated.control_at(&compiled_before_format, &dialog, accept),
        ],
        [false, false]
    );

    let before_seconds = interpreted.render_shared();
    let compiled_before_seconds = generated.render_shared();
    interpreted.set("seconds", true.into()).unwrap();
    generated.set_seconds(true);
    assert!(!interpreted.control_at(&before_seconds, &dialog, accept));
    assert!(!generated.control_at(&compiled_before_seconds, &dialog, accept));
    assert_eq!(interpreted.get("picker-open"), Ok(true.into()));
    assert!(generated.get_picker_open());
    assert_eq!(interpreted.get("accepts"), Ok(0_i64.into()));
    assert_eq!(generated.get_accepts(), 0);

    assert!(interpreted.control_at(&interpreted.render_shared(), &dialog, accept));
    assert!(generated.control_at(&generated.render_shared(), &dialog, accept));
    let selected = Time::new(23, 7, 41).unwrap();
    assert_eq!(interpreted.get("selected"), Ok(selected.into()));
    assert_eq!(generated.get_selected(), selected);
    assert_eq!(interpreted.get("accepts"), Ok(1_i64.into()));
    assert_eq!(generated.get_accepts(), 1);

    interpreted.set("picker-open", true.into()).unwrap();
    generated.set_picker_open(true);
    let old = interpreted.render_shared();
    let compiled_old = generated.render_shared();
    interpreted.set("seconds", false.into()).unwrap();
    generated.set_seconds(false);
    assert!(interpreted.control_at(&old, &dialog, cancel));
    assert!(generated.control_at(&compiled_old, &dialog, cancel));
    assert_eq!(interpreted.get("cancels"), Ok(1_i64.into()));
    assert_eq!(generated.get_cancels(), 1);
    assert_same_scene(&interpreted.render(), &generated.render());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn static_tab_keyboard_close_checks_live_inheritance_and_reports_the_value() {
    use navigation_ui::StaticTabCloseFixture;
    use xrack_layout::{Interaction, Size};

    fn pending(ui: &impl Component) -> (std::rc::Rc<Node>, xrack_layout::ControlInput) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(360.0, 90.0));
        assert!(layout.at_path(&[0, 0]).unwrap().tab_close.is_none());
        let tab = input
            .accessibility_target(&scene, &layout, &[0, 1])
            .unwrap();
        input.focus_target(&scene, &layout, tab);
        let request = input.focused_tab_close(&scene, &layout).unwrap();
        (scene, request)
    }

    let mut actual = interpret_navigation_fixture("StaticTabCloseFixture");
    let mut generated = StaticTabCloseFixture::new();
    let (scene, request) = pending(&actual);
    let (other, expected) = pending(&generated);
    actual.set("close-enabled", false.into()).unwrap();
    generated.set_close_enabled(false);
    assert!(!actual.control_at(&scene, &request.path, request.action));
    assert!(!generated.control_at(&other, &expected.path, expected.action));
    actual.set("close-enabled", true.into()).unwrap();
    generated.set_close_enabled(true);
    let (scene, request) = pending(&actual);
    let (other, expected) = pending(&generated);
    assert!(actual.control_at(&scene, &request.path, request.action));
    assert!(generated.control_at(&other, &expected.path, expected.action));
    assert_eq!(actual.get("requested"), Ok(1_i64.into()));
    assert_eq!(generated.get_requested(), 1);
    assert_eq!(actual.get("requested-value"), Ok("notes".to_owned().into()));
    assert_eq!(generated.get_requested_value(), "notes");
    assert_eq!(
        xrack_runtime::group_index(&actual.render().children[0]),
        Some(0)
    );
    assert_eq!(
        xrack_runtime::group_index(&generated.render().children[0]),
        Some(0)
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn theme_updates_window_palette_without_changing_editor_state() {
    use controls_ui::ThemeDemo;
    use xrack_runtime::{Color, ColorScheme};

    let mut actual = interpret_controls_fixture("ThemeDemo");
    let mut expected = ThemeDemo::new();
    assert_same_scene(&actual.render(), &expected.render());
    assert!(actual.edit_at(&actual.render(), &[5], "用户草稿".into()));
    assert!(expected.edit_at(&expected.render(), &[5], "用户草稿".into()));
    for path in [[2], [3], [4], [9]] {
        assert!(actual.dispatch_at(&actual.render(), &path, "clicked"));
        assert!(expected.dispatch_at(&expected.render(), &path, "clicked"));
        assert_same_scene(&actual.render(), &expected.render());
    }
    assert_eq!(
        actual.get("scheme").unwrap(),
        Value::ColorScheme(ColorScheme::Dark)
    );
    assert_eq!(
        actual.get("accent").unwrap(),
        Value::Color(Color(0xf5a63bff))
    );
    assert_eq!(
        actual.get("draft").unwrap(),
        Value::String("用户草稿".into())
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn text_edits_recheck_live_constraints_and_parent_overlay() {
    use xrack_runtime::InputType;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RoutedEditorParity")
        .unwrap();
    let mut expected = expressions_ui::RoutedEditorParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let field = [0, 0];

    actual.set("locked", true.into()).unwrap();
    expected.set_locked(true);
    assert!(!actual.edit_at(&actual_scene, &field, "12".into()));
    assert!(!expected.edit_at(&expected_scene, &field, "12".into()));
    actual.set("locked", false.into()).unwrap();
    expected.set_locked(false);

    actual
        .set("mode", Value::InputType(InputType::Number))
        .unwrap();
    expected.set_mode(InputType::Number);
    assert!(!actual.edit_at(&actual_scene, &field, "ab".into()));
    assert!(!expected.edit_at(&expected_scene, &field, "ab".into()));
    actual.set("limit", 2_i64.into()).unwrap();
    expected.set_limit(2);
    assert!(!actual.edit_at(&actual_scene, &field, "123".into()));
    assert!(!expected.edit_at(&expected_scene, &field, "123".into()));
    assert!(actual.edit_at(&actual_scene, &field, "12".into()));
    assert!(expected.edit_at(&expected_scene, &field, "12".into()));

    actual.set("opened", false.into()).unwrap();
    expected.set_opened(false);
    assert!(!actual.edit_at(&actual_scene, &field, "23".into()));
    assert!(!expected.edit_at(&expected_scene, &field, "23".into()));
    assert_eq!(actual.get("value"), Ok(Value::String("12".into())));
    assert_eq!(expected.get_value(), "12");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn text_edit_conflicts_preserve_host_writes_and_skip_stale_callbacks() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TextEditConflictParity")
        .unwrap();
    let mut generated = expressions_ui::TextEditConflictParity::new();
    let shown = actual.render_shared();
    let compiled = generated.render_shared();
    actual.set("line", "external".to_owned().into()).unwrap();
    actual
        .set("paragraph", "external".to_owned().into())
        .unwrap();
    actual.set("query", "external".to_owned().into()).unwrap();
    generated.set_line("external".into());
    generated.set_paragraph("external".into());
    generated.set_query("external".into());

    let actual_reads = Rc::new(Cell::new(0));
    let generated_reads = Rc::new(Cell::new(0));
    actual
        .on("line-limit", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(40_i64.into()))
            })
        })
        .unwrap();
    generated.on_line_limit({
        let reads = generated_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            40
        }
    });
    for index in 0..3 {
        assert!(!actual.edit_at(&shown, &[index], "stale edit".into()));
        assert!(!generated.edit_at(&compiled, &[index], "stale edit".into()));
    }
    assert_eq!((actual_reads.get(), generated_reads.get()), (0, 0));
    assert_eq!(actual.get("edits"), Ok(0_i64.into()));
    assert_eq!(generated.get_edits(), 0);
    let shown = actual.render_shared();
    let compiled = generated.render_shared();
    assert_same_scene(&shown, &compiled);
    for index in 0..3 {
        assert_eq!(
            shown.at_path(&[index]).unwrap().text("text"),
            Some("external")
        );
    }

    actual
        .on("line-limit", {
            let owner = actual.as_weak();
            Rc::new(move |_| {
                owner
                    .upgrade()
                    .unwrap()
                    .set("line", "callback".to_owned().into())
                    .unwrap();
                Ok(Some(40_i64.into()))
            })
        })
        .unwrap();
    generated.on_line_limit({
        let owner = generated.as_weak();
        move || {
            owner.upgrade().unwrap().set_line("callback".into());
            40
        }
    });
    assert!(!actual.edit_at(&shown, &[0], "interrupted".into()));
    assert!(!generated.edit_at(&compiled, &[0], "interrupted".into()));
    assert_eq!(actual.get("line"), Ok("callback".to_owned().into()));
    assert_eq!(generated.get_line(), "callback");
    assert_eq!(actual.get("edits"), Ok(0_i64.into()));
    assert_eq!(generated.get_edits(), 0);

    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        for index in 0..3 {
            assert!(ui.edit_at(&ui.render_shared(), &[index], "fresh".into()));
        }
    }
    assert_eq!(actual.get("edits"), Ok(3_i64.into()));
    assert_eq!(generated.get_edits(), 3);
    assert_same_scene(&actual.render_shared(), &generated.render_shared());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn picker_editor_resolves_its_live_visibility_once_per_input() {
    use expressions_ui::PickerCancelBindingsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, RangeAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("PickerCancelBindingsParity")
        .unwrap();
    let mut generated = PickerCancelBindingsParity::new();
    let interpreted_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    let interpreted_visible = Rc::new(Cell::new(true));
    let generated_visible = Rc::new(Cell::new(true));
    interpreted
        .on("color-visible", {
            let calls = interpreted_calls.clone();
            let visible = interpreted_visible.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(visible.get().into()))
            })
        })
        .unwrap();
    generated.on_color_visible({
        let calls = generated_calls.clone();
        let visible = generated_visible.clone();
        move || {
            calls.set(calls.get() + 1);
            visible.get()
        }
    });

    for visible in [true, false] {
        for edit in 0..3 {
            interpreted_visible.set(true);
            generated_visible.set(true);
            let actual = interpreted.render_shared();
            let expected = generated.render_shared();
            // Route input from the visible scene even after its live state changes.
            interpreted_visible.set(visible);
            generated_visible.set(visible);
            interpreted_calls.set(0);
            generated_calls.set(0);
            let deliver = |ui: &mut dyn Component, scene: &Node| match edit {
                0 => ui.edit_at(scene, &[0, 0, 0, 0, 1], "#12AB349A".into()),
                1 => ui.adjust_range_at(scene, &[0, 0, 0, 1, 1], RangeAction::SetValue(32.0)),
                _ => ui.control_at(
                    scene,
                    &[0, 0, 0, 3, 2],
                    ControlAction::Spin(SpinAction::Step(2)),
                ),
            };
            assert_eq!(
                deliver(&mut generated, &expected),
                visible,
                "compiled edit {edit}"
            );
            assert_eq!(
                deliver(&mut interpreted, &actual),
                visible,
                "interpreted edit {edit}"
            );
            assert_eq!(generated_calls.get(), 1, "compiled edit {edit}");
            assert_eq!(interpreted_calls.get(), 1, "interpreted edit {edit}");
            assert_eq!(interpreted.take_error(), None);
        }
    }
}

#[test]
fn picker_editor_ignores_previous_session_before_reading_current_options() {
    use expressions_ui::PickerCancelBindingsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, RangeAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("PickerCancelBindingsParity")
        .unwrap();
    let mut compiled = PickerCancelBindingsParity::new();
    let old_actual = actual.render_shared();
    let old_compiled = compiled.render_shared();
    actual.set("color-open", false.into()).unwrap();
    compiled.set_color_open(false);
    assert!(actual.render_shared().children[0].children.is_empty());
    assert!(compiled.render_shared().children[0].children.is_empty());
    actual.set("color-open", true.into()).unwrap();
    compiled.set_color_open(true);
    let current_actual = actual.render_shared();
    let current_compiled = compiled.render_shared();
    let actual_reads = Rc::new(Cell::new(0));
    let compiled_reads = Rc::new(Cell::new(0));
    actual
        .on("color-alpha", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    compiled.on_color_alpha({
        let reads = compiled_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            true
        }
    });

    for (ui, old) in [
        (&mut actual as &mut dyn Component, &old_actual),
        (&mut compiled as &mut dyn Component, &old_compiled),
    ] {
        assert!(!ui.edit_at(old, &[0, 0, 0, 0, 1], "#12AB349A".into()));
        assert!(!ui.adjust_range_at(old, &[0, 0, 0, 1, 1], RangeAction::SetValue(32.0)));
        assert!(!ui.control_at(
            old,
            &[0, 0, 0, 3, 2],
            ControlAction::Spin(SpinAction::Step(2))
        ));
    }
    assert_eq!([actual_reads.get(), compiled_reads.get()], [0, 0]);
    assert_eq!(actual.take_error(), None);

    assert!(actual.edit_at(&current_actual, &[0, 0, 0, 0, 1], "#12AB349A".into()));
    assert!(compiled.edit_at(&current_compiled, &[0, 0, 0, 0, 1], "#12AB349A".into()));
    assert_eq!([actual_reads.get(), compiled_reads.get()], [1, 1]);
    assert_same_scene(&actual.render_shared(), &compiled.render_shared());
}

#[test]
fn time_picker_rejects_unrelated_actions_and_wrong_rows_before_reading_options() {
    use expressions_ui::PickerCancelBindingsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, Tumbler};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("PickerCancelBindingsParity")
        .unwrap();
    let mut compiled = PickerCancelBindingsParity::new();
    let frames = [interpreted.render_shared(), compiled.render_shared()];
    let reads = Rc::new(Cell::new(0));
    for name in ["time-format", "inline-time-format"] {
        let callback: xrack_interpreter::Callback = {
            let reads = reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(true.into()))
            })
        };
        interpreted.on(name, callback).unwrap();
    }
    let count_read = || {
        let reads = reads.clone();
        move || {
            reads.set(reads.get() + 1);
            true
        }
    };
    compiled.on_time_format(count_read());
    compiled.on_inline_time_format(count_read());
    for (ui, scene) in [&mut interpreted as &mut dyn Component, &mut compiled]
        .into_iter()
        .zip(frames)
    {
        for (hour, minute) in [(&[2, 0, 0][..], &[2, 0, 1][..]), (&[3, 0][..], &[3, 1][..])] {
            let pick = |path| {
                Tumbler::from_node(scene.at_path(path).unwrap())
                    .select(1)
                    .unwrap()
            };
            assert!(!ui.control_at(&scene, hour, ControlAction::Select(1)));
            assert!(!ui.control_at(&scene, hour, pick(minute)));
            assert_eq!(reads.replace(0), 0);
            assert!(ui.control_at(&scene, hour, pick(hour)));
            assert_eq!(reads.replace(0), 1);
        }
    }
    assert_eq!(interpreted.take_error(), None);
    assert_same_scene(&interpreted.render(), &compiled.render());
}

#[test]
fn picker_confirmation_preserves_a_draft_edited_while_reading_options() {
    use xrack_runtime::{Color, ColorPopupState, ControlAction, DialogRole, RoutedEvent};

    let popup = ColorPopupState::default();
    let render = || {
        let mut dialog = Node::new("Dialog", None);
        dialog.write_input("open", true);
        dialog.write_input("show-alpha", true);
        popup.populate_editor(&mut dialog, || Color(0x336699ff));
        dialog
    };
    let old = render();
    let text = old.at_path(&[0, 0, 0, 1]).unwrap();
    let accept = RoutedEvent::Control(ControlAction::Dialog(DialogRole::Accept));
    assert_eq!(
        accept.with_input(&old, &[], |route| {
            popup.finish_input(&old, DialogRole::Accept, route, || {
                assert!(popup.edit_hex(true, text, "#12AB349A".into()));
                true
            })
        }),
        Some(None)
    );
    let updated = render();
    assert_eq!(
        accept.with_input(&updated, &[], |route| {
            popup.finish_input(&updated, DialogRole::Accept, route, || true)
        }),
        Some(Some(Color(0x12ab349a)))
    );
}

#[test]
fn masked_edit_normalizes_paste_and_ime_and_keeps_validation_live_in_both_backends() {
    use form_ui::InputMaskDemo;
    use std::time::Instant;
    use xrack_layout::{EditAction, EditSource, Interaction, Size, TextPosition};

    fn drive(ui: &mut impl Component) {
        let size = Size::new(440.0, 320.0);
        let date = [0, 1];
        let device = [0, 3];
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(ui, &input, size);
        let target = input.accessibility_target(&scene, &frame, &date).unwrap();
        input.focus_target(&scene, &frame, target);
        let now = Instant::now();
        assert!(input.edit_text(
            ui,
            &scene,
            EditAction::Insert("2026"),
            EditSource::Keyboard,
            now
        ));
        let scene = ui.render_shared();
        assert_eq!(scene.at_path(&date).unwrap().text("text"), Some("2026"));
        assert!(!ui.dispatch_at(&scene, &date, "accepted"));
        assert!(input.edit_text(
            ui,
            &scene,
            EditAction::Insert("1117"),
            EditSource::Atomic,
            now
        ));
        let scene = ui.render_shared();
        assert_eq!(
            scene.at_path(&date).unwrap().text("text"),
            Some("2026-11-17")
        );

        let editor = input.editor.as_mut().unwrap();
        editor.place_caret(
            "2026-11-17",
            TextPosition {
                offset: 5,
                trailing: false,
            },
            false,
        );
        assert!(input.edit_text(ui, &scene, EditAction::Backspace, EditSource::Keyboard, now));
        let scene = ui.render_shared();
        assert_eq!(
            scene.at_path(&date).unwrap().text("text"),
            Some("2021-11-7")
        );
        assert!(!ui.dispatch_at(&scene, &date, "accepted"));
        assert!(input.replay_text_edit(ui, &scene, false));
        let (scene, frame) = prepare_list(ui, &input, size);
        assert_eq!(
            scene.at_path(&date).unwrap().text("text"),
            Some("2026-11-17")
        );
        assert_eq!(input.editor.as_ref().unwrap().caret("2026-11-17"), 5);
        assert!(!input.edit_text(ui, &scene, EditAction::Insert("!"), EditSource::Atomic, now));
        assert_eq!(input.editor.as_ref().unwrap().caret("2026-11-17"), 5);
        assert!(ui.dispatch_at(&scene, &date, "accepted"));
        assert!(!scene.find("send").unwrap().boolean("enabled", true));

        let target = input.accessibility_target(&scene, &frame, &device).unwrap();
        input.focus_target(&scene, &frame, target);
        input.sync_editor(&scene);
        assert!(input.begin_text_composition(&scene, 42));
        assert!(input.update_text_composition(&scene, 42, "e\u{301}中".into()));
        assert_eq!(
            ui.render_shared().at_path(&device).unwrap().text("text"),
            Some("")
        );
        assert_eq!(input.finish_text_composition(&scene, 42), (true, true));
        assert!(input.edit_text(
            ui,
            &scene,
            EditAction::Insert("e\u{301}中017"),
            EditSource::Atomic,
            now
        ));
        let scene = ui.render_shared();
        assert_eq!(
            scene.at_path(&device).unwrap().text("text"),
            Some("e\u{301}中-017")
        );
        assert!(scene.find("send").unwrap().boolean("enabled", false));
    }

    let mut interpreted = interpret_form_fixture("InputMaskDemo");
    let mut compiled = InputMaskDemo::new();
    drive(&mut interpreted);
    drive(&mut compiled);
    assert_eq!(compiled.get_submitted(), "2026-11-17");
    assert_eq!(
        interpreted.get("submitted"),
        Ok("2026-11-17".to_owned().into())
    );
    let stale = interpreted.render_shared();
    let previous = compiled.render_shared();
    interpreted
        .set("date-mask", "99/99/9999".to_owned().into())
        .unwrap();
    compiled.set_date_mask("99/99/9999".into());
    assert!(!interpreted.edit_at(&stale, &[0, 1], "2027-01-01".into()));
    assert!(!compiled.edit_at(&previous, &[0, 1], "2027-01-01".into()));
    assert!(!interpreted.dispatch_at(&stale, &[0, 1], "accepted"));
    assert!(!compiled.dispatch_at(&previous, &[0, 1], "accepted"));
    assert_eq!(interpreted.get("date-ready"), Ok(false.into()));
    assert!(!compiled.get_date_ready());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn editing_finished_reports_a_live_draft_once_per_effective_edit_in_both_backends() {
    use form_ui::EditingLifecycleDemo;
    use std::time::Instant;
    use xrack_layout::{EditAction, EditSource, FocusObservers, Interaction, Size};

    fn drive(ui: &mut impl Component) {
        let mut input = Interaction::default();
        let mut observers = FocusObservers::default();
        let now = Instant::now();
        let code = [0, 1];
        let note = [0, 2];
        let button = [0, 3];
        fn focus(
            ui: &mut impl Component,
            input: &mut Interaction,
            observers: &mut FocusObservers,
            path: &[usize],
        ) {
            let (scene, frame) = prepare_list(ui, input, Size::new(488.0, 386.0));
            let target = input.accessibility_target(&scene, &frame, path).unwrap();
            input.focus_target(&scene, &frame, target);
            for event in observers.sync(input, &scene, &frame, true) {
                event.apply(ui, &scene);
            }
        }

        let change = |ui: &mut _, input: &mut Interaction, text: &str| {
            let scene = Component::render_shared(ui);
            input.edit_text(
                ui,
                &scene,
                EditAction::ReplaceAll(text),
                EditSource::Atomic,
                now,
            )
        };

        focus(ui, &mut input, &mut observers, &code);
        assert!(change(ui, &mut input, "123456"));
        assert!(ui.dispatch_at(&ui.render_shared(), &code, "accepted"));
        assert_eq!(
            ui.render_shared().find("result").unwrap().text("text"),
            Some("Saved 123-456")
        );
        focus(ui, &mut input, &mut observers, &button);
        assert!(
            ui.render_shared()
                .find("totals")
                .unwrap()
                .text("text")
                .unwrap()
                .contains("Finish editing 1 times")
        );

        focus(ui, &mut input, &mut observers, &code);
        assert!(change(ui, &mut input, "12"));
        assert!(!ui.dispatch_at(&ui.render_shared(), &code, "accepted"));
        focus(ui, &mut input, &mut observers, &note);
        assert_eq!(
            ui.render_shared().find("result").unwrap().text("text"),
            Some("Incomplete 12")
        );
        assert!(change(ui, &mut input, "a\nbc"));
        focus(ui, &mut input, &mut observers, &code);
        assert_eq!(
            ui.render_shared().find("result").unwrap().text("text"),
            Some("Saved a\nbc")
        );

        assert!(change(ui, &mut input, "321"));
        let scene = ui.render_shared();
        assert!(input.replay_text_edit(ui, &scene, false));
        focus(ui, &mut input, &mut observers, &button);
        assert!(
            ui.render_shared()
                .find("totals")
                .unwrap()
                .text("text")
                .unwrap()
                .contains("Finish editing 3 times")
        );

        focus(ui, &mut input, &mut observers, &code);
        assert!(change(ui, &mut input, "456789"));
        assert!(ui.dispatch_at(&ui.render_shared(), &button, "clicked"));
        focus(ui, &mut input, &mut observers, &button);
        assert_eq!(
            ui.render_shared().find("code-field").unwrap().text("text"),
            Some("987-654")
        );
    }

    let mut actual = interpret_form_fixture("EditingLifecycleDemo");
    let mut aot = EditingLifecycleDemo::new();
    drive(&mut actual);
    drive(&mut aot);
    let trace = "accept;code:valid;code:draft;note:valid;";
    assert_eq!(aot.get_trace(), trace);
    assert_eq!(actual.get("trace"), Ok(trace.to_owned().into()));
    assert_eq!(aot.get_finishes(), 3);
    assert_eq!(actual.get("finishes"), Ok(3_i64.into()));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn editor_commands_preserve_word_edits_and_history_in_both_backends() {
    use form_ui::EditorSelectionDemo;
    use std::time::Instant;
    use xrack_layout::{EditAction, EditSource, Interaction, Size};

    fn drive(ui: &mut impl Component, text: &str) {
        let mut input = Interaction::default();
        let path = [0, 0];
        let (scene, frame) = prepare_list(ui, &input, Size::new(456.0, 330.0));
        let target = input.accessibility_target(&scene, &frame, &path).unwrap();
        input.focus_target(&scene, &frame, target);
        input.sync_editor(&scene);
        let now = Instant::now();
        for action in [
            EditAction::WordLeft(false),
            EditAction::WordLeft(false),
            EditAction::WordRight(true),
        ] {
            assert!(!input.edit_text(ui, &scene, action, EditSource::Keyboard, now));
        }
        assert_eq!(&text[input.editor.as_ref().unwrap().selection(text)], "👩‍💻");
        assert!(input.edit_text(
            ui,
            &scene,
            EditAction::DeleteWord,
            EditSource::Keyboard,
            now
        ));
        let updated = ui.render_shared();
        assert_eq!(
            updated.at_path(&path).unwrap().text("text"),
            Some("e\u{301}clair   猫")
        );
        assert!(input.replay_text_edit(ui, &updated, false));
        assert_eq!(
            ui.render_shared().at_path(&path).unwrap().text("text"),
            Some(text)
        );
        assert_eq!(&text[input.editor.as_ref().unwrap().selection(text)], "👩‍💻");
    }
    let text = "e\u{301}clair  👩‍💻 猫";
    let mut actual = interpret_form_fixture("EditorSelectionDemo");
    let mut aot = EditorSelectionDemo::new();
    actual.set("document", text.to_owned().into()).unwrap();
    aot.set_document(text.into());
    drive(&mut actual, text);
    drive(&mut aot, text);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn text_selection_bindings_follow_the_active_editor_in_both_backends() {
    use form_ui::EditorSelectionDemo;
    use std::time::Instant;
    use xrack_layout::{EditAction, EditSource, FocusObservers, Interaction, Size};
    use xrack_runtime::FocusRequests;

    fn exercise<C: Component>(
        ui: &mut C,
        select: impl Fn(&mut C),
        conceal: impl Fn(&mut C),
        read: impl Fn(&C) -> (i64, i64, i64, String),
    ) {
        let queue = FocusRequests::default();
        let _context = queue.enter();
        let mut input = Interaction::default();
        let mut observations = FocusObservers::default();
        let size = Size::new(456.0, 330.0);

        assert_eq!(read(ui), (0, 0, 0, String::new()));
        let (scene, layout) = prepare_list(ui, &input, size);
        select(ui);
        input.apply_focus_requests(&scene, &layout, queue.drain());
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(read(ui), (0, 0, 9, "Task log:".into()));

        assert!(!input.edit_text(
            ui,
            &scene,
            EditAction::Right(false),
            EditSource::Keyboard,
            Instant::now(),
        ));
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(read(ui), (9, 9, 9, String::new()));

        assert!(!input.edit_text(
            ui,
            &scene,
            EditAction::Right(true),
            EditSource::Keyboard,
            Instant::now(),
        ));
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(read(ui), (12, 9, 12, "e\u{301}".into()));

        conceal(ui);
        let (scene, layout) = prepare_list(ui, &input, size);
        observations.sync(&input, &scene, &layout, true);
        assert_eq!(read(ui), (12, 9, 12, String::new()));

        observations.sync(&input, &scene, &layout, false);
        assert_eq!(read(ui), (0, 0, 0, String::new()));
    }

    let mut native = EditorSelectionDemo::new();
    exercise(
        &mut native,
        EditorSelectionDemo::invoke_select_prefix,
        |ui| ui.set_concealed(true),
        |ui| {
            (
                ui.get_caret(),
                ui.get_selection_start(),
                ui.get_selection_end(),
                ui.get_selected(),
            )
        },
    );
    let mut interpreted = interpret_form_fixture("EditorSelectionDemo");
    exercise(
        &mut interpreted,
        |ui| {
            ui.invoke("select-prefix", &[]).unwrap();
        },
        |ui| {
            ui.set("concealed", true.into()).unwrap();
        },
        |ui| {
            let read_offset = |name| match ui.get(name).unwrap() {
                Value::Int(offset) => offset,
                other => panic!("expected selection offset, got {other:?}"),
            };
            let Value::String(selected) = ui.get("selected").unwrap() else {
                panic!("expected selected text");
            };
            (
                read_offset("caret"),
                read_offset("selection-start"),
                read_offset("selection-end"),
                selected,
            )
        },
    );
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn replacement_scroll_artwork_keeps_mouse_touch_and_keyboard_on_the_control() {
    use xrack_layout::{NavigationKey, Size};
    use xrack_runtime::Length;

    fn exercise<C: Component>(component: C, read_offset: impl Fn(&C) -> Length) {
        let mut ui = ui_driver::UiDriver::new(component, FixedText, Size::new(332.0, 180.0));
        let first = ui.scroll_bar("bar").unwrap();
        assert_eq!(first.thumb, xrack_layout::Rect::new(46.0, 82.0, 80.0, 12.0));
        assert!(ui.drag_scroll_bar("bar", 0.5, false));
        assert!((ui.scroll_bar("bar").unwrap().scroll.offset - 400.0).abs() < 0.001);
        assert!(ui.drag_scroll_bar("bar", 0.25, true));
        assert!((ui.scroll_bar("bar").unwrap().scroll.offset - 200.0).abs() < 0.001);
        for _ in 0..5 {
            if ui.focused() == Some("bar") {
                break;
            }
            ui.tab();
        }
        assert_eq!(ui.focused(), Some("bar"));
        assert_eq!(ui.scroll_bar_key(NavigationKey::End), Some(true));
        assert_eq!(ui.scroll_bar("bar").unwrap().scroll.offset, 800.0);
        assert_eq!(read_offset(ui.component()), Length(-800.0));
    }

    // Both engines go through the same interaction dispatch and bound viewport.
    exercise(list_ui::ScrollVisualMetricsDemo::new(), |ui| {
        ui.get_offset()
    });
    exercise(interpret_list_fixture("ScrollVisualMetricsDemo"), |ui| {
        let Value::Length(offset) = ui.get("offset").unwrap() else {
            panic!("expected bound horizontal offset");
        };
        offset
    });
}
