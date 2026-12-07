use consumer_aot::{
    AppearanceConsumer, BackConsumer, Consumer, GeometryConsumer, GestureConsumer, HapticConsumer,
    HardwareKeyboardConsumer, MultilineSelectionConsumer, RestorationConsumer,
    ScrollGeometryConsumer, TextMenuConsumer, WorkspaceConsumer,
};
use std::rc::Rc;
use xrack_interpreter::{RecordRowEdit, load_mlir_file};
use xrack_platform_winit::{
    EmbeddedAccessAction, EmbeddedAppearance, EmbeddedPoint, EmbeddedPointer, EmbeddedRect,
    EmbeddedTextCommand, EmbeddedTextEdit, EmbeddedTouchPhase, EmbeddedView, offscreen_view,
};
use xrack_runtime::Value;

#[test]
fn haptic_requests_have_the_same_callback_sequence_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use std::cell::RefCell;
    let interpreted = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?
        .create("HapticConsumer")?;
    let mut generated = HapticConsumer::new();
    let weak = generated.as_weak();
    let aot_feedback = Rc::new(RefCell::new(Vec::new()));
    let interpreter_feedback = Rc::new(RefCell::new(Vec::new()));
    let aot_calls = aot_feedback.clone();
    generated.on_feedback(move |kind| aot_calls.borrow_mut().push(kind));
    let interpreter_calls = interpreter_feedback.clone();
    interpreted.on(
        "feedback",
        Rc::new(move |args| {
            let [Value::Int(kind)] = args else {
                return Err("invalid haptic request".into());
            };
            interpreter_calls.borrow_mut().push(*kind);
            Ok(None)
        }),
    )?;
    let mut views = [
        offscreen_view(generated, [360, 256], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 256], 1.0)?,
    ];
    for view in &mut views {
        let mut previous = view.snapshot()?;
        for (id, (x, y)) in [(90., 70.), (250., 70.), (90., 124.), (250., 124.)]
            .into_iter()
            .enumerate()
        {
            let point = EmbeddedPoint { x, y };
            assert!(view.touch(id as u64, EmbeddedTouchPhase::Begin, point));
            assert!(view.touch(id as u64, EmbeddedTouchPhase::End, point));
            let current = view.snapshot()?;
            assert_ne!(previous.rgba, current.rgba);
            previous = current;
        }
    }
    assert_eq!(*aot_feedback.borrow(), [0, 1, 4, 6]);
    assert_eq!(*interpreter_feedback.borrow(), [0, 1, 4, 6]);
    assert_eq!(
        weak.upgrade()
            .ok_or("missing generated haptic consumer")?
            .get_request_count(),
        4
    );
    assert_eq!(interpreted.get("request-count")?, Value::Int(4));
    Ok(())
}

#[test]
fn embedded_consumers_dispatch_the_same_button_before_and_after_resize()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted =
        load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?.create("Consumer")?;
    let generated = Consumer::new();
    let original = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    for (expected, size) in [(1, [360, 300]), (2, [300, 240])] {
        for view in &mut views {
            view.resize(size, 1.0)?;
            let before = view.snapshot()?;
            let point = EmbeddedPoint { x: 120.0, y: 142.0 };
            if expected == 1 {
                view.pointer(EmbeddedPointer::Down(point));
                view.pointer(EmbeddedPointer::Up(point));
            } else {
                let (frame, input, _) = view.frame_context().ok_or("missing embedded frame")?;
                let index = frame
                    .scene()
                    .children
                    .iter()
                    .position(|node| node.element_id() == Some("increment"))
                    .ok_or("missing accessible button")?;
                let target = input
                    .accessibility_target(frame.scene(), frame.layout(), &[index])
                    .ok_or("missing accessible button target")?;
                assert!(view.accessibility_action(target, EmbeddedAccessAction::Activate));
            }
            let after = view.snapshot()?;
            assert_eq!([after.width, after.height], size);
            assert_ne!(before.rgba, after.rgba);
        }
        assert_eq!(
            original
                .upgrade()
                .ok_or("missing generated component")?
                .get_count(),
            expected
        );
        assert_eq!(interpreted.get("count")?, Value::Int(expected));
    }
    let mut generated = original.upgrade().ok_or("missing generated component")?;
    generated.set_can_increment(false);
    interpreted.set("can-increment", Value::Bool(false))?;
    for view in &mut views {
        let (frame, input, _) = view.frame_context().ok_or("missing embedded frame")?;
        let index = frame
            .scene()
            .children
            .iter()
            .position(|node| node.element_id() == Some("increment"))
            .ok_or("missing accessible button")?;
        let stale = input
            .accessibility_target(frame.scene(), frame.layout(), &[index])
            .ok_or("missing accessible button target")?;
        view.snapshot()?;
        assert!(!view.accessibility_action(stale, EmbeddedAccessAction::Activate));
    }
    assert_eq!(generated.get_count(), 2);
    assert_eq!(interpreted.get("count")?, Value::Int(2));
    Ok(())
}

