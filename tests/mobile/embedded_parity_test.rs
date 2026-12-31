use consumer_aot::{
    AppearanceConsumer, AutofillConsumer, BackConsumer, Consumer, GeometryConsumer,
    GestureConsumer, HapticConsumer, HardwareKeyboardConsumer, KeyboardFormConsumer,
    MultilineSelectionConsumer, OrientationConsumer, RestorationConsumer, ScrollGeometryConsumer,
    TextMenuConsumer, WorkspaceConsumer,
};
use std::rc::Rc;
use xrack_host::state;
use xrack_interpreter::{RecordRowEdit, load_mlir_file};
use xrack_layout::FontScale;
use xrack_platform_winit::{
    EmbeddedAccessAction, EmbeddedAppearance, EmbeddedEditorAction, EmbeddedPoint, EmbeddedPointer,
    EmbeddedRect, EmbeddedTextCommand, EmbeddedTextEdit, EmbeddedTouchPhase, EmbeddedView,
    offscreen_view,
};
use xrack_runtime::Value;

#[test]
fn embedded_native_dialogs_deliver_results_in_order() -> Result<(), Box<dyn std::error::Error>> {
    use consumer_aot::NativeDialogConsumer;
    use xrack_runtime::{
        FileDialogMode, NativeDialogOptions, NativeDialogResult, StandardButtonKind,
    };

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let source = std::env::temp_dir()
        .join("xrack-fixture.txt")
        .to_string_lossy()
        .into_owned();
    let mut generated = NativeDialogConsumer::new();
    generated.set_export_source(source.clone());
    let interpreted = program.create("NativeDialogConsumer")?;
    interpreted.set("export-source", Value::String(source.clone()))?;
    let mut views = [
        offscreen_view(generated, [390, 350], 1.0)?,
        offscreen_view(interpreted, [390, 350], 1.0)?,
    ];
    fn tap(view: &mut EmbeddedView, y: f32) -> Result<(), String> {
        let position = EmbeddedPoint { x: 68.0, y };
        view.pointer(EmbeddedPointer::Down(position));
        view.pointer(EmbeddedPointer::Up(position));
        view.snapshot()?;
        Ok(())
    }
    for view in &mut views {
        view.snapshot()?;
        tap(view, 41.0)?;
        for (title, button) in [
            ("Save these changes?", StandardButtonKind::No),
            ("Queued confirmation", StandardButtonKind::Ok),
        ] {
            let request = view
                .begin_native_dialog()
                .ok_or("missing queued native dialog")?;
            assert!(
                matches!(request.options.as_ref(), NativeDialogOptions::Message(options) if options.title == title)
            );
            assert!(view.native_dialog_is_current(request.id));
            assert!(view.begin_native_dialog().is_none());
            assert!(!view.finish_native_dialog(request.id, NativeDialogResult::Canceled));
            assert!(view.finish_native_dialog(request.id, NativeDialogResult::Button(button)));
            assert!(!view.native_dialog_is_current(request.id));
            view.snapshot()?;
        }
        tap(view, 100.0)?;
        let request = view
            .begin_native_dialog()
            .ok_or("missing embedded file dialog")?;
        assert!(
            matches!(request.options.as_ref(), NativeDialogOptions::File(options) if options.mode == FileDialogMode::OpenFile)
        );
        assert!(view.finish_native_dialog(request.id, NativeDialogResult::Canceled));
        view.snapshot()?;
        let (frame, _, _) = view
            .frame_context()
            .ok_or("missing scene after closing dialogs")?;
        let labels: Vec<_> = frame
            .scene()
            .children
            .iter()
            .filter_map(|node| node.text("text"))
            .collect();
        assert!(labels.contains(&"Replies: No OK"));
        assert!(labels.contains(&"Document selection canceled"));

        tap(view, 305.0)?;
        let export = view.begin_native_dialog().ok_or("missing export request")?;
        let NativeDialogOptions::File(options) = export.options.as_ref() else {
            return Err("expected export file options".into());
        };
        let (path, name) = options.export_request()?.ok_or("missing export source")?;
        assert_eq!(path.to_str(), Some(source.as_str()));
        assert_eq!(name, "xrack-export-report.txt");
        assert!(
            !view.finish_native_dialog(export.id, NativeDialogResult::Files(vec![source.clone()]))
        );
        assert!(view.finish_native_dialog(export.id, NativeDialogResult::Exported));
        assert!(!view.finish_native_dialog(export.id, NativeDialogResult::Exported));
        view.snapshot()?;
        assert!(
            view.frame_context()
                .ok_or("missing exported frame")?
                .0
                .scene()
                .children
                .iter()
                .any(|node| node.text("text") == Some("Report exported"))
        );
    }
    Ok(())
}

#[test]
fn mobile_live_text_keeps_node_identity_through_status_changes()
-> Result<(), Box<dyn std::error::Error>> {
    use accesskit::{Live, TreeUpdate};
    use live_status_aot::LiveStatusConsumer;
    use xrack_platform_winit::EmbeddedAccessibility;

    fn find(update: &TreeUpdate, text: &str) -> Option<(accesskit::NodeId, Option<Live>)> {
        update.nodes.iter().find_map(|(id, node)| {
            (node.label() == Some(text) || node.value() == Some(text)).then(|| (*id, node.live()))
        })
    }

    let program = load_mlir_file("tests/mobile/assets/live-status.mlir")?;
    let interpreted = program.create("LiveStatusConsumer")?;
    let generated = LiveStatusConsumer::new();
    let weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [390, 440], 1.0)?,
        offscreen_view(interpreted.clone(), [390, 440], 1.0)?,
    ];
    let mut adapters = [
        EmbeddedAccessibility::default(),
        EmbeddedAccessibility::default(),
    ];
    let mut previous = Vec::new();
    for (view, adapter) in views.iter_mut().zip(&mut adapters) {
        view.snapshot()?;
        let snapshot = adapter.update(view).ok_or("missing accessibility tree")?;
        let sync = find(&snapshot, "Sync pending").ok_or("missing polite label")?;
        let connection = find(&snapshot, "Connection ready").ok_or("missing assertive label")?;
        assert_eq!(sync.1, Some(Live::Polite));
        assert_eq!(connection.1, Some(Live::Assertive));
        assert_eq!(
            find(&snapshot, "Regular status")
                .ok_or("missing regular label")?
                .1,
            None
        );
        previous.push((sync.0, connection.0));
    }

    let mut generated = weak.upgrade().ok_or("missing generated live status")?;
    generated.set_sync_status("Sync complete".into());
    generated.set_connection_status("Connection lost".into());
    interpreted.set("sync-status", Value::String("Sync complete".into()))?;
    interpreted.set("connection-status", Value::String("Connection lost".into()))?;
    for ((view, adapter), (sync, connection)) in views.iter_mut().zip(&mut adapters).zip(previous) {
        view.snapshot()?;
        let snapshot = adapter
            .update(view)
            .ok_or("missing updated accessibility tree")?;
        assert_eq!(
            find(&snapshot, "Sync complete"),
            Some((sync, Some(Live::Polite)))
        );
        assert_eq!(
            find(&snapshot, "Connection lost"),
            Some((connection, Some(Live::Assertive)))
        );
    }
    Ok(())
}

#[test]
fn global_callbacks_and_signals_update_the_owning_order_window()
-> Result<(), Box<dyn std::error::Error>> {
    use record_models_aot::RecordModelsConsumer;
    use std::cell::RefCell;
    use xrack_runtime::Component;
    let program = load_mlir_file("tests/mobile/assets/record-models.mlir")?;
    let mut dynamic = program.create("RecordModelsConsumer")?;
    let mut aot = RecordModelsConsumer::new();
    let mut book = aot.global_OrderBook();
    book.on_format_label(|title| format!("Pinned {title}"));
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let _aot = book
        .pinned()
        .connect(move |title| seen.borrow_mut().push(title.clone()));
    let (target, name) = xrack_host::member(&dynamic, "OrderBook.format-label")?;
    target.on(
        name,
        Rc::new(|args| {
            let [Value::String(title)] = args else {
                return Err("missing title".into());
            };
            Ok(Some(Value::String(format!("Pinned {title}"))))
        }),
    )?;
    let (target, name) = xrack_host::member(&dynamic, "OrderBook.pinned")?;
    let seen = events.clone();
    let _live = target.connect(name, move |args| {
        let [Value::String(title)] = args else {
            panic!("missing title")
        };
        seen.borrow_mut().push(title.clone());
    })?;
    for window in [&mut aot as &mut dyn Component, &mut dynamic] {
        assert_eq!(
            window.render().find("pin").unwrap().text("text"),
            Some("Empty (0)")
        );
        assert!(window.dispatch("pin", "clicked"));
        assert_eq!(
            window.render().find("pin").unwrap().text("text"),
            Some("Pinned First (0)")
        );
    }
    assert_eq!(*events.borrow(), ["First", "First"]);
    assert_eq!(
        dynamic.get("model-status")?,
        Value::String("Typed model ready".into())
    );
    assert_eq!(aot.get_model_status(), "Typed model ready");
    Ok(())
}

#[test]
fn keyed_model_updates_keep_delegate_state_in_both_execution_modes()
-> Result<(), Box<dyn std::error::Error>> {
    use record_models_aot::{Order, RecordModelsConsumer};
    use xrack_layout::LayoutNode;
    use xrack_runtime::{ItemKind, Node};

    fn button(node: &Node, layout: &LayoutNode, label: &str) -> Option<EmbeddedRect> {
        if node.kind == ItemKind::Button && node.text("text") == Some(label) {
            return Some(layout.bounds);
        }
        node.materialized_children()
            .find_map(|(index, child)| button(child, layout.children.get(index)?, label))
    }

    let program = load_mlir_file("tests/mobile/assets/record-models.mlir")?;
    let interpreted = program.create("RecordModelsConsumer")?;
    let generated = RecordModelsConsumer::new();
    let generated_model = generated.model_orders();
    let mut views = [
        offscreen_view(generated, [390, 440], 1.0)?,
        offscreen_view(interpreted.clone(), [390, 440], 1.0)?,
    ];
    for view in &mut views {
        view.snapshot()?;
        let (frame, _, _) = view.frame_context().ok_or("missing order layout")?;
        let bounds =
            button(frame.scene(), frame.layout(), "Second: 0").ok_or("missing second row")?;
        let point = EmbeddedPoint {
            x: bounds.x + bounds.width / 2.0,
            y: bounds.y + bounds.height / 2.0,
        };
        assert!(view.touch(1, EmbeddedTouchPhase::Begin, point));
        assert!(view.touch(1, EmbeddedTouchPhase::End, point));
    }

    let key = generated_model.row_key(1).ok_or("missing generated key")?;
    let row = generated_model.row(1).ok_or("missing generated row")?;
    assert!(generated_model.move_row(1, 0));
    assert_eq!(generated_model.row_index(key), Some(0));
    assert!(generated_model.set_row(
        0,
        Order {
            title: "Second updated".into(),
            ..row
        }
    ));

    let key = interpreted.record_model_row_key("order-view", 1)?;
    interpreted.edit_record_rows("orders", RecordRowEdit::Move { from: 1, to: 0 })?;
    assert_eq!(interpreted.record_model_row_index("orders", key)?, Some(0));
    let row = interpreted
        .record_model("orders")?
        .model()
        .row(0)
        .ok_or("missing interpreted row")?;
    interpreted.edit_record_rows(
        "orders",
        RecordRowEdit::Replace(
            0,
            row.with_overrides(vec![("title", Value::String("Second updated".into()))]),
        ),
    )?;
    assert_eq!(interpreted.record_model_row_key("orders", 0)?, key);

    for view in &mut views {
        view.snapshot()?;
        let (frame, _, _) = view.frame_context().ok_or("missing updated order layout")?;
        let moved = button(frame.scene(), frame.layout(), "Second updated: 1")
            .ok_or("row state was lost")?;
        let first = button(frame.scene(), frame.layout(), "First: 0").ok_or("missing first row")?;
        assert!(moved.y < first.y);
    }
    Ok(())
}

