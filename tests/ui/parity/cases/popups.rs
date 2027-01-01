use crate::*;

#[test]
fn layout_feedback_tracks_child_and_instance_geometry_and_popup_lifetime() {
    use layout_ui::GeometryDemo;
    use xrack_layout::Size;
    use xrack_runtime::{ControlAction, Length};

    let source = include_str!("../../../../examples/layout/layout.xr");
    let module = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("GeometryDemo")
        .unwrap();
    let size = Size::new(500.0, 290.0);
    let mut instance = ui_driver::UiDriver::new(instance, FixedText, size);
    let mut generated = ui_driver::UiDriver::new(GeometryDemo::new(), FixedText, size);

    let compare = |instance: &Instance, generated: &GeometryDemo| {
        for (name, expected) in [
            ("panel-ready", generated.get_panel_ready().into()),
            ("panel-x", generated.get_panel_x().into()),
            ("panel-width", generated.get_panel_width().into()),
            (
                "panel-window-width",
                generated.get_panel_window_width().into(),
            ),
            ("component-width", generated.get_component_width().into()),
            ("tip-width", generated.get_tip_width().into()),
            ("tip-ready", generated.get_tip_ready().into()),
        ] {
            assert_eq!(instance.get(name), Ok(expected), "{name}");
        }
    };
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.component().get("panel-ready"),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        instance.component().get("tip-ready"),
        Ok(Value::Bool(false))
    );

    instance.update(|ui| ui.set("rotated", true.into()).unwrap());
    generated.update(|ui| ui.set_rotated(true));
    compare(instance.component(), generated.component());
    assert_ne!(
        instance.component().get("panel-width"),
        instance.component().get("panel-window-width")
    );
    assert_eq!(
        instance.component().get("panel-width"),
        instance.component().get("component-width")
    );

    instance.update(|ui| {
        ui.invoke("show-details", &[]).unwrap();
    });
    generated.update(|ui| ui.invoke_show_details());
    compare(instance.component(), generated.component());
    assert_eq!(instance.component().get("tip-ready"), Ok(Value::Bool(true)));
    assert_eq!(
        instance.component().get("tip-width"),
        instance.component().get("panel-width")
    );

    instance.update(|ui| {
        let scene = ui.render_shared();
        assert!(ui.control_at(&scene, &[0, 2, 0], ControlAction::Popup(false)));
        assert!(!ui.control_at(&ui.render_shared(), &[0, 2, 0], ControlAction::Popup(false)));
        ui.set("show-panel", false.into()).unwrap();
    });
    generated.update(|ui| {
        assert!(ui.control_at(&ui.render_shared(), &[0, 2, 0], ControlAction::Popup(false)));
        ui.set_show_panel(false);
    });
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.component().get("panel-width"),
        Ok(Length(0.0).into())
    );
    assert_eq!(
        instance.component().get("tip-ready"),
        Ok(Value::Bool(false))
    );
}