#[test]
fn native_text_menus_edit_once_and_keep_passwords_off_the_clipboard()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTextCommand::{Copy, Cut, Paste};
    use EmbeddedTouchPhase::{Begin, End};
    let interpreted = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?
        .create("TextMenuConsumer")?;
    let generated = TextMenuConsumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    let source = EmbeddedPoint { x: 35.0, y: 44.0 };
    let destination = EmbeddedPoint { x: 35.0, y: 124.0 };
    let protected = EmbeddedPoint { x: 35.0, y: 206.0 };
    let menu = |view: &mut EmbeddedView, point| {
        view.touch(1, Begin, point);
        let opened = view.begin_text_menu(point);
        assert!(!view.touch(1, End, point));
        opened
    };
    for view in &mut views {
        let opened = menu(view, source).ok_or("missing source menu")?;
        assert_ne!(opened.commands & (1 << Cut as u32), 0);
        assert!(view.text_menu_command(opened.session, Cut));
        let request = view
            .take_clipboard_request()
            .ok_or("missing requested cut")?;
        assert_eq!(request.text.as_deref(), Some("alpha"));
        assert!(!view.finish_clipboard(request.id, false, ""));

        let opened = menu(view, source).ok_or("missing retry menu")?;
        assert!(view.text_menu_command(opened.session, Cut));
        let request = view.take_clipboard_request().ok_or("missing retry cut")?;
        assert!(view.finish_clipboard(request.id, true, ""));
        assert!(!view.finish_clipboard(request.id, true, ""));
        view.snapshot()?;

        let opened = menu(view, destination).ok_or("missing destination menu")?;
        assert_ne!(opened.commands & (1 << Paste as u32), 0);
        assert!(view.text_menu_command(opened.session, Paste));
        let request = view
            .take_clipboard_request()
            .ok_or("missing paste request")?;
        assert!(request.text.is_none());
        assert!(view.finish_clipboard(request.id, true, "alpha"));
        view.snapshot()?;

        let opened = menu(view, destination).ok_or("missing copy menu")?;
        assert!(view.text_menu_command(opened.session, Copy));
        let request = view
            .take_clipboard_request()
            .ok_or("missing copy request")?;
        assert_eq!(request.text.as_deref(), Some("alpha"));

        let opened = menu(view, protected).ok_or("missing protected menu")?;
        assert_eq!(
            opened.commands & ((1 << Cut as u32) | (1 << Copy as u32)),
            0
        );
        assert!(!view.text_menu_command(opened.session, Copy));
        assert!(view.take_clipboard_request().is_none());

        let opened = menu(view, destination).ok_or("missing destination menu")?;
        assert!(view.text_menu_command(opened.session, Paste));
        let request = view
            .take_clipboard_request()
            .ok_or("missing stale paste request")?;
        view.touch(1, Begin, source);
        view.touch(1, End, source);
        view.snapshot()?;
        assert!(!view.finish_clipboard(request.id, true, "stale"));
    }
    let generated = handle
        .upgrade()
        .ok_or("missing generated text menu component")?;
    assert_eq!(generated.get_source_value(), " beta");
    assert_eq!(generated.get_target_value(), "alpha");
    assert_eq!(
        interpreted.get("source-value")?,
        Value::String(" beta".into())
    );
    assert_eq!(
        interpreted.get("target-value")?,
        Value::String("alpha".into())
    );
    Ok(())
}

fn selection_knob(view: &EmbeddedView, trailing: bool) -> Option<EmbeddedPoint> {
    let (frame, input, renderer) = view.frame_context()?;
    renderer
        .text
        .touch_selection_handles(frame.scene(), frame.layout(), input)
        .into_iter()
        .find(|handle| handle.position.trailing == trailing)
        .map(|handle| handle.center)
}

#[test]
fn embedded_selection_handles_keep_the_opposite_endpoint_and_reopen_the_menu()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTouchPhase::{Begin, End, Move};
    let interpreted = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?
        .create("TextMenuConsumer")?;
    let mut views = [
        offscreen_view(TextMenuConsumer::new(), [360, 300], 1.0)?,
        offscreen_view(interpreted, [360, 300], 1.0)?,
    ];
    let word = EmbeddedPoint { x: 35.0, y: 44.0 };
    for view in &mut views {
        view.touch(1, Begin, word);
        view.touch(1, End, word);
        view.snapshot()?;
        let editor = view.editor().ok_or("missing editor before hold")?;
        view.touch(1, Begin, word);
        assert!(view.native_text_edit(EmbeddedTextEdit {
            session: editor.session,
            expected: &editor.text,
            text: &editor.text,
            selection: [1, 1],
            marked: Some([0, 5]),
        }));
        let initial = view.begin_text_menu(word).ok_or("missing text menu")?;
        view.snapshot()?;
        let right = selection_knob(view, true).ok_or("missing trailing handle")?;
        let end = EmbeddedPoint {
            x: 170.0,
            y: right.y,
        };
        assert!(view.touch(2, Begin, right));
        assert!(!view.text_menu_is_current(initial.session));
        assert!(view.touch(2, Move, end));
        assert!(view.touch(2, End, end));
        view.snapshot()?;
        assert_eq!(view.editor().ok_or("missing editor")?.selection, [0, 10]);
        let menu = view
            .take_text_menu()
            .ok_or("missing menu after trailing drag")?;
        assert!(view.text_menu_command(menu.session, EmbeddedTextCommand::Copy));
        let copy = view.take_clipboard_request().ok_or("missing copy")?;
        assert_eq!(copy.text.as_deref(), Some("alpha beta"));

        let left = selection_knob(view, false).ok_or("missing leading handle")?;
        let moved = EmbeddedPoint {
            x: left.x + 22.0,
            y: left.y,
        };
        assert!(view.touch(3, Begin, left));
        assert!(view.touch(3, End, moved));
        view.snapshot()?;
        let [anchor, caret] = view.editor().ok_or("missing editor")?.selection;
        assert_eq!(anchor, 10);
        assert!((1..10).contains(&caret));
        assert!(view.take_text_menu().is_some());
        let left = selection_knob(view, false).ok_or("missing leading handle after drag")?;
        assert!(view.touch(4, Begin, left));
        assert!(view.touch(4, EmbeddedTouchPhase::Cancel, left));
        assert!(view.take_text_menu().is_none());
        assert!(view.touch(4, Begin, left));
        assert!(view.cancel_touches());
        assert!(!view.touch(4, End, left));
        assert!(view.take_text_menu().is_none());
    }
    Ok(())
}