#[test]
fn mobile_visual_values_update_pixels_and_round_trip_in_saved_state()
-> Result<(), Box<dyn std::error::Error>> {
    use visual_values_aot::{VisualStyle, VisualValuesConsumer};
    use xrack_runtime::{Color, Length, RecordValue};

    let program = load_mlir_file("tests/mobile/assets/visual-values.mlir")?;
    let interpreted = program.create("VisualValuesConsumer")?;
    let generated = VisualValuesConsumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [390, 360], 1.0)?,
        offscreen_view(interpreted.clone(), [390, 360], 1.0)?,
    ];
    let before = views[0].snapshot()?;
    assert_eq!(before.rgba, views[1].snapshot()?.rgba);

    let color = Color(0xe9512580);
    let width = Length(143.625);
    let style = VisualStyle {
        accent: Color(0x256bc8f4),
        spacing: Length(101.5),
    };
    let palette = Value::Record(RecordValue::new(
        "VisualStyle",
        [
            ("accent".into(), Value::Color(style.accent)),
            ("spacing".into(), Value::Length(style.spacing)),
        ]
        .into(),
    ));
    let mut generated = handle.upgrade().ok_or("missing generated visual fixture")?;
    generated.set_sample_color(color);
    generated.set_sample_width(width);
    generated.set_palette(style);
    interpreted.set("sample-color", Value::Color(color))?;
    interpreted.set("sample-width", Value::Length(width))?;
    interpreted.set("palette", palette.clone())?;

    let after = views[0].snapshot()?;
    assert_eq!(after.rgba, views[1].snapshot()?.rgba);
    let pixel = |x: usize, y: usize| (y * 390 + x) * 4;
    for (x, y) in [(120, 262), (110, 320)] {
        let sample = pixel(x, y);
        assert_eq!(&before.rgba[sample..sample + 4], &[255, 255, 255, 255]);
        assert_ne!(&after.rgba[sample..sample + 4], &[255, 255, 255, 255]);
    }

    let snapshot = state::save(&interpreted, &["sample-color", "sample-width", "palette"])?;
    let restored = state::open(&program, "VisualValuesConsumer", Some(snapshot.as_bytes()))?;
    assert_eq!(restored.get("sample-color")?, Value::Color(color));
    assert_eq!(restored.get("sample-width")?, Value::Length(width));
    assert_eq!(restored.get("palette")?, palette);
    Ok(())
}

#[test]
fn anchored_web_view_layout_and_popup_match_between_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("tests/mobile/assets/web-view.mlir")?;
    let mut views = [
        offscreen_view(web_view_aot::AnchoredWebConsumer::new(), [390, 520], 1.0)?,
        offscreen_view(program.create("AnchoredWebConsumer")?, [390, 520], 1.0)?,
    ];
    let mut previous = None;
    for view in &mut views {
        view.snapshot()?;
        let (frame, input, _) = view.frame_context().ok_or("missing initial frame")?;
        let portal =
            element_bounds(frame.scene(), frame.layout(), "portal").ok_or("missing portal")?;
        if let Some(previous) = previous {
            assert_eq!(portal, previous);
        }
        previous = Some(portal);
        assert!(portal.width > 0.0 && portal.height > 0.0);
        assert!(input.overlay_layers(frame.layout()).next().is_none());
        let button = element_bounds(frame.scene(), frame.layout(), "actions")
            .ok_or("missing popup button")?;
        let tap = EmbeddedPoint {
            x: button.x + button.width / 2.0,
            y: button.y + button.height / 2.0,
        };
        assert!(view.touch(1, EmbeddedTouchPhase::Begin, tap));
        assert!(view.touch(1, EmbeddedTouchPhase::End, tap));
        view.snapshot()?;
        let (frame, input, _) = view.frame_context().ok_or("missing popup frame")?;
        assert!(input.overlay_layers(frame.layout()).next().is_some());
        assert!(view.handle_back());
        view.snapshot()?;
        let (frame, input, _) = view.frame_context().ok_or("missing dismissed frame")?;
        assert!(input.overlay_layers(frame.layout()).next().is_none());
        assert_eq!(
            element_bounds(frame.scene(), frame.layout(), "portal"),
            Some(portal)
        );
    }
    Ok(())
}

#[test]
fn sampled_font_scale_updates_the_same_text_layout_and_pixels_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut views = [
        offscreen_view(AppearanceConsumer::new(), [360, 284], 1.0)?,
        offscreen_view(program.create("AppearanceConsumer")?, [360, 284], 1.0)?,
    ];
    let sizes = |layout: &xrack_layout::LayoutNode| {
        let row = &layout.children[4];
        [row.children[0].bounds.width, row.children[1].bounds.width]
    };
    let make_scale = |heading_factor| {
        FontScale::sampled(std::array::from_fn(|size| {
            size.min(16) as f32 * 1.5 + size.saturating_sub(16) as f32 * heading_factor
        }))
        .ok_or("invalid test curve")
    };
    let mut snapshots = Vec::new();
    for view in &mut views {
        let normal = view.snapshot()?;
        let normal_sizes = sizes(&normal.layout);
        view.set_appearance_with_font_scale(EmbeddedAppearance::default(), make_scale(0.5)?);
        let enlarged = view.snapshot()?;
        let enlarged_sizes = sizes(&enlarged.layout);
        assert!(enlarged_sizes[0] > normal_sizes[0] * 1.4);
        assert!(enlarged_sizes[1] < normal_sizes[1] * 1.15);
        view.set_appearance_with_font_scale(EmbeddedAppearance::default(), make_scale(1.0)?);
        let changed = view.snapshot()?;
        let changed_sizes = sizes(&changed.layout);
        assert_eq!(changed_sizes[0], enlarged_sizes[0]);
        assert!(changed_sizes[1] > enlarged_sizes[1]);
        assert_ne!(changed.rgba, enlarged.rgba);
        view.set_appearance(EmbeddedAppearance::default())?;
        assert_eq!(view.snapshot()?.rgba, normal.rgba);
        snapshots.push(changed);
    }
    assert_eq!(sizes(&snapshots[0].layout), sizes(&snapshots[1].layout));
    assert_eq!(snapshots[0].rgba, snapshots[1].rgba);
    Ok(())
}

#[test]
fn haptic_requests_have_the_same_callback_sequence_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use std::cell::RefCell;
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("HapticConsumer")?;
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
    let interpreted = load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("Consumer")?;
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
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("TextMenuConsumer")?;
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
        assert!(view.text_menu_is_current(opened.session));
        assert!(view.take_clipboard_request().is_none());

        let old = opened.session;
        let opened = menu(view, destination).ok_or("missing destination menu")?;
        assert_ne!(opened.session, old);
        assert!(!view.text_menu_command(old, Paste));
        view.dismiss_text_menu(old);
        assert!(view.text_menu_is_current(opened.session));
        assert!(view.text_menu_command(opened.session, Paste));
        assert!(!view.text_menu_command(opened.session, Paste));
        let request = view
            .take_clipboard_request()
            .ok_or("missing stale paste request")?;
        view.touch(1, Begin, source);
        view.touch(1, End, source);
        view.snapshot()?;
        assert!(!view.finish_clipboard(request.id, true, "stale"));

        let rich = EmbeddedPoint { x: 35., y: 254. };
        let opened = menu(view, rich).ok_or("missing rich paste menu")?;
        assert!(view.text_menu_command(opened.session, Paste));
        let request = view
            .take_clipboard_request()
            .ok_or("missing rich paste request")?;
        assert!(view.wants_formatted_paste(request.id));
        let html = "<b>North</b> <a href='#east'>East</a>";
        assert!(view.finish_clipboard_with_html(request.id, true, "North East", Some(html)));
        assert!(!view.finish_clipboard_with_html(request.id, true, "North East", Some(html)));
        view.snapshot()?;
        let opened = menu(view, rich).ok_or("missing rich copy menu")?;
        assert!(view.text_menu_command(opened.session, Copy));
        let (request, html) = view
            .take_clipboard_request_with_html()
            .ok_or("missing rich reply")?;
        assert_eq!(request.text.as_deref(), Some("North"));
        assert!(html.is_some_and(|value| value.contains("<b>North</b>")));
    }
    let generated = handle
        .upgrade()
        .ok_or("missing generated text menu component")?;
    assert_eq!(generated.get_source_value(), " beta");
    assert_eq!(generated.get_target_value(), "alpha");
    let rich = generated.get_rich_value();
    assert_eq!(rich.text(), "North East");
    assert!(rich.runs()[0].style.bold);
    assert_eq!(rich.links()[0].href, "#east");
    let markup = generated.get_rich_markup();
    assert!(markup.contains("<b>North</b>") && markup.contains(r##"href="#east""##));
    assert_eq!(interpreted.get("rich-markup")?, Value::String(markup));
    assert_eq!(interpreted.get("rich-value")?, Value::StyledText(rich));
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
fn embedded_tap_drag_and_hold_share_caret_affinity_and_menu_lifetime()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTouchPhase::{Begin, Cancel, End, Move};
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("TextMenuConsumer")?;
    for mut view in [
        offscreen_view(TextMenuConsumer::new(), [360, 300], 1.)?,
        offscreen_view(interpreted, [360, 300], 1.)?,
    ] {
        let start = EmbeddedPoint { x: 36., y: 44. };
        view.touch(61, Begin, start);
        view.touch(61, End, start);
        view.snapshot()?;
        let knob = {
            let (frame, input, renderer) = view.frame_context().ok_or("missing text frame")?;
            let handles =
                renderer
                    .text
                    .touch_selection_handles(frame.scene(), frame.layout(), input);
            assert_eq!(handles.len(), 1);
            handles[0].center
        };
        let at = EmbeddedPoint { x: 170., y: knob.y };
        assert!(view.touch(62, Begin, knob));
        assert!(view.touch(62, Move, at));
        view.snapshot()?;
        let selection = view.editor().ok_or("missing caret during drag")?.selection;
        assert_eq!(selection, [10, 10]);
        assert!(view.touch(62, Cancel, at));
        assert!(view.take_text_menu().is_none());
        assert!(
            view.begin_text_menu(start).is_none(),
            "cancelled contact held a menu"
        );
        view.touch(64, Begin, start);
        let word = view.begin_text_menu(start).ok_or("missing menu")?;
        view.snapshot()?;
        assert!(view.text_menu_is_current(word.session));
        assert_eq!(view.editor().ok_or("missing selection")?.selection, [0, 5]);
        let right = selection_knob(&view, true).ok_or("missing right handle")?;
        let moved = EmbeddedPoint {
            x: 170.,
            y: right.y,
        };
        assert!(view.touch(63, Begin, right));
        assert!(view.touch(63, End, moved));
        view.snapshot()?;
        let all = view.take_text_menu().ok_or("missing expanded menu")?;
        assert!(view.text_menu_is_current(all.session));
        view.touch(65, Begin, start);
        let repeated = view.begin_text_menu(start).ok_or("hold inside selection")?;
        assert!(view.text_menu_is_current(repeated.session));
        assert!(!view.text_menu_is_current(all.session));
        assert_eq!(
            view.editor().ok_or("missing expanded selection")?.selection,
            [0, 10]
        );
    }
    Ok(())
}

#[test]
fn embedded_selection_handles_keep_the_opposite_endpoint_and_reopen_the_menu()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTouchPhase::{Begin, End, Move};
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("TextMenuConsumer")?;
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
        let selected = view.snapshot()?;
        let right = selection_knob(view, true).ok_or("missing trailing handle")?;
        // The Android device probe locates this knob in the lower half of the field.
        assert!((44.0..64.0).contains(&right.y));
        let i = (right.y.round() as usize * 360 + right.x.round() as usize) * 4;
        assert_eq!(&selected.rgba[i..i + 4], &[0x12, 0x6d, 0x98, 0xff]);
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
    let interpreted = load_mlir_file("tests/mobile/assets/consumer.mlir")?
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
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("ScrollGeometryConsumer")?;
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
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("GeometryConsumer")?;
    let generated = GeometryConsumer::new();
    let generated_weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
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
    let read = |backend, name| {
        if backend != 0 {
            return interpreted.get(name).unwrap();
        }
        let generated = generated_weak.upgrade().unwrap();
        Value::Length(match name {
            "measured-content-width" => generated.get_measured_content_width(),
            "measured-content-height" => generated.get_measured_content_height(),
            "measured-safe-bottom" => generated.get_measured_safe_bottom(),
            "measured-keyboard-x" => generated.get_measured_keyboard_x(),
            "measured-keyboard-y" => generated.get_measured_keyboard_y(),
            "measured-keyboard-width" => generated.get_measured_keyboard_width(),
            "measured-keyboard-height" => generated.get_measured_keyboard_height(),
            _ => panic!("unknown geometry metric {name}"),
        })
    };
    for (backend, view) in views.iter_mut().enumerate() {
        let initial = bounds(view, "safe-bottom").ok_or("missing initial bottom anchor")?;
        assert_eq!(initial.y + initial.height, 292.0);
        let insets = [18.0, 24.0, 12.0, 16.0];
        view.set_content_geometry(insets, None)?;
        view.snapshot()?;
        let top = bounds(view, "safe-top").ok_or("missing top anchor")?;
        assert_eq!([top.x, top.y], [26.0, 32.0]);
        assert_eq!(
            read(backend, "measured-content-width"),
            xrack_runtime::Length(330.0).into()
        );
        assert_eq!(
            read(backend, "measured-content-height"),
            xrack_runtime::Length(260.0).into()
        );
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
        for (name, expected) in [
            ("measured-content-height", 164.0),
            ("measured-safe-bottom", 16.0),
            ("measured-keyboard-y", 188.0),
            ("measured-keyboard-height", 112.0),
        ] {
            assert_eq!(
                read(backend, name),
                xrack_runtime::Length(expected).into(),
                "{name}"
            );
        }
        let frame = view.frame_context().unwrap().0;
        assert!(
            frame
                .scene()
                .children
                .iter()
                .any(|node| node.text("text") == Some("Keyboard overlaps view"))
        );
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
            read(backend, "measured-content-height"),
            xrack_runtime::Length(260.0).into()
        );
        assert_eq!(
            read(backend, "measured-keyboard-x"),
            xrack_runtime::Length(60.0).into()
        );
        assert_eq!(
            read(backend, "measured-keyboard-width"),
            xrack_runtime::Length(190.0).into()
        );
        assert_eq!(
            view.frame_context()
                .and_then(|(_, input, _)| input.floating_keyboard()),
            Some(floating)
        );

        view.set_content_geometry([0.0; 4], None)?;
        view.snapshot()?;
        assert_eq!(bounds(view, "safe-bottom"), Some(initial));
        assert_eq!(
            read(backend, "measured-keyboard-height"),
            xrack_runtime::Length(0.0).into()
        );
    }
    Ok(())
}

