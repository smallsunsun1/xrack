use crate::*;

#[test]
fn states_choose_the_first_condition_and_only_evaluate_the_selected_binding() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::Length;

    let mut ui = StatesDemo::new();
    let calls = Rc::new(Cell::new(0));
    let called = calls.clone();
    ui.on_base_width(move || {
        called.set(called.get() + 1);
        Length(96.0)
    });
    ui.set_level(2);
    let alert = ui.render_shared();
    assert_eq!(alert.find("tile").unwrap().length("width"), Some(280.0));
    assert_eq!(alert.find("caption").unwrap().text("text"), Some("Alert"));
    assert!(alert.find("badge").unwrap().is_visible());
    let leds = &alert.find("status-leds").unwrap().children[0].children;
    assert_eq!(leds[0].color("background"), Some(Color(0x314051ff)));
    assert_eq!(leds[2].color("background"), Some(Color(0x9adcb7ff)));
    assert_eq!(calls.get(), 0);
    ui.set_level(1);
    let warning = ui.render_shared();
    assert_eq!(warning.find("tile").unwrap().length("width"), Some(168.0));
    assert!(!warning.find("badge").unwrap().is_visible());
    assert_eq!(calls.get(), 0);
    ui.set_level(0);
    let normal = ui.render_shared();
    assert_eq!(normal.find("tile").unwrap().length("width"), Some(96.0));
    assert_eq!(normal.find("caption").unwrap().text("text"), Some("Normal"));
    assert_eq!(calls.get(), 1);
    assert!(Rc::ptr_eq(&normal, &ui.render_shared()));
    assert_eq!(calls.get(), 1);

    let mut bound = StatesDemo::new();
    bound.set_level(2);
    let previous = bound.render_shared();
    bound.set_baseline(Length(124.0));
    assert!(Rc::ptr_eq(&previous, &bound.render_shared()));
    bound.set_level(0);
    assert_eq!(
        bound.render().find("tile").unwrap().length("width"),
        Some(124.0)
    );
}

#[test]
fn a_close_guard_can_keep_the_window_open_and_retry_after_confirmation() {
    use xrack_runtime::{NativeDialogQueue, NativeDialogResult};

    let mut ui = CloseGuardDemo::new();
    assert!(ui.close_requested());
    assert!(ui.render_shared().native_dialogs().is_empty());
    ui.set_dirty(true);
    ui.set_draft("Draft".into());

    assert!(ui.dispatch("close-window", "clicked"));
    assert!(ui.dispatch("close-window", "clicked"));
    assert!(ui.take_window_close_request());
    assert!(!ui.take_window_close_request());
    assert!(!ui.close_requested());

    let mut queue = NativeDialogQueue::default();
    let scene = ui.render_shared();
    queue.sync(&[&scene.native_dialogs()[0]]);
    let request = queue.begin_next().unwrap();
    assert!(queue.complete(
        request.id,
        NativeDialogResult::Button(StandardButtonKind::Cancel)
    ));
    assert!(ui.get_dirty());
    assert_eq!(ui.get_draft(), "Draft");
    assert!(!ui.take_window_close_request());

    assert!(!ui.close_requested());
    let scene = ui.render_shared();
    queue.sync(&[&scene.native_dialogs()[0]]);
    let request = queue.begin_next().unwrap();
    assert!(queue.complete(
        request.id,
        NativeDialogResult::Button(StandardButtonKind::Ok)
    ));
    assert!(!ui.get_dirty());
    assert!(ui.take_window_close_request());
    assert!(ui.close_requested());
    assert_eq!(ui.get_requests(), 4);
    assert!(ui.render_shared().native_dialogs().is_empty());
}