#[test]
fn embedded_selection_handle_scrolls_a_multiline_editor_until_lifted()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTouchPhase::{Begin, End, Move};
    let interpreted = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?
        .create("MultilineSelectionConsumer")?;
    let mut views = [
        offscreen_view(MultilineSelectionConsumer::new(), [360, 300], 1.0)?,
        offscreen_view(interpreted, [360, 300], 1.0)?,
    ];
    let word = EmbeddedPoint { x: 35.0, y: 42.0 };
    for view in &mut views {
        view.touch(1, Begin, word);
        view.begin_text_menu(word)
            .ok_or("missing multiline text menu")?;
        view.snapshot()?;
        let right = selection_knob(view, true).ok_or("missing multiline handle")?;
        let beyond = EmbeddedPoint {
            x: right.x + 40.0,
            y: 150.0,
        };
        assert!(view.touch(2, Begin, right));
        assert!(view.touch(2, Move, beyond));
        let mut scrolled = false;
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            view.snapshot()?;
            let (_, input, _) = view.frame_context().ok_or("missing scrolling frame")?;
            scrolled = input.text_scroll(&[0]).y > 0.0;
            if scrolled {
                break;
            }
        }
        assert!(
            scrolled,
            "a stationary handle beyond the bottom must keep scrolling"
        );
        assert!(view.touch(2, End, beyond));
        view.snapshot()?;
        let menu = view
            .take_text_menu()
            .ok_or("missing multiline menu after drag")?;
        assert!(view.text_menu_command(menu.session, EmbeddedTextCommand::Copy));
        let copy = view
            .take_clipboard_request()
            .ok_or("missing multiline copy")?;
        assert!(copy.text.is_some_and(|text| text.contains('\n')));
    }
    Ok(())
}

#[test]
fn embedded_floating_keyboard_temporarily_reveals_the_scroll_editor()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?
        .create("ScrollGeometryConsumer")?;
    let mut views = [
        offscreen_view(ScrollGeometryConsumer::new(), [360, 300], 1.0)?,
        offscreen_view(interpreted, [360, 300], 1.0)?,
    ];
    let editor_bounds = |view: &EmbeddedView| -> Option<EmbeddedRect> {
        let (frame, _, _) = view.frame_context()?;
        let editor = frame.layout().at_path(&[0, 0])?;
        Some(editor.window_bounds(editor.bounds))
    };
    for view in &mut views {
        let point = EmbeddedPoint { x: 80.0, y: 145.0 };
        view.touch(1, EmbeddedTouchPhase::Begin, point);
        view.touch(1, EmbeddedTouchPhase::End, point);
        view.snapshot()?;
        let original = editor_bounds(view).ok_or("missing initial scroll editor")?;
        let (_, input, _) = view
            .frame_context()
            .ok_or("missing initial geometry frame")?;
        let original_offsets = input.scroll_offsets().clone();

        let keyboard = EmbeddedRect::new(70.0, 150.0, 185.0, 100.0);
        view.set_content_geometry([0.0; 4], Some(keyboard))?;
        view.snapshot()?;
        let visible = editor_bounds(view).ok_or("missing relocated scroll editor")?;
        assert!(visible.y < original.y && visible.y + visible.height <= keyboard.y);
        let (_, input, _) = view
            .frame_context()
            .ok_or("missing floating geometry frame")?;
        assert_eq!(input.scroll_offsets(), &original_offsets);

        view.set_content_geometry([0.0; 4], None)?;
        view.snapshot()?;
        assert_eq!(editor_bounds(view), Some(original));
    }
    Ok(())
}