#[test]
fn embedded_touch_preserves_contacts_and_arbitrates_taps_and_gestures()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTouchPhase::{Begin, Cancel, End, Move};
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("GestureConsumer")?;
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
    let interpreted = load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("Consumer")?;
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
    let interpreted = load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("Consumer")?;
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

fn element_bounds(
    node: &xrack_runtime::Node,
    layout: &xrack_layout::LayoutNode,
    name: &str,
) -> Option<EmbeddedRect> {
    if node.element_id() == Some(name) {
        return Some(layout.bounds);
    }
    node.materialized_children()
        .find_map(|(index, child)| element_bounds(child, layout.children.get(index)?, name))
}

#[test]
fn replacing_an_identical_mobile_document_retires_the_native_keyboard_session()
-> Result<(), Box<dyn std::error::Error>> {
    use document_ui::OpenDocumentDemo;

    let original = "ab👩‍💻 中文 العربية";
    let mut generated = OpenDocumentDemo::new();
    generated.set_opened(true);
    generated.set_writable(true);
    generated.invoke_replace_draft(original.into());
    let handle = generated.as_weak();
    let live =
        load_mlir_file("tests/mobile/assets/open-document.mlir")?.create("OpenDocumentDemo")?;
    live.set("opened", Value::Bool(true))?;
    live.set("writable", Value::Bool(true))?;
    let reload = || live.invoke("replace-draft", &[Value::String(original.into())]);
    reload()?;
    let mut views = [
        offscreen_view(generated, [392, 520], 1.0)?,
        offscreen_view(live.clone(), [392, 520], 1.0)?,
    ];
    for (backend, view) in views.iter_mut().enumerate() {
        view.snapshot()?;
        let (frame, _, _) = view.frame_context().ok_or("missing document frame")?;
        let rect = element_bounds(frame.scene(), frame.layout(), "draft").ok_or("missing draft")?;
        let point = EmbeddedPoint {
            x: rect.x + 12.,
            y: rect.y + rect.height / 2.,
        };
        view.touch(1, EmbeddedTouchPhase::Begin, point);
        view.touch(1, EmbeddedTouchPhase::End, point);
        view.snapshot()?;
        let before = view.editor().ok_or("missing document editor")?;
        let marked = format!("ni{original}");
        let commit = format!("你{original}");
        assert!(view.native_text_edit(EmbeddedTextEdit {
            session: before.session,
            expected: original,
            text: &marked,
            selection: [2, 2],
            marked: Some([0, 2]),
        }));
        assert_eq!(view.editor().unwrap().text, original);
        let replace = || {
            if backend == 0 {
                handle
                    .upgrade()
                    .unwrap()
                    .invoke_replace_draft(original.into());
            } else {
                reload().unwrap();
            }
        };
        replace();
        // Send the delayed keyboard update before the next painted frame.
        let edit = |session| EmbeddedTextEdit {
            session,
            expected: original,
            text: &commit,
            selection: [1, 1],
            marked: None,
        };
        assert!(!view.native_text_edit(edit(before.session)));
        assert!(!view.native_editor_action(before.session, EmbeddedEditorAction::Submit));
        let next = view.editor().ok_or("lost focus on replacement")?;
        assert_ne!(next.session, before.session);
        assert_eq!(next.text, original);
        assert!(
            view.frame_context()
                .and_then(|(_, input, _)| input.editor.as_ref())
                .is_some_and(|edit| edit.preedit.is_empty())
        );
        assert!(view.begin_composition(731));
        assert!(view.update_composition(731, "zhong".into()));
        replace();
        assert!(!view.commit_composition(731, "中"));
        assert_eq!(view.editor().unwrap().text, original);

        view.touch(2, EmbeddedTouchPhase::Begin, point);
        let menu = view.begin_text_menu(point).ok_or("missing draft menu")?;
        view.touch(2, EmbeddedTouchPhase::End, point);
        assert!(view.text_menu_command(menu.session, EmbeddedTextCommand::Paste));
        let pending = view.take_clipboard_request().ok_or("missing draft paste")?;
        replace();
        assert!(!view.finish_clipboard(pending.id, true, "late paste"));
        let fresh = view.editor().ok_or("missing replacement editor")?;
        assert_eq!(fresh.text, original);
        assert!(view.native_text_edit(edit(fresh.session)));
        assert_eq!(view.editor().unwrap().text, commit);
    }
    assert_eq!(
        live.get("draft")?,
        Value::String(handle.upgrade().unwrap().get_draft())
    );
    Ok(())
}

