use crate::*;

#[test]
fn path_dispatch_delivers_terminal_events_and_leaves_typed_handlers_untouched() {
    let mut actual = direct_dispatch_fixture();
    let mut generated = expressions_ui::DirectDispatchScene::new();
    for (path, event, expected) in [
        (&[0][..], "clicked", false),
        (&[2][..], "started", false),
        (&[2][..], "ended", true),
        (&[2][..], "cancelled", true),
        (&[3][..], "changed", false),
    ] {
        assert_eq!(
            generated.dispatch_at(&generated.render(), path, event),
            expected,
            "{path:?} {event}"
        );
        assert_eq!(
            actual.dispatch_at(&actual.render(), path, event),
            expected,
            "{path:?} {event}"
        );
    }
    assert_eq!(actual.get("endings").unwrap(), Value::Int(3));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn split_drag_and_dsl_restore_match_compiled_panes() {
    use split_ui::SplitDemo;
    use xrack_layout::{Interaction, Point, Size};

    let mut actual = interpret_split_fixture("SplitDemo");
    let mut expected = SplitDemo::new();
    let size = Size::new(760.0, 420.0);
    let path = [0, 2];
    fn drag(component: &mut impl Component, size: Size, path: &[usize], offset: f32) -> [f32; 3] {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(component, &input, size);
        let bounds = layout
            .at_path(path)
            .unwrap()
            .split
            .as_ref()
            .unwrap()
            .handles[0]
            .bounds;
        let point = Point {
            x: bounds.x + 3.0,
            y: bounds.y + 12.0,
        };
        input.pointer_move(&scene, &layout, point);
        input.pointer_press_in_scene(&scene, &layout);
        input.split_press(&scene, &layout);
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: point.x + offset,
                y: point.y,
            },
        );
        let drag = input.split_drag(&scene, &layout).unwrap();
        assert!(component.resize_split_at(&scene, &drag.path, &drag.weights));
        assert!(!component.resize_split_at(&scene, &drag.path, &drag.weights));
        assert!(input.finish_split_resize());
        split_widths(&prepare_list(component, &input, size).1)
    }
    let widths = drag(&mut actual, size, &path, 40.0);
    assert_eq!(widths, drag(&mut expected, size, &path, 40.0));
    assert!(actual.dispatch("save-layout", "clicked"));
    assert!(expected.dispatch("save-layout", "clicked"));
    let saved = expected.get_saved_layout();
    assert_eq!(actual.get("saved-layout"), Ok(saved.into()));
    assert_ne!(drag(&mut actual, size, &path, -25.0), widths);
    assert_ne!(drag(&mut expected, size, &path, -25.0), widths);
    assert!(actual.dispatch("restore-layout", "clicked"));
    assert!(expected.dispatch("restore-layout", "clicked"));
    assert_eq!(actual.get("edits"), Ok(Value::Int(expected.get_edits())));
    assert_eq!(actual.get("edits"), Ok(Value::Int(3)));
    let input = Interaction::default();
    assert_eq!(split_widths(&prepare_list(&actual, &input, size).1), widths);
    assert_eq!(
        split_widths(&prepare_list(&expected, &input, size).1),
        widths
    );
}

#[test]
fn custom_split_handle_uses_its_own_hover_and_press_state() {
    use split_ui::CustomSplitDemo;
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::Color;

    let actual = interpret_split_fixture("CustomSplitDemo");
    let mut expected = CustomSplitDemo::new();
    let size = Size::new(640.0, 240.0);
    let handle = [0, 3];
    let color = |component: &dyn Component, slot| {
        component
            .render_shared()
            .at_path(&[0, slot, 0])
            .unwrap()
            .color("background")
            .unwrap()
    };
    fn press(component: &impl Component, size: Size, handle: &[usize]) -> Interaction {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(component, &input, size);
        let bounds = layout.at_path(handle).unwrap().bounds;
        let point = Point {
            x: bounds.x + 5.0,
            y: bounds.y + 32.0,
        };
        input.pointer_move(&scene, &layout, point);
        assert_eq!(
            component
                .render_shared()
                .at_path(&[0, 3, 0])
                .unwrap()
                .color("background"),
            Some(Color(0x58c9c7ff))
        );
        input.pointer_press_in_scene(&scene, &layout);
        input.split_press(&scene, &layout);
        input
    }
    assert_eq!(color(&actual, 3), color(&expected, 3));
    assert_eq!(color(&actual, 4), color(&expected, 4));
    let mut input = press(&actual, size, &handle);
    let mut expected_input = press(&expected, size, &handle);
    assert_eq!(actual.get("dragging"), Ok(expected.get_dragging().into()));
    assert_eq!(actual.get("dragging"), Ok(Value::Bool(true)));
    assert_eq!(color(&actual, 3), Color(0xffbf69ff));
    assert_eq!(color(&actual, 3), color(&expected, 3));
    assert_eq!(color(&actual, 4), color(&expected, 4));
    actual.set("show-center", false.into()).unwrap();
    expected.set_show_center(false);
    let (scene, layout) = prepare_list(&actual, &input, size);
    let (expected_scene, expected_layout) = prepare_list(&expected, &expected_input, size);
    input.reconcile(&scene, &layout);
    expected_input.reconcile(&expected_scene, &expected_layout);
    assert_eq!(actual.get("dragging"), Ok(expected.get_dragging().into()));
    assert_eq!(actual.get("dragging"), Ok(Value::Bool(false)));
    assert!(scene.at_path(&[0, 4, 0]).is_none());
}

#[test]
fn double_clicked_runs_after_clicks_and_rechecks_live_buttons_in_both_backends() {
    use controls_ui::RepeatButtonsDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{ButtonClick, Interaction, Point, Size};

    const SIZE: Size = Size::new(476.0, 280.0);
    const INCREMENT: &[usize] = &[0, 1, 0];
    const ACTION: &[usize] = &[0, 1, 2];

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (i64, i64, i64, i64),
        set_limit: impl FnOnce(&mut C),
    ) {
        let input = Interaction::default();
        let start = Instant::now();
        let click = |ui: &mut C, path: &[usize], touch, millis| {
            let (scene, layout) = prepare_list(ui, &input, SIZE);
            let target = input.accessibility_target(&scene, &layout, path).unwrap();
            let bounds = layout.at_path(path).unwrap().bounds;
            let point = Point {
                x: bounds.x + bounds.width / 2.0,
                y: bounds.y + bounds.height / 2.0,
            };
            let sample = ButtonClick::new(
                &scene,
                &target,
                touch,
                (point, start + Duration::from_millis(millis)),
            )
            .unwrap();
            assert!(ui.dispatch_at(&scene, path, "clicked"));
            sample
        };
        let deliver = |ui: &mut C, click: ButtonClick<bool>| {
            let (scene, layout) = prepare_list(ui, &input, SIZE);
            click.deliver(ui, &input, &scene, &layout)
        };
        let first = click(&mut ui, INCREMENT, false, 0);
        assert_eq!(read(&ui), (1, 0, 0, 0));
        let second = click(&mut ui, INCREMENT, false, 100);
        assert!(second.follows(&first));
        assert_eq!(read(&ui), (2, 0, 0, 0));
        assert!(deliver(&mut ui, second));
        assert_eq!(read(&ui), (2, 0, 1, 2));

        set_limit(&mut ui);
        let first = click(&mut ui, INCREMENT, false, 1000);
        let second = click(&mut ui, INCREMENT, false, 1100);
        assert!(second.follows(&first));
        assert!(!deliver(&mut ui, second));
        assert_eq!(read(&ui), (4, 0, 1, 2));

        let first = click(&mut ui, ACTION, true, 2000);
        let second = click(&mut ui, ACTION, true, 2100);
        assert!(second.follows(&first));
        assert!(deliver(&mut ui, second));
        assert_eq!(read(&ui), (4, 2, 2, 6));
    }

    exercise(
        RepeatButtonsDemo::new(),
        |ui| {
            (
                ui.get_activations(),
                ui.get_commands(),
                ui.get_doubles(),
                ui.get_clicks_before_double(),
            )
        },
        |ui| ui.set_limit(4),
    );
    exercise(
        interpret_controls_fixture("RepeatButtonsDemo"),
        |ui| {
            let int = |name| match ui.get(name).unwrap() {
                Value::Int(value) => value,
                other => panic!("expected an int, got {other:?}"),
            };
            (
                int("activations"),
                int("commands"),
                int("doubles"),
                int("clicks-before-double"),
            )
        },
        |ui| ui.set("limit", 4_i64.into()).unwrap(),
    );
}