#[test]
fn embedded_geometry_repositions_safe_anchors_and_preserves_the_editor()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?
        .create("GeometryConsumer")?;
    let mut views = [
        offscreen_view(GeometryConsumer::new(), [360, 300], 1.0)?,
        offscreen_view(interpreted, [360, 300], 1.0)?,
    ];
    let bounds = |view: &EmbeddedView, id: &str| -> Option<EmbeddedRect> {
        let (frame, _, _) = view.frame_context()?;
        let index = frame
            .scene()
            .children
            .iter()
            .position(|node| node.element_id() == Some(id))?;
        Some(frame.layout().at_path(&[index])?.bounds)
    };
    for view in &mut views {
        let initial = bounds(view, "safe-bottom").ok_or("missing initial bottom anchor")?;
        assert_eq!(initial.y + initial.height, 292.0);
        let insets = [18.0, 24.0, 12.0, 16.0];
        view.set_content_geometry(insets, None)?;
        view.snapshot()?;
        let top = bounds(view, "safe-top").ok_or("missing top anchor")?;
        assert_eq!([top.x, top.y], [26.0, 32.0]);
        let editor = bounds(view, "editor").ok_or("missing editor")?;
        let point = EmbeddedPoint {
            x: editor.x + 15.0,
            y: editor.y + 15.0,
        };
        view.touch(1, EmbeddedTouchPhase::Begin, point);
        view.touch(1, EmbeddedTouchPhase::End, point);
        view.snapshot()?;
        let focused = view.editor().ok_or("could not focus geometry editor")?;

        view.set_content_geometry(insets, Some(EmbeddedRect::new(0.0, 188.0, 360.0, 112.0)))?;
        view.snapshot()?;
        let bottom = bounds(view, "safe-bottom").ok_or("missing docked bottom anchor")?;
        assert_eq!(bottom.y + bottom.height, 180.0);
        assert_eq!(
            view.editor()
                .ok_or("lost editor to docked keyboard")?
                .session,
            focused.session
        );

        let floating = EmbeddedRect::new(60.0, 160.0, 190.0, 94.0);
        view.set_content_geometry(insets, Some(floating))?;
        view.snapshot()?;
        let bottom = bounds(view, "safe-bottom").ok_or("missing floating bottom anchor")?;
        assert_eq!(bottom.y + bottom.height, 276.0);
        assert_eq!(
            view.frame_context()
                .and_then(|(_, input, _)| input.floating_keyboard()),
            Some(floating)
        );

        view.set_content_geometry([0.0; 4], None)?;
        view.snapshot()?;
        assert_eq!(bounds(view, "safe-bottom"), Some(initial));
    }
    Ok(())
}

#[test]
fn embedded_touch_preserves_contacts_and_arbitrates_taps_and_gestures()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTouchPhase::{Begin, Cancel, End, Move};
    let interpreted = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?
        .create("GestureConsumer")?;
    let generated = GestureConsumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    let left = EmbeddedPoint { x: 75.0, y: 100.0 };
    let right = EmbeddedPoint { x: 235.0, y: 100.0 };
    let left_out = EmbeddedPoint { x: 40.0, y: 65.0 };
    let right_out = EmbeddedPoint { x: 280.0, y: 145.0 };
    for view in &mut views {
        view.snapshot()?;
        assert!(!view.touch(19, Move, left));
        view.touch(19, Begin, left);
        assert!(!view.touch(19, Begin, right));
        view.touch(7, Begin, right);
        view.touch(19, Move, left_out);
        view.touch(7, Move, right_out);
        view.touch(19, End, left_out);
        view.touch(7, End, right_out);

        view.touch(19, Begin, left);
        view.touch(7, Begin, right);
        view.touch(19, Move, left_out);
        view.touch(7, Move, right_out);
        assert!(view.cancel_touches());
        assert!(!view.touch(19, End, left_out));
        assert!(!view.touch(7, End, right_out));

        view.touch(19, Begin, left);
        view.touch(7, Begin, right);
        view.touch(19, Move, left_out);
        view.touch(7, Move, right_out);
        view.set_focused(false);
        assert!(!view.touch(19, End, left));
        assert!(!view.cancel_touches());
        view.set_focused(true);
        assert!(!view.touch(7, End, right));

        let strip_left = EmbeddedPoint { x: 90.0, y: 221.0 };
        let strip_right = EmbeddedPoint { x: 215.0, y: 221.0 };
        view.touch(19, Begin, strip_left);
        view.touch(7, Begin, strip_right);
        view.touch(19, Cancel, strip_left);
        view.touch(7, End, strip_right);
        view.snapshot()?;

        view.touch(19, Begin, left);
        view.touch(19, End, left);
        view.snapshot()?;
    }
    let generated = handle
        .upgrade()
        .ok_or("missing generated gesture component")?;
    for (name, actual, expected) in [
        ("starts", generated.get_starts(), 3),
        ("finishes", generated.get_finishes(), 1),
        ("cancellations", generated.get_cancellations(), 2),
        ("taps", generated.get_taps(), 1),
        ("max-contacts", generated.get_max_contacts(), 2),
        ("active-contacts", generated.get_active_contacts(), 0),
    ] {
        assert_eq!(actual, expected, "generated {name}");
        assert_eq!(
            interpreted.get(name)?,
            Value::Int(expected),
            "interpreted {name}"
        );
    }
    assert!(generated.get_pinch_observed() && generated.get_rotation_observed());
    assert_eq!(interpreted.get("pinch-observed")?, Value::Bool(true));
    assert_eq!(interpreted.get("rotation-observed")?, Value::Bool(true));
    Ok(())
}

#[test]
fn native_host_callbacks_match_generated_callback_inputs_and_results()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted =
        load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?.create("Consumer")?;
    let mut generated = Consumer::new();
    generated.on_resolve(|query, enabled, count, level| {
        assert!(enabled);
        assert_eq!((count, level), (8, 37.5));
        format!("Host confirmed {query}")
    });
    interpreted.on(
        "resolve",
        Rc::new(|args| {
            let [
                Value::String(query),
                Value::Bool(true),
                Value::Int(8),
                Value::Float(level),
            ] = args
            else {
                return Err("invalid callback arguments".into());
            };
            assert_eq!(*level, 37.5);
            Ok(Some(Value::String(format!("Host confirmed {query}"))))
        }),
    )?;
    let query = "订单🚀".to_owned();
    let expected = generated.invoke_send(query.clone(), true, 8, 37.5);
    assert_eq!(expected, "Host confirmed 订单🚀");
    assert_eq!(
        interpreted.invoke(
            "send",
            &[
                Value::String(query),
                Value::Bool(true),
                Value::Int(8),
                Value::Float(37.5),
            ]
        )?,
        Some(Value::String(expected))
    );
    assert!(interpreted.invoke("send", &[Value::Int(8)]).is_err());
    Ok(())
}