#[test]
fn embedded_native_input_preserves_preedit_selection_and_callback_order()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted = load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("Consumer")?;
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
        // Candidate geometry must follow the UTF-16 insertion point in the
        // displayed mark even when the committed buffer is unchanged.
        assert!(view.native_text_edit(edit("anihcd", [2, 2], Some([1, 4]))));
        view.snapshot()?;
        let first = view.ime_area().ok_or("missing first marked caret")?;
        assert!(view.native_text_edit(edit("anihcd", [4, 4], Some([1, 4]))));
        view.snapshot()?;
        let last = view.ime_area().ok_or("missing last marked caret")?;
        assert!(first.x < last.x && first.height > 0.0 && last.y == first.y);
        assert!(view.native_text_edit(edit("a拼🚀音cd", [4, 4], Some([1, 5]))));
        view.snapshot()?;
        assert!(view.ime_area().is_some());
        assert!(!view.native_text_edit(edit("a拼🚀音cd", [3, 3], Some([1, 5]))));
        // An invalid UTF-16 stop during preedit retires the keyboard session.
        // Reject the old connection even if it subsequently sends valid text.
        let recovered = view.editor().ok_or("editor after invalid suggestion")?;
        assert_ne!(recovered.session, original.session);
        assert_eq!(recovered.text, original.text);
        assert!(!view.native_text_edit(edit("anihcd", [4, 4], Some([1, 4]))));
        let edit = |text, selection, marked| EmbeddedTextEdit {
            session: recovered.session,
            expected: &recovered.text,
            text,
            selection,
            marked,
        };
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
        assert!(view.ime_area().is_none());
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
fn embedded_submit_reads_the_visible_native_preedit() -> Result<(), Box<dyn std::error::Error>> {
    #[derive(Clone, Copy)]
    enum Activation {
        Pointer,
        Touch,
        Accessibility,
    }

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    for activation in [
        Activation::Pointer,
        Activation::Touch,
        Activation::Accessibility,
    ] {
        let interpreted = program.create("Consumer")?;
        interpreted.set("requests-enabled", Value::Bool(true))?;
        let interpreted_weak = interpreted.as_weak();
        interpreted.on(
            "resolve",
            Rc::new(move |_| {
                let component = interpreted_weak.upgrade().ok_or("missing component")?;
                component
                    .get("draft")
                    .map(Some)
                    .map_err(|error| error.to_string())
            }),
        )?;
        let mut generated = Consumer::new();
        generated.set_requests_enabled(true);
        let generated_weak = generated.as_weak();
        let callback_weak = generated_weak.clone();
        generated.on_resolve(move |_, _, _, _| {
            callback_weak
                .upgrade()
                .map_or_else(String::new, |component| component.get_draft())
        });
        let mut views = [
            offscreen_view(generated, [360, 300], 1.0)?,
            offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
        ];
        for (index, view) in views.iter_mut().enumerate() {
            let tap = |view: &mut EmbeddedView, y| {
                let point = EmbeddedPoint { x: 100.0, y };
                if matches!(activation, Activation::Touch) {
                    view.touch(1, EmbeddedTouchPhase::Begin, point);
                    view.touch(1, EmbeddedTouchPhase::End, point);
                } else {
                    view.pointer(EmbeddedPointer::Down(point));
                    view.pointer(EmbeddedPointer::Up(point));
                }
            };
            view.snapshot()?;
            tap(view, 252.0);
            view.snapshot()?;
            let editor = view.editor().ok_or("missing focused editor")?;
            assert!(view.native_text_edit(EmbeddedTextEdit {
                session: editor.session,
                expected: &editor.text,
                text: "a候選🚀cd",
                selection: [5, 5],
                marked: Some([1, 5]),
            }));
            assert_eq!(
                view.editor().ok_or("missing composing editor")?.text,
                "ab🚀cd"
            );
            let target = {
                let (frame, input, _) = view.frame_context().ok_or("missing embedded frame")?;
                let button_index = frame
                    .scene()
                    .children
                    .iter()
                    .position(|node| node.element_id() == Some("increment"))
                    .ok_or("missing accessible submit button")?;
                input
                    .accessibility_target(frame.scene(), frame.layout(), &[button_index])
                    .ok_or("missing accessible action")?
            };
            let click_submit = |view: &mut EmbeddedView| {
                if matches!(activation, Activation::Accessibility) {
                    assert!(
                        view.accessibility_action(target.clone(), EmbeddedAccessAction::Activate)
                    );
                } else {
                    tap(view, 140.0);
                }
            };
            let set_focus_on_click = |enabled| -> Result<(), Box<dyn std::error::Error>> {
                if index == 0 {
                    generated_weak
                        .upgrade()
                        .ok_or("missing generated component")?
                        .set_focus_on_increment(enabled);
                } else {
                    interpreted.set("focus-on-increment", Value::Bool(enabled))?;
                }
                Ok(())
            };
            set_focus_on_click(false)?;
            view.snapshot()?;
            click_submit(view);
            let composing = view.editor().ok_or("the non-focusing button took focus")?;
            assert_eq!(
                (composing.session, composing.text.as_str()),
                (editor.session, "ab🚀cd")
            );
            assert_eq!(
                view.frame_context()
                    .and_then(|(_, input, _)| input.editor.as_ref())
                    .map(|editor| editor.preedit.as_str()),
                Some("候選🚀")
            );
            set_focus_on_click(true)?;
            view.snapshot()?;
            if matches!(activation, Activation::Accessibility) {
                let set_enabled = |enabled| -> Result<(), Box<dyn std::error::Error>> {
                    if index == 0 {
                        generated_weak
                            .upgrade()
                            .ok_or("missing generated component")?
                            .set_can_increment(enabled);
                    } else {
                        interpreted.set("can-increment", Value::Bool(enabled))?;
                    }
                    Ok(())
                };
                set_enabled(false)?;
                view.snapshot()?;
                assert!(!view.accessibility_action(target.clone(), EmbeddedAccessAction::Activate));
                let composing = view.editor().ok_or("missing composing editor")?;
                assert_eq!(
                    (composing.session, composing.text),
                    (editor.session, editor.text.clone())
                );
                assert_eq!(
                    view.frame_context()
                        .and_then(|(_, input, _)| input.editor.as_ref())
                        .map(|editor| editor.preedit.as_str()),
                    Some("候選🚀")
                );
                set_enabled(true)?;
                view.snapshot()?;
            }
            click_submit(view);
            assert!(!view.native_text_edit(EmbeddedTextEdit {
                session: editor.session,
                expected: &editor.text,
                text: "late IME update",
                selection: [15, 15],
                marked: None,
            }));
        }
        let generated = generated_weak
            .upgrade()
            .ok_or("missing generated component")?;
        assert_eq!(generated.get_response(), "a候選🚀cd");
        assert_eq!(generated.get_text_edits(), 1);
        assert_eq!(
            interpreted.get("response")?,
            Value::String("a候選🚀cd".into())
        );
        assert_eq!(interpreted.get("text-edits")?, Value::Int(1));
    }
    Ok(())
}

#[test]
fn explicit_return_keys_validate_navigate_and_keep_the_composer_active()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedEditorAction::{PreviousField, Submit};
    use xrack_runtime::{KeyEvent, ReturnKey};
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("KeyboardActionsConsumer")?;
    let generated = consumer_aot::KeyboardActionsConsumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 400], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 400], 1.0)?,
    ];
    for (index, view) in views.iter_mut().enumerate() {
        let tap = |view: &mut EmbeddedView, y| -> Result<(), String> {
            let point = EmbeddedPoint { x: 80.0, y };
            view.pointer(EmbeddedPointer::Down(point));
            view.pointer(EmbeddedPointer::Up(point));
            view.snapshot()?;
            Ok(())
        };
        view.snapshot()?;
        tap(view, 74.0)?;
        let query = view.editor().ok_or("missing search field")?;
        assert_eq!(
            (query.return_key, query.return_key_code()),
            (ReturnKey::Search, 5)
        );
        assert_eq!(query.field_navigation, None);
        assert!(view.native_editor_action(query.session, Submit));
        assert!(view.editor().is_none());

        tap(view, 178.0)?;
        let code = view.editor().ok_or("missing room field")?;
        assert_eq!(
            (code.return_key, code.return_key_code()),
            (ReturnKey::Previous, 6)
        );
        assert_eq!(code.field_navigation, None);
        assert!(!view.native_editor_action(code.session, PreviousField));
        assert!(!view.native_editor_action(code.session, Submit));
        assert!(view.native_text_edit(EmbeddedTextEdit {
            session: code.session,
            expected: "",
            text: "47",
            selection: [2, 2],
            marked: None,
        }));
        assert!(view.native_editor_action(code.session, Submit));
        let link = view.editor().ok_or("previous did not focus URL")?;
        assert_ne!(link.session, code.session);
        assert_eq!(
            (link.return_key, link.return_key_code()),
            (ReturnKey::Go, 3)
        );
        assert!(!view.native_editor_action(code.session, Submit));
        assert!(view.native_editor_action(link.session, Submit));
        assert!(view.editor().is_none());

        tap(view, 230.0)?;
        let composer = view.editor().ok_or("missing message field")?;
        assert_eq!(
            (composer.return_key, composer.return_key_code()),
            (ReturnKey::Send, 4)
        );
        assert!(!view.native_editor_action(composer.session, Submit));
        for (step, text) in ["你好🚀", "OK"].into_iter().enumerate() {
            let edit = |marked| EmbeddedTextEdit {
                session: composer.session,
                expected: "",
                text,
                selection: [text.encode_utf16().count(); 2],
                marked,
            };
            if step == 0 {
                assert!(view.native_text_edit(edit(Some([0, text.encode_utf16().count()]))));
                assert!(!view.native_editor_action(composer.session, Submit));
            }
            assert!(view.native_text_edit(edit(None)));
            if step == 0 {
                assert!(view.native_editor_action(composer.session, Submit));
            } else {
                assert!(view.keyboard(
                    &KeyEvent {
                        key: "Enter".into(),
                        ..Default::default()
                    },
                    true
                ));
            }
            let ready = view.editor().ok_or("send dismissed the editor")?;
            assert_eq!(ready.session, composer.session);
            assert_eq!(ready.text, "");
            let status = if index == 0 {
                handle.upgrade().ok_or("lost AOT page")?.get_status()
            } else {
                let Value::String(value) = interpreted.get("status")? else {
                    return Err("missing status".into());
                };
                value
            };
            assert_eq!(status, format!("Sent {} / {text}", step + 1));
        }

        if index == 0 {
            let mut page = handle.upgrade().ok_or("lost AOT page")?;
            page.set_send_as_search(true);
            page.set_first_is_previous(true);
        } else {
            interpreted.set("send-as-search", Value::Bool(true))?;
            interpreted.set("first-is-previous", Value::Bool(true))?;
        }
        view.snapshot()?;
        let changed = view.editor().ok_or("lost dynamic editor")?;
        assert_eq!(changed.session, composer.session);
        assert_eq!(changed.return_key, ReturnKey::Search);
        tap(view, 74.0)?;
        let first = view.editor().ok_or("missing first field")?;
        assert_eq!(first.return_key, ReturnKey::Done);
        assert!(view.native_editor_action(first.session, Submit));
        assert!(view.editor().is_none());
    }
    Ok(())
}

#[test]
fn embedded_form_validates_and_navigates_native_editor_actions()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedEditorAction::{NextField, PreviousField, Submit};
    use xrack_runtime::{KeyEvent, KeyboardCapitalization, ReturnKey};

    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("KeyboardFormConsumer")?;
    let generated = KeyboardFormConsumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 244], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 244], 1.0)?,
    ];
    for (index, view) in views.iter_mut().enumerate() {
        let point = EmbeddedPoint { x: 72.0, y: 62.0 };
        view.pointer(EmbeddedPointer::Down(point));
        view.pointer(EmbeddedPointer::Up(point));
        view.snapshot()?;
        let contact = view.editor().ok_or("missing contact editor")?;
        assert_eq!(contact.return_key, ReturnKey::Next);
        assert_eq!(contact.field_navigation, Some([false, true]));
        assert_eq!(
            contact.assistance.capitalization,
            KeyboardCapitalization::Words
        );
        assert_eq!(contact.assistance.correction, Some(true));
        assert_eq!(contact.assistance.spelling, Some(true));
        assert!(!view.native_editor_action(contact.session, PreviousField));
        assert!(!view.native_editor_action(contact.session, Submit));
        assert_eq!(
            view.editor().ok_or("lost invalid editor")?.session,
            contact.session
        );
        assert!(view.native_text_edit(EmbeddedTextEdit {
            session: contact.session,
            expected: &contact.text,
            text: "Mei",
            selection: [3, 3],
            marked: Some([0, 3]),
        }));
        if index == 0 {
            handle
                .upgrade()
                .ok_or("missing generated form")?
                .set_identifier_mode(true);
        } else {
            interpreted.set("identifier-mode", Value::Bool(true))?;
        }
        view.snapshot()?;
        let requested = view.editor().ok_or("lost composing editor")?;
        assert_eq!(requested.session, contact.session);
        assert_eq!(
            requested.assistance.capitalization,
            KeyboardCapitalization::Characters
        );
        assert_eq!(requested.assistance.correction, Some(false));
        assert_eq!(requested.assistance.spelling, Some(false));
        assert_eq!(
            view.frame_context()
                .and_then(|(_, input, _)| input.editor.as_ref())
                .map(|editor| editor.preedit.as_str()),
            Some("Mei")
        );
        assert!(!view.native_editor_action(contact.session, Submit));
        assert!(view.native_text_edit(EmbeddedTextEdit {
            session: contact.session,
            expected: &contact.text,
            text: "Mei",
            selection: [3, 3],
            marked: None,
        }));
        assert!(view.native_editor_action(contact.session, Submit));
        let phone = view.editor().ok_or("missing phone editor")?;
        assert_eq!(phone.text, "123");
        assert_eq!(phone.return_key, ReturnKey::Done);
        assert_eq!(phone.field_navigation, Some([true, false]));
        assert!(!view.native_editor_action(contact.session, Submit));
        assert!(!view.native_editor_action(phone.session, NextField));
        assert!(view.native_editor_action(phone.session, PreviousField));
        assert_eq!(view.editor().ok_or("missing previous editor")?.text, "Mei");

        // Changing the following fields updates keyboard traits in the current session.
        assert!(view.keyboard(
            &KeyEvent {
                key: "Enter".into(),
                ..Default::default()
            },
            true
        ));
        let phone = view.editor().ok_or("hardware Return did not advance")?;
        if index == 0 {
            handle
                .upgrade()
                .ok_or("missing generated form")?
                .set_show_notes(true);
        } else {
            interpreted.set("show-notes", Value::Bool(true))?;
        }
        view.snapshot()?;
        let updated = view.editor().ok_or("focus lost after revealing notes")?;
        assert_eq!(updated.session, phone.session);
        assert_eq!(updated.return_key, ReturnKey::Next);
        assert!(view.native_editor_action(updated.session, Submit));
        let notes = view.editor().ok_or("missing multiline editor")?;
        assert!(notes.multiline);
        assert_eq!(notes.return_key, ReturnKey::Auto);
        assert!(!view.native_editor_action(notes.session, Submit));
        assert!(view.keyboard(
            &KeyEvent {
                key: "Enter".into(),
                text: "\n".into(),
                ..Default::default()
            },
            true
        ));
        view.snapshot()?;
        assert_eq!(
            view.editor()
                .ok_or("lost multiline editor")?
                .text
                .matches('\n')
                .count(),
            1
        );

        assert!(view.native_editor_action(notes.session, PreviousField));
        let phone = view.editor().ok_or("missing phone after moving back")?;
        if index == 0 {
            handle
                .upgrade()
                .ok_or("missing generated form")?
                .set_show_notes(false);
        } else {
            interpreted.set("show-notes", Value::Bool(false))?;
        }
        view.snapshot()?;
        assert_eq!(
            view.editor().ok_or("phone lost focus")?.return_key,
            ReturnKey::Done
        );
        assert!(view.native_editor_action(phone.session, Submit));
        assert!(view.editor().is_none());
    }
    assert_eq!(
        interpreted.get("submissions")?,
        Value::String(
            handle
                .upgrade()
                .ok_or("missing generated form")?
                .get_submissions()
        )
    );
    assert_eq!(
        interpreted.get("submissions")?,
        Value::String("Mei / 123 / 123".into())
    );
    Ok(())
}