#[test]
fn button_pressed_tracks_physical_input_and_is_current_during_clicks_in_both_backends() {
    use controls_ui::RepeatButtonsDemo;
    use std::time::Instant;
    use xrack_layout::{ActivationKey, Interaction, Point, ScrollGestureKind, Size};

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (bool, bool),
        configure: impl FnOnce(&mut C),
    ) {
        let mut input = Interaction::default();
        let size = Size::new(476.0, 280.0);
        let path = &[0, 1, 0];
        let now = Instant::now();
        configure(&mut ui);
        let (scene, layout) = prepare_list(&ui, &input, size);
        let bounds = layout.at_path(path).unwrap().bounds;
        let point = Point {
            x: bounds.x + bounds.width / 2.0,
            y: bounds.y + bounds.height / 2.0,
        };
        assert_eq!(scene.at_path(path).unwrap().element_id(), Some("increment"));
        assert!(scene.at_path(path).unwrap().button_press_handle().is_some());
        assert!(
            scene
                .at_path(&[0, 1, 1])
                .unwrap()
                .button_press_handle()
                .is_none()
        );
        assert_eq!(read(&ui), (false, false));

        input.pointer_move(&scene, &layout, point);
        input.pointer_press_in_scene(&scene, &layout);
        input.publish_button_presses(&scene, &layout);
        assert_eq!(read(&ui), (true, false));
        input.pointer_move(&scene, &layout, Point { x: 0.0, y: 0.0 });
        input.publish_button_presses(&scene, &layout);
        assert_eq!(read(&ui), (false, false));
        input.pointer_move(&scene, &layout, point);
        input.publish_button_presses(&scene, &layout);
        assert_eq!(read(&ui), (true, false));
        let target = input.pointer_release_target().unwrap();
        input.publish_button_presses(&scene, &layout);
        assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
        assert_eq!(read(&ui), (false, false));

        let (scene, layout) = prepare_list(&ui, &input, size);
        input.key_press_with_scene(&scene, ActivationKey::Space);
        input.publish_button_presses(&scene, &layout);
        assert_eq!(read(&ui), (true, false));
        input.cancel_press();
        assert_eq!(read(&ui), (false, false));

        assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
        assert!(input.button_hold_deadline().is_none());
        input.publish_button_presses(&scene, &layout);
        assert_eq!(read(&ui), (true, false));
        input.move_scroll_gesture(
            &scene,
            &layout,
            Point {
                y: point.y + 9.0,
                ..point
            },
            now,
        );
        input.publish_button_presses(&scene, &layout);
        assert_eq!(read(&ui), (false, false));
        input.cancel_scroll_gesture();
    }

    exercise(
        RepeatButtonsDemo::new(),
        |ui| (ui.get_increase_pressed(), ui.get_pressed_at_click()),
        |ui| {
            ui.set_repeating(false);
            ui.set_hold_interval(0);
        },
    );
    exercise(
        interpret_controls_fixture("RepeatButtonsDemo"),
        |ui| {
            (
                ui.get("increase-pressed").unwrap() == Value::Bool(true),
                ui.get("pressed-at-click").unwrap() == Value::Bool(true),
            )
        },
        |ui| {
            ui.set("repeating", false.into()).unwrap();
            ui.set("hold-interval", 0_i64.into()).unwrap();
        },
    );
}

#[test]
fn animated_click_restarts_release_and_cancels_unavailable_targets_in_both_backends() {
    use controls_ui::ProgrammaticButtonsDemo;
    use std::time::Duration;
    use xrack_runtime::ButtonAnimations;

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (String, bool),
        animate: impl Fn(&mut C),
        enable: impl Fn(&mut C, bool),
        show: impl Fn(&mut C, bool),
    ) {
        let initial = ui.render_shared();
        let handle = initial
            .find("target")
            .unwrap()
            .button_press_handle()
            .unwrap();
        let mut animations = ButtonAnimations::default();
        animations.sync([&handle]);
        assert!(animations.deadline().is_none());

        animate(&mut ui);
        let first = animations.deadline().unwrap();
        assert!(handle.pressed());
        assert!(animations.take_redraw());
        assert_eq!(read(&ui), ("press queued ".into(), false));
        animate(&mut ui);
        let restarted = animations.deadline().unwrap();
        assert!(restarted >= first);
        assert!(!animations.take_redraw());
        assert_eq!(read(&ui), ("press queued queued ".into(), false));
        let scene = ui.render_shared();
        assert!(
            animations
                .next(&scene, restarted - Duration::from_millis(1))
                .is_none()
        );
        animations
            .next(&scene, restarted)
            .unwrap()
            .apply(&mut ui, &scene);
        assert_eq!(
            read(&ui),
            ("press queued queued release toggle click ".into(), true)
        );
        assert!(!handle.pressed());
        assert!(animations.take_redraw());
        assert!(animations.deadline().is_none());

        animate(&mut ui);
        let due = animations.deadline().unwrap();
        enable(&mut ui, false);
        let disabled = ui.render_shared();
        animations
            .next(&disabled, due - Duration::from_millis(1))
            .unwrap()
            .apply(&mut ui, &disabled);
        assert!(read(&ui).0.ends_with("press queued cancel "));
        assert!(read(&ui).1);
        assert!(!handle.pressed());

        enable(&mut ui, true);
        animate(&mut ui);
        assert!(handle.pressed());
        show(&mut ui, false);
        animations.sync([]);
        assert!(!handle.pressed());
        assert!(animations.deadline().is_none());
    }

    exercise(
        ProgrammaticButtonsDemo::new(),
        |ui| (ui.get_events(), ui.get_checked()),
        |ui| ui.invoke_run_animated(),
        ProgrammaticButtonsDemo::set_allow_click,
        ProgrammaticButtonsDemo::set_show_target,
    );
    exercise(
        interpret_controls_fixture("ProgrammaticButtonsDemo"),
        |ui| {
            let Value::String(events) = ui.get("events").unwrap() else {
                unreachable!()
            };
            (events, ui.get("checked") == Ok(true.into()))
        },
        |ui| {
            ui.invoke("run-animated", &[]).unwrap();
        },
        |ui, value| ui.set("allow-click", value.into()).unwrap(),
        |ui, value| ui.set("show-target", value.into()).unwrap(),
    );
}