#[test]
fn messages_and_file_panels_share_request_order_and_preserve_each_button_result() {
    use xrack_runtime::{
        FileDialogMode, MessageButtons, MessageLevel, NativeDialogOptions, NativeDialogQueue,
        NativeDialogResult,
    };

    let mut message = MessageDialogDemo::new();
    message.set_confirm_enabled(false);
    message.invoke_ask();
    assert!(message.render_shared().native_dialogs().is_empty());
    message.set_confirm_enabled(true);
    message.invoke_ask();
    let message_scene = message.render_shared();

    let mut files = FileDialogDemo::new();
    files.invoke_choose(FileDialogMode::OpenFile);
    let file_scene = files.render_shared();
    let mut queue = NativeDialogQueue::default();
    queue.sync(&[
        &file_scene.native_dialogs()[0],
        &message_scene.native_dialogs()[0],
    ]);
    let prompt = queue.begin_next().unwrap();
    let NativeDialogOptions::Message(options) = prompt.options.as_ref() else {
        panic!("the message was requested first")
    };
    assert_eq!(options.buttons, MessageButtons::YesNoCancel);
    assert_eq!(options.level, MessageLevel::Warning);
    assert!(queue.begin_next().is_none());
    assert!(queue.complete(
        prompt.id,
        NativeDialogResult::Button(StandardButtonKind::No)
    ));
    assert_eq!(message.get_answer(), StandardButtonKind::No);
    assert_eq!(message.get_rejects(), 1);

    let file = queue.begin_next().unwrap();
    assert!(matches!(
        file.options.as_ref(),
        NativeDialogOptions::File(_)
    ));
    assert!(queue.complete(file.id, NativeDialogResult::Canceled));
    assert_eq!(files.get_status(), "Canceled");

    for button in [StandardButtonKind::Yes, StandardButtonKind::Cancel] {
        message.invoke_ask();
        let scene = message.render_shared();
        queue.sync(&[&scene.native_dialogs()[0]]);
        let current = queue.begin_next().unwrap();
        assert!(queue.complete(current.id, NativeDialogResult::Button(button)));
        assert_eq!(message.get_answer(), button);
    }
    assert_eq!(message.get_accepts(), 1);
    assert_eq!(message.get_rejects(), 2);
    assert_eq!(message.get_status(), "Canceled");

    message.invoke_ask();
    let scene = message.render_shared();
    queue.sync(&[&scene.native_dialogs()[0]]);
    let closing = queue.begin_next().unwrap();
    queue.close();
    assert!(closing.is_abandoned());
    assert!(message.render_shared().native_dialogs().is_empty());
    assert!(!queue.complete(
        closing.id,
        NativeDialogResult::Button(StandardButtonKind::Yes)
    ));
    assert_eq!(message.get_accepts(), 1);
}

#[test]
fn compiled_timer_restarts_pauses_and_stops_single_shots() {
    use xrack_runtime::TimerQueue;

    let mut ui = TimerDemo::new();
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let mut queue = TimerQueue::default();
    let sync = |queue: &mut TimerQueue, ui: &TimerDemo, millis| {
        let scene = ui.render_shared();
        assert!(
            scene
                .children
                .iter()
                .all(|node| node.kind != ItemKind::Timer)
        );
        queue.sync(at(millis), &scene.timers());
    };
    sync(&mut queue, &ui, 0);
    assert_eq!(queue.deadline(), Some(at(250)));
    assert!(queue.next_due(at(249)).is_none());
    assert!(queue.next_due(at(250)).unwrap().fire());
    assert_eq!(ui.get_remaining(), 3);
    assert!(ui.dispatch("pause-countdown", "clicked"));
    assert!(!ui.get_ticking());
    sync(&mut queue, &ui, 300);
    assert_eq!(queue.deadline(), None);
    assert!(ui.dispatch("resume-countdown", "clicked"));
    sync(&mut queue, &ui, 400);
    assert_eq!(queue.deadline(), Some(at(650)));
    assert!(ui.dispatch("resume-countdown", "clicked"));
    sync(&mut queue, &ui, 500);
    assert_eq!(queue.deadline(), Some(at(650)));
    let old = queue.next_due(at(650)).unwrap();
    assert!(ui.dispatch("restart-countdown", "clicked"));
    assert!(!old.fire());
    assert_eq!(ui.get_remaining(), 4);
    sync(&mut queue, &ui, 650);
    assert_eq!(queue.deadline(), Some(at(900)));

    assert!(ui.dispatch("start-pulse", "clicked"));
    sync(&mut queue, &ui, 660);
    assert_eq!(queue.deadline(), Some(at(780)));
    assert!(ui.get_pulse_pending());
    assert!(queue.next_due(at(780)).unwrap().fire());
    assert!(!ui.get_pulse_pending());
    assert_eq!(ui.get_pulses(), 1);
    sync(&mut queue, &ui, 780);
    ui.set_interval_ms(0);
    sync(&mut queue, &ui, 810);
    assert!(queue.deadline().is_none());

    assert!(ui.dispatch("start-pulse", "clicked"));
    sync(&mut queue, &ui, 820);
    let delivery = queue.next_due(at(940)).unwrap();
    drop(ui);
    assert!(!delivery.fire());
}