#[test]
fn embedded_autofill_fills_an_unfocused_field_and_retires_stale_targets()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::InputPurpose;

    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("AutofillConsumer")?;
    let generated = AutofillConsumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 244], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 244], 1.0)?,
    ];
    for (index, view) in views.iter_mut().enumerate() {
        let account = EmbeddedPoint { x: 74.0, y: 60.0 };
        view.pointer(EmbeddedPointer::Down(account));
        view.pointer(EmbeddedPointer::Up(account));
        view.snapshot()?;
        let fields = view.autofill_fields();
        assert_eq!(fields.len(), 3);
        assert_eq!(
            fields
                .iter()
                .map(|field| field.kind as i32)
                .collect::<Vec<_>>(),
            [1, 2, 4]
        );
        let [account, password, code] = [fields[0].id, fields[1].id, fields[2].id];
        assert!(fields[0].focused);
        assert!(fields[1..].iter().all(|field| !field.focused));
        assert_eq!(
            view.editor().ok_or("missing account editor")?.purpose,
            InputPurpose::Username
        );
        view.set_focused(false);
        assert!(view.autofill_fields().is_empty());
        assert!(view.autofill_text(password, "Fixture-35!"));
        view.set_focused(true);
        assert!(view.autofill_text(account, "tester@example.invalid"));
        assert!(!view.autofill_text(code, "abcdef"));
        assert!(view.autofill_text(code, "123456"));
        let current = view.autofill_fields();
        assert_eq!(
            current.iter().map(|field| field.id).collect::<Vec<_>>(),
            [account, password, code]
        );
        assert!(current[0].focused);

        if index == 0 {
            let mut component = handle.upgrade().ok_or("missing AOT form")?;
            component.set_show_code(false);
            component.set_new_password(true);
        } else {
            interpreted.set("show-code", Value::Bool(false))?;
            interpreted.set("new-password", Value::Bool(true))?;
        }
        assert!(!view.autofill_text(code, "654321"));
        assert!(!view.autofill_text(password, "outdated"));
        let updated = view.autofill_fields();
        assert_eq!(updated.len(), 2);
        assert_eq!(updated[0].id, account);
        assert_eq!(updated[1].kind as i32, 3);
        assert_ne!(updated[1].id, password);
    }
    let generated = handle.upgrade().ok_or("missing AOT form")?;
    assert!(generated.get_login_filled() && generated.get_code_filled());
    assert_eq!(generated.get_edit_count(), 3);
    assert_eq!(interpreted.get("login-filled")?, Value::Bool(true));
    assert_eq!(interpreted.get("code-filled")?, Value::Bool(true));
    assert_eq!(interpreted.get("edit-count")?, Value::Int(3));
    Ok(())
}

#[test]
fn embedded_contact_autofill_preserves_field_purposes_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use consumer_aot::ContactAutofillConsumer;
    use xrack_runtime::{InputPurpose, InputType};

    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("ContactAutofillConsumer")?;
    let generated = ContactAutofillConsumer::new();
    let handle = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 400], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 400], 1.0)?,
    ];
    let shipping = [
        (InputPurpose::Name, "River Stone"),
        (InputPurpose::GivenName, "River"),
        (InputPurpose::MiddleName, "Avery"),
        (InputPurpose::FamilyName, "Stone"),
        (InputPurpose::Email, "river@example.invalid"),
        (InputPurpose::Tel, "+1 202 555 0147"),
        (InputPurpose::StreetAddress, "25 North Lane, Unit 3"),
        (InputPurpose::AddressLine1, "25 North Lane"),
        (InputPurpose::AddressLine2, "Unit 3"),
        (InputPurpose::AddressCity, "Montréal"),
        (InputPurpose::AddressRegion, "Québec"),
        (InputPurpose::AddressSublocality, "Ville-Marie"),
        (InputPurpose::PostalCode, "H2X 1Y4"),
        (InputPurpose::CountryName, "Canada"),
    ];
    for view in &mut views {
        view.snapshot()?;
        let recipient = EmbeddedPoint { x: 69.0, y: 60.0 };
        view.pointer(EmbeddedPointer::Down(recipient));
        view.pointer(EmbeddedPointer::Up(recipient));
        view.snapshot()?;
        let fields = view.autofill_fields();
        assert_eq!(fields.len(), shipping.len());
        assert_eq!(
            view.editor().ok_or("missing recipient editor")?.purpose,
            InputPurpose::Name
        );
        for (purpose, text) in shipping {
            let field = fields
                .iter()
                .find(|field| field.kind as i32 == purpose as i32)
                .ok_or_else(|| format!("missing {purpose:?} field"))?;
            assert_eq!(field.focused, purpose == InputPurpose::Name);
            if purpose == InputPurpose::Email {
                assert_eq!(field.input_type, InputType::Email);
            }
            if purpose == InputPurpose::Tel {
                assert_eq!(field.input_type, InputType::Tel);
            }
            assert!(view.autofill_text(field.id, text), "{purpose:?}");
        }
        let populated = view.autofill_fields();
        assert_eq!(
            populated.iter().map(|field| field.id).collect::<Vec<_>>(),
            fields.iter().map(|field| field.id).collect::<Vec<_>>()
        );
        assert_eq!(
            populated
                .iter()
                .find(|field| field.focused)
                .map(|field| field.value.as_str()),
            Some("River Stone")
        );
    }
    assert!(
        handle
            .upgrade()
            .ok_or("missing AOT contact form")?
            .get_filled()
    );
    assert_eq!(interpreted.get("filled")?, Value::Bool(true));
    Ok(())
}