#[test]
fn host_record_edits_keep_row_identity_in_both_execution_modes()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted =
        load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?.create("Consumer")?;
    let generated = Consumer::new();
    let interpreted_orders = interpreted.record_model("orders")?;
    let model = interpreted_orders.model();
    let generated_model = generated.model_orders();
    let unchanged_keys = [model.row_key(1), generated_model.row_key(1)];
    assert!(unchanged_keys.iter().all(Option::is_some));
    let second = model.row(1).ok_or("missing interpreted order")?;
    let first = model.row(0).ok_or("missing first interpreted order")?;
    let updated = second.with_overrides(vec![("title", Value::String("第二".into()))]);
    let added = first.with_overrides(vec![("title", Value::String("第三🚀".into()))]);
    let mut generated_updated = generated_model.row(1).ok_or("missing generated order")?;
    generated_updated.title = "第二".into();
    let mut generated_added = generated_model
        .row(0)
        .ok_or("missing first generated order")?;
    generated_added.title = "第三🚀".into();

    interpreted.edit_record_rows("orders", RecordRowEdit::Replace(1, updated))?;
    assert!(generated_model.set_row(1, generated_updated));
    assert_eq!(
        [model.row_key(1), generated_model.row_key(1)],
        unchanged_keys
    );
    interpreted.edit_record_rows("orders", RecordRowEdit::Insert(2, added))?;
    assert!(generated_model.insert(2, generated_added));
    let moved_keys = [model.row_key(2), generated_model.row_key(2)];
    assert!(moved_keys.iter().all(Option::is_some));
    interpreted.edit_record_rows("orders", RecordRowEdit::Move { from: 2, to: 0 })?;
    assert!(generated_model.move_row(2, 0));
    interpreted.edit_record_rows("orders", RecordRowEdit::Remove(1))?;
    assert!(generated_model.remove(1).is_some());
    assert_eq!([model.row_key(0), generated_model.row_key(0)], moved_keys);
    assert_eq!(
        [model.row_key(1), generated_model.row_key(1)],
        unchanged_keys
    );
    assert_eq!(generated.get_order_summary(), "Orders: 第三🚀 (2)");
    assert_eq!(
        interpreted.get("order-summary")?,
        Value::String(generated.get_order_summary())
    );
    assert!(
        interpreted
            .edit_record_rows("order-view", RecordRowEdit::Remove(0))
            .is_err()
    );
    assert!(
        interpreted
            .edit_record_rows("orders", RecordRowEdit::Remove(2))
            .is_err()
    );
    assert_eq!(model.len(), 2);
    Ok(())
}

#[test]
fn embedded_native_input_preserves_preedit_selection_and_callback_order()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted =
        load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?.create("Consumer")?;
    let generated = Consumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    for view in &mut views {
        let point = EmbeddedPoint { x: 100.0, y: 252.0 };
        view.pointer(EmbeddedPointer::Down(point));
        view.pointer(EmbeddedPointer::Up(point));
        view.snapshot()?;
        let original = view
            .editor()
            .ok_or("no native editor after focusing the input")?;
        assert_eq!(original.text, "ab🚀cd");
        let edit = |text, selection, marked| EmbeddedTextEdit {
            session: original.session,
            expected: &original.text,
            text,
            selection,
            marked,
        };
        assert!(!view.native_text_edit(edit("ab🚀cd", [3, 3], None)));
        assert!(view.native_text_edit(edit("ab🚀cd", [1, 4], None)));
        assert_eq!(
            view.editor().ok_or("no editor after selecting")?.selection,
            [1, 4]
        );
        assert!(view.native_text_edit(edit("anihcd", [4, 4], Some([1, 4]))));
        assert_eq!(
            view.editor().ok_or("no editor during preedit")?.text,
            "ab🚀cd"
        );
        assert_eq!(
            view.frame_context()
                .and_then(|(_, input, _)| input.editor.as_ref())
                .map(|editor| editor.preedit.as_str()),
            Some("nih")
        );
        assert!(view.native_text_edit(edit("a你好cd", [3, 3], None)));
        let committed = view.editor().ok_or("no editor after commit")?;
        assert_eq!(
            (committed.text.as_str(), committed.selection),
            ("a你好cd", [3, 3])
        );
        assert!(!view.native_text_edit(edit("stale", [5, 5], None)));
        assert!(view.native_text_edit(EmbeddedTextEdit {
            session: committed.session,
            expected: &committed.text,
            text: "a你好zzcd",
            selection: [5, 5],
            marked: Some([3, 5]),
        }));
        view.set_focused(false);
        assert!(view.editor().is_none());
        assert!(
            view.frame_context()
                .and_then(|(_, input, _)| input.editor.as_ref())
                .is_none_or(|editor| editor.preedit.is_empty())
        );
        assert!(!view.native_text_edit(EmbeddedTextEdit {
            session: committed.session,
            expected: &committed.text,
            text: "stale",
            selection: [5, 5],
            marked: None,
        }));
    }
    let generated = handle.upgrade().ok_or("missing generated component")?;
    assert_eq!(generated.get_draft(), "a你好cd");
    assert_eq!(generated.get_text_edits(), 1);
    assert_eq!(interpreted.get("draft")?, Value::String("a你好cd".into()));
    assert_eq!(interpreted.get("text-edits")?, Value::Int(1));
    Ok(())
}