#[test]
fn delay_button_requires_a_continuous_hold_and_fires_once() {
    let mut ui = DelayDemo::new();
    let mut input = Interaction::default();
    let prepare = |ui: &DelayDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(400.0, 214.0),
            &mut FixedText,
            input,
        )
    };
    let path = [1];
    let point = Point { x: 62.0, y: 79.0 };
    let now = Instant::now();
    let half = now + Duration::from_millis(400);
    let complete = now + Duration::from_millis(800);
    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, point);
    input.pointer_press();
    input.begin_pointer_delay(&scene, &layout, now);
    assert_eq!(input.delay_deadline(), Some(complete));
    assert!(input.advance_delay(&scene, &layout, half).is_none());
    assert_eq!(input.delay_progress(&path), Some((0.5, true)));
    input.pointer_move(&scene, &layout, Point { x: 370.0, ..point });
    input.pointer_move(&scene, &layout, point);
    assert!(input.advance_delay(&scene, &layout, complete).is_none());
    assert!(input.pointer_release_target().is_none());

    input.pointer_press();
    input.begin_pointer_delay(&scene, &layout, now);
    assert!(input.pointer_release_target().is_none());
    assert!(input.advance_delay(&scene, &layout, complete).is_none());

    input.pointer_press();
    input.begin_pointer_delay(&scene, &layout, now);
    let confirm = input.advance_delay(&scene, &layout, complete).unwrap();
    assert!(ui.control_at(&scene, &confirm.path, confirm.action));
    assert_eq!(ui.get_activations(), 1);
    assert!(ui.get_confirmed());
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(
        input
            .advance_delay(&scene, &layout, complete + Duration::from_millis(100))
            .is_none()
    );
    assert!(input.pointer_release_target().is_none());
    input.pointer_press();
    input.begin_pointer_delay(&scene, &layout, complete);
    let reset = input.pointer_release_target().unwrap();
    assert!(ui.control_at(&scene, &reset.path, ControlAction::DelayButton(false)));
    assert!(!ui.get_confirmed());
    assert_eq!(ui.get_activations(), 1);
}

#[test]
fn color_picker_hex_preserves_alpha_and_blocks_accept_until_valid() {
    let mut driver = UiDriver::new(ColorDemo::new(), FixedText, Size::new(478.0, 384.0));
    let hex = [5, 0, 0, 0, 1];
    let preview = [5, 0, 0, 0, 0];
    let dialog = [5];
    let accept = [5, 1, 1];
    let original = driver.component().get_selected();
    driver.click("open-color");
    assert!(driver.input().is_focused(&hex));
    let old = driver.scene().clone();

    driver.fill_focused("#11223");
    assert_eq!(
        driver.scene().at_path(&preview).unwrap().color("color"),
        Some(original)
    );
    assert!(
        !driver
            .scene()
            .at_path(&accept)
            .unwrap()
            .boolean("enabled", true)
    );
    driver.update(|ui| {
        assert!(!ui.control_at(&old, &dialog, ControlAction::Dialog(DialogRole::Accept)));
        assert!(!ui.edit_at(&old, &hex, "#00FF0080".into()));
    });
    driver.fill_focused("#11223372");
    assert_eq!(
        driver.scene().at_path(&preview).unwrap().color("color"),
        Some(Color(0x11223372))
    );
    assert!(
        driver
            .scene()
            .at_path(&accept)
            .unwrap()
            .boolean("enabled", true)
    );
    assert_eq!(driver.component().get_selected(), original);
    driver.update(|ui| ui.set_alpha_visible(false));
    assert_eq!(
        driver.scene().at_path(&hex).unwrap().text("text"),
        Some("#112233")
    );

    driver.fill_focused("AB34CD");
    assert_eq!(
        driver.scene().at_path(&preview).unwrap().color("color"),
        Some(Color(0xab34cd72))
    );
    driver.click_at_path(&accept);
    assert_eq!(driver.component().get_selected(), Color(0xab34cd72));
    assert_eq!(driver.component().get_accepted_color(), Color(0xab34cd72));
    assert_eq!(driver.component().get_accepts(), 1);
    assert!(!driver.component().get_picker_open());
}