#[test]
fn native_back_preview_is_live_and_cannot_cross_tab_boundaries()
-> Result<(), Box<dyn std::error::Error>> {
    use consumer_aot::TabbedBackConsumer;
    use xrack_runtime::Color;
    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let interpreted = program.create("TabbedBackConsumer")?;
    let generated = TabbedBackConsumer::new();
    let weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    let mut generated = weak.upgrade().ok_or("missing generated tabs")?;
    for (index, view) in views.iter_mut().enumerate() {
        let tap = |view: &mut EmbeddedView| {
            let point = EmbeddedPoint { x: 64.0, y: 34.0 };
            assert!(view.touch(1, EmbeddedTouchPhase::Begin, point));
            assert!(view.touch(1, EmbeddedTouchPhase::End, point));
        };
        view.snapshot()?;
        tap(view);
        view.snapshot()?;
        assert!(view.can_handle_back());
        tap(view);
        view.snapshot()?;
        let session = view.editor().ok_or("editor should be focused")?.session;
        view.begin_back_gesture();
        assert!(view.update_back_progress(0.5));
        assert_eq!(
            view.snapshot()?.pixel(40, 245),
            Some([0xdb, 0xec, 0xff, 0xff])
        );
        let (frame, input, _) = view.frame_context().ok_or("missing preview frame")?;
        let stack = input
            .stack_back_in_window(frame.scene(), frame.layout())
            .ok_or("missing current stack")?;
        let active = frame
            .scene()
            .at_path(&stack.path)
            .ok_or("missing active stack")?;
        assert!(active.find("open-detail").is_none());
        let (slot, preview) = active
            .stack_view()
            .swipe_preview
            .as_ref()
            .and_then(|preview| preview.page.as_ref())
            .ok_or("missing inbox preview")?;
        assert_eq!(*slot, 1);
        assert!(preview.find("open-detail").is_some());
        let mut preview_button = stack.path;
        preview_button.extend([1, 1]);
        assert!(
            input
                .accessibility_target(frame.scene(), frame.layout(), &preview_button)
                .is_none()
        );
        assert_eq!(
            input
                .focused
                .as_ref()
                .and_then(|target| target.element_id()),
            Some("draft")
        );
        if index == 0 {
            generated.set_tint(Color(0xedd4ffff));
        } else {
            interpreted.set("tint", Value::Color(Color(0xedd4ffff)))?;
        }
        assert_eq!(
            view.snapshot()?.pixel(40, 245),
            Some([0xed, 0xd4, 0xff, 0xff])
        );
        view.cancel_back_gesture();
        view.snapshot()?;
        assert_eq!(
            view.editor().ok_or("lost editor on cancellation")?.session,
            session
        );
        let mut select = |page| -> Result<(), Box<dyn std::error::Error>> {
            if index == 0 {
                generated.set_selected(page);
            } else {
                interpreted.set("selected", Value::Int(page))?;
            }
            Ok(())
        };
        view.begin_back_gesture();
        assert!(view.update_back_progress(0.5));
        view.snapshot()?;
        select(1)?;
        assert_eq!(
            view.snapshot()?.pixel(40, 245),
            Some([0xd1, 0xfa, 0xdd, 0xff])
        );
        assert!(!view.can_handle_back());
        tap(view);
        view.snapshot()?;
        assert!(view.can_handle_back());
        select(0)?;
        view.snapshot()?;
        // Even if the first tab is visible again, the old gesture is gone.
        view.commit_back_gesture();
        view.snapshot()?;
        assert!(view.can_handle_back());
        assert!(view.handle_back());
        assert_eq!(
            view.snapshot()?.pixel(40, 245),
            Some([0xed, 0xd4, 0xff, 0xff])
        );
        assert!(!view.can_handle_back());
        select(1)?;
        view.snapshot()?;
        assert!(view.can_handle_back());
        assert!(view.handle_back());
        assert_eq!(
            view.snapshot()?.pixel(40, 245),
            Some([0xd1, 0xfa, 0xdd, 0xff])
        );
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn native_back_previews_an_earlier_entry_of_the_same_page_without_changing_the_current_binding()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::StackNavigation;

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut interpreted = program.create("BackConsumer")?;
    let mut generated = BackConsumer::new();
    let routes = ["home", "details", "details"].map(str::to_owned);
    let args = ["", "57", "81"].map(str::to_owned);
    let open = StackNavigation::ResetToWithArguments(&routes, &args);
    assert!(generated.navigate_stack("navigation", open));
    assert!(interpreted.navigate_stack("navigation", open)?);
    generated.set_allow_leave(true);
    interpreted.set("allow-leave", Value::Bool(true))?;
    let weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    let generated = weak.upgrade().ok_or("missing BackConsumer")?;
    let previous = Some([0x9c, 0xde, 0xd0, 0xff]);
    let top = Some([0xf5, 0xe5, 0xce, 0xff]);
    for (index, view) in views.iter_mut().enumerate() {
        let check_id = |expected: &str| {
            if index == 0 {
                assert_eq!(generated.get_detail_id(), expected);
            } else {
                assert_eq!(
                    interpreted.get("detail-id").unwrap(),
                    Value::String(expected.into())
                );
            }
        };
        check_id("81");
        let initial = view.snapshot()?;
        assert_eq!(initial.pixel(42, 244), top);
        for (distance, edge) in [(96.0, 42), (-96.0, 296)] {
            view.begin_back_gesture();
            assert!(view.update_back_gesture(distance));
            let moving = view.snapshot()?;
            assert_eq!(moving.pixel(edge, 244), previous);
            assert_eq!(moving.pixel(154, 244), top);
            check_id("81");
            view.cancel_back_gesture();
            assert_eq!(view.snapshot()?.rgba, initial.rgba);
        }
        view.begin_back_gesture();
        assert!(view.update_back_gesture(180.0));
        view.commit_back_gesture();
        assert_eq!(view.snapshot()?.pixel(42, 244), previous);
        check_id("57");
    }
    Ok(())
}

#[test]
fn native_back_return_keeps_the_release_pixels_and_does_not_pop_after_a_veto()
-> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let interpreted = program.create("BackConsumer")?;
    let generated = BackConsumer::new();
    let weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 300], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 300], 1.0)?,
    ];
    let mut generated = weak
        .upgrade()
        .ok_or("missing generated navigation component")?;
    let home = Some([0xdb, 0xec, 0xff, 0xff]);
    let detail = Some([0xf5, 0xe5, 0xce, 0xff]);
    for (index, view) in views.iter_mut().enumerate() {
        view.snapshot()?;
        let open = EmbeddedPoint { x: 65.0, y: 34.0 };
        assert!(view.touch(1, EmbeddedTouchPhase::Begin, open));
        assert!(view.touch(1, EmbeddedTouchPhase::End, open));
        assert_eq!(view.snapshot()?.pixel(42, 244), detail);
        // Enable transitions only after opening. Keep the duration long enough
        // that a slow GPU readback cannot finish the transition during the probe.
        if index == 0 {
            generated.set_page_transition(5000);
        } else {
            interpreted.set("page-transition", Value::Int(5000))?;
        }
        view.snapshot()?;
        for (commit, displacement, edge) in [(false, 120.0, 42), (true, -120.0, 296)] {
            view.begin_back_gesture();
            assert!(view.update_back_gesture(displacement));
            let held = view.snapshot()?;
            assert_eq!(held.pixel(edge, 244), home);
            if commit {
                view.commit_back_gesture();
            } else {
                view.cancel_back_gesture();
            }
            let released = view.snapshot()?;
            assert!(released.layout.children[2].swipe_preview.is_none());
            assert_eq!(released.pixel(edge, 244), home, "the release frame jumped");
            assert_eq!(released.pixel(164, 244), detail);
            assert!(view.next_display_frame_delay().is_some());
            let (page, attempts) = if index == 0 {
                (
                    Value::String(generated.get_page()),
                    Value::Int(generated.get_leave_attempts()),
                )
            } else {
                (interpreted.get("page")?, interpreted.get("leave-attempts")?)
            };
            assert_eq!(page, Value::String("details".into()));
            assert_eq!(attempts, Value::Int(i64::from(commit)));
            view.set_appearance(EmbeddedAppearance {
                reduce_motion: true,
                ..Default::default()
            })?;
            assert_eq!(view.snapshot()?.pixel(edge, 244), detail);
            view.set_appearance(EmbeddedAppearance::default())?;
            view.snapshot()?;
        }
    }
    Ok(())
}

#[test]
fn native_back_dismisses_one_layer_and_honors_leave_guards_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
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
        assert_eq!(view.back_mode(), 2);
        assert_eq!(
            view.edge_back_direction(),
            Some(xrack_runtime::LayoutDirection::LeftToRight)
        );
        let at_rest = view.snapshot()?;
        view.begin_back_gesture();
        assert!(view.update_back_gesture(96.0));
        let moving = view.snapshot()?;
        assert_eq!(
            at_rest.layout.children[2].bounds,
            moving.layout.children[2].bounds
        );
        assert!(at_rest.layout.children[2].swipe_preview.is_none());
        assert!(moving.layout.children[2].swipe_preview.is_some());
        let home = [0xdb, 0xec, 0xff, 0xff];
        let details = [0xf5, 0xe5, 0xce, 0xff];
        assert_eq!(at_rest.pixel(42, 244), Some(details));
        assert_eq!(moving.pixel(42, 244), Some(home));
        assert_eq!(moving.pixel(144, 244), Some(details));
        assert_eq!(moving.pixel(340, 244), at_rest.pixel(340, 244));
        assert_eq!(read(&generated, "page")?, Value::String("details".into()));
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(0));
        view.cancel_back_gesture();
        let cancelled = view.snapshot()?;
        assert!(cancelled.layout.children[2].swipe_preview.is_none());
        assert_eq!(at_rest.rgba, cancelled.rgba);
        view.begin_back_gesture();
        assert!(view.update_back_gesture(-96.0));
        let reversed = view.snapshot()?;
        assert_eq!(reversed.pixel(296, 244), Some(home));
        assert_eq!(reversed.pixel(144, 244), Some(details));
        view.cancel_back_gesture();
        assert_eq!(at_rest.rgba, view.snapshot()?.rgba);
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(0));
        view.begin_back_gesture();
        tap(view, EmbeddedPoint { x: 65.0, y: 152.0 });
        view.snapshot()?;
        assert_eq!(view.back_mode(), 1);
        // The gesture started on the stack and cannot dismiss a new modal.
        view.commit_back_gesture();
        assert_eq!(read(&generated, "notice-open")?, Value::Bool(true));
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(0));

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
        view.begin_back_gesture();
        view.commit_back_gesture();
        assert_eq!(read(&generated, "page")?, Value::String("home".into()));
        assert_eq!(read(&generated, "leave-attempts")?, Value::Int(2));
        view.snapshot()?;
        assert!(!view.can_handle_back());
        assert!(!view.handle_back());
    }
    Ok(())
}

#[test]
fn stack_back_preserves_a_partial_row_across_a_background_insert()
-> Result<(), Box<dyn std::error::Error>> {
    use consumer_aot::StackReadingConsumer;
    use xrack_layout::{Interaction, Size, TextMeasurer, prepare_scene_with_input};
    use xrack_runtime::{Component, Orientation, StackNavigation};

    struct Text;
    impl TextMeasurer for Text {
        fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
            Size::new(80.0, 18.0)
        }
    }

    fn check<C: Component>(ui: &mut C, cover: impl FnOnce(&mut C), reveal: impl FnOnce(&mut C)) {
        let mut input = Interaction::default();
        let prepare = |ui: &C, input: &mut Interaction| {
            let (scene, layout) = prepare_scene_with_input(
                ui,
                ui.render_shared(),
                Size::new(320.0, 240.0),
                &mut Text,
                input,
            );
            input.reconcile(&scene, &layout);
            (scene, layout)
        };
        let path = [0, 0, 0];
        let (_, layout) = prepare(ui, &mut input);
        assert!(input.accessibility_scroll_to(&layout, &path, Orientation::Vertical, 407.0));
        let (scene, _) = prepare(ui, &mut input);
        let list = scene.at_path(&path).unwrap();
        assert_eq!(list.list_view().metrics.unwrap().first_row, 10);
        let row = list.children[0].row_key.unwrap();
        cover(ui);
        let (covered, _) = prepare(ui, &mut input);
        assert!(covered.at_path(&path).is_none());
        assert!(input.follow_system_back(&covered, &[0], 110.0));
        let (drag, layout) = prepare(ui, &mut input);
        assert!(drag.at_path(&path).is_none());
        let (_, preview) = drag.children[0]
            .stack_view()
            .swipe_preview
            .as_ref()
            .unwrap()
            .page
            .as_ref()
            .unwrap();
        let list = &preview.children[0];
        assert_eq!(list.list_view().metrics.unwrap().first_row, 11);
        assert_eq!(list.children[0].row_key, Some(row));
        assert!(list.children.len() <= 6);
        let prior = layout.children[0].swipe_preview.as_ref().unwrap();
        assert_eq!(prior.children[0].scroll.unwrap().offset, 447.0);
        assert!(input.finish_system_back(false));
        let (cancelled, _) = prepare(ui, &mut input);
        assert!(cancelled.children[0].stack_view().swipe_preview.is_none());
        reveal(ui);
        let (scene, layout) = prepare(ui, &mut input);
        let list = scene.at_path(&path).unwrap();
        assert_eq!(list.list_view().metrics.unwrap().first_row, 11);
        assert_eq!(list.children[0].row_key, Some(row));
        assert!(list.children.len() <= 6);
        assert_eq!(layout.at_path(&path).unwrap().scroll.unwrap().offset, 447.0);
        let (_, next) = prepare(ui, &mut input);
        assert_eq!(next.at_path(&path).unwrap().scroll.unwrap().offset, 447.0);
    }

    let rows: Vec<String> = (0..1000).map(|row| format!("Order {row}")).collect();
    let mut generated = StackReadingConsumer::new();
    generated.set_rows(rows.clone());
    check(
        &mut generated,
        |ui| {
            assert!(ui.navigate_stack("navigation", StackNavigation::Push("details")));
            ui.invoke_prepend();
        },
        |ui| assert!(ui.navigate_stack("navigation", StackNavigation::Pop)),
    );
    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut interpreted = program.create("StackReadingConsumer")?;
    interpreted.set("rows", Value::StringList(rows))?;
    check(
        &mut interpreted,
        |ui| {
            assert!(
                ui.navigate_stack("navigation", StackNavigation::Push("details"))
                    .unwrap()
            );
            ui.invoke("prepend", &[]).unwrap();
        },
        |ui| {
            assert!(
                ui.navigate_stack("navigation", StackNavigation::Pop)
                    .unwrap()
            )
        },
    );
    Ok(())
}