#[test]
fn programmatic_click_uses_live_availability_and_lifecycle_in_both_backends() {
    use controls_ui::ProgrammaticButtonsDemo;

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (String, bool, i64),
        invoke: impl Fn(&mut C, &str),
        configure: impl Fn(&mut C, &str, bool),
        clear_events: impl Fn(&mut C),
    ) {
        invoke(&mut ui, "run-click");
        assert_eq!(
            read(&ui),
            ("press release toggle click done ".into(), true, 0)
        );
        assert!(
            !ui.render_shared()
                .find("target")
                .unwrap()
                .button_press_handle()
                .as_ref()
                .unwrap()
                .pressed()
        );

        let effects = xrack_runtime::FocusRequests::default();
        let _focus = effects.enter();
        invoke(&mut ui, "run-command");
        assert_eq!(read(&ui).2, 1);
        assert_eq!(effects.drain().len(), 1);
        invoke(&mut ui, "run-choice");
        assert!(
            ui.render_shared()
                .find("choice-button")
                .unwrap()
                .boolean("checked", false)
        );

        clear_events(&mut ui);
        configure(&mut ui, "allow-click", false);
        invoke(&mut ui, "run-click");
        assert_eq!(read(&ui).0, "done ");

        clear_events(&mut ui);
        configure(&mut ui, "allow-click", true);
        configure(&mut ui, "disable-on-press", true);
        invoke(&mut ui, "run-click");
        assert_eq!(read(&ui).0, "press cancel done ");

        clear_events(&mut ui);
        configure(&mut ui, "allow-click", true);
        configure(&mut ui, "disable-on-press", false);
        configure(&mut ui, "disable-on-release", true);
        invoke(&mut ui, "run-click");
        assert_eq!(read(&ui).0, "press release done ");
        assert!(read(&ui).1);

        clear_events(&mut ui);
        configure(&mut ui, "allow-click", true);
        configure(&mut ui, "show-target", false);
        invoke(&mut ui, "run-click");
        assert_eq!(read(&ui).0, "done ");
    }

    exercise(
        ProgrammaticButtonsDemo::new(),
        |ui| (ui.get_events(), ui.get_checked(), ui.get_command_count()),
        |ui, callback| match callback {
            "run-click" => ui.invoke_run_click(),
            "run-command" => ui.invoke_run_command(),
            "run-choice" => ui.invoke_run_choice(),
            _ => unreachable!(),
        },
        |ui, name, value| match name {
            "allow-click" => ui.set_allow_click(value),
            "show-target" => ui.set_show_target(value),
            "disable-on-press" => ui.set_disable_on_press(value),
            "disable-on-release" => ui.set_disable_on_release(value),
            _ => unreachable!(),
        },
        |ui| ui.set_events(String::new()),
    );
    exercise(
        interpret_controls_fixture("ProgrammaticButtonsDemo"),
        |ui| {
            let Value::String(events) = ui.get("events").unwrap() else {
                unreachable!()
            };
            let Value::Int(commands) = ui.get("command-count").unwrap() else {
                unreachable!()
            };
            (events, ui.get("checked") == Ok(true.into()), commands)
        },
        |ui, callback| {
            ui.invoke(callback, &[]).unwrap();
        },
        |ui, name, value| ui.set(name, value.into()).unwrap(),
        |ui| ui.set("events", Value::String(String::new())).unwrap(),
    );
}

#[test]
fn button_lifecycle_preserves_input_order_and_touch_replay_in_both_backends() {
    use controls_ui::RepeatButtonsDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{ActivationKey, Interaction, Point, ScrollGestureKind, Size};

    fn exercise<C: Component>(
        mut ui: C,
        configure: impl FnOnce(&mut C),
        log: impl Fn(&C) -> String,
    ) {
        configure(&mut ui);
        let mut input = Interaction::default();
        let size = Size::new(476.0, 302.0);
        let path = &[0, 1, 0];
        let (_, layout) = prepare_list(&ui, &input, size);
        let bounds = layout.at_path(path).unwrap().bounds;
        let center = Point {
            x: bounds.x + bounds.width / 2.0,
            y: bounds.y + bounds.height / 2.0,
        };
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let flush = |ui: &mut C, input: &mut Interaction| {
            let (scene, layout) = prepare_list(ui, input, size);
            input.dispatch_button_press_events(ui, &scene, &layout)
        };
        let press = |ui: &mut C, input: &mut Interaction| {
            let (scene, layout) = prepare_list(ui, input, size);
            input.pointer_move(&scene, &layout, center);
            input.pointer_press_in_scene(&scene, &layout);
            assert!(flush(ui, input));
        };

        press(&mut ui, &mut input);
        assert_eq!(log(&ui), "press ");
        let target = input.pointer_release_target().unwrap();
        assert!(flush(&mut ui, &mut input));
        assert_eq!(log(&ui), "press release ");
        assert!(ui.dispatch_at(&ui.render_shared(), &target.path, "clicked"));
        assert_eq!(log(&ui), "press release click ");

        press(&mut ui, &mut input);
        let (scene, layout) = prepare_list(&ui, &input, size);
        input.pointer_move(&scene, &layout, Point { x: 0.0, y: 0.0 });
        assert!(input.pointer_release_target().is_none());
        assert!(flush(&mut ui, &mut input));
        assert_eq!(log(&ui), "press cancel ");

        let (scene, layout) = prepare_list(&ui, &input, size);
        assert!(input.begin_scroll_gesture(
            &scene,
            &layout,
            center,
            at(1000),
            ScrollGestureKind::Touch
        ));
        assert!(flush(&mut ui, &mut input));
        input.move_scroll_gesture(
            &scene,
            &layout,
            Point {
                y: center.y + 10.0,
                ..center
            },
            at(1010),
        );
        assert!(flush(&mut ui, &mut input));
        assert_eq!(log(&ui), "press cancel ");
        assert!(
            !input
                .end_scroll_gesture(&scene, &layout, center, at(1100))
                .tap
        );
        assert!(!flush(&mut ui, &mut input));

        let (scene, layout) = prepare_list(&ui, &input, size);
        assert!(input.begin_scroll_gesture(
            &scene,
            &layout,
            center,
            at(2000),
            ScrollGestureKind::Touch
        ));
        assert!(flush(&mut ui, &mut input));
        assert!(
            input
                .end_scroll_gesture(&scene, &layout, center, at(2100))
                .tap
        );
        assert!(flush(&mut ui, &mut input));
        input.pointer_move(&scene, &layout, center);
        input.replay_tap_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert!(!flush(&mut ui, &mut input));
        assert!(ui.dispatch_at(&ui.render_shared(), &target.path, "clicked"));
        assert_eq!(log(&ui), "press release click ");

        let (scene, layout) = prepare_list(&ui, &input, size);
        input.key_press_with_scene(&scene, ActivationKey::Space);
        input.begin_key_button_hold(&scene, &layout, ActivationKey::Space, at(3000));
        assert!(flush(&mut ui, &mut input));
        let (target, event) = input
            .advance_button_hold(&scene, &layout, at(3800))
            .unwrap();
        assert_eq!(event, xrack_layout::ButtonHoldEvent::PressAndHold);
        assert!(ui.dispatch_at(&scene, &target.path, event.handler()));
        assert!(
            input
                .key_release_with_scene(&scene, ActivationKey::Space)
                .is_none()
        );
        assert!(flush(&mut ui, &mut input));
        assert_eq!(log(&ui), "press release ");
    }

    exercise(
        RepeatButtonsDemo::new(),
        |ui| ui.set_repeating(false),
        RepeatButtonsDemo::get_lifecycle,
    );
    exercise(
        interpret_controls_fixture("RepeatButtonsDemo"),
        |ui| ui.set("repeating", false.into()).unwrap(),
        |ui| match ui.get("lifecycle").unwrap() {
            Value::String(log) => log,
            other => panic!("expected a lifecycle log, got {other:?}"),
        },
    );
}