#[test]
fn native_back_dismisses_one_layer_and_honors_leave_guards_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?;
    let interpreted = program.create("BackConsumer")?;
    let generated = BackConsumer::new();
    let weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    let tap = |view: &mut EmbeddedView, point: EmbeddedPoint| {
        assert!(view.touch(1, EmbeddedTouchPhase::Begin, point));
        assert!(view.touch(1, EmbeddedTouchPhase::End, point));
    };
    let mut generated = weak
        .upgrade()
        .ok_or("missing generated navigation component")?;
    for (index, view) in views.iter_mut().enumerate() {
        let read = |generated: &BackConsumer,
                    property: &str|
         -> Result<Value, Box<dyn std::error::Error>> {
            if index == 1 {
                return Ok(interpreted.get(property)?);
            }
            Ok(match property {
                "page" => Value::String(generated.get_page()),
                "allow-leave" => Value::Bool(generated.get_allow_leave()),
                "notice-open" => Value::Bool(generated.get_notice_open()),
                "leave-attempts" => Value::Int(generated.get_leave_attempts()),
                _ => return Err(format!("unexpected navigation property {property}").into()),
            })
        };
        view.snapshot()?;
        assert!(!view.can_handle_back());
        assert!(!view.handle_back());
        tap(view, EmbeddedPoint { x: 65.0, y: 34.0 });
        view.snapshot()?;
        assert_eq!(read(&generated, "page")?, Value::String("details".into()));
        assert!(view.can_handle_back());
        tap(view, EmbeddedPoint { x: 65.0, y: 152.0 });
        view.snapshot()?;
        assert_eq!(read(&generated, "notice-open")?, Value::Bool(true));

        if index == 0 {
            generated.set_protect_notice(true);
        } else {
            interpreted.set("protect-notice", Value::Bool(true))?;
        }
        // Handle Back against the current component even before it is presented again.
        assert!(view.handle_back());
        assert_eq!(read(&generated, "notice-open")?, Value::Bool(true));
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(0));
        if index == 0 {
            generated.set_protect_notice(false);
        } else {
            interpreted.set("protect-notice", Value::Bool(false))?;
        }
        assert!(view.handle_back());
        assert_eq!(read(&generated, "notice-open")?, Value::Bool(false));
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(0));

        assert!(view.handle_back());
        assert_eq!(read(&generated, "page")?, Value::String("details".into()));
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(1));
        view.set_focused(false);
        assert!(!view.can_handle_back());
        assert!(!view.handle_back());
        view.set_focused(true);
        view.snapshot()?;
        tap(view, EmbeddedPoint { x: 65.0, y: 196.0 });
        assert_eq!(read(&generated, "allow-leave")?, Value::Bool(true));
        assert!(view.handle_back());
        assert_eq!(read(&generated, "page")?, Value::String("home".into()));
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(2));
        view.snapshot()?;
        assert!(!view.can_handle_back());
        assert!(!view.handle_back());
    }
    Ok(())
}