#[test]
fn mobile_restoration_keeps_arguments_aligned_through_back_and_invalid_restores()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::StackNavigation;

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut interpreted = program.create("RestorationConsumer")?;
    let mut generated = RestorationConsumer::new();
    let path = ["home", "history", "details"].map(str::to_owned).to_vec();
    let expected = ["", "待发", "57"].map(str::to_owned).to_vec();
    for values in [expected.clone(), vec!["wrong".into()], vec![]] {
        generated.invoke_restore_entries(path.clone(), values.clone());
        interpreted.invoke(
            "restore-entries",
            &[Value::StringList(path.clone()), Value::StringList(values)],
        )?;
        assert_eq!(generated.get_route_arguments(), expected);
        assert_eq!(
            interpreted.get("route-arguments")?,
            Value::StringList(expected.clone())
        );
        assert_eq!(generated.get_current_id(), "57");
        assert_eq!(interpreted.get("current-id")?, Value::String("57".into()));
    }
    assert!(generated.navigate_stack("navigation", StackNavigation::Pop));
    assert!(interpreted.navigate_stack("navigation", StackNavigation::Pop)?);
    assert_eq!(generated.get_current_id(), "待发");
    assert_eq!(interpreted.get("current-id")?, Value::String("待发".into()));
    assert_eq!(generated.get_route_arguments(), ["", "待发"]);
    assert_eq!(
        interpreted.get("route-arguments")?,
        Value::StringList(generated.get_route_arguments())
    );
    Ok(())
}

#[test]
fn mobile_restoration_keeps_the_predecessor_of_the_same_detail_page()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::StackNavigation;

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut interpreted = program.create("RestorationConsumer")?;
    let mut generated = RestorationConsumer::new();
    for (route, previous) in [
        (vec!["home", "details"], "home"),
        (vec!["home", "history", "details"], "history"),
    ] {
        let path: Vec<String> = route.into_iter().map(str::to_owned).collect();
        let reset = StackNavigation::ResetTo(&path);
        assert!(interpreted.navigate_stack("navigation", reset)?);
        assert!(generated.navigate_stack("navigation", reset));
        assert_eq!(generated.get_route_path(), path);
        assert_eq!(interpreted.get("route-path")?, Value::StringList(path));

        let saved = state::save(&interpreted, &["route-path"])?;
        let mut restored = state::open(&program, "RestorationConsumer", Some(saved.as_bytes()))?;
        restored.invoke("restore-navigation", &[])?;
        let mut restored_aot = RestorationConsumer::new();
        restored_aot.set_route_path(generated.get_route_path());
        restored_aot.invoke_restore_navigation();
        assert!(restored.navigate_stack("navigation", StackNavigation::Pop)?);
        assert!(restored_aot.navigate_stack("navigation", StackNavigation::Pop));
        assert_eq!(restored.get("page")?, Value::String(previous.into()));
        assert_eq!(restored_aot.get_page(), previous);
        assert_eq!(
            restored.get("route-path")?,
            Value::StringList(restored_aot.get_route_path())
        );
    }
    for invalid in [vec!["home", "deleted"], vec!["details"], vec![]] {
        let stale: Vec<_> = invalid.into_iter().map(str::to_owned).collect();
        generated.set_route_path(stale.clone());
        interpreted.set("route-path", Value::StringList(stale))?;
        generated.invoke_restore_navigation();
        interpreted.invoke("restore-navigation", &[])?;
        assert_eq!(generated.get_route_path(), ["home", "history", "details"]);
        assert_eq!(
            interpreted.get("route-path")?,
            Value::StringList(generated.get_route_path())
        );
    }
    Ok(())
}