#[test]
fn promised_file_drops_validate_loaded_paths_and_deliver_only_complete_batches() {
    use std::sync::Arc;
    use xrack_layout::{FileDragInput, Interaction, Point, Size};
    use xrack_runtime::DragEvent;

    const ERROR: &str = "Could not read one or more dropped files.";

    fn exercise<C: Component>(mut ui: C, paths: Arc<[String]>) -> C {
        let viewport = Size::new(320.0, 310.0);
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
        let mut input = Interaction::default();
        let point = Point { x: 244.0, y: 110.0 };
        let extensions: Arc<[Option<String>]> = [Some("TXT".to_owned()), None].into();
        let scope = input.file_drop_scope(&layout);
        let target = scope
            .target_for_extensions(&scene, &layout, point, &extensions)
            .unwrap();
        assert_eq!(
            target.node_in(&scene).unwrap().strings("file-extensions"),
            [".txt", "md"]
        );
        assert!(
            scope
                .target_for_extensions(&scene, &layout, point, &[Some("png".into())])
                .is_none()
        );
        let offered = |sequence| FileDragInput::Offered {
            sequence,
            point,
            extensions: extensions.clone(),
        };
        let copied = |sequence, paths| FileDragInput::Copied {
            sequence,
            point,
            paths,
            target: target.clone(),
        };
        let preview = input.file_drag_event(&scene, &layout, offered(1));
        assert!(
            matches!(preview.events.as_slice(), [update] if matches!(update.event, DragEvent::Moved { .. }))
        );
        let wrong: Arc<[String]> = [std::env::temp_dir()
            .join("mismatch.png")
            .to_str()
            .unwrap()
            .to_owned()]
        .into();
        let rejected = input.file_drag_event(&scene, &layout, copied(1, wrong));
        assert!(
            matches!(rejected.events.as_slice(), [update] if matches!(update.event, DragEvent::Exited))
        );
        assert!(
            input
                .file_drag_event(&scene, &layout, copied(1, paths.clone()))
                .events
                .is_empty()
        );

        input.file_drag_event(&scene, &layout, offered(2));
        input.file_drag_event(&scene, &layout, FileDragInput::Left { sequence: 2 });
        let delivery = input.file_drag_event(&scene, &layout, copied(2, paths.clone()));
        assert!(matches!(delivery.events.as_slice(), [enter, drop]
            if matches!(&enter.event, DragEvent::FilesEntered(list) if list == &paths)
                && matches!(&drop.event, DragEvent::FilesDropped(list) if list == &paths)));
        for event in delivery.events {
            assert!(event.apply(&mut ui, &scene));
        }

        let failed = |sequence| FileDragInput::Failed {
            sequence,
            point,
            extensions: extensions.clone(),
            target: target.clone(),
            message: ERROR.into(),
        };
        let failure = input.file_drag_event(&scene, &layout, failed(3));
        assert!(matches!(failure.events.as_slice(), [failure]
            if matches!(&failure.event, DragEvent::FilesFailed(message) if message == ERROR)));
        for event in failure.events {
            assert!(event.apply(&mut ui, &scene));
        }
        assert!(
            input
                .file_drag_event(&scene, &layout, failed(3))
                .events
                .is_empty()
        );
        assert!(
            input
                .file_drag_event(&scene, &layout, copied(3, paths.clone()))
                .events
                .is_empty()
        );

        let mut changed_scene = scene.as_ref().clone();
        let changed_target = target.path.iter().fold(&mut changed_scene, |node, &index| {
            node.child_at_mut(index).unwrap()
        });
        changed_target.write_input("enabled", false);
        let changed_layout = xrack_layout::layout(&changed_scene, viewport, &mut FixedText);
        assert!(
            input
                .file_drag_event(&changed_scene, &changed_layout, copied(4, paths))
                .events
                .is_empty()
        );
        assert!(
            input
                .file_drag_event(&changed_scene, &changed_layout, failed(5))
                .events
                .is_empty()
        );
        ui
    }

    let paths: Arc<[String]> = ["巡检.TXT", "second.md"]
        .map(|name| std::env::temp_dir().join(name).to_str().unwrap().to_owned())
        .into();
    let aot = exercise(form_ui::FileDropDemo::new(), paths.clone());
    let interpreted = exercise(interpret_form_fixture("FileDropDemo"), paths.clone());
    assert_eq!(aot.get_paths(), paths.as_ref());
    assert_eq!(
        interpreted.get("paths").unwrap(),
        Value::StringList(paths.to_vec())
    );
    assert_eq!(aot.get_batches(), 1);
    assert_eq!(interpreted.get("batches").unwrap(), Value::Int(1));
    assert_eq!(aot.get_failure(), ERROR);
    assert_eq!(
        interpreted.get("failure").unwrap(),
        Value::String(ERROR.into())
    );
    assert_same_scene(&interpreted.render(), &aot.render());
}

#[test]
fn wheel_batches_choose_the_same_numeric_target_and_fall_through_at_bounds() {
    use controls_ui::WheelControlsDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Point, Size, WheelAdjustment};
    use xrack_runtime::{Length, WheelEvent};

    let mut actual = interpret_controls_fixture("WheelControlsDemo");
    let mut expected = WheelControlsDemo::new();
    let mut actual_input = Interaction::default();
    let mut expected_input = Interaction::default();
    let now = Instant::now();

    fn wheel(
        ui: &mut impl Component,
        input: &mut Interaction,
        path: &[usize],
        delta: f64,
        now: Instant,
    ) -> Option<WheelAdjustment> {
        let (scene, layout) = prepare_list(ui, input, Size::new(460.0, 310.0));
        let bounds = layout.at_path(path).unwrap().bounds;
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: bounds.x + bounds.width * 0.8,
                y: bounds.y + bounds.height * 0.5,
            },
        );
        let event = WheelEvent {
            delta_y: Length(delta),
            ..Default::default()
        };
        let adjustment = input.wheel_adjustment(&scene, &layout, event, now);
        match &adjustment {
            Some(WheelAdjustment::Range(input)) => {
                assert!(ui.adjust_range_at(&scene, &input.path, input.action))
            }
            Some(WheelAdjustment::Spin(input)) => {
                assert!(ui.control_at(&scene, &input.path, input.action))
            }
            _ => {}
        }
        adjustment
    }

    for (step, (path, delta)) in [
        (&[1, 0, 1][..], -14.0),
        (&[1, 0, 1], -14.0),
        (&[1, 0, 1], -28.0),
        (&[1, 0, 3], 28.0),
        (&[1, 0, 4], -84.0),
        (&[1, 0, 5], -56.0),
        (&[1, 0, 6], -56.0),
    ]
    .into_iter()
    .enumerate()
    {
        let now = now + Duration::from_millis(10 * step as u64);
        let outcome = wheel(&mut actual, &mut actual_input, path, delta, now);
        assert_eq!(
            outcome,
            wheel(&mut expected, &mut expected_input, path, delta, now)
        );
        if step == 2 {
            assert!(outcome.is_none());
        }
    }
    for (name, value) in [
        ("slider-value", Value::Float(5.0)),
        ("interval-end", Value::Float(7.0)),
        ("dial-value", Value::Float(1.0)),
        ("spin-value", Value::Int(14)),
        ("decimal-value", Value::Float(0.0)),
        ("releases", Value::Int(0)),
        ("edits", Value::Int(2)),
    ] {
        assert_eq!(actual.get(name).unwrap(), value);
    }
    assert_same_scene(&actual.render(), &expected.render());
}