#[test]
fn mobile_saved_state_restores_typed_properties_and_a_route_before_presentation()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::Component;

    let program = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?;
    let mut source = program.create("RestorationConsumer")?;
    let mut aot_source = RestorationConsumer::new();
    let prepare = |ui: &mut dyn Component| {
        let scene = ui.render();
        assert!(ui.dispatch_at(&scene, &[0], "clicked"));
    };
    prepare(&mut source);
    prepare(&mut aot_source);
    let fields = ["draft", "save-count", "orders", "route-path"];
    let saved = xrack_mobile_state::save(&source, &fields)?;
    source.set("draft", Value::String("changed after capture".into()))?;
    source.edit_record_rows("orders", RecordRowEdit::Remove(0))?;

    let mut expected = RestorationConsumer::new();
    expected.set_draft(aot_source.get_draft());
    expected.set_save_count(aot_source.get_save_count());
    expected.set_orders(aot_source.get_orders());
    expected.set_route_path(aot_source.get_route_path());
    expected.invoke_restore_navigation();

    let restored =
        xrack_mobile_state::open(&program, "RestorationConsumer", Some(saved.as_bytes()))?;
    restored.invoke("restore-navigation", &[])?;
    assert_eq!(restored.get("draft")?, Value::String(expected.get_draft()));
    assert_eq!(
        restored.get("save-count")?,
        Value::Int(expected.get_save_count())
    );
    assert_eq!(restored.get("transient-count")?, Value::Int(0));
    assert_eq!(expected.get_transient_count(), 0);
    let restored_order = restored
        .record_model("orders")?
        .model()
        .row(0)
        .ok_or("missing row")?;
    let expected_order = expected
        .get_orders()
        .into_iter()
        .next()
        .ok_or("missing AOT row")?;
    assert_eq!(
        restored_order.field("title"),
        Some(&Value::String(expected_order.title))
    );
    assert_eq!(
        restored_order.field("tags"),
        Some(&Value::StringList(expected_order.tags.snapshot()))
    );
    assert_eq!(
        restored_order.field("identifiers"),
        Some(&Value::IntList(expected_order.identifiers.snapshot()))
    );
    let stack = restored.stack_snapshot("navigation")?;
    let expected_stack = expected
        .stack_snapshot("navigation")
        .ok_or("missing AOT stack")?;
    assert_eq!(stack.routes(), expected_stack.routes());
    assert_eq!(stack.depth(), 2);
    assert_eq!(restored.get("page")?, Value::String("details".into()));

    assert!(xrack_mobile_state::save(&restored, &["transient-count"]).is_err());
    assert!(xrack_mobile_state::save(&restored, &["draft", "draft"]).is_err());
    let incorrect_type = saved.replace(
        r#""save-count":{"int":17}"#,
        r#""save-count":{"string":"17"}"#,
    );
    let unknown_property = saved.replace(r#""save-count":"#, r#""unknown-saved-property":"#);
    assert_ne!(incorrect_type, saved);
    assert_ne!(unknown_property, saved);
    let unknown_version = saved.replace(r#""version":1"#, r#""version":999"#);
    assert_ne!(unknown_version, saved);
    for incompatible in [
        &saved[..saved.len() - 1],
        unknown_version.as_str(),
        incorrect_type.as_str(),
        unknown_property.as_str(),
    ] {
        assert!(
            xrack_mobile_state::open(
                &program,
                "RestorationConsumer",
                Some(incompatible.as_bytes())
            )
            .is_err()
        );
    }
    assert!(xrack_mobile_state::open(&program, "BackConsumer", Some(saved.as_bytes())).is_err());

    let defaults = xrack_mobile_state::open(&program, "RestorationConsumer", None)?;
    assert_eq!(defaults.get("draft")?, Value::String(String::new()));
    assert_eq!(defaults.get("page")?, Value::String("home".into()));
    Ok(())
}

#[test]
fn mobile_workspace_instances_keep_separate_drafts_and_counts()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::Component;

    let program = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?;
    let mut interpreted_a = program.create("WorkspaceConsumer")?;
    let mut interpreted_b = program.create("WorkspaceConsumer")?;
    let mut generated_a = WorkspaceConsumer::new();
    let mut generated_b = WorkspaceConsumer::new();
    interpreted_a.set("workspace", Value::String("A".into()))?;
    interpreted_b.set("workspace", Value::String("B".into()))?;
    generated_a.set_workspace("A".into());
    generated_b.set_workspace("B".into());

    let edit = |component: &mut dyn Component, draft: &str, clicks| {
        let scene = component.render();
        assert!(component.edit_at(&scene, &[2], draft.into()));
        for _ in 0..clicks {
            assert!(component.dispatch_at(&component.render(), &[1], "clicked"));
        }
    };
    edit(&mut interpreted_a, "alpha", 1);
    edit(&mut generated_a, "alpha", 1);
    edit(&mut interpreted_b, "beta", 2);
    edit(&mut generated_b, "beta", 2);
    for (interpreted, generated, draft, count) in [
        (interpreted_a, generated_a, "alpha", 1),
        (interpreted_b, generated_b, "beta", 2),
    ] {
        assert_eq!(interpreted.get("draft")?, Value::String(draft.into()));
        assert_eq!(interpreted.get("count")?, Value::Int(count));
        assert_eq!(generated.get_draft(), draft);
        assert_eq!(generated.get_count(), count);
    }
    Ok(())
}

#[test]
fn mobile_hardware_keys_match_for_text_focus_activation_and_shortcuts()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{KeyEvent, KeyModifiers};
    let program = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?;
    let interpreted = program.create("HardwareKeyboardConsumer")?;
    let generated = HardwareKeyboardConsumer::new();
    let generated_weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 220], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 220], 1.0)?,
    ];
    let point = EmbeddedPoint { x: 70.0, y: 30.0 };
    let activate = |view: &mut EmbeddedView, key: &str, text: &str, modifiers: KeyModifiers| {
        let mut event = KeyEvent {
            key: key.into(),
            text: text.into(),
            modifiers,
            repeat: false,
        };
        assert!(view.keyboard(&event, true));
        event.text.clear();
        view.keyboard(&event, false);
    };
    let plain = KeyModifiers::default();
    let primary = KeyModifiers {
        control: cfg!(not(any(target_os = "macos", target_os = "ios"))),
        meta: cfg!(any(target_os = "macos", target_os = "ios")),
        primary: true,
        ..plain
    };
    for view in &mut views {
        view.snapshot()?;
        assert!(view.touch(1, EmbeddedTouchPhase::Begin, point));
        assert!(view.touch(1, EmbeddedTouchPhase::End, point));
        activate(view, "a", "a", plain);
        activate(view, "b", "b", plain);
        activate(view, "ArrowLeft", "", plain);
        activate(view, "x", "x", plain);
        assert_eq!(view.editor().ok_or("editor missing")?.text, "axb");
        activate(view, "a", "", primary);
        activate(view, "z", "z", plain);
        activate(view, "Tab", "", plain);
        assert!(view.editor().is_none());
        let space = KeyEvent {
            key: " ".into(),
            ..Default::default()
        };
        assert!(view.keyboard(&space, true));
        view.cancel_keyboard();
        view.keyboard(&space, false);
        activate(view, " ", " ", plain);
        activate(
            view,
            "k",
            "",
            KeyModifiers {
                shift: true,
                ..primary
            },
        );
    }
    let generated = generated_weak
        .upgrade()
        .ok_or("generated consumer missing")?;
    assert_eq!(generated.get_draft(), "z");
    assert_eq!(interpreted.get("draft")?, Value::String("z".into()));
    assert_eq!(generated.get_clicks(), 1);
    assert_eq!(interpreted.get("clicks")?, Value::Int(1));
    assert_eq!(generated.get_shortcuts(), 1);
    assert_eq!(interpreted.get("shortcuts")?, Value::Int(1));
    Ok(())
}