#[test]
fn mobile_saved_state_restores_typed_properties_and_a_route_before_presentation()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::Component;

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut source = program.create("RestorationConsumer")?;
    let mut aot_source = RestorationConsumer::new();
    let prepare = |ui: &mut dyn Component| {
        let scene = ui.render();
        assert!(ui.dispatch_at(&scene, &[0], "clicked"));
    };
    prepare(&mut source);
    prepare(&mut aot_source);
    let fields = [
        "draft",
        "save-count",
        "orders",
        "route-path",
        "route-arguments",
    ];
    let saved = state::save(&source, &fields)?;
    source.set("draft", Value::String("changed after capture".into()))?;
    source.edit_record_rows("orders", RecordRowEdit::Remove(0))?;

    let mut expected = RestorationConsumer::new();
    expected.set_draft(aot_source.get_draft());
    expected.set_save_count(aot_source.get_save_count());
    expected.set_orders(aot_source.get_orders());
    expected.set_route_path(aot_source.get_route_path());
    expected.set_route_arguments(aot_source.get_route_arguments());
    expected.invoke_restore_navigation();

    let mut restored = state::open(&program, "RestorationConsumer", Some(saved.as_bytes()))?;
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
    assert_eq!(stack.arguments(), expected_stack.arguments());
    assert_eq!(stack.arguments(), ["", "42"]);
    assert_eq!(stack.depth(), 2);
    assert_eq!(restored.get("page")?, Value::String("details".into()));

    assert!(state::save(&restored, &["transient-count"]).is_err());
    assert!(state::save(&restored, &["draft", "draft"]).is_err());
    let incorrect_type = saved.replace(
        r#""save-count":{"int":17}"#,
        r#""save-count":{"string":"17"}"#,
    );
    let unknown_property = saved.replace(r#""save-count":"#, r#""unknown-saved-property":"#);
    assert_ne!(incorrect_type, saved);
    assert_ne!(unknown_property, saved);
    let unknown_version = saved.replace(r#""version":2"#, r#""version":999"#);
    assert_ne!(unknown_version, saved);
    for incompatible in [
        &saved[..saved.len() - 1],
        unknown_version.as_str(),
        incorrect_type.as_str(),
        unknown_property.as_str(),
    ] {
        assert!(
            state::open(
                &program,
                "RestorationConsumer",
                Some(incompatible.as_bytes())
            )
            .is_err()
        );
    }
    assert!(state::open(&program, "BackConsumer", Some(saved.as_bytes())).is_err());

    for ui in [&mut restored as &mut dyn Component, &mut expected] {
        let scene = ui.render();
        let clear = scene
            .children
            .iter()
            .position(|node| node.element_id() == Some("clear-draft"))
            .ok_or("missing clear draft button")?;
        assert!(ui.dispatch_at(&scene, &[clear], "clicked"));
    }
    assert!(expected.get_draft().is_empty());
    assert_eq!(expected.get_save_count(), 18);
    assert_eq!(expected.get_orders().len(), 0);
    assert_eq!(expected.get_route_path(), vec!["home".to_owned()]);
    assert_eq!(expected.get_transient_count(), 1);
    let cleared = state::save(&restored, &fields)?;
    let restored_clear = state::open(&program, "RestorationConsumer", Some(cleared.as_bytes()))?;
    restored_clear.invoke("restore-navigation", &[])?;
    assert_eq!(
        restored_clear.get("draft")?,
        Value::String(expected.get_draft())
    );
    assert_eq!(
        restored_clear.get("save-count")?,
        Value::Int(expected.get_save_count())
    );
    assert_eq!(restored_clear.record_model("orders")?.model().len(), 0);
    assert_eq!(restored_clear.get("page")?, Value::String("home".into()));
    assert_eq!(restored_clear.get("transient-count")?, Value::Int(0));

    let mut aot_link = RestorationConsumer::new();
    prepare(&mut aot_link);
    aot_link.invoke_open_home_from_link();
    let interp_link = state::open(&program, "RestorationConsumer", Some(saved.as_bytes()))?;
    interp_link.invoke("restore-navigation", &[])?;
    interp_link.invoke("open-home-from-link", &[])?;
    assert_eq!(aot_link.get_link_result(), "Link saw draft: [草稿🚀]");
    assert_eq!(
        interp_link.get("link-result")?,
        Value::String(aot_link.get_link_result())
    );
    assert_eq!(interp_link.get("page")?, Value::String(aot_link.get_page()));
    assert_eq!(aot_link.get_page(), "home");
    assert_eq!(interp_link.record_model("orders")?.model().len(), 1);

    let defaults = state::open(&program, "RestorationConsumer", None)?;
    assert_eq!(defaults.get("draft")?, Value::String(String::new()));
    assert_eq!(defaults.get("page")?, Value::String("home".into()));
    Ok(())
}

#[test]
fn mobile_workspace_instances_keep_separate_drafts_and_counts()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::Component;

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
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
    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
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

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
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
    let badge_position = |layout: &xrack_layout::LayoutNode| {
        let badge = layout.children[5].bounds;
        (badge.x as u32, badge.y as u32)
    };
    for view in &mut views {
        view.set_appearance(light)?;
        let before = view.snapshot()?;
        assert_eq!(&before.rgba[..4], &[0xf3, 0xf6, 0xfb, 0xff]);
        let (x, y) = badge_position(&before.layout);
        assert_eq!(before.pixel(x + 4, y + 20), Some([0xdb, 0xea, 0xfe, 0xff]));
        let inherited = before.layout.children[0].children[0].bounds;
        let explicit = before.layout.children[1].children[0].bounds;
        view.set_appearance(dark_rtl)?;
        let after = view.snapshot()?;
        assert_eq!(&after.rgba[..4], &[0x18, 0x20, 0x2b, 0xff]);
        let (x, y) = badge_position(&after.layout);
        assert_eq!(after.pixel(x + 4, y + 20), Some([0x21, 0x3e, 0x5b, 0xff]));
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
    assert_eq!(
        generated.get_system_direction(),
        LayoutDirection::RightToLeft
    );
    assert_eq!(
        interpreted.get("system-direction")?,
        Value::LayoutDirection(LayoutDirection::RightToLeft)
    );
    generated.set_fixed_light(true);
    generated.set_expanded(true);
    interpreted.set("fixed-light", Value::Bool(true))?;
    interpreted.set("expanded", Value::Bool(true))?;
    for view in &mut views {
        let animated = view.snapshot()?;
        assert_eq!(&animated.rgba[..4], &[0xf3, 0xf6, 0xfb, 0xff]);
        let (x, y) = badge_position(&animated.layout);
        assert_eq!(
            animated.pixel(x + 4, y + 20),
            Some([0x21, 0x3e, 0x5b, 0xff])
        );
        assert!(animated.layout.children[2].bounds.width < 240.0);
        assert_eq!(
            view.next_display_frame_delay(),
            Some(std::time::Duration::ZERO)
        );
        assert!(
            view.next_frame_delay()
                .is_some_and(|delay| delay.as_millis() >= 16)
        );
        view.set_appearance(EmbeddedAppearance {
            reduce_motion: true,
            increased_contrast: true,
            ..dark_rtl
        })?;
        let final_frame = view.snapshot()?;
        assert_eq!(final_frame.layout.children[2].bounds.width, 240.0);
        let (x, y) = badge_position(&final_frame.layout);
        assert_eq!(final_frame.pixel(x + 1, y + 28), Some([0xff; 4]));
        assert_eq!(view.next_display_frame_delay(), None);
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
    let program = load_mlir_file("tests/mobile/assets/xrack/ui.mlir")?;
    let interpreted =
        state::open_with_locale(&program, "LocalizedConsumer", None, context.clone())?;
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

#[test]
fn orientation_consumer_keeps_state_and_edge_anchors_after_rotation()
-> Result<(), Box<dyn std::error::Error>> {
    let interpreted =
        load_mlir_file("tests/mobile/assets/consumer.mlir")?.create("OrientationConsumer")?;
    let generated = OrientationConsumer::new();
    let weak = generated.as_weak();
    let mut views = [
        offscreen_view(generated, [360, 720], 1.0)?,
        offscreen_view(interpreted.clone(), [360, 720], 1.0)?,
    ];
    for (expected, size) in [(1, [360, 720]), (2, [720, 360]), (3, [360, 720])] {
        for view in &mut views {
            view.resize(size, 1.0)?;
            let snapshot = view.snapshot()?;
            assert_eq!([snapshot.width, snapshot.height], size);
            let [width, height] = size.map(|dimension| dimension as f32);
            let point = EmbeddedPoint {
                x: width - 80.0,
                y: height - 37.0,
            };
            view.pointer(EmbeddedPointer::Down(point));
            view.pointer(EmbeddedPointer::Up(point));
        }
        assert_eq!(
            weak.upgrade()
                .ok_or("missing orientation component")?
                .get_presses(),
            expected
        );
        assert_eq!(interpreted.get("presses")?, Value::Int(expected));
    }
    Ok(())
}

#[test]
fn embedded_memory_trim_rebuilds_pixels_without_replacing_the_editor()
-> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut views = [
        offscreen_view(Consumer::new(), [360, 300], 1.0)?,
        offscreen_view(program.create("Consumer")?, [360, 300], 1.0)?,
    ];
    for view in &mut views {
        let point = EmbeddedPoint { x: 100.0, y: 252.0 };
        view.pointer(EmbeddedPointer::Down(point));
        view.pointer(EmbeddedPointer::Up(point));
        view.snapshot()?;
        let editor = view.editor().ok_or("missing focused editor")?;
        assert!(view.native_text_edit(EmbeddedTextEdit {
            session: editor.session,
            expected: &editor.text,
            text: "Prepared 🚀",
            selection: [11, 11],
            marked: None,
        }));
        view.snapshot()?;
        let before = view.snapshot()?;
        view.trim_render_caches();
        view.trim_render_caches();
        view.snapshot()?;
        let after = view.snapshot()?;
        let changed = before
            .rgba
            .chunks_exact(4)
            .zip(after.rgba.chunks_exact(4))
            .enumerate()
            .filter(|(_, (left, right))| left != right)
            .map(|(index, _)| (index % 360, index / 360))
            .collect::<Vec<_>>();
        assert!(
            changed.is_empty(),
            "{} pixels changed, first positions: {:?}",
            changed.len(),
            &changed[..changed.len().min(8)]
        );
        let restored = view.editor().ok_or("missing editor after trim")?;
        assert_eq!(restored.session, editor.session);
        assert_eq!(
            (restored.text.as_str(), restored.selection),
            ("Prepared 🚀", [11, 11])
        );
    }
    Ok(())
}

#[test]
fn embedded_memory_trim_releases_image_textures_until_the_next_draw()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Component, Image, Length, LoadedImage, Node};

    struct ImageFixture(Node);

    impl Component for ImageFixture {
        fn render(&self) -> Node {
            self.0.clone()
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let color = [20, 50, 80, 255];
    let rgba = [color.repeat(64 * 64), [120, 80, 20, 255].repeat(64 * 64)].concat();
    let pixels = LoadedImage::from_rgba8([64, 128], rgba).ok_or("invalid RGBA test image")?;
    let mut image = Node::new("Image", None);
    image
        .properties
        .insert("source", Image::Loaded(pixels).into());
    image.properties.insert("width", Length(32.0).into());
    image.properties.insert("height", Length(32.0).into());
    let mut scene = Node::new("Window", None);
    scene.children.push(image);
    let mut view = offscreen_view(ImageFixture(scene), [64, 64], 1.0)?;
    let before = view.snapshot()?;
    assert_eq!(before.pixel(12, 12), Some(color));
    let snapshot_with_uploads = |view: &mut EmbeddedView| {
        let mut snapshot = None;
        let profile = xrack_runtime::update_profile::measure(|| {
            snapshot = Some(view.snapshot());
        })
        .ok_or("missing image upload counters")?;
        Ok::<_, Box<dyn std::error::Error>>((
            snapshot.ok_or("missing image snapshot")??,
            profile.texture_upload_bytes,
        ))
    };
    let (_, warm_uploads) = snapshot_with_uploads(&mut view)?;
    assert_eq!(warm_uploads, 0);
    view.trim_render_caches();
    let (rebuilt, cold_uploads) = snapshot_with_uploads(&mut view)?;
    assert!(
        cold_uploads >= 64 * 128 * 4,
        "restored image uploaded {cold_uploads} bytes"
    );
    assert_eq!(rebuilt.rgba, before.rgba);
    Ok(())
}

#[test]
fn paused_embedded_frame_clock_keeps_the_running_animation_after_a_long_gap()
-> Result<(), Box<dyn std::error::Error>> {
    use consumer_aot::FramePacingConsumer;
    use std::time::Duration;
    use xrack_runtime::Node;

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut views = [
        offscreen_view(FramePacingConsumer::new(), [360, 240], 1.0)?,
        offscreen_view(program.create("FramePacingConsumer")?, [360, 240], 1.0)?,
    ];
    let sampling = |scene: &Node| {
        scene
            .children
            .iter()
            .any(|node| node.text("text") == Some("Sampling frames"))
    };
    for view in &mut views {
        let point = EmbeddedPoint { x: 62.0, y: 43.0 };
        view.pointer(EmbeddedPointer::Down(point));
        view.pointer(EmbeddedPointer::Up(point));
        view.snapshot()?;
        let (frame, _, _) = view.frame_context().ok_or("missing initial frame")?;
        assert!(sampling(frame.scene()));
        view.pause_frame_animations();
    }
    // This is longer than the sample's one second of active animation time.
    std::thread::sleep(Duration::from_millis(1100));
    for view in &mut views {
        view.snapshot()?;
        let (frame, _, _) = view.frame_context().ok_or("missing resumed frame")?;
        assert!(sampling(frame.scene()));
        assert_eq!(view.next_display_frame_delay(), Some(Duration::ZERO));
        assert!(
            view.next_display_frame_delay_at_rate(1)
                .is_some_and(|delay| delay > Duration::ZERO && delay <= Duration::from_secs(1))
        );
    }
    Ok(())
}

#[test]
fn queued_touch_samples_use_gesture_time_for_scroll_and_parent_fling()
-> Result<(), Box<dyn std::error::Error>> {
    use EmbeddedTouchPhase::{Begin, End, Move};
    use consumer_aot::FramePacingConsumer;
    use std::time::{Duration, Instant};

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    // Deliver every sample back to back. A slow drag, a flick and a pause before
    // release cover the same distance but only the flick should keep moving.
    for (step, pause, flick) in [(1000, 0, false), (16, 0, true), (16, 150, false)] {
        for mut view in [
            offscreen_view(FramePacingConsumer::new(), [360, 400], 1.0)?,
            offscreen_view(program.create("FramePacingConsumer")?, [360, 400], 1.0)?,
        ] {
            view.snapshot()?;
            let point = |y| EmbeddedPoint { x: 150.0, y };
            let start = Instant::now() - Duration::from_secs(6);
            let at = |ms| start + Duration::from_millis(ms);
            // Moving down from the top hands the excess to the parent.
            view.touch_at(1, Begin, point(175.0), start);
            view.set_host_scroll_axes(1, [false, true]);
            view.touch_at(1, Move, point(195.0), at(step));
            view.touch_at(1, Move, point(207.0), at(2 * step));
            let end = at(2 * step + pause);
            let [vx, vy] = view.host_scroll_fling_at(1, end);
            assert_eq!(vx, 0.0);
            assert_eq!(
                vy < -500.0,
                flick,
                "parent velocity {vy}, step {step}, pause {pause}"
            );
            if pause > 0 {
                assert_eq!(vy, 0.0);
            }
            view.touch_at(1, End, point(207.0), end);

            // Reverse direction inside the child. No animation frame or sleep
            // intervenes between down and up, even for the two-second drag.
            // An input backlog can exceed the 250 ms animation suspension cutoff.
            let start = Instant::now() - Duration::from_millis(2 * step + pause + 600);
            let at = |ms| start + Duration::from_millis(ms);
            view.touch_at(2, Begin, point(235.0), start);
            view.touch_at(2, Move, point(215.0), at(step));
            view.touch_at(2, Move, point(203.0), at(2 * step));
            let dispatch = Instant::now();
            view.touch_at(2, End, point(203.0), at(2 * step + pause));
            let (_, input, _) = view.frame_context().ok_or("missing scroll frame")?;
            assert_eq!(
                input.scroll_motion_active(),
                flick,
                "step {step}, pause {pause}"
            );
            if flick {
                assert!(
                    input
                        .scroll_motion_deadline()
                        .is_some_and(|time| time >= dispatch)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn mobile_scroll_requests_the_next_display_frame_and_stops_when_hidden()
-> Result<(), Box<dyn std::error::Error>> {
    use consumer_aot::FramePacingConsumer;
    use std::time::Duration;

    let program = load_mlir_file("tests/mobile/assets/consumer.mlir")?;
    let mut views = [
        offscreen_view(FramePacingConsumer::new(), [360, 400], 1.0)?,
        offscreen_view(program.create("FramePacingConsumer")?, [360, 400], 1.0)?,
    ];
    for view in &mut views {
        view.set_display_synchronized_scroll(true);
        let points = [
            (
                EmbeddedTouchPhase::Begin,
                EmbeddedPoint { x: 150.0, y: 260.0 },
            ),
            (
                EmbeddedTouchPhase::Move,
                EmbeddedPoint { x: 150.0, y: 201.0 },
            ),
            (
                EmbeddedTouchPhase::Move,
                EmbeddedPoint { x: 150.0, y: 169.0 },
            ),
            (
                EmbeddedTouchPhase::End,
                EmbeddedPoint { x: 150.0, y: 169.0 },
            ),
        ];
        for (phase, point) in points {
            view.touch(1, phase, point);
            if phase != EmbeddedTouchPhase::End {
                std::thread::sleep(Duration::from_millis(12));
            }
        }
        view.snapshot()?;
        assert_eq!(view.next_display_frame_delay(), Some(Duration::ZERO));
        let (frame, input, _) = view.frame_context().ok_or("missing moving frame")?;
        let path = frame
            .scene()
            .children
            .iter()
            .position(|node| node.element_id() == Some("scroll"))
            .ok_or("missing flick fixture")?;
        let offset = *input
            .scroll_offsets()
            .get(&[path][..])
            .ok_or("missing scroll offset")?;
        assert!(offset > 0.0 && input.scroll_motion_active());

        view.pause_frame_animations();
        view.snapshot()?;
        let (_, input, _) = view.frame_context().ok_or("missing suspended frame")?;
        assert_eq!(input.scroll_offsets()[&[path][..]], offset);
        assert!(!input.scroll_motion_active());
        assert_eq!(view.next_display_frame_delay(), None);
    }
    Ok(())
}