#[test]
fn swipe_drag_prepares_only_the_requested_neighbor_and_commits_from_the_drag_position() {
    use navigation_ui::ModelSwipeDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size, StackTransitions};
    use xrack_runtime::{ControlAction, group_index};

    fn exercise(ui: &mut impl Component) {
        let size = Size::new(520.0, 286.0);
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        let details = input
            .accessibility_target(&scene, &frame, &[1, 1, 0, 2])
            .unwrap();
        input.focus_target(&scene, &frame, details);
        let view = scene.at_path(&[1]).unwrap();
        assert!(
            view.stack_view()
                .swipe_preview
                .as_ref()
                .unwrap()
                .page
                .is_none()
        );

        let start = Point { x: 430.0, y: 169.0 };
        let short = Point { x: 386.0, y: 169.0 };
        let now = Instant::now();
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(&scene, &frame, short, now + Duration::from_millis(18)));
        let (dragged, drag_frame) = prepare_list(ui, &input, size);
        let view = dragged.at_path(&[1]).unwrap();
        let (slot, prepared) = view
            .stack_view()
            .swipe_preview
            .as_ref()
            .unwrap()
            .page
            .as_ref()
            .unwrap();
        assert_eq!(*slot, 2);
        assert_eq!(group_index(view), Some(1));
        assert!(prepared.find("details").is_some());
        assert!(view.children[0].children.is_empty());
        assert!(view.children[2].children.is_empty());
        assert!(drag_frame.at_path(&[1]).unwrap().swipe_preview.is_some());
        assert!(
            input
                .accessibility_target(&dragged, &drag_frame, &[1, 2, 0, 2])
                .is_none()
        );
        assert!(!ui.dispatch_at(&dragged, &[1, 2, 0, 1], "clicked"));
        assert!(input.is_focused(&[1, 1, 0, 2]));

        let released = now + Duration::from_millis(45);
        let release = input.end_scroll_gesture(&dragged, &drag_frame, short, released);
        assert!(release.control.is_none() && !release.tap);
        assert!(input.scroll_motion_deadline().is_some());
        input.advance_scroll_motion(&dragged, &drag_frame, released + Duration::from_millis(181));
        let (scene, frame) = prepare_list(ui, &input, size);
        assert!(
            scene
                .at_path(&[1])
                .unwrap()
                .stack_view()
                .swipe_preview
                .as_ref()
                .unwrap()
                .page
                .is_none()
        );
        assert_eq!(group_index(scene.at_path(&[1]).unwrap()), Some(1));
        assert!(input.is_focused(&[1, 1, 0, 2]));

        let now = released + Duration::from_millis(240);
        // Release after a quick movement well below the normal distance threshold.
        let first_sample = Point {
            x: start.x - 22.0,
            y: start.y,
        };
        let short_flick = Point {
            x: start.x - 49.0,
            y: start.y,
        };
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(
            &scene,
            &frame,
            first_sample,
            now + Duration::from_millis(10)
        ));
        assert!(input.move_scroll_gesture(
            &scene,
            &frame,
            short_flick,
            now + Duration::from_millis(24)
        ));
        let (dragged, drag_frame) = prepare_list(ui, &input, size);
        let committed = now + Duration::from_millis(30);
        let action = input
            .end_scroll_gesture(&dragged, &drag_frame, short_flick, committed)
            .control
            .unwrap();
        assert_eq!(action.action, ControlAction::Select(2));
        assert!(ui.control_at(&dragged, &action.path, action.action));
        let (after, layout) = prepare_list(ui, &input, size);
        input.reconcile(&after, &layout);
        let mut transitions = StackTransitions::default();
        transitions.update_with_input(
            (&dragged, &drag_frame),
            (&after, &layout),
            committed,
            Some(&input),
        );
        let incoming = transitions.at(&[1]).unwrap().incoming_offset();
        assert!((incoming - (1.0 - 49.0 / 488.0)).abs() < 1e-6);
        assert!(input.is_focused(&[1, 2, 0, 1]));
        assert!(
            after
                .at_path(&[1])
                .unwrap()
                .stack_view()
                .swipe_preview
                .as_ref()
                .unwrap()
                .page
                .is_none()
        );
    }

    let mut interpreted = interpret_navigation_fixture("ModelSwipeDemo");
    let mut aot = ModelSwipeDemo::new();
    exercise(&mut interpreted);
    exercise(&mut aot);
    assert_eq!(interpreted.get("page-changes"), Ok(1_i64.into()));
    assert_eq!(aot.get_page_changes(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn uniform_transform_preserves_hit_testing_and_rotated_slider_coordinates() {
    use layout_ui::TransformDemo;
    use xrack_layout::{Interaction, Point, Size, SliderGeometry};
    use xrack_runtime::Orientation;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/layout/layout.xr"),
        "layout.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TransformDemo")
        .unwrap();
    let mut expected = TransformDemo::new();

    fn exercise(ui: &mut impl Component) {
        assert!(ui.dispatch_at(&ui.render(), &[3], "clicked"));
        let mut input = Interaction::default();
        let size = Size::new(460.0, 286.0);
        let (scene, layout) = prepare_list(ui, &input, size);
        let hot = layout.at_path(&[1, 0, 0]).unwrap();
        let center = hot.map_to_window(Point {
            x: hot.bounds.x + hot.bounds.width / 2.0,
            y: hot.bounds.y + hot.bounds.height / 2.0,
        });
        input.pointer_move(&scene, &layout, center);
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert_eq!(target.path, [1, 0, 0]);
        assert!(ui.dispatch_at(&scene, &target.path, "clicked"));

        let (scene, layout) = prepare_list(ui, &input, size);
        let path = [1, 1];
        let slider = layout.at_path(&path).unwrap();
        let geometry = SliderGeometry::new(slider.bounds, Orientation::Horizontal);
        let start = slider.map_to_window(geometry.position(0.0));
        let end = slider.map_to_window(geometry.position(0.7));
        assert!(input.range_pointer_press(&scene, &layout, start));
        if let Some(action) = input.slider_press(&scene, &layout) {
            ui.adjust_range_at(&scene, &action.path, action.action);
        }
        input.pointer_move(&scene, &layout, end);
        let drag = input.slider_drag(&scene, &layout).unwrap();
        assert!(ui.adjust_range_at(&scene, &drag.path, drag.action));
        let (scene, layout) = prepare_list(ui, &input, size);
        let release = input.slider_release(&scene, &layout).unwrap();
        assert!(ui.adjust_range_at(&scene, &release.path, release.action));
    }
    exercise(&mut actual);
    exercise(&mut expected);
    assert_eq!(actual.get("clicks").unwrap(), Value::Int(1));
    assert_eq!(actual.get("scale-factor").unwrap(), Value::Float(0.75));
    assert!((expected.get_amount() - 0.7).abs() < 0.001);
    assert_eq!(
        actual.get("amount").unwrap(),
        Value::Float(expected.get_amount())
    );
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn untyped_input_rechecks_container_state_and_keeps_gesture_cleanup() {
    use std::{cell::Cell, rc::Rc};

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
    let paths: [&[usize]; 5] = [
        &[0, 0, 0],
        &[1, 0, 0],
        &[2, 0, 0],
        &[3, 0, 0, 0],
        &[4, 0, 0, 0],
    ];
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        for path in paths {
            assert!(ui.dispatch_at(scene, path, "clicked"), "{path:?}");
        }
    }
    actual
        .on("read-popup-check", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner
                        .set("popup-open", false.into())
                        .map_err(|error| error.to_string())?;
                }
                Ok(Some(false.into()))
            })
        })
        .unwrap();
    expected.on_read_popup_check({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_popup_open(false);
            false
        }
    });
    assert!(!actual.dispatch_at(&actual_scene, &[3, 0, 0, 2], "clicked"));
    assert!(!expected.dispatch_at(&expected_scene, &[3, 0, 0, 2], "clicked"));
    assert_eq!(actual.get("popup-open"), Ok(false.into()));
    assert!(!expected.get_popup_open());
    for property in ["checked", "dialog-open", "drawer-open", "popup-open"] {
        actual.set(property, false.into()).unwrap();
    }
    actual
        .set("side", xrack_runtime::SwipeSide::Right.into())
        .unwrap();
    expected.set_checked(false);
    expected.set_dialog_open(false);
    expected.set_drawer_open(false);
    expected.set_popup_open(false);
    expected.set_side(xrack_runtime::SwipeSide::Right);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        for path in paths {
            assert!(!ui.dispatch_at(scene, path, "clicked"), "{path:?}");
        }
        let hover = [3, 0, 0, 1];
        assert!(!ui.dispatch_at(scene, &hover, "entered"));
        assert!(ui.dispatch_at(scene, &hover, "exited"));
        assert!(ui.dispatch_at(scene, &[4, 1, 0, 0], "clicked"));
    }
    let events = "group;dialog;drawer;popup;left;exited-popup;content;";
    assert_eq!(actual.get("events"), Ok(Value::String(events.into())));
    assert_eq!(expected.get_events(), events);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn typed_wheel_routes_share_coordinates_modifiers_and_acceptance() {
    use layout_ui::WheelDemo;
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::{EventResult, KeyModifiers, Length, WheelEvent};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/layout/layout.xr"),
        "layout.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("WheelDemo")
        .unwrap();
    let mut expected = WheelDemo::new();

    fn wheel(ui: &mut impl Component, control: bool) -> EventResult {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(460.0, 300.0));
        input.pointer_move(&scene, &layout, Point { x: 80.0, y: 100.0 });
        input
            .wheel_route(
                &scene,
                &layout,
                WheelEvent {
                    delta_y: Length(-28.0),
                    lines_y: -1.0,
                    is_line: true,
                    modifiers: KeyModifiers {
                        control,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap()
            .dispatch(ui, &scene)
    }

    assert_eq!(wheel(&mut actual, false), EventResult::Reject);
    assert_eq!(wheel(&mut expected, false), EventResult::Reject);
    assert_eq!(actual.get("inner-events").unwrap(), Value::Int(1));
    assert_eq!(actual.get("outer-events").unwrap(), Value::Int(1));
    assert_eq!(wheel(&mut actual, true), EventResult::Accept);
    assert_eq!(wheel(&mut expected, true), EventResult::Accept);
    assert_eq!(actual.get("outer-events").unwrap(), Value::Int(1));
    assert_eq!(actual.get("last-lines").unwrap(), Value::Float(-1.0));
    assert_eq!(
        actual.get("last-x").unwrap(),
        Value::Length(expected.get_last_x())
    );
    assert_eq!(
        actual.get("last-y").unwrap(),
        Value::Length(expected.get_last_y())
    );
    assert_eq!(
        actual.get("zoom").unwrap(),
        Value::Float(expected.get_zoom())
    );
    assert!(expected.get_zoom() > 1.0);
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn hover_observers_publish_nested_state_before_callbacks_in_both_modes() {
    use layout_ui::HoverDemo;
    use xrack_layout::{HoverObservers, Interaction, Point, Size};
    use xrack_runtime::CursorShape;

    let mut actual = interpret_layout_fixture("HoverDemo");
    let mut expected = HoverDemo::new();
    let mut actual_hover = HoverObservers::default();
    let mut expected_hover = HoverObservers::default();
    let point = Point { x: 70.0, y: 128.0 };

    fn sync(ui: &mut impl Component, observers: &mut HoverObservers, point: Option<Point>) {
        let input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(420.0, 240.0));
        for event in observers.sync(&input, &scene, &layout, point) {
            event.apply(ui, &scene);
        }
    }

    sync(&mut actual, &mut actual_hover, Some(point));
    sync(&mut expected, &mut expected_hover, Some(point));
    assert_eq!(actual_hover.cursor_shape(), CursorShape::Pointer);
    assert_eq!(actual_hover.cursor_shape(), expected_hover.cursor_shape());
    assert_eq!(actual.get("both-on-entry").unwrap(), Value::Bool(true));
    let next = Some(Point { x: 90.0, y: 132.0 });
    sync(&mut actual, &mut actual_hover, next);
    sync(&mut expected, &mut expected_hover, next);
    assert_eq!(actual.get("button-moves").unwrap(), Value::Int(1));
    actual.set("block-inner", true.into()).unwrap();
    expected.set_block_inner(true);
    sync(&mut actual, &mut actual_hover, next);
    sync(&mut expected, &mut expected_hover, next);
    assert_eq!(actual.get("area-hovered").unwrap(), Value::Bool(false));
    assert_eq!(actual.get("area-exits").unwrap(), Value::Int(1));
    actual.set("inner-enabled", false.into()).unwrap();
    expected.set_inner_enabled(false);
    sync(&mut actual, &mut actual_hover, next);
    sync(&mut expected, &mut expected_hover, next);
    assert_eq!(actual_hover.cursor_shape(), CursorShape::Crosshair);
    assert_eq!(actual.get("button-exits").unwrap(), Value::Int(1));
    sync(&mut actual, &mut actual_hover, None);
    sync(&mut expected, &mut expected_hover, None);
    assert_eq!(actual.get("area-exits").unwrap(), Value::Int(2));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn pointer_sequences_publish_release_before_click_and_keep_touch_rows_live() {
    use layout_ui::PointerDemo;
    use std::time::Instant;
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::{KeyModifiers, PointerEvent, PointerEventKind, TouchPoints};

    let mut actual = interpret_layout_fixture("PointerDemo");
    let mut expected = PointerDemo::new();

    fn exercise(
        ui: &mut impl Component,
        mut points: impl FnMut(&mut dyn Component, &[xrack_runtime::TouchPoint]),
    ) {
        let input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(420.0, 270.0));
        let point = Point { x: 70.0, y: 92.0 };
        let moved = Point { x: 85.0, y: 102.0 };
        let now = Instant::now();
        let modifiers = KeyModifiers {
            shift: true,
            ..Default::default()
        };
        let event = PointerEvent {
            modifiers,
            ..Default::default()
        };
        let (mut mouse, down) = input
            .begin_pointer_sequence(&scene, &layout, point, event, now)
            .unwrap();
        let target = mouse.target().path.clone();
        assert!(down.apply(ui, &scene));
        assert!(
            mouse
                .sample(
                    &input,
                    &scene,
                    &layout,
                    moved,
                    PointerEventKind::Move,
                    modifiers
                )
                .unwrap()
                .apply(ui, &scene)
        );
        assert!(
            mouse
                .sample(
                    &input,
                    &scene,
                    &layout,
                    moved,
                    PointerEventKind::Up,
                    modifiers
                )
                .unwrap()
                .apply(ui, &scene)
        );
        assert!(ui.dispatch_at(&scene, &target, "clicked"));

        let (first, down) = input
            .begin_pointer_sequence(
                &scene,
                &layout,
                point,
                PointerEvent {
                    is_touch: true,
                    touch_finger_id: 1,
                    ..event
                },
                now,
            )
            .unwrap();
        assert!(down.apply(ui, &scene));
        let (mut second, down) = input
            .begin_pointer_sequence(
                &scene,
                &layout,
                moved,
                PointerEvent {
                    is_touch: true,
                    touch_finger_id: 2,
                    ..event
                },
                now,
            )
            .unwrap();
        assert!(down.apply(ui, &scene));
        let handle = scene.at_path(&target).unwrap().pointer_handle().unwrap();
        let model: TouchPoints = handle.touch_points();
        let both = model.snapshot();
        assert_eq!(both.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 2]);
        points(ui, &both);
        assert!(first.cancel(modifiers).apply(ui, &scene));
        let remaining = model.snapshot();
        assert_eq!(remaining.iter().map(|p| p.id).collect::<Vec<_>>(), [2]);
        points(ui, &remaining);
        assert!(
            second
                .sample(
                    &input,
                    &scene,
                    &layout,
                    moved,
                    PointerEventKind::Up,
                    modifiers
                )
                .unwrap()
                .apply(ui, &scene)
        );
        assert!(model.snapshot().is_empty());
        points(ui, &[]);
    }

    let mut actual_states = Vec::new();
    let mut expected_states = Vec::new();
    let capture =
        |states: &mut Vec<_>, ui: &mut dyn Component, points: &[xrack_runtime::TouchPoint]| {
            let scene = ui.render();
            let marks = scene.at_path(&[1, 0, 0, 0, 1]).unwrap();
            assert_eq!(marks.children.len(), points.len());
            states.push((points.to_vec(), marks.clone()));
        };
    exercise(&mut actual, |ui, points| {
        capture(&mut actual_states, ui, points)
    });
    exercise(&mut expected, |ui, points| {
        capture(&mut expected_states, ui, points)
    });
    assert_eq!(actual_states.len(), expected_states.len());
    for ((actual_points, actual_scene), (expected_points, expected_scene)) in
        actual_states.iter().zip(&expected_states)
    {
        assert_eq!(actual_points, expected_points);
        assert_same_scene(actual_scene, expected_scene);
    }
    assert_eq!(actual.get("click-saw-up").unwrap(), Value::Bool(true));
    assert_eq!(
        actual.get("moves").unwrap(),
        Value::Int(expected.get_moves())
    );
    assert_eq!(actual.get("active-touches").unwrap(), Value::Int(0));
    assert_eq!(actual.get("last-finger-id").unwrap(), Value::Int(2));
    assert_eq!(actual.get("shift-held").unwrap(), Value::Bool(true));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn accepted_buttons_pass_primary_clicks_through_to_lower_controls() {
    use layout_ui::PointerPassThroughDemo;
    use std::time::Instant;
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::{KeyModifiers, PointerButton, PointerEvent, PointerEventKind};

    let mut actual = interpret_layout_fixture("PointerPassThroughDemo");
    let mut expected = PointerPassThroughDemo::new();
    actual.set("secondary-only", true.into()).unwrap();
    expected.set_secondary_only(true);
    fn exercise(ui: &mut impl Component) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(420.0, 210.0));
        let point = Point { x: 65.0, y: 101.0 };
        let now = Instant::now();
        assert!(
            input
                .begin_pointer_sequence(&scene, &layout, point, PointerEvent::default(), now)
                .is_none()
        );
        input.pointer_move(&scene, &layout, point);
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert!(ui.dispatch_at(&scene, &target.path, "clicked"));

        let event = PointerEvent {
            button: PointerButton::Secondary,
            ..Default::default()
        };
        let (mut secondary, down) = input
            .begin_pointer_sequence(&scene, &layout, point, event, now)
            .unwrap();
        assert!(down.apply(ui, &scene));
        let up = secondary
            .sample(
                &input,
                &scene,
                &layout,
                point,
                PointerEventKind::Up,
                KeyModifiers::default(),
            )
            .unwrap();
        assert!(up.apply(ui, &scene));
    }
    exercise(&mut actual);
    exercise(&mut expected);
    assert_eq!(actual.get("lower-clicks").unwrap(), Value::Int(1));
    assert_eq!(actual.get("overlay-clicks").unwrap(), Value::Int(0));
    assert_eq!(actual.get("secondary-releases").unwrap(), Value::Int(1));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn drag_delivery_requires_a_static_element_path_in_its_component() {
    use xrack_runtime::{DragAction, DragEvent};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RepeatedDragRoutingParity")
        .unwrap();
    let mut compiled = expressions_ui::RepeatedDragRoutingParity::new();
    for ui in [&mut actual as &mut dyn Component, &mut compiled] {
        let scene = ui.render_shared();
        assert_eq!(scene.at_path(&[0, 0]).unwrap().kind, ItemKind::DragArea);
        for event in [DragEvent::Started, DragEvent::Finished(DragAction::Copy)] {
            assert!(!ui.drag_event_at(&scene, &[0, 0], &event));
            assert!(ui.drag_event_at(&scene, &[1], &event));
        }
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn internal_and_file_drag_events_match_generated_components() {
    use std::sync::Arc;
    use xrack_layout::{FileDragInput, Interaction, Point, Size};
    use xrack_runtime::{DragAction, DragEvent, Length};

    fn drop_card(ui: &mut impl Component) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(560.0, 258.0));
        let target = Point { x: 420.0, y: 117.0 };
        input.arm_drag(&scene, &layout, Point { x: 102.0, y: 117.0 });
        let action = Some(DragAction::Copy);
        let moved = input.drag_motion(&scene, &layout, target, action);
        assert!(moved.captured);
        for event in moved.events {
            assert!(event.apply(ui, &scene));
        }
        let done = input.finish_drag(&scene, &layout, target, action);
        for event in done.events {
            assert!(event.apply(ui, &scene));
        }
    }

    fn drop_files(ui: &mut impl Component, paths: Arc<[String]>) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(536.0, 310.0));
        let point = Point { x: 120.0, y: 110.0 };
        let scope = input.file_drop_scope(&layout);
        let target = scope.target(&scene, &layout, point, &paths).unwrap();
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
            for event in input.file_drag_event(&scene, &layout, command).events {
                assert!(event.apply(ui, &scene));
            }
        }
    }

    let mut actual = interpret_form_fixture("DragDropDemo");
    let mut expected = form_ui::DragDropDemo::new();
    drop_card(&mut actual);
    drop_card(&mut expected);
    assert_eq!(
        actual.get("trace").unwrap(),
        Value::String("start-enter-drop-finish".into())
    );
    assert_eq!(
        actual.get("received").unwrap(),
        Value::String(expected.get_received())
    );
    assert_eq!(
        actual.get("result").unwrap(),
        Value::DragAction(expected.get_result())
    );
    for ui in [&mut actual as &mut dyn Component, &mut expected] {
        let scene = ui.render_shared();
        let source = [1];
        let target = [2];
        let moved = DragEvent::Moved {
            x: Length(12.5),
            y: Length(9.0),
        };
        assert!(!ui.drag_event_at(&scene, &source, &moved));
        assert!(ui.drag_event_at(&scene, &target, &moved));
        assert!(!ui.drag_event_at(&scene, &target, &DragEvent::Started));
        assert!(ui.drag_event_at(&scene, &target, &DragEvent::Exited));
    }
    assert_eq!(actual.get("last-x"), Ok(Value::Length(Length(12.5))));
    assert_eq!(expected.get_last_x(), Length(12.5));
    assert_eq!(actual.get("trace"), Ok(Value::String(expected.get_trace())));
    assert_eq!(expected.get_trace(), "start-enter-drop-finish-exit");
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());

    let mut actual = interpret_form_fixture("FileDropDemo");
    let mut expected = form_ui::FileDropDemo::new();
    let paths: Arc<[String]> = [std::env::temp_dir()
        .join("photo.png")
        .to_str()
        .unwrap()
        .into()]
    .into();
    drop_files(&mut actual, paths.clone());
    drop_files(&mut expected, paths.clone());
    assert_eq!(actual.get("batches").unwrap(), Value::Int(1));
    assert_eq!(
        actual.get("paths").unwrap(),
        Value::StringList(paths.to_vec())
    );
    assert_eq!(expected.get_paths(), paths.as_ref());
    for ui in [&mut actual as &mut dyn Component, &mut expected] {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(536.0, 310.0), &mut FixedText);
        let target = Interaction::default()
            .file_drop_scope(&layout)
            .target(&scene, &layout, Point { x: 120.0, y: 110.0 }, &paths)
            .unwrap();
        assert!(ui.drag_event_at(
            &scene,
            &target.path,
            &DragEvent::FilesEntered(paths.clone())
        ));
    }
    assert_eq!(actual.get("preview"), Ok(Value::StringList(paths.to_vec())));
    assert_eq!(expected.get_preview(), paths.as_ref());
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());
}