#[test]
fn embedded_appearance_updates_layout_theme_and_motion_for_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{ColorScheme, LayoutDirection};

    let program = load_mlir_file("bindings/mobile/consumer/assets/consumer.mlir")?;
    let interpreted = program.create("AppearanceConsumer")?;
    let generated = AppearanceConsumer::new();
    let generated_weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 220], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 220], 1.0)?,
    ];
    let light = EmbeddedAppearance {
        color_scheme: ColorScheme::Light,
        ..Default::default()
    };
    let dark_rtl = EmbeddedAppearance {
        color_scheme: ColorScheme::Dark,
        layout_direction: LayoutDirection::RightToLeft,
        text_scale: 1.5,
        ..light
    };
    for view in &mut views {
        view.set_appearance(light)?;
        let before = view.snapshot()?;
        assert_eq!(&before.rgba[..4], &[0xf3, 0xf6, 0xfb, 0xff]);
        let inherited = before.layout.children[0].children[0].bounds;
        let explicit = before.layout.children[1].children[0].bounds;
        view.set_appearance(dark_rtl)?;
        let after = view.snapshot()?;
        assert_eq!(&after.rgba[..4], &[0x18, 0x20, 0x2b, 0xff]);
        assert_eq!(
            after.layout.children[0].layout_direction,
            LayoutDirection::RightToLeft
        );
        let changed = after.layout.children[0].children[0].bounds;
        assert!(changed.width > inherited.width);
        assert!(changed.x > inherited.x);
        assert_eq!(after.layout.children[1].children[0].bounds.x, explicit.x);
        assert!(
            view.set_appearance(EmbeddedAppearance {
                text_scale: f32::NAN,
                ..light
            })
            .is_err()
        );
    }

    let mut generated = generated_weak
        .upgrade()
        .ok_or("generated consumer missing")?;
    generated.set_fixed_light(true);
    generated.set_expanded(true);
    interpreted.set("fixed-light", Value::Bool(true))?;
    interpreted.set("expanded", Value::Bool(true))?;
    for view in &mut views {
        let animated = view.snapshot()?;
        assert_eq!(&animated.rgba[..4], &[0xf3, 0xf6, 0xfb, 0xff]);
        assert!(animated.layout.children[2].bounds.width < 240.0);
        view.set_appearance(EmbeddedAppearance {
            reduce_motion: true,
            ..dark_rtl
        })?;
        let final_frame = view.snapshot()?;
        assert_eq!(final_frame.layout.children[2].bounds.width, 240.0);
    }
    generated.set_expanded(false);
    interpreted.set("expanded", Value::Bool(false))?;
    for view in &mut views {
        view.set_appearance(dark_rtl)?;
        assert!(view.snapshot()?.layout.children[2].bounds.width > 32.0);
    }
    Ok(())
}

#[test]
fn mobile_language_preferences_and_overrides_match_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use localized_aot::LocalizedConsumer;
    use xrack_runtime::LocaleContext;

    let context = LocaleContext::default();
    context.set_system_locales(["ja-JP", "fr-CA", "en-US"]);
    let mut aot = LocalizedConsumer::new_with_locale(context.clone());
    let program = load_mlir_file("bindings/mobile/consumer/assets/xrack/ui.mlir")?;
    let interpreted =
        xrack_mobile_state::open_with_locale(&program, "LocalizedConsumer", None, context.clone())?;
    assert_eq!(aot.get_opening_locale(), "fr");
    assert_eq!(
        interpreted.get("opening-locale")?,
        Value::String("fr".into())
    );
    let check = |aot: &LocalizedConsumer,
                 locale: &str,
                 greeting: &str|
     -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(aot.get_locale(), locale);
        assert_eq!(aot.get_greeting(), greeting);
        assert_eq!(interpreted.get("locale")?, Value::String(locale.into()));
        assert_eq!(interpreted.get("greeting")?, Value::String(greeting.into()));
        assert_eq!(interpreted.get("total")?, Value::String(aot.get_total()));
        Ok(())
    };
    check(&aot, "fr", "Préparer la commande")?;
    let initial_total = aot.get_total();
    aot.invoke_add_item();
    interpreted.invoke("add-item", &[])?;

    context.set_locale("en-US")?;
    context.set_system_locales(["fr-CA"]);
    check(&aot, "en-US", "Prepare the order")?;
    assert_eq!(aot.get_total(), initial_total);
    context.follow_system_locale();
    check(&aot, "fr", "Préparer la commande")?;
    assert!(aot.get_total().ends_with(",50"));
    context.set_system_locales(["ja-JP"]);
    check(&aot, "en-US", "Prepare the order")?;
    assert_eq!(aot.get_items(), 1);
    assert_eq!(interpreted.get("items")?, Value::Int(1));
    assert_eq!(aot.get_opening_locale(), "fr");
    Ok(())
}