#[test]
fn overlay_handlers_observe_committed_open_state_in_both_backends() {
    use xrack_runtime::{ControlAction, DialogCommand, DialogRole};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("OverlayTransitionParity")
        .unwrap();
    let mut generated = expressions_ui::OverlayTransitionParity::new();
    actual.invoke("show-popup", &[]).unwrap();
    generated.invoke_show_popup();

    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        let popup = ui.render_shared();
        assert!(ui.control_at(&popup, &[0, 0], ControlAction::Popup(false)));
        assert!(!ui.control_at(&popup, &[0, 0], ControlAction::Popup(false)));
        let drawer = ui.render_shared();
        assert!(ui.control_at(&drawer, &[1], ControlAction::Drawer(true)));
        assert!(!ui.control_at(&drawer, &[1], ControlAction::Drawer(true)));
        assert!(ui.control_at(&ui.render_shared(), &[1], ControlAction::Drawer(false)));
        let dialog = ui.render_shared();
        assert!(ui.control_at(
            &dialog,
            &[2],
            ControlAction::DialogCommand(DialogCommand::Apply)
        ));
        assert!(ui.control_at(&dialog, &[2], ControlAction::Dialog(DialogRole::Accept)));
        assert!(!ui.control_at(&dialog, &[2], ControlAction::Dialog(DialogRole::Accept)));
    }
    let events = "popup-open:true;popup-close:false;drawer-open:true;drawer-close:false;apply:true;accept:false;";
    assert_eq!(actual.get("events"), Ok(events.to_owned().into()));
    assert_eq!(generated.get_events(), events);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn popup_show_does_not_emit_opened_if_its_binding_already_opened_it() {
    use expressions_ui::OverlayTransitionParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("OverlayTransitionParity")
        .unwrap();
    let mut compiled = OverlayTransitionParity::new();
    let reads = Rc::new(Cell::new(0));
    interpreted
        .on("read-popup-open", {
            let ui = interpreted.as_weak();
            let reads = reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                ui.upgrade()
                    .unwrap()
                    .set("popup-open", true.into())
                    .unwrap();
                Ok(Some(false.into()))
            })
        })
        .unwrap();
    compiled.on_read_popup_open({
        let ui = compiled.as_weak();
        let reads = reads.clone();
        move || {
            reads.set(reads.get() + 1);
            ui.upgrade().unwrap().set_popup_open(true);
            false
        }
    });
    interpreted.invoke("show-popup", &[]).unwrap();
    compiled.invoke_show_popup();
    assert_eq!(reads.get(), 2);
    assert_eq!(interpreted.get("popup-open"), Ok(true.into()));
    assert!(compiled.get_popup_open());
    assert_eq!(interpreted.get("events"), Ok(String::new().into()));
    assert!(compiled.get_events().is_empty());

    for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
        assert!(ui.control_at(&ui.render_shared(), &[0, 0], ControlAction::Popup(false)));
    }
    assert_eq!(
        interpreted.get("events"),
        Ok("popup-close:false;".to_owned().into())
    );
    assert_eq!(compiled.get_events(), "popup-close:false;");
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn native_dialog_options_are_sampled_in_the_same_order() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{FileDialogMode, MessageButtons, MessageLevel, NativeDialogOptions};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("NativeDialogOptionOrderParity")
        .unwrap();
    let mut generated = expressions_ui::NativeDialogOptionOrderParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));
    for (name, tag, value) in [
        (
            "file-mode",
            1,
            Value::FileDialogMode(FileDialogMode::SaveFile),
        ),
        ("filters", 5, Value::StringList(vec!["Text (*.txt)".into()])),
        (
            "message-level",
            6,
            Value::MessageLevel(MessageLevel::Warning),
        ),
        (
            "message-buttons",
            7,
            Value::MessageButtons(MessageButtons::OkCancel),
        ),
    ] {
        let calls = actual_calls.clone();
        interpreted
            .on(
                name,
                Rc::new(move |_| {
                    calls.borrow_mut().push(tag);
                    Ok(Some(value.clone()))
                }),
            )
            .unwrap();
    }
    let text = |calls: &RefCell<Vec<i64>>, tag| {
        let mut calls = calls.borrow_mut();
        calls.push(tag);
        format!("{tag}@{}", calls.len())
    };
    interpreted
        .on("text-option", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                Ok(Some(Value::String(text(&calls, *tag))))
            })
        })
        .unwrap();
    generated.on_file_mode({
        let calls = expected_calls.clone();
        move || {
            calls.borrow_mut().push(1);
            FileDialogMode::SaveFile
        }
    });
    generated.on_filters({
        let calls = expected_calls.clone();
        move || {
            calls.borrow_mut().push(5);
            vec!["Text (*.txt)".into()]
        }
    });
    generated.on_message_level({
        let calls = expected_calls.clone();
        move || {
            calls.borrow_mut().push(6);
            MessageLevel::Warning
        }
    });
    generated.on_message_buttons({
        let calls = expected_calls.clone();
        move || {
            calls.borrow_mut().push(7);
            MessageButtons::OkCancel
        }
    });
    generated.on_text_option({
        let calls = expected_calls.clone();
        move |tag| text(&calls, tag)
    });

    interpreted.invoke("open-file", &[]).unwrap();
    interpreted.invoke("open-file", &[]).unwrap();
    interpreted.invoke("open-message", &[]).unwrap();
    generated.invoke_open_file();
    generated.invoke_open_file();
    generated.invoke_open_message();
    let order: Vec<_> = (1..=10).collect();
    assert_eq!(expected_calls.take(), order);
    assert_eq!(actual_calls.take(), order);
    for scene in [interpreted.render_shared(), generated.render_shared()] {
        let dialogs = scene.native_dialogs();
        let [file, message] = dialogs.as_slice() else {
            panic!("expected two dialogs");
        };
        let file = file.options();
        let message = message.options();
        let NativeDialogOptions::File(file) = file.as_ref() else {
            panic!("expected file options");
        };
        let NativeDialogOptions::Message(message) = message.as_ref() else {
            panic!("expected message options");
        };
        assert_eq!(file.title, "2@2");
        assert_eq!(file.directory, "3@3");
        assert_eq!(file.file_name, "4@4");
        assert_eq!(file.name_filters, ["Text (*.txt)"]);
        assert_eq!(message.title, "8@8");
        assert_eq!(message.text, "9@9");
        assert_eq!(message.informative_text, "10@10");
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn native_dialog_open_ignores_reentry_during_binding_evaluation() {
    use std::{
        cell::{Cell, RefCell},
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_runtime::NativeDialogOptions;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut outcomes = Vec::new();
    for reenter_from_enabled in [true, false] {
        let interpreted = program.create("NativeDialogOptionOrderParity").unwrap();
        let mut generated = expressions_ui::NativeDialogOptionOrderParity::new();
        let actual_calls = Rc::new(RefCell::new(Vec::new()));
        let compiled_calls = Rc::new(RefCell::new(Vec::new()));

        interpreted
            .on("file-enabled", {
                let calls = actual_calls.clone();
                let owner = Cell::new(reenter_from_enabled.then(|| interpreted.clone()));
                Rc::new(move |_| {
                    calls.borrow_mut().push(0);
                    if let Some(owner) = owner.take() {
                        owner.invoke("open-file", &[]).unwrap();
                    }
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        interpreted
            .on("text-option", {
                let calls = actual_calls.clone();
                let owner = Cell::new((!reenter_from_enabled).then(|| interpreted.clone()));
                Rc::new(move |args| {
                    let [Value::Int(tag)] = args else {
                        unreachable!()
                    };
                    calls.borrow_mut().push(*tag);
                    if *tag == 2
                        && let Some(owner) = owner.take()
                    {
                        assert_eq!(owner.get("file-pending"), Ok(false.into()));
                        owner.invoke("open-file", &[]).unwrap();
                    }
                    Ok(Some(Value::String(tag.to_string())))
                })
            })
            .unwrap();
        generated.on_file_enabled({
            let calls = compiled_calls.clone();
            let owner = generated.as_weak();
            let reenter = Cell::new(reenter_from_enabled);
            move || {
                calls.borrow_mut().push(0);
                if reenter.replace(false) {
                    owner.upgrade().unwrap().invoke_open_file();
                }
                true
            }
        });
        generated.on_text_option({
            let calls = compiled_calls.clone();
            let owner = generated.as_weak();
            let reenter = Cell::new(!reenter_from_enabled);
            move |tag| {
                calls.borrow_mut().push(tag);
                if tag == 2 && reenter.replace(false) {
                    let mut owner = owner.upgrade().unwrap();
                    assert!(!owner.get_file_pending());
                    owner.invoke_open_file();
                }
                tag.to_string()
            }
        });

        let actual = catch_unwind(AssertUnwindSafe(|| interpreted.invoke("open-file", &[])));
        let compiled = catch_unwind(AssertUnwindSafe(|| generated.invoke_open_file()));
        let actual_scene = interpreted.render_shared();
        let compiled_scene = generated.render_shared();
        outcomes.push((
            matches!(actual, Ok(Ok(None))),
            compiled.is_ok(),
            actual_calls.take(),
            compiled_calls.take(),
            actual_scene.native_dialogs().len(),
            compiled_scene.native_dialogs().len(),
        ));
        for scene in [&actual_scene, &compiled_scene] {
            if let Some(dialog) = scene.native_dialogs().first() {
                let options = dialog.options();
                let NativeDialogOptions::File(options) = options.as_ref() else {
                    panic!("expected file options");
                };
                assert_eq!(options.title, "2");
            }
        }
    }
    for outcome in outcomes {
        assert_eq!(
            outcome,
            (true, true, vec![0, 2, 3, 4], vec![0, 2, 3, 4], 1, 1)
        );
    }
}

#[test]
fn native_dialog_open_checks_live_permission_before_publishing() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::NativeDialogResult;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for (command, pending, title) in [
        ("open-file", "file-pending", 2),
        ("open-message", "message-pending", 8),
    ] {
        let interpreted = program.create("NativeDialogOptionOrderParity").unwrap();
        let mut compiled = expressions_ui::NativeDialogOptionOrderParity::new();
        let actual_checks = Rc::new(Cell::new(0));
        let compiled_checks = Rc::new(Cell::new(0));
        interpreted
            .on("file-enabled", {
                let weak = interpreted.as_weak();
                let checks = actual_checks.clone();
                Rc::new(move |_| {
                    checks.set(checks.get() + 1);
                    Ok(Some(weak.upgrade().unwrap().get("can-open").unwrap()))
                })
            })
            .unwrap();
        compiled.on_file_enabled({
            let weak = compiled.as_weak();
            let checks = compiled_checks.clone();
            move || {
                checks.set(checks.get() + 1);
                weak.upgrade().unwrap().get_can_open()
            }
        });
        interpreted
            .on("text-option", {
                let weak = interpreted.as_weak();
                Rc::new(move |args| {
                    if args == [Value::Int(title)] {
                        weak.upgrade()
                            .unwrap()
                            .set("can-open", false.into())
                            .unwrap();
                    }
                    Ok(Some("draft".to_owned().into()))
                })
            })
            .unwrap();
        compiled.on_text_option({
            let weak = compiled.as_weak();
            move |tag| {
                if tag == title {
                    weak.upgrade().unwrap().set_can_open(false);
                }
                "draft".into()
            }
        });
        let open = |compiled: &mut expressions_ui::NativeDialogOptionOrderParity| {
            interpreted.invoke(command, &[]).unwrap();
            if command == "open-file" {
                compiled.invoke_open_file();
            } else {
                compiled.invoke_open_message();
            }
        };
        open(&mut compiled);
        assert_eq!(interpreted.get("can-open"), Ok(false.into()));
        assert!(!compiled.get_can_open());
        assert_eq!(interpreted.get(pending), Ok(false.into()));
        assert!(interpreted.render_shared().native_dialogs().is_empty());
        assert!(compiled.render_shared().native_dialogs().is_empty());

        interpreted.set("can-open", true.into()).unwrap();
        compiled.set_can_open(true);
        interpreted
            .on(
                "text-option",
                Rc::new(|_| Ok(Some("ready".to_owned().into()))),
            )
            .unwrap();
        compiled.on_text_option(|_| "ready".into());
        open(&mut compiled);
        assert_eq!(interpreted.get(pending), Ok(true.into()));
        let actual = interpreted.render_shared();
        let expected = compiled.render_shared();
        assert_eq!(
            (
                actual.native_dialogs().len(),
                expected.native_dialogs().len()
            ),
            (1, 1)
        );
        open(&mut compiled);
        assert_eq!((actual_checks.get(), compiled_checks.get()), (2, 2));
        for scene in [actual, expected] {
            assert!(
                scene.native_dialogs()[0]
                    .clone()
                    .deliver(NativeDialogResult::Abandoned)
            );
        }
        assert_eq!(interpreted.get(pending), Ok(false.into()));
        assert!(compiled.render_shared().native_dialogs().is_empty());
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn native_file_dialog_snapshots_options_and_commits_results_before_callbacks() {
    use form_ui::FileDialogDemo;
    use xrack_runtime::{
        FileDialogMode, NativeDialogOptions, NativeDialogQueue, NativeDialogResult,
        StandardButtonKind,
    };

    let actual = interpret_form_fixture("FileDialogDemo");
    let mut expected = FileDialogDemo::new();
    actual
        .set("start-directory", Value::String("/workspace".into()))
        .unwrap();
    expected.set_start_directory("/workspace".into());

    let open = |mode| {
        actual
            .invoke("choose", &[Value::FileDialogMode(mode)])
            .unwrap()
    };
    open(FileDialogMode::OpenFiles);
    expected.invoke_choose(FileDialogMode::OpenFiles);
    let stale = actual.render_shared().native_dialogs()[0].clone();
    let expected_stale = expected.render_shared().native_dialogs()[0].clone();
    for registration in [&stale, &expected_stale] {
        assert!(
            !registration
                .clone()
                .deliver(NativeDialogResult::Button(StandardButtonKind::Ok))
        );
    }
    assert_eq!(actual.get("pending").unwrap(), Value::Bool(true));
    assert!(expected.get_pending());
    actual
        .set("start-directory", Value::String("/changed".into()))
        .unwrap();
    expected.set_start_directory("/changed".into());
    open(FileDialogMode::SaveFile);
    expected.invoke_choose(FileDialogMode::SaveFile);

    let mut actual_queue = NativeDialogQueue::default();
    let mut expected_queue = NativeDialogQueue::default();
    for (scene, stale, queue) in [
        (actual.render_shared(), &stale, &mut actual_queue),
        (
            expected.render_shared(),
            &expected_stale,
            &mut expected_queue,
        ),
    ] {
        assert_eq!(
            scene.native_dialogs().as_slice(),
            std::slice::from_ref(stale)
        );
        assert_eq!(scene.children.len(), 1);
        queue.sync(&[&scene.native_dialogs()[0]]);
        let request = queue.begin_next().unwrap();
        let NativeDialogOptions::File(options) = request.options.as_ref() else {
            panic!("expected a file dialog");
        };
        assert_eq!(options.mode, FileDialogMode::OpenFiles);
        assert_eq!(options.directory, "/workspace");
        assert_eq!(options.name_filters, ["Text files (*.txt *.md)"]);
        assert!(options.file_name.is_empty());
        assert!(queue.begin_next().is_none());
        assert!(queue.complete(
            request.id,
            NativeDialogResult::Files(vec!["/workspace/design.txt".into()])
        ));
    }
    assert_eq!(actual.get("pending").unwrap(), Value::Bool(false));
    assert_eq!(
        actual.get("callback-path").unwrap(),
        Value::String(expected.get_callback_path())
    );
    assert_eq!(
        actual.get("status").unwrap(),
        Value::String("Selected".into())
    );
    assert_eq!(
        actual.get("paths").unwrap(),
        Value::StringList(expected.get_paths())
    );

    open(FileDialogMode::SaveFile);
    expected.invoke_choose(FileDialogMode::SaveFile);
    assert!(!stale.deliver(NativeDialogResult::Files(vec!["/stale".into()])));
    assert!(!expected_stale.deliver(NativeDialogResult::Files(vec!["/stale".into()])));
    for (scene, queue) in [
        (actual.render_shared(), &mut actual_queue),
        (expected.render_shared(), &mut expected_queue),
    ] {
        queue.sync(&[&scene.native_dialogs()[0]]);
        let request = queue.begin_next().unwrap();
        let NativeDialogOptions::File(options) = request.options.as_ref() else {
            panic!("expected a save dialog");
        };
        assert_eq!(options.mode, FileDialogMode::SaveFile);
        assert_eq!(options.file_name, "notes.txt");
        queue.sync(&[]);
        assert!(request.is_abandoned());
        assert!(queue.complete(
            request.id,
            NativeDialogResult::Files(vec!["/abandoned".into()])
        ));
    }
    assert_eq!(
        actual.get("paths").unwrap(),
        Value::StringList(vec!["/workspace/design.txt".into()])
    );
    assert_eq!(actual.get("pending").unwrap(), Value::Bool(false));
    assert!(actual.render_shared().native_dialogs().is_empty());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn calendar_and_date_popup_match_across_bounds_and_draft_sessions() {
    use controls_ui::CalendarDemo;
    use xrack_runtime::{CalendarAction, ControlAction, Date, DialogRole};

    let mut actual = interpret_controls_fixture("CalendarDemo");
    let mut expected = CalendarDemo::new();
    let date = |month, day| Date::new(2024, month, day).unwrap();
    assert_same_scene(&actual.render(), &expected.render());
    for action in [
        CalendarAction::Select(date(2, 3)),
        CalendarAction::Select(date(2, 29)),
        CalendarAction::Browse(date(3, 1)),
    ] {
        let action = ControlAction::Calendar(action);
        assert_eq!(
            actual.control_at(&actual.render(), &[1], action),
            expected.control_at(&expected.render(), &[1], action),
        );
        assert_same_scene(&actual.render(), &expected.render());
    }
    assert_eq!(actual.get("selected").unwrap(), Value::Date(date(2, 29)));
    assert_eq!(actual.get("month").unwrap(), Value::Date(date(3, 1)));

    assert!(actual.dispatch_at(&actual.render(), &[2], "clicked"));
    assert!(expected.dispatch_at(&expected.render(), &[2], "clicked"));
    let original = actual.render();
    let expected_original = expected.render();
    let draft = ControlAction::Calendar(CalendarAction::Select(date(4, 10)));
    assert!(actual.control_at(&original, &[3, 0], draft));
    assert!(expected.control_at(&expected_original, &[3, 0], draft));
    assert_eq!(actual.get("selected").unwrap(), Value::Date(date(2, 29)));
    assert_same_scene(&actual.render(), &expected.render());

    let old_draft = actual.render();
    let expected_old_draft = expected.render();
    actual.set("latest", Value::Date(date(4, 5))).unwrap();
    expected.set_latest(date(4, 5));
    assert!(!actual.control_at(&old_draft, &[3, 0], draft));
    assert!(!expected.control_at(&expected_old_draft, &[3, 0], draft));
    let accept = ControlAction::Dialog(DialogRole::Accept);
    // Confirmation uses the current bounds even if the draft was shown before they changed.
    assert!(actual.control_at(&old_draft, &[3], accept));
    assert!(expected.control_at(&expected_old_draft, &[3], accept));
    assert_eq!(expected.get_selected(), date(4, 5));
    assert_eq!(expected.get_accepts(), 1);
    assert_eq!(actual.get("selected").unwrap(), Value::Date(date(4, 5)));
    assert_eq!(actual.get("accepts").unwrap(), Value::Int(1));

    actual.set("picker-open", true.into()).unwrap();
    expected.set_picker_open(true);
    assert_same_scene(&actual.render(), &expected.render());
    assert!(!actual.control_at(&original, &[3], accept));
    assert!(!expected.control_at(&expected_original, &[3], accept));
    let cancel = ControlAction::Dialog(DialogRole::Reject);
    let before_bounds_change = actual.render_shared();
    let expected_before_bounds_change = expected.render_shared();
    actual.set("latest", date(4, 4).into()).unwrap();
    expected.set_latest(date(4, 4));
    assert!(actual.control_at(&before_bounds_change, &[3], cancel));
    assert!(expected.control_at(&expected_before_bounds_change, &[3], cancel));
    assert_eq!(actual.get("cancels").unwrap(), Value::Int(1));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn split_resize_rechecks_parent_overlay_for_both_resize_modes() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RoutedRangeParity")
        .unwrap();
    let mut expected = expressions_ui::RoutedRangeParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let weights = [(0, 2.0), (1, 1.0)];
    let sizes = [(0, 110.0), (1, 210.0)];

    actual.set("opened", false.into()).unwrap();
    expected.set_opened(false);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        assert!(!ui.resize_split_at(scene, &[0, 1], &weights));
        assert!(!ui.resize_split_sizes_at(scene, &[0, 2], &sizes));
    }
    actual.set("opened", true.into()).unwrap();
    expected.set_opened(true);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        assert!(ui.resize_split_at(scene, &[0, 1], &weights));
        assert!(ui.resize_split_sizes_at(scene, &[0, 2], &sizes));
        assert!(!ui.resize_split_at(scene, &[0, 1], &weights));
        assert!(!ui.resize_split_sizes_at(scene, &[0, 2], &sizes));
    }
    assert_eq!(actual.get("split-edits"), Ok(2_i64.into()));
    assert_eq!(expected.get_split_edits(), 2);
    assert_eq!(actual.take_error(), None);
}