#[test]
fn switch_drag_previews_then_commits_one_change_in_both_backends() {
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size, ToggleGeometry};
    use xrack_runtime::ControlAction;

    fn exercise<C: Component>(
        mut ui: C,
        state: impl Fn(&C) -> (bool, i64),
        enable: impl Fn(&mut C, bool),
        rtl: bool,
    ) {
        if !rtl {
            assert!(ui.dispatch("flip", "clicked"));
        }
        let size = Size::new(464.0, 310.0);
        let path = [1, 1];
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(&ui, &input, size);
        let item = frame.at_path(&path).unwrap();
        let geometry = ToggleGeometry::new(
            scene.at_path(&path).unwrap(),
            item.bounds,
            item.layout_direction,
        );
        let start = Point {
            x: geometry.indicator.x + geometry.indicator.width * 0.5,
            y: geometry.indicator.y + geometry.indicator.height * 0.5,
        };
        let now = Instant::now();
        let off = if rtl { 1.0 } else { -1.0 };
        let toward_off = Point {
            x: start.x + off * 13.5,
            ..start
        };
        let toward_on = Point {
            x: start.x - off * 13.5,
            ..start
        };
        assert!(input.begin_scroll_gesture(
            &scene,
            &frame,
            start,
            now,
            ScrollGestureKind::MouseControl
        ));
        assert!(input.move_scroll_gesture(
            &scene,
            &frame,
            toward_off,
            now + Duration::from_millis(40)
        ));
        assert_eq!(state(&ui), (true, 0));
        let (_, preview) = prepare_list(&ui, &input, size);
        assert_eq!(preview.at_path(&path).unwrap().switch_position, Some(0.25));
        let release =
            input.end_scroll_gesture(&scene, &frame, toward_off, now + Duration::from_millis(80));
        assert!(!release.tap);
        let action = release.control.unwrap();
        assert_eq!(action.action, ControlAction::SetSwitch(false));
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui), (false, 1));
        assert!(!ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui), (false, 1));
        assert!(!input.has_switch_preview());

        let (scene, frame) = prepare_list(&ui, &input, size);
        let now = now + Duration::from_millis(100);
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        let no_change =
            input.end_scroll_gesture(&scene, &frame, toward_off, now + Duration::from_millis(40));
        assert!(!no_change.tap && no_change.control.is_none());

        let now = now + Duration::from_millis(80);
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(
            &scene,
            &frame,
            toward_on,
            now + Duration::from_millis(20)
        ));
        input.cancel_scroll_gesture();
        assert!(!input.has_switch_preview());
        assert!(
            input
                .end_scroll_gesture(&scene, &frame, toward_on, now + Duration::from_millis(40))
                .control
                .is_none()
        );

        let now = now + Duration::from_millis(80);
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(
            &scene,
            &frame,
            toward_on,
            now + Duration::from_millis(20)
        ));
        enable(&mut ui, false);
        let (scene, frame) = prepare_list(&ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(!input.has_switch_preview());
        enable(&mut ui, true);
        let (scene, frame) = prepare_list(&ui, &input, size);
        let cancelled =
            input.end_scroll_gesture(&scene, &frame, toward_on, now + Duration::from_millis(40));
        assert!(!cancelled.tap && cancelled.control.is_none());
        assert_eq!(state(&ui), (false, 1));

        let now = now + Duration::from_millis(80);
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        let release =
            input.end_scroll_gesture(&scene, &frame, toward_on, now + Duration::from_millis(40));
        let action = release.control.unwrap();
        assert_eq!(action.action, ControlAction::SetSwitch(true));
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui), (true, 2));
    }

    for rtl in [true, false] {
        exercise(
            controls_ui::DirectionalFeedbackDemo::new(),
            |ui| (ui.get_wireless(), ui.get_wireless_changes()),
            |ui, enabled| ui.set_wireless_enabled(enabled),
            rtl,
        );
        exercise(
            interpret_controls_fixture("DirectionalFeedbackDemo"),
            |ui| {
                let wireless = ui.get("wireless").unwrap() == Value::Bool(true);
                let Value::Int(changes) = ui.get("wireless-changes").unwrap() else {
                    panic!("expected switch change count");
                };
                assert_eq!(ui.take_error(), None);
                (wireless, changes)
            },
            |ui, enabled| ui.set("wireless-enabled", enabled.into()).unwrap(),
            rtl,
        );
    }
}