#[test]
fn slider_previews_snap_and_commit_only_on_release() {
    use xrack_layout::SliderGeometry;

    let mut ui = SnapSlidersDemo::new();
    let viewport = Size::new(500.0, 290.0);
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    let path = [0, 3];
    let geometry = SliderGeometry::new(
        layout.at_path(&path).unwrap().bounds,
        Orientation::Horizontal,
    );
    let mut input = Interaction::default();
    input.pointer_move(&scene, &layout, geometry.position(0.2));
    input.pointer_press_in_scene(&scene, &layout);
    assert!(input.slider_press(&scene, &layout).is_none());
    input.pointer_move(&scene, &layout, geometry.position(0.46));
    assert!(input.slider_drag(&scene, &layout).is_none());
    let draft = input.slider_preview(&path).unwrap();
    assert!((draft - 0.46).abs() < 0.001);
    assert_eq!(ui.get_level(), 20.0);
    assert_eq!(ui.get_level_changes(), 0);
    let commit = input.slider_release(&scene, &layout).unwrap();
    assert!(matches!(commit.action, RangeAction::CommitFraction(_)));
    assert!(ui.adjust_range_at(&scene, &commit.path, commit.action));
    assert_eq!(ui.get_level(), 50.0);
    assert_eq!(ui.get_level_changes(), 1);
    assert_eq!(ui.get_level_releases(), 1);
    assert_eq!(ui.get_released_level(), 50.0);
    assert!(input.slider_preview(&path).is_none());

    let scene = ui.render_shared();
    input.pointer_move(&scene, &layout, geometry.position(0.85));
    input.pointer_press_in_scene(&scene, &layout);
    assert!(input.slider_press(&scene, &layout).is_none());
    assert!(input.cancel_slider_preview());
    assert!(input.slider_release(&scene, &layout).is_none());
    assert_eq!(ui.get_level(), 50.0);
}

#[test]
fn range_slider_snaps_on_release_and_clamps_accessible_values() {
    use xrack_layout::SliderGeometry;

    let mut ui = SnapSlidersDemo::new();
    ui.set_live_update(true);
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, Size::new(500.0, 290.0), &mut FixedText);
    let path = [0, 5];
    let geometry = SliderGeometry::new(
        layout.at_path(&path).unwrap().bounds,
        Orientation::Horizontal,
    );
    let mut input = Interaction::default();
    input.pointer_move(&scene, &layout, geometry.position(0.2));
    input.pointer_press_in_scene(&scene, &layout);
    assert!(input.slider_press(&scene, &layout).is_none());
    input.pointer_move(&scene, &layout, geometry.position(0.46));
    let drag = input.slider_drag(&scene, &layout).unwrap();
    assert!(ui.adjust_range_at(&scene, &drag.path, drag.action));
    assert!((ui.get_lower() - 46.0).abs() < 0.001);
    let scene = ui.render_shared();
    let commit = input.slider_release(&scene, &layout).unwrap();
    assert!(ui.adjust_range_at(&scene, &commit.path, commit.action));
    assert_eq!((ui.get_lower(), ui.get_upper()), (50.0, 80.0));
    assert_eq!(ui.get_released_lower(), 50.0);
    assert_eq!(ui.get_band_changes(), 2);

    let scene = ui.render_shared();
    assert!(ui.adjust_range_at(&scene, &[0, 5, 1], RangeAction::SetValue(27.0)));
    assert_eq!((ui.get_lower(), ui.get_upper()), (50.0, 50.0));
    assert_eq!(ui.get_band_changes(), 3);
}