#[test]
fn custom_switch_thumb_tracks_the_gesture_and_keeps_the_switch_as_input_owner() {
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size};
    use xrack_runtime::ControlAction;

    fn exercise<C: Component>(mut ui: C, state: impl Fn(&C) -> (bool, i64), rtl: bool) {
        if !rtl {
            assert!(ui.dispatch("flip", "clicked"));
        }
        let size = Size::new(464.0, 310.0);
        let path = [1, 7];
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(&ui, &input, size);
        let item = frame.at_path(&path).unwrap();
        let track = item.child_at(1).unwrap().bounds;
        let thumb = item.child_at(0).unwrap().bounds;
        assert_eq!(track.width, 64.0);
        assert_eq!(thumb.width, 32.0);
        assert_eq!(thumb.height, 18.0);
        let start = Point {
            x: thumb.x + thumb.width * 0.5,
            y: thumb.y + thumb.height * 0.5,
        };
        input.pointer_move(&scene, &frame, start);
        let pressed = input.hovered.as_ref().unwrap();
        assert_eq!(pressed.path, path);
        assert_eq!(pressed.element_id(), Some("custom"));

        let now = Instant::now();
        let dx = if rtl { -24.0 } else { 24.0 };
        let end = Point {
            x: start.x + dx,
            ..start
        };
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(25)));
        let (_, preview) = prepare_list(&ui, &input, size);
        let preview = preview.at_path(&path).unwrap();
        assert_eq!(preview.switch_position, Some(0.75));
        assert_eq!(preview.child_at(0).unwrap().bounds.x, thumb.x + dx);
        assert_eq!(preview.child_at(1).unwrap().bounds, track);
        assert_eq!(state(&ui), (false, 0));

        let action = input
            .end_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(50))
            .control
            .unwrap();
        assert_eq!(action.path, path);
        assert_eq!(action.action, ControlAction::SetSwitch(true));
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui), (true, 1));
        let (_, committed) = prepare_list(&ui, &input, size);
        let committed = committed.at_path(&path).unwrap();
        assert_eq!(committed.switch_position, None);
        assert_eq!(
            committed.child_at(0).unwrap().bounds.x,
            thumb.x + dx.signum() * 32.0
        );
    }

    for rtl in [true, false] {
        exercise(
            controls_ui::DirectionalFeedbackDemo::new(),
            |ui| (ui.get_custom_enabled(), ui.get_custom_changes()),
            rtl,
        );
        exercise(
            interpret_controls_fixture("DirectionalFeedbackDemo"),
            |ui| {
                let checked = ui.get("custom-enabled").unwrap() == Value::Bool(true);
                let Value::Int(changes) = ui.get("custom-changes").unwrap() else {
                    panic!("expected switch change count");
                };
                assert_eq!(ui.take_error(), None);
                (checked, changes)
            },
            rtl,
        );
    }
}

#[test]
fn scroll_activity_is_visible_during_touch_and_mouse_capture_in_both_engines() {
    use xrack_layout::Size;

    fn exercise<C: Component>(component: C, state: impl Fn(&C) -> (bool, bool, bool)) {
        let mut ui = ui_driver::UiDriver::new(component, FixedText, Size::new(332.0, 180.0));
        assert_eq!(state(ui.component()), (false, false, false));
        assert!(ui.drag_scroll_bar_with("bar", 0.55, false, |ui| {
            let (active, pressed, _) = state(ui.component());
            assert!(active && pressed);
            true
        }));
        ui.update(|_| {});
        assert!(!state(ui.component()).1);
        assert!(ui.drag_scroll_bar_with("bar", 0.25, true, |ui| {
            assert_eq!(state(ui.component()), (true, true, false));
            true
        }));
        ui.update(|_| {});
        assert_eq!(state(ui.component()), (true, false, false));
    }

    exercise(list_ui::ScrollVisualMetricsDemo::new(), |ui| {
        (
            ui.get_bar_active(),
            ui.get_bar_pressed(),
            ui.get_bar_hovered(),
        )
    });
    exercise(interpret_list_fixture("ScrollVisualMetricsDemo"), |ui| {
        let read = |name| ui.get(name).unwrap() == Value::Bool(true);
        (read("bar-active"), read("bar-pressed"), read("bar-hovered"))
    });
}

#[test]
fn retained_frames_cannot_reschedule_dropped_components_in_both_backends() {
    use xrack_layout::{FrameCache, Interaction, Size, WindowEffects, prepare_scene_with_input};
    use xrack_runtime::TimerQueue;

    fn retain_frame(component: impl Component) {
        let mut cache = FrameCache::default();
        let input = Interaction::default();
        let size = Size::new(200.0, 100.0);
        let frame = cache.prepare(component.render_shared(), size, &input, |scene| {
            prepare_scene_with_input(&component, scene, size, &mut ui_driver::FixedText, &input)
        });
        let later = std::time::Instant::now();
        let effects: WindowEffects = frame.window_effects();
        assert_eq!(effects.timers().count(), 1);
        let mut queue = TimerQueue::default();
        queue.sync(later, effects.timers());
        assert!(queue.deadline().is_some());

        drop(component);
        assert_eq!(effects.timers().count(), 0);
        assert_eq!(frame.window_effects().timers().count(), 0);
        queue.sync(later, frame.window_effects().timers());
        assert!(queue.deadline().is_none());
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    retain_frame(program.create("TimerRevisionParity").unwrap());
    retain_frame(expressions_ui::TimerRevisionParity::new());
}
