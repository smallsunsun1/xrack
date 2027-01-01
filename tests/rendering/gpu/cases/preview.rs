use crate::*;

#[test]
fn refresh_indicator_animates_in_both_backends_and_respects_reduced_motion() {
    use std::time::Duration;

    let mut renderer = test_renderer().unwrap();
    let mut aot = list_ui::RefreshDemo::new();
    aot.invoke_refresh();
    let interpreted = interpret_example("examples/list/list.xr")
        .create("RefreshDemo")
        .unwrap();
    interpreted.invoke("refresh", &[]).unwrap();

    let scene = aot.render_shared();
    let mut input = Interaction::default();
    let first = renderer
        .snapshot_at(&scene, 390, 540, 1.0, &input, Duration::ZERO)
        .unwrap();
    let next = renderer
        .snapshot_at(&scene, 390, 540, 1.0, &input, Duration::from_millis(600))
        .unwrap();
    assert_ne!(first.rgba, next.rgba);
    let other = renderer
        .snapshot_at(
            &interpreted.render(),
            390,
            540,
            1.0,
            &input,
            Duration::from_millis(600),
        )
        .unwrap();
    assert_same_pixels(&next, &other);

    input.set_reduce_motion(true);
    let still = renderer
        .snapshot_at(&scene, 390, 540, 1.0, &input, Duration::from_millis(600))
        .unwrap();
    assert_same_pixels(&still, &first);
}

#[test]
fn rgba8_rounding_budget_keeps_isolated_and_systematic_errors_bounded() {
    let expected = [0; 32];
    let mut edge = expected;
    edge[2] = 2;
    assert_composite(true, &edge, &expected, 1, "isolated rounding");
    let rejected = |software, actual: &[u8]| {
        std::panic::catch_unwind(|| assert_composite(software, actual, &expected, 1, "test"))
            .is_err()
    };
    assert!(rejected(false, &edge));
    edge[2] = 3;
    assert!(rejected(true, &edge));
    assert!(rejected(true, &[2; 32]));
    assert_composite_stages(true, &edge, &expected, 1, 2, "overlapping layers");
    assert!(
        std::panic::catch_unwind(|| {
            assert_composite_stages(true, &[2; 32], &expected, 1, 2, "uniform shift");
        })
        .is_err()
    );
}

#[test]
fn custom_range_handle_follows_the_same_rendered_preview_in_both_backends() {
    use xrack_runtime::Component;

    let mut renderer = test_renderer().unwrap();
    let size = Size::new(440.0, 300.0);
    let mut aot = slots_ui::RangeHandleDemo::new();
    let interpreter = interpret_example("examples/slots/slots.xr")
        .create("RangeHandleDemo")
        .unwrap();
    fn drag(renderer: &mut Renderer, ui: &impl Component, size: Size) -> (Interaction, f32) {
        let mut input = Interaction::default();
        let (scene, layout) = renderer.prepare_scene(ui, ui.render_shared(), size, &input);
        let track = SliderGeometry::for_node(
            layout.at_path(&[0, 1]).unwrap().bounds,
            scene.find("band").unwrap(),
        );
        input.pointer_move(&scene, &layout, track.position(0.2));
        input.pointer_press_in_scene(&scene, &layout);
        assert!(input.slider_press(&scene, &layout).is_none());
        let next = track.position(0.48);
        input.pointer_move(&scene, &layout, next);
        assert!(input.slider_drag(&scene, &layout).is_none());
        (input, next.x)
    }
    let (base, original) =
        renderer.prepare_scene(&aot, aot.render_shared(), size, &Interaction::default());
    let original = original.at_path(&[0, 1, 0]).unwrap().bounds;
    assert_eq!(
        base.at_path(&[0, 0]).unwrap().text("text"),
        Some("Budget: 20 – 80")
    );
    let (mut input, expected) = drag(&mut renderer, &aot, size);
    let (mut interpreted_input, _) = drag(&mut renderer, &interpreter, size);

    let (scene, layout) = renderer.prepare_scene(&aot, aot.render_shared(), size, &input);
    assert_eq!(
        scene.at_path(&[0, 0]).unwrap().text("text"),
        Some("Budget: 20 – 80")
    );
    let moved = layout.at_path(&[0, 1, 0]).unwrap().bounds;
    assert!((moved.x + moved.width * 0.5 - expected).abs() < 0.01);
    assert!(moved.x > original.x);
    let painted = renderer
        .snapshot_prepared(&scene, layout, 440, 300, 1.0, &input)
        .unwrap();
    let (scene, layout) = renderer.prepare_scene(
        &interpreter,
        interpreter.render_shared(),
        size,
        &interpreted_input,
    );
    let interpreted = renderer
        .snapshot_prepared(&scene, layout, 440, 300, 1.0, &interpreted_input)
        .unwrap();
    assert_same_pixels(&interpreted, &painted);

    let center = |rect: xrack_layout::Rect| {
        painted.pixel(
            (rect.x + rect.width * 0.5) as u32,
            (rect.y + rect.height * 0.5) as u32,
        )
    };
    let custom = Some([0x27, 0x7f, 0x93, 0xff]);
    assert_eq!(center(moved), custom);
    let old_edge = Point {
        x: original.x + 6.0,
        y: original.y + original.height * 0.5,
    };
    assert!(!moved.contains(old_edge));
    assert_ne!(painted.pixel(old_edge.x as u32, old_edge.y as u32), custom);
    assert!((aot.get_preview_lower() - 0.48).abs() < 1e-6);
    assert_eq!(aot.get_low(), 20.0);
    assert!(input.cancel_slider_preview());
    assert_eq!(aot.get_preview_lower(), 0.2);
    assert!(interpreted_input.cancel_slider_preview());
    assert_eq!(interpreter.get("preview-lower"), Ok(0.2_f64.into()));
    aot.set_rtl(true);
    interpreter.set("rtl", true.into()).unwrap();
    let mut observers = xrack_layout::LayoutObservers::default();
    let (scene, layout) = renderer.prepare_scene(&aot, aot.render_shared(), size, &input);
    observers.sync(&scene, &layout);
    assert_eq!(aot.get_horizontal_visual(), 0.8);
    assert!((aot.get_vertical_visual() - 0.3).abs() < 1e-6);
    let (scene, layout) = renderer.prepare_scene(
        &interpreter,
        interpreter.render_shared(),
        size,
        &interpreted_input,
    );
    observers.sync(&scene, &layout);
    assert_eq!(interpreter.get("horizontal-visual"), Ok(0.8_f64.into()));
}

#[test]
fn swipe_handler_moves_the_card_during_preview_and_commits_on_release() {
    use layout_ui::SwipeGestureDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;
    use xrack_runtime::{Component, Length};

    let mut renderer = test_renderer().unwrap();
    let viewport = Size::new(360.0, 280.0);
    let mut ui = UiDriver::new(
        SwipeGestureDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        viewport,
    );
    let before = renderer
        .snapshot(ui.scene(), 360, 280, 1.0, ui.input())
        .unwrap();
    let layout = xrack_layout::layout(ui.scene(), viewport, &mut renderer.text);
    let mut input = Interaction::default();
    let now = Instant::now();
    let start = Point { x: 120.0, y: 105.0 };
    let end = Point { x: 180.0, y: 105.0 };
    assert!(input.begin_scroll_gesture(
        ui.scene(),
        &layout,
        start,
        now,
        ScrollGestureKind::MouseControl
    ));
    input.move_scroll_gesture(ui.scene(), &layout, end, now + Duration::from_millis(10));
    ui.update(|component| {
        let scene = component.render_shared();
        for event in input.take_swipe_events() {
            event.apply(component, &scene);
        }
    });
    assert!(ui.component().get_swiping());
    assert_eq!(ui.component().get_shift(), Length(0.0));
    let preview = renderer
        .snapshot(ui.scene(), 360, 280, 1.0, ui.input())
        .unwrap();
    assert_eq!(before.pixel(240, 105), Some([0x25, 0x33, 0x4c, 0xff]));
    assert_eq!(preview.pixel(240, 105), Some([0x77, 0xd6, 0xb3, 0xff]));
    let outcome =
        input.end_scroll_gesture(ui.scene(), &layout, end, now + Duration::from_millis(20));
    assert!(!outcome.tap);
    ui.update(|component| {
        let scene = component.render_shared();
        for event in input.take_swipe_events() {
            event.apply(component, &scene);
        }
    });
    assert!(!ui.component().get_swiping());
    assert_eq!(ui.component().get_shift(), Length(60.0));
    assert_eq!(ui.component().get_swipes(), 1);
    let after = renderer
        .snapshot(ui.scene(), 360, 280, 1.0, ui.input())
        .unwrap();
    assert_eq!(preview.pixel(240, 105), after.pixel(240, 105));

    assert!(input.begin_scroll_gesture(
        ui.scene(),
        &layout,
        start,
        now,
        ScrollGestureKind::MouseControl
    ));
    input.move_scroll_gesture(ui.scene(), &layout, end, now + Duration::from_millis(10));
    ui.update(|component| {
        let scene = component.render_shared();
        for event in input.take_swipe_events() {
            event.apply(component, &scene);
        }
        component.invoke_cancel_swipe();
        input.reconcile_swipe(&scene, &layout);
        for event in input.take_swipe_events() {
            event.apply(component, &scene);
        }
    });
    assert!(!ui.component().get_swiping());
    assert_eq!(ui.component().get_cancellations(), 1);
    assert_eq!(ui.component().get_shift(), Length(60.0));
}

#[test]
fn preview_window_commands_update_bindings_and_restore_a_minimized_window() {
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{Component, WindowCommand, WindowLifecycle, WindowMetric, WindowStatus};

    #[derive(Clone, Default)]
    struct WindowProbe(std::rc::Rc<WindowLifecycle>);

    impl Component for WindowProbe {
        xrack_runtime::component_capabilities!(WindowController);

        fn render(&self) -> Node {
            let mut window = Node::new("Window", None);
            window.write_input("width", Length(160.0));
            window.write_input("height", Length(100.0));
            window
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }
    impl xrack_runtime::capabilities::WindowController for WindowProbe {
        fn take_window_commands(&mut self) -> Vec<WindowCommand> {
            self.0.take_commands()
        }
        fn publish_window_status(&self, status: WindowStatus) {
            self.0.publish(status);
        }
    }

    let mut renderer = test_renderer().unwrap();
    let ui = WindowProbe::default();
    let mut preview = PreviewScene::new(Box::new(ui.clone()));
    assert!(ui.0.get(WindowMetric::MinimizedKnown));
    ui.0.request(WindowCommand::Maximize);
    preview.render_animated(&mut renderer).unwrap();
    assert!(ui.0.get(WindowMetric::Maximized));
    preview.set_window_active(false);
    assert!(!ui.0.get(WindowMetric::Active));
    assert!(ui.0.get(WindowMetric::Maximized));
    preview.set_window_active(true);
    ui.0.request(WindowCommand::Minimize);
    preview.render_animated(&mut renderer).unwrap();
    assert!(ui.0.get(WindowMetric::Minimized));
    assert!(!ui.0.get(WindowMetric::Active));
    preview.request_window_restore();
    preview.render_animated(&mut renderer).unwrap();
    assert!(!ui.0.get(WindowMetric::Minimized));
    assert!(!ui.0.get(WindowMetric::Maximized));
    assert!(ui.0.get(WindowMetric::Active));
    ui.0.request(WindowCommand::Maximize);
    ui.0.request(WindowCommand::Restore);
    preview.render_animated(&mut renderer).unwrap();
    assert!(!ui.0.get(WindowMetric::Maximized));
}

#[test]
fn preview_retries_cancelled_visible_rows_when_the_base_scene_is_clean() {
    use std::{cell::Cell, rc::Rc};
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{
        Component, Length, ListMetrics, ListRowRenderer, Node, Repeater, VecModel,
    };

    struct ListUi(Rc<Node>);

    impl Component for ListUi {
        fn render(&self) -> Node {
            self.0.as_ref().clone()
        }

        fn render_shared(&self) -> Rc<Node> {
            self.0.clone()
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let mut renderer = test_renderer().unwrap();
    let rows = VecModel::from(vec!["first".to_owned(), "second".to_owned()]);
    let repeater = Repeater::<_, ()>::default();
    let pending = Cell::new(true);
    let mut list = Node::new("ListView", None);
    list.list_view_mut().metrics = Some(ListMetrics {
        row_count: 2,
        first_row: 0,
    });
    list.write_input("width", Length(160.0));
    list.write_input("height", Length(60.0));
    list.write_input("row-height", Length(24.0));
    list.set_list_row_renderer(ListRowRenderer::new(move |range| {
        repeater.render_range(
            || rows.clone(),
            range,
            |_, item, _| {
                let text = item();
                if text == "second" && pending.replace(false) {
                    assert!(rows.set_row(0, "updated".into()));
                }
                let mut label = Node::new("Text", None);
                label.write_input("text", text);
                label
            },
        )
    }));
    let mut window = Node::new("Window", None);
    window.write_input("width", Length(160.0));
    window.write_input("height", Length(60.0));
    window.push_child(list);
    let mut preview = PreviewScene::new(Box::new(ListUi(Rc::new(window))));
    preview.render_animated(&mut renderer).unwrap();
    let (scene, layout, _) = preview.inspect_frame().unwrap();
    let rows = &scene.children[0].children;
    assert!(!layout.has_missing_list_rows());
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].children[0].text("text"), Some("updated"));
    assert_eq!(rows[1].children[0].text("text"), Some("second"));
}

#[test]
fn preview_renders_at_display_density_and_keeps_logical_hit_testing() {
    use xrack_renderer_wgpu::preview::PreviewScene;

    let mut renderer = test_renderer().unwrap();
    let ui = Counter::new();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    let pixel_size = |png: &[u8]| {
        assert_eq!(&png[12..16], b"IHDR");
        [
            u32::from_be_bytes(png[16..20].try_into().unwrap()),
            u32::from_be_bytes(png[20..24].try_into().unwrap()),
        ]
    };
    assert_eq!(
        pixel_size(preview.render_scaled(&mut renderer, 2.0).unwrap()),
        [640, 360]
    );
    assert_eq!(preview.logical_size(), [320, 180]);
    let layout = renderer.layout(&ui.render(), Size::new(320.0, 180.0));
    let button = layout.children[0].children[2].bounds;
    preview.click(Point {
        x: button.x + button.width * 0.5,
        y: button.y + button.height * 0.5,
    });
    assert_eq!(ui.get_count(), 1);
    assert_eq!(
        pixel_size(preview.render_scaled(&mut renderer, 1.5).unwrap()),
        [480, 270]
    );
    assert_eq!(preview.logical_size(), [320, 180]);
}

#[test]
fn preview_keyboard_capture_and_clipboard_results_share_the_focused_editor() {
    use layout_ui::ScopedKeysDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{KeyEvent, KeyModifiers};

    let mut renderer = test_renderer().unwrap();
    let ui = ScopedKeysDemo::new();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(Point { x: 350.0, y: 190.0 });
    preview.render_animated(&mut renderer).unwrap();

    let key = |key: &str, text: &str| KeyEvent {
        key: key.into(),
        text: text.into(),
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &key("x", "x"), true));
    assert!(preview.keyboard(&mut renderer, &key("x", ""), false));
    assert_eq!(ui.get_accepted_releases(), 1);
    assert_eq!(ui.get_text(), "");
    assert!(preview.keyboard(&mut renderer, &key("a", "a"), true));
    assert_eq!(ui.get_text(), "a");
    preview.render_animated(&mut renderer).unwrap();

    let command = |name| KeyEvent {
        modifiers: KeyModifiers {
            control: true,
            primary: true,
            ..Default::default()
        },
        ..key(name, "")
    };
    assert!(preview.keyboard(&mut renderer, &command("a"), true));
    assert!(preview.keyboard(&mut renderer, &command("x"), true));
    let cut = preview.take_clipboard_request().unwrap();
    assert_eq!(cut.text.as_deref(), Some("a"));
    assert!(!preview.finish_clipboard(cut.id + 1, true, ""));
    assert_eq!(ui.get_text(), "a");
    assert!(preview.finish_clipboard(cut.id, true, ""));
    assert_eq!(ui.get_text(), "");
    preview.render_animated(&mut renderer).unwrap();

    assert!(preview.keyboard(&mut renderer, &command("v"), true));
    let paste = preview.take_clipboard_request().unwrap();
    assert!(paste.text.is_none());
    assert!(preview.finish_clipboard(paste.id, true, "剪贴板"));
    assert_eq!(ui.get_text(), "剪贴板");
}

#[test]
fn preview_native_close_guard_waits_for_the_current_dialog_result() {
    use form_ui::CloseGuardDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{NativeDialogOptions, NativeDialogResult, StandardButtonKind};

    let mut renderer = test_renderer().unwrap();
    let mut ui = CloseGuardDemo::new();
    ui.set_dirty(true);
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();

    assert!(ui.dispatch("close-window", "clicked"));
    preview.render_animated(&mut renderer).unwrap();
    assert!(!preview.window_closed());
    let first = preview.begin_native_dialog().unwrap();
    assert!(matches!(
        first.options.as_ref(),
        NativeDialogOptions::Message(_)
    ));
    assert!(preview.begin_native_dialog().is_none());
    assert!(preview.finish_native_dialog(
        first.id,
        NativeDialogResult::Button(StandardButtonKind::Cancel)
    ));
    preview.render_animated(&mut renderer).unwrap();
    assert!(!preview.window_closed() && ui.get_dirty());

    assert!(ui.dispatch("close-window", "clicked"));
    preview.render_animated(&mut renderer).unwrap();
    let current = preview.begin_native_dialog().unwrap();
    assert_ne!(first.id, current.id);
    assert!(
        !preview.finish_native_dialog(first.id, NativeDialogResult::Button(StandardButtonKind::Ok))
    );
    assert!(preview.finish_native_dialog(
        current.id,
        NativeDialogResult::Button(StandardButtonKind::Ok)
    ));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.window_closed() && !ui.get_dirty());
}

#[test]
fn preview_calendar_keyboard_commits_only_the_accepted_popup_draft() {
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{Date, KeyEvent};

    let mut renderer = test_renderer().unwrap();
    let mut ui = CalendarDemo::new();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    let send = |preview: &mut PreviewScene, renderer: &mut Renderer, name: &str, pressed| {
        let event = KeyEvent {
            key: name.into(),
            ..Default::default()
        };
        assert!(preview.keyboard(renderer, &event, pressed));
        preview.render_animated(renderer).unwrap();
    };

    ui.set_picker_open(true);
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.control_navigation_enabled());
    send(&mut preview, &mut renderer, "ArrowRight", true);
    assert_eq!(ui.get_selected(), Date::new(2024, 2, 28).unwrap());
    send(&mut preview, &mut renderer, "Escape", true);
    assert_eq!(ui.get_cancels(), 1);
    assert_eq!(ui.get_selected(), Date::new(2024, 2, 28).unwrap());

    ui.set_picker_open(true);
    preview.render_animated(&mut renderer).unwrap();
    send(&mut preview, &mut renderer, "ArrowRight", true);
    tab_to_picker_button(&mut preview, &mut renderer, "picker", DialogRole::Accept);
    send(&mut preview, &mut renderer, "Enter", true);
    assert_eq!(ui.get_accepts(), 0);
    send(&mut preview, &mut renderer, "Enter", false);
    assert_eq!(ui.get_accepts(), 1);
    assert_eq!(ui.get_selected(), Date::new(2024, 2, 29).unwrap());

    ui.set_picker_open(true);
    preview.render_animated(&mut renderer).unwrap();
    send(&mut preview, &mut renderer, "ArrowRight", true);
    tab_to_picker_button(&mut preview, &mut renderer, "picker", DialogRole::Reject);
    send(&mut preview, &mut renderer, "Enter", true);
    assert_eq!(ui.get_cancels(), 1);
    send(&mut preview, &mut renderer, "Enter", false);
    assert_eq!(ui.get_cancels(), 2);
    assert_eq!(ui.get_accepts(), 1);
    assert_eq!(ui.get_selected(), Date::new(2024, 2, 29).unwrap());
}

#[test]
fn preview_color_hex_blocks_confirmation_until_the_draft_is_valid() {
    use xrack_layout::EditAction;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::KeyEvent;

    let mut renderer = test_renderer().unwrap();
    let mut ui = ColorDemo::new();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    ui.set_picker_open(true);
    preview.render_animated(&mut renderer).unwrap();
    preview.edit(EditAction::SelectAll);
    preview.edit(EditAction::Insert("#12"));
    preview.render_animated(&mut renderer).unwrap();

    let enter = KeyEvent {
        key: "Enter".into(),
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &enter, true));
    preview.render_animated(&mut renderer).unwrap();
    assert!(ui.get_picker_open());
    assert_eq!(ui.get_accepts(), 0);
    assert_eq!(ui.get_selected(), Color(0x4080c080));

    preview.edit(EditAction::SelectAll);
    preview.edit(EditAction::Insert("#12AB349A"));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.keyboard(&mut renderer, &enter, true));
    assert!(!ui.get_picker_open());
    assert_eq!(ui.get_accepts(), 1);
    assert_eq!(ui.get_selected(), Color(0x12ab349a));
}

#[test]
fn preview_double_press_selects_a_word_and_drag_extends_to_whole_words() {
    use form_ui::EditorSelectionDemo;
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{KeyEvent, KeyModifiers, PointerButton, PointerEvent};

    let mut renderer = test_renderer().unwrap();
    let mut ui = EditorSelectionDemo::new();
    ui.set_document("alpha beta gamma".into());
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    let bounds = preview
        .inspect_frame()
        .unwrap()
        .1
        .at_path(&[0, 0])
        .unwrap()
        .bounds;
    preview.click(Point {
        x: bounds.x + 10.0,
        y: bounds.y + 10.0,
    });
    preview.render_animated(&mut renderer).unwrap();

    // Measure the hits using the same shaped caret coordinates as the preview.
    let mut caret_x = |key: &str, word| {
        let event = KeyEvent {
            key: key.into(),
            modifiers: KeyModifiers {
                control: word,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(preview.keyboard_for_platform(&mut renderer, &event, true, false));
        preview.render_animated(&mut renderer).unwrap();
        preview.ime_area().unwrap().x
    };
    let start = caret_x("Home", false);
    let first_end = caret_x("ArrowRight", true);
    let second_end = caret_x("ArrowRight", true);
    let first = Point {
        x: start.midpoint(first_end),
        y: bounds.y + 10.0,
    };
    let second = Point {
        x: first_end.midpoint(second_end),
        y: bounds.y + 10.0,
    };
    preview.click(first);
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected(), "");

    let contact = PointerContact {
        id: 19,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    assert!(preview.press_contact(contact, first, false));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected(), "alpha");
    assert!(preview.move_contact(contact, second));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected(), "alpha beta");
    assert!(preview.move_contact(contact, first));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected(), "alpha");
    preview.finish_contact(contact, first, false, false);
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected(), "alpha");
}

#[test]
fn preview_mouse_selection_modes_match_between_interpreter_and_aot() {
    use form_ui::EditorSelectionDemo;
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{KeyEvent, KeyModifiers, MouseSelectionMode, PointerButton, PointerEvent};

    fn selected(preview: &PreviewScene) -> &str {
        preview
            .inspect_frame()
            .unwrap()
            .0
            .find("selection-text")
            .unwrap()
            .text("text")
            .unwrap()
            .strip_prefix("Selected text:")
            .unwrap()
    }

    fn exercise(renderer: &mut Renderer, component: Box<dyn Component>, mode: MouseSelectionMode) {
        let mut preview = PreviewScene::new(component);
        preview.render_animated(renderer).unwrap();
        let bounds = preview
            .inspect_frame()
            .unwrap()
            .1
            .at_path(&[0, 0])
            .unwrap()
            .bounds;
        let y = bounds.y + 10.0;
        preview.click(Point {
            x: bounds.x + bounds.width - 15.0,
            y,
        });
        preview.render_animated(renderer).unwrap();

        let mut caret_x = |key: &str, word: bool, shift: bool| {
            let event = KeyEvent {
                key: key.into(),
                modifiers: KeyModifiers {
                    control: word,
                    shift,
                    ..Default::default()
                },
                ..Default::default()
            };
            assert!(preview.keyboard_for_platform(renderer, &event, true, false));
            preview.render_animated(renderer).unwrap();
            preview.ime_area().unwrap().x
        };
        let start = caret_x("Home", false, false);
        let first_end = caret_x("ArrowRight", true, false);
        let second_end = caret_x("ArrowRight", true, false);
        let first = Point {
            x: start.midpoint(first_end),
            y,
        };
        let second = Point {
            x: first_end.midpoint(second_end),
            y,
        };

        let contact = PointerContact {
            id: 20,
            primary: true,
            event: PointerEvent {
                button: PointerButton::Primary,
                ..Default::default()
            },
        };
        assert!(preview.press_contact(contact, first, false));
        preview.render_animated(renderer).unwrap();
        assert_eq!(selected(&preview), "");
        let press_caret = preview.ime_area().unwrap().x;
        assert!(preview.move_contact(contact, second));
        preview.render_animated(renderer).unwrap();
        match mode {
            MouseSelectionMode::Characters => {
                let selection = selected(&preview);
                assert!(!selection.is_empty() && "alpha beta".contains(selection));
                assert_ne!(selection, "alpha beta");
            }
            MouseSelectionMode::Words => assert_eq!(selected(&preview), "alpha beta"),
            MouseSelectionMode::Caret => {
                assert_eq!(selected(&preview), "");
                assert_eq!(preview.ime_area().unwrap().x, press_caret);
            }
        }
        preview.finish_contact(contact, second, false, false);
        preview.render_animated(renderer).unwrap();

        preview.click(first);
        preview.render_animated(renderer).unwrap();
        let shifted = PointerContact {
            id: 21,
            event: PointerEvent {
                modifiers: KeyModifiers {
                    shift: true,
                    ..Default::default()
                },
                ..contact.event
            },
            ..contact
        };
        assert!(preview.press_contact(shifted, second, false));
        preview.render_animated(renderer).unwrap();
        if mode == MouseSelectionMode::Words {
            assert_eq!(selected(&preview), "alpha beta");
        }
        if mode == MouseSelectionMode::Caret {
            assert_eq!(selected(&preview), "");
        }
        preview.finish_contact(shifted, second, false, false);

        if mode == MouseSelectionMode::Caret {
            for _ in 0..2 {
                preview.click(first);
                preview.render_animated(renderer).unwrap();
                assert_eq!(selected(&preview), "");
            }
            let extend = KeyEvent {
                key: "Home".into(),
                modifiers: KeyModifiers {
                    shift: true,
                    ..Default::default()
                },
                ..Default::default()
            };
            assert!(preview.keyboard_for_platform(renderer, &extend, true, false));
            preview.render_animated(renderer).unwrap();
            assert!(!selected(&preview).is_empty());
        }
    }

    let mut renderer = test_renderer().unwrap();
    let program = interpret_example("examples/form/form.xr");
    for mode in [
        MouseSelectionMode::Characters,
        MouseSelectionMode::Words,
        MouseSelectionMode::Caret,
    ] {
        let mut aot = EditorSelectionDemo::new();
        aot.set_document("alpha beta gamma".into());
        aot.set_mouse_mode(mode);
        exercise(&mut renderer, Box::new(aot), mode);
        let interpreted = program.create("EditorSelectionDemo").unwrap();
        interpreted
            .set("document", "alpha beta gamma".to_owned().into())
            .unwrap();
        interpreted.set("mouse-mode", mode.into()).unwrap();
        exercise(&mut renderer, Box::new(interpreted), mode);
    }
}

#[test]
fn preview_overwrite_and_select_word_match_between_interpreter_and_aot() {
    use form_ui::EditorSelectionDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;

    const ORIGINAL: &str = "e\u{301}👩‍💻 cat";
    fn value(preview: &PreviewScene) -> &str {
        preview
            .inspect_frame()
            .unwrap()
            .0
            .find("entry")
            .unwrap()
            .text("text")
            .unwrap()
    }
    fn exercise(renderer: &mut Renderer, ui: Box<dyn Component>) {
        let mut preview = PreviewScene::new(ui);
        preview.render_animated(renderer).unwrap();
        let bounds = preview
            .inspect_frame()
            .unwrap()
            .1
            .at_path(&[0, 0])
            .unwrap()
            .bounds;
        preview.click(Point {
            x: bounds.x + 10.0,
            y: bounds.y + 10.0,
        });
        preview.render_animated(renderer).unwrap();
        preview.edit(EditAction::Home(false));
        preview.edit(EditAction::Insert("A"));
        preview.render_animated(renderer).unwrap();
        assert_eq!(value(&preview), "A👩‍💻 cat");
        preview.edit(EditAction::Insert("B"));
        preview.render_animated(renderer).unwrap();
        assert_eq!(value(&preview), "AB cat");
        preview.replay_edit(false);
        preview.render_animated(renderer).unwrap();
        assert_eq!(value(&preview), ORIGINAL);
        preview.replay_edit(true);
        preview.render_animated(renderer).unwrap();
        assert_eq!(value(&preview), "AB cat");

        preview.edit(EditAction::Home(false));
        assert!(preview.begin_text_composition(renderer, 81));
        assert!(preview.update_text_composition(81, "猫".into()));
        preview.render_animated(renderer).unwrap();
        assert_eq!(value(&preview), "AB cat");
        assert!(preview.finish_text_composition(81, "猫"));
        preview.render_animated(renderer).unwrap();
        assert_eq!(value(&preview), "猫B cat");
        preview.edit(EditAction::Home(false));
        preview.paste("!");
        preview.render_animated(renderer).unwrap();
        assert_eq!(value(&preview), "!猫B cat");

        preview.edit(EditAction::End(false));
        preview.render_animated(renderer).unwrap();
        let bounds = preview
            .inspect_frame()
            .unwrap()
            .1
            .at_path(&[0, 5, 1])
            .unwrap()
            .bounds;
        preview.click(Point {
            x: bounds.x + 10.0,
            y: bounds.y + 10.0,
        });
        preview.render_animated(renderer).unwrap();
        let scene = preview.inspect_frame().unwrap().0;
        assert_eq!(
            scene.find("selection-text").unwrap().text("text"),
            Some("Selected text:cat")
        );
    }

    let mut renderer = test_renderer().unwrap();
    let mut aot = EditorSelectionDemo::new();
    aot.set_document(ORIGINAL.into());
    aot.set_overwrite(true);
    exercise(&mut renderer, Box::new(aot));

    let interpreted = interpret_example("examples/form/form.xr")
        .create("EditorSelectionDemo")
        .unwrap();
    interpreted
        .set("document", ORIGINAL.to_owned().into())
        .unwrap();
    interpreted.set("overwrite", true.into()).unwrap();
    exercise(&mut renderer, Box::new(interpreted));
}

#[test]
fn preview_word_shortcuts_preserve_unicode_and_use_the_clients_platform() {
    use form_ui::EditorSelectionDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{KeyEvent, KeyModifiers};

    let mut renderer = test_renderer().unwrap();
    let mut ui = EditorSelectionDemo::new();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    let original = "alpha e\u{301}clair 👩‍💻";
    ui.set_document(original.into());

    preview.render_animated(&mut renderer).unwrap();
    let bounds = preview
        .inspect_frame()
        .unwrap()
        .1
        .at_path(&[0, 0])
        .unwrap()
        .bounds;
    preview.click(Point {
        x: bounds.x + 5.0,
        y: bounds.y + 5.0,
    });
    preview.render_animated(&mut renderer).unwrap();
    let event = |key: &str, modifiers| KeyEvent {
        key: key.into(),
        modifiers,
        ..Default::default()
    };
    let end = event("End", KeyModifiers::default());
    assert!(preview.keyboard_for_platform(&mut renderer, &end, true, true));
    assert!(preview.keyboard_for_platform(
        &mut renderer,
        &event(
            "ArrowLeft",
            KeyModifiers {
                alt: true,
                shift: true,
                ..Default::default()
            }
        ),
        true,
        true,
    ));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected(), "👩‍💻");
    assert!(preview.keyboard_for_platform(
        &mut renderer,
        &event(
            "Backspace",
            KeyModifiers {
                alt: true,
                ..Default::default()
            }
        ),
        true,
        true,
    ));
    assert_eq!(ui.get_document(), "alpha e\u{301}clair ");
    preview.render_animated(&mut renderer).unwrap();
    preview.replay_edit(false);
    assert_eq!(ui.get_document(), original);
    preview.render_animated(&mut renderer).unwrap();

    assert!(preview.keyboard_for_platform(&mut renderer, &end, true, false));
    assert!(preview.keyboard_for_platform(
        &mut renderer,
        &event(
            "Backspace",
            KeyModifiers {
                control: true,
                ..Default::default()
            }
        ),
        true,
        false,
    ));
    assert_eq!(ui.get_document(), "alpha e\u{301}clair ");
}

#[test]
fn preview_links_keyboard_tabs_and_middle_button_swipe_pages() {
    use navigation_ui::TabBarDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::KeyEvent;

    let mut renderer = test_renderer().unwrap();
    let ui = TabBarDemo::new();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(Point { x: 64.0, y: 75.0 });
    preview.render_animated(&mut renderer).unwrap();
    let right = KeyEvent {
        key: "ArrowRight".into(),
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &right, true));
    assert_eq!(ui.get_page(), 3);
    preview.render_animated(&mut renderer).unwrap();

    let start = Point { x: 460.0, y: 165.0 };
    let end = Point { x: 225.0, y: 165.0 };
    assert!(preview.begin_pan(start));
    preview.move_pointer(end);
    assert_eq!(ui.get_page(), 3);
    assert!(preview.release_pointer(end, false));
    assert_eq!(ui.get_page(), 4);
    assert_eq!(ui.get_changes(), 1);
    preview.render_animated(&mut renderer).unwrap();
}

#[test]
fn preview_stack_renders_slides_and_routes_keyboard_back_to_the_current_stack() {
    use navigation_ui::StackDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{Component, KeyEvent, KeyModifiers};

    let mut renderer = test_renderer().unwrap();
    let ui = StackDemo::new();
    let (_, layout) = renderer.prepare_scene(
        &ui,
        ui.render_shared(),
        Size::new(590.0, 324.0),
        &Interaction::default(),
    );
    let button = layout.at_path(&[0, 2, 0, 0, 1]).unwrap().bounds;
    let point = Point {
        x: button.x + button.width / 2.0,
        y: button.y + button.height / 2.0,
    };
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(point);
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.next_frame_delay().is_some());
    assert_eq!(
        ui.stack_snapshot("navigation").unwrap().current(),
        Some("details")
    );

    let back = KeyEvent {
        key: "ArrowLeft".into(),
        modifiers: KeyModifiers {
            alt: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &back, true));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(
        ui.stack_snapshot("navigation").unwrap().current(),
        Some("overview")
    );
    assert_eq!(ui.get_navigations(), 2);
    assert!(preview.next_frame_delay().is_some());
}

#[test]
fn preview_selects_a_table_delegate_cell_before_clicking_its_button() {
    use records_ui::DelegateTableDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::Component;

    let ui = DelegateTableDemo::new();
    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let size = Size::new(620.0, 338.0);
    let (_, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let star = [0, 1, 0, 0, 0, 1];
    let button = layout.at_path(&star).unwrap().bounds;
    let point = Point {
        x: button.x + button.width / 2.0,
        y: button.y + button.height / 2.0,
    };

    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_row(), -1);
    preview.click(point);
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_row(), 0);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    assert_eq!(scene.at_path(&star).unwrap().text("text"), Some("★ 1"));
}

#[test]
fn preview_touch_scroll_cancels_the_captured_area_before_release() {
    use layout_ui::PointerDemo;
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{PointerEvent, PointerEventKind};

    let ui = PointerDemo::new();
    let mut renderer = test_renderer().unwrap();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    let start = Point { x: 80.0, y: 128.0 };
    let end = Point { x: 80.0, y: 67.0 };
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            is_touch: true,
            ..Default::default()
        },
    };
    assert!(preview.press_contact(contact, start, false));
    assert_eq!(ui.get_phase(), PointerEventKind::Down);
    assert_eq!(ui.get_active_touches(), 1);
    assert!(preview.move_contact(contact, end));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_phase(), PointerEventKind::Cancel);
    assert!(preview.finish_contact(contact, end, false, false));
    assert_eq!(ui.get_active_touches(), 0);
    assert_eq!(ui.get_clicks(), 0);
}

#[test]
fn custom_progress_artwork_mirrors_and_uses_the_indicator_clock() {
    use std::time::Duration;
    use xrack_runtime::Value;

    let mut renderer = test_renderer().unwrap();
    let mut generated = controls_ui::CustomProgressDemo::new();
    let interpreted = interpret_example("examples/controls/controls.xr")
        .create("CustomProgressDemo")
        .unwrap();
    let input = Interaction::default();
    let sample = |renderer: &mut Renderer, scene: &xrack_runtime::Node, time| {
        renderer
            .snapshot_at(scene, 440, 252, 1.0, &input, time)
            .unwrap()
    };
    let zero = Duration::ZERO;
    let midpoint = Duration::from_millis(700);
    let track = [0x27, 0x3b, 0x55, 0xff];
    let fill = [0x53, 0xaf, 0x9b, 0xff];
    for rtl in [true, false] {
        generated.set_rtl(rtl);
        interpreted.set("rtl", Value::Bool(rtl)).unwrap();
        let left = sample(&mut renderer, &generated.render(), zero);
        assert_same_pixels(&left, &sample(&mut renderer, &interpreted.render(), zero));
        let filled_x = if rtl { 394 } else { 46 };
        let unfilled_x = if rtl { 46 } else { 394 };
        assert_eq!(left.pixel(filled_x, 70), Some(fill));
        assert_eq!(left.pixel(unfilled_x, 70), Some(track));
        assert_eq!(left.pixel(55, 110), Some([0xdc, 0x99, 0x57, 0xff]));
    }

    generated.set_running(true);
    interpreted.set("running", true.into()).unwrap();
    let start = sample(&mut renderer, &generated.render(), zero);
    assert!(renderer.needs_redraw());
    let end = sample(&mut renderer, &generated.render(), midpoint);
    assert!(renderer.needs_redraw());
    assert_eq!(start.pixel(30, 70), Some([0xe3, 0xff, 0xf7, 0xff]));
    assert_eq!(end.pixel(30, 70), Some(track));
    assert_eq!(end.pixel(322, 70), Some([0xe3, 0xff, 0xf7, 0xff]));
    assert_same_pixels(
        &end,
        &sample(&mut renderer, &interpreted.render(), midpoint),
    );

    let mut viewport = xrack_runtime::Node::new("Rectangle", None);
    viewport.write_input("width", xrack_runtime::Length(90.0));
    viewport.write_input("height", xrack_runtime::Length(90.0));
    viewport.write_input("clip", true);
    viewport.push_child(generated.render().find("styled-progress").unwrap().clone());
    let mut cropped = xrack_runtime::Node::new("Window", None);
    cropped.push_child(viewport);
    assert_eq!(
        sample(&mut renderer, &cropped, zero).pixel(30, 70),
        Some([0xe3, 0xff, 0xf7, 0xff])
    );
    assert_eq!(
        sample(&mut renderer, &cropped, midpoint).pixel(30, 70),
        Some(track)
    );
    assert!(renderer.needs_redraw());

    generated.set_animated(false);
    interpreted.set("animated", false.into()).unwrap();
    let stopped = sample(&mut renderer, &generated.render(), zero);
    assert!(!renderer.needs_redraw());
    assert_same_pixels(
        &stopped,
        &sample(&mut renderer, &generated.render(), midpoint),
    );
    assert_same_pixels(
        &stopped,
        &sample(&mut renderer, &interpreted.render(), midpoint),
    );
    assert_eq!(stopped.pixel(176, 70), Some([0xe3, 0xff, 0xf7, 0xff]));
}

#[test]
fn window_palette_updates_controls_and_overlays_without_rebuilding_the_scene() {
    use xrack_runtime::ColorScheme;

    let mut renderer = test_renderer().unwrap();
    let mut ui = ThemeDemo::new();
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    assert!(renderer.set_system_color_scheme(ColorScheme::Dark));
    let dark = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
    assert!(renderer.set_system_color_scheme(ColorScheme::Light));
    let light = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
    assert!(std::rc::Rc::ptr_eq(&scene, &ui.render_shared()));
    assert_eq!(dark.pixel(10, 10), Some([24, 32, 43, 255]));
    assert_eq!(light.pixel(10, 10), Some([243, 246, 251, 255]));
    assert_ne!(dark.pixel(410, 132), light.pixel(410, 132));
    assert_eq!(dark.pixel(30, 282), Some([188, 80, 134, 255]));
    assert_eq!(dark.pixel(30, 282), light.pixel(30, 282));
    assert_eq!(
        dark.layout.at_path(&[5]).unwrap().bounds,
        light.layout.at_path(&[5]).unwrap().bounds
    );

    input.pointer_move(&scene, &light.layout, Point { x: 80.0, y: 181.0 });
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert!(input.open_choice_at_pointer(&scene, &light.layout, target));
    let menu = input.choice_menu(&scene, &light.layout).unwrap();
    let (x, y) = (
        (menu.bounds.x + 1.0) as u32,
        (menu.bounds.y + menu.bounds.height * 0.5) as u32,
    );
    let light_menu = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
    assert_eq!(light_menu.pixel(x, y), Some([255, 255, 255, 255]));
    renderer.set_system_color_scheme(ColorScheme::Dark);
    let dark_menu = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
    assert_eq!(dark_menu.pixel(x, y), Some([39, 53, 77, 255]));

    input.dismiss_choice();
    ui.set_scheme(ColorScheme::Light);
    ui.set_accent(Color(0xf5a63bff));
    let scene = ui.render_shared();
    let forced = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
    assert_eq!(forced.pixel(10, 10), light.pixel(10, 10));
    assert_eq!(light.pixel(30, 72), Some([62, 101, 232, 255]));
    assert_eq!(forced.pixel(30, 72), Some([245, 166, 59, 255]));
    assert_eq!(ui.get_draft(), "Keep input state");
    assert!(ui.get_selected());
}

#[test]
fn application_window_keeps_its_bands_outside_the_scrolled_content() {
    use navigation_ui::ApplicationWindowDemo;

    let mut renderer = test_renderer().unwrap();
    let ui = ApplicationWindowDemo::new();
    let scene = ui.render();
    let mut input = Interaction::default();
    let before = renderer.snapshot(&scene, 500, 340, 1.0, &input).unwrap();
    for (x, y, expected) in [
        (470, 16, [0x27, 0x35, 0x4d, 255]),
        (470, 50, [0x30, 0x47, 0x65, 255]),
        (470, 318, [0x29, 0x39, 0x4c, 255]),
        (9, 160, [0x18, 0x23, 0x31, 255]),
    ] {
        assert_eq!(before.pixel(x, y), Some(expected));
    }
    input.pointer_move(&scene, &before.layout, Point { x: 415.0, y: 180.0 });
    assert!(input.scroll_wheel(&before.layout, Point { x: 0.0, y: 95.0 }, false));
    let after = renderer.snapshot(&scene, 500, 340, 1.0, &input).unwrap();
    for (x, y) in [(470, 16), (470, 50), (470, 318), (9, 160)] {
        assert_eq!(after.pixel(x, y), before.pixel(x, y));
    }
    assert_ne!(before.pixel(49, 130), after.pixel(49, 130));
    assert_eq!(after.pixel(49, 130), Some([0x1d, 0x2b, 0x3a, 255]));
}

#[test]
fn tumbler_paints_a_drag_preview_without_committing_the_index() {
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;

    let mut renderer = test_renderer().unwrap();
    let ui = TumblerDemo::new();
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    let before = renderer.snapshot(&scene, 388, 324, 1.0, &input).unwrap();
    let wheel = before
        .layout
        .at_path(&[2])
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap();
    let point = Point {
        x: wheel.center.x + 18.0,
        y: wheel.center.y + 12.0,
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(
        &scene,
        &before.layout,
        point,
        now,
        ScrollGestureKind::Touch
    ));
    let moved = Point {
        y: point.y - wheel.center.height * 0.6,
        ..point
    };
    assert!(input.move_scroll_gesture(
        &scene,
        &before.layout,
        moved,
        now + Duration::from_millis(25)
    ));
    let preview = renderer.snapshot(&scene, 388, 324, 1.0, &input).unwrap();
    assert_ne!(before.rgba, preview.rgba);
    assert_eq!(ui.get_minute(), 30);
    assert_eq!(ui.get_changes(), 0);
    input.cancel_scroll_gesture();
    let restored = renderer.snapshot(&scene, 388, 324, 1.0, &input).unwrap();
    assert_same_pixels(&restored, &before);
}

#[test]
fn time_field_preserves_hidden_seconds_and_rechecks_the_open_popup_range() {
    use form_ui::TimeFieldDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{KeyEvent, Time};

    fn exercise(
        renderer: &mut Renderer,
        component: Box<dyn Component>,
        mut maximum: impl FnMut(Time),
    ) {
        let mut preview = PreviewScene::new(component);
        preview.render_animated(renderer).unwrap();
        let label = |preview: &PreviewScene, index| {
            preview
                .inspect_frame()
                .unwrap()
                .0
                .child_at(index)
                .unwrap()
                .text("text")
                .unwrap()
                .to_owned()
        };
        let key = |preview: &mut PreviewScene, renderer: &mut Renderer, name: &str| {
            let event = KeyEvent {
                key: name.into(),
                ..Default::default()
            };
            preview.keyboard(renderer, &event, true);
            preview.keyboard(renderer, &event, false);
            preview.render_animated(renderer).unwrap();
        };
        let paste = |preview: &mut PreviewScene, renderer: &mut Renderer, value: &str| {
            preview.click(Point { x: 85.0, y: 78.0 });
            preview.render_animated(renderer).unwrap();
            preview.edit(EditAction::SelectAll);
            preview.paste(value);
            preview.render_animated(renderer).unwrap();
        };
        let accept_enabled = |preview: &PreviewScene| {
            let popup = preview
                .inspect_frame()
                .unwrap()
                .0
                .find("time-picker")
                .unwrap();
            assert!(popup.is_visible());
            popup
                .child_at(1)
                .unwrap()
                .child_at(1)
                .unwrap()
                .boolean("enabled", true)
        };
        assert_eq!(label(&preview, 3), "Submitted · 13:30:42");
        paste(&mut preview, renderer, "2400");
        assert_eq!(label(&preview, 2), "Check time and business hours");
        key(&mut preview, renderer, "Enter");
        assert_eq!(label(&preview, 3), "Submitted · 13:30:42");
        key(&mut preview, renderer, "Escape");
        assert_eq!(label(&preview, 2), "Ready to submit");
        paste(&mut preview, renderer, "1459");
        key(&mut preview, renderer, "Enter");
        assert_eq!(label(&preview, 3), "Submitted · 14:59:42");
        preview.click(Point { x: 75.0, y: 198.0 });
        preview.render_animated(renderer).unwrap();
        assert_eq!(
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find("second-entry")
                .unwrap()
                .text("text"),
            Some("14:59:42")
        );
        for incomplete_or_late in ["1459", "173001"] {
            paste(&mut preview, renderer, incomplete_or_late);
            assert_eq!(label(&preview, 2), "Check time and business hours");
        }
        paste(&mut preview, renderer, "153005");
        key(&mut preview, renderer, "Enter");
        assert_eq!(label(&preview, 3), "Submitted · 15:30:05");
        paste(&mut preview, renderer, "240000");
        let clock = Point { x: 380.0, y: 76.0 };
        preview.click(clock);
        preview.render_animated(renderer).unwrap();
        assert!(accept_enabled(&preview));
        key(&mut preview, renderer, "Escape");
        assert_eq!(label(&preview, 2), "Check time and business hours");
        assert_eq!(label(&preview, 3), "Submitted · 15:30:05");
        preview.click(clock);
        preview.render_animated(renderer).unwrap();
        maximum(Time::new(15, 0, 0).unwrap());
        preview.render_animated(renderer).unwrap();
        assert!(!accept_enabled(&preview));
        key(&mut preview, renderer, "ArrowUp");
        assert!(accept_enabled(&preview));
        for name in ["Minute", "Second", "AM/PM"] {
            key(&mut preview, renderer, "Tab");
            let (scene, _, focus) = preview.inspect_frame().unwrap();
            let wheel = scene.at_path(focus.unwrap()).unwrap();
            assert_eq!(wheel.kind, ItemKind::Tumbler);
            assert_eq!(wheel.text("accessible-name"), Some(name));
        }
        tab_to_picker_button(&mut preview, renderer, "time-picker", DialogRole::Accept);
        key(&mut preview, renderer, "Enter");
        assert_eq!(label(&preview, 3), "Submitted · 14:30:05");
        assert_eq!(label(&preview, 2), "Ready to submit");
    }

    let mut renderer = test_renderer().unwrap();
    let aot = TimeFieldDemo::new();
    let mut handle = aot.as_weak().upgrade().unwrap();
    exercise(&mut renderer, Box::new(aot), |value| {
        handle.set_latest(value)
    });
    assert_eq!(handle.get_commits(), 3);
    let interpreter = interpret_example("examples/form/form.xr")
        .create("TimeFieldDemo")
        .unwrap();
    let handle = interpreter.clone();
    exercise(&mut renderer, Box::new(interpreter), |value| {
        handle.set("latest", value.into()).unwrap()
    });
    assert_eq!(handle.get("commits").unwrap(), xrack_runtime::Value::Int(3));
}

#[test]
fn password_echo_uses_the_preview_deadline_in_both_backends() {
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::preview::PreviewScene;

    fn exercise(renderer: &mut Renderer, component: Box<dyn Component>) {
        let mut preview = PreviewScene::new(component);
        preview.render_animated(renderer).unwrap();
        preview.click(Point { x: 40.0, y: 80.0 });
        preview.render_animated(renderer).unwrap();
        preview.edit(EditAction::Insert("👩‍💻"));
        let visible = preview.render_animated(renderer).unwrap().to_vec();
        let delay = preview
            .next_frame_delay()
            .expect("password echo schedules a repaint");
        assert!(delay <= Duration::from_millis(750));
        preview.advance_at(renderer, Instant::now() + Duration::from_secs(1));
        let hidden = preview.draw_prepared(renderer).unwrap().to_vec();
        assert_ne!(visible, hidden);
        assert!(preview.next_frame_delay().is_none());

        // A paste of the same glyph stays masked even for a one-grapheme paste.
        preview.edit(EditAction::SelectAll);
        preview.paste("👨‍💻");
        assert_eq!(preview.render_animated(renderer).unwrap(), &hidden);
        assert!(preview.next_frame_delay().is_none());
        preview.edit(EditAction::SelectAll);
        preview.edit(EditAction::Insert("W"));
        assert!(preview.render_animated(renderer).unwrap() != hidden);
        preview.set_window_active(false);
        preview.render_animated(renderer).unwrap();
        preview.set_window_active(true);
        assert_eq!(preview.render_animated(renderer).unwrap(), &hidden);
    }

    let mut renderer = test_renderer().unwrap();
    let mut aot = PasswordDemo::new();
    aot.set_briefly_reveal(true);
    exercise(&mut renderer, Box::new(aot));
    let interpreted = interpret_example("examples/form/form.xr")
        .create("PasswordDemo")
        .unwrap();
    interpreted.set("briefly-reveal", true.into()).unwrap();
    exercise(&mut renderer, Box::new(interpreted));
}

#[test]
fn search_field_paints_the_matching_candidate_popup() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = AsyncDemo::new();
    ui.set_suggestions(vec!["candidate for XRack".into()]);
    ui.set_result_query("older query".into());
    let mut input = Interaction::default();
    let viewport = Size::new(540.0, 350.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.focus_next(&scene, &layout, false);
    input.choice_key(&scene, &layout, ChoiceKey::Open);
    assert!(input.choice_menu(&scene, &layout).is_none());
    let before = renderer.snapshot(&scene, 540, 350, 1.0, &input).unwrap();
    ui.set_result_query("XRack".into());
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&scene, &layout);
    let popup = input.choice_menu(&scene, &layout).unwrap();
    let x = popup.bounds.x as u32 + 3;
    let y = popup.bounds.y as u32 + 8;
    let after = renderer.snapshot(&scene, 540, 350, 1.0, &input).unwrap();
    assert_ne!(before.pixel(x, y), after.pixel(x, y));
}

#[test]
fn date_picker_popup_draws_the_leap_day_draft_before_commit() {
    use xrack_layout::CalendarGeometry;
    use xrack_runtime::{CalendarAction, Date};

    let mut renderer = test_renderer().unwrap();
    let mut ui = CalendarDemo::new();
    let input = Interaction::default();
    let original = ui.get_selected();
    ui.set_picker_open(true);
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 440, 460, 1.0, &input).unwrap();
    assert_eq!(before.layout.dialog_paths(), &[vec![3]]);
    let path = [3, 0];
    let geometry = CalendarGeometry::new(
        scene.at_path(&path).unwrap(),
        before.layout.at_path(&path).unwrap().bounds,
    );
    let day = Date::new(2024, 2, 29).unwrap();
    let action = CalendarAction::Select(day);
    let target = geometry.action_bounds(action).unwrap();
    let initial = geometry
        .action_bounds(CalendarAction::Select(original))
        .unwrap();
    let selected = before.pixel(initial.x as u32 + 8, initial.y as u32 + 8);
    let (x, y) = (target.x as u32 + 8, target.y as u32 + 8);
    assert_ne!(before.pixel(x, y), selected);
    assert!(ui.control_at(&scene, &path, ControlAction::Calendar(action)));
    let after = renderer
        .snapshot(&ui.render(), 440, 460, 1.0, &input)
        .unwrap();
    assert_eq!(after.pixel(x, y), selected);
    assert_eq!(ui.get_selected(), original);
}

#[test]
fn time_popup_paints_visible_wheels_and_the_draft_before_accepting() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = TimeDemo::new();
    let input = Interaction::default();
    let capture = |ui: &TimeDemo, renderer: &mut Renderer| {
        renderer
            .snapshot(&ui.render(), 520, 372, 1.0, &input)
            .unwrap()
    };
    let inline = capture(&ui, &mut renderer);
    ui.set_use_24(false);
    ui.set_picker_open(true);
    let before = capture(&ui, &mut renderer);
    assert_ne!(before.pixel(5, 5), inline.pixel(5, 5));
    assert_eq!(before.layout.dialog_paths(), &[vec![5]]);
    assert!(!before.layout.at_path(&[5, 0, 2]).unwrap().visible);
    assert!(before.layout.at_path(&[5, 0, 3]).unwrap().visible);
    let minute = [5, 0, 1];
    let area = before
        .layout
        .at_path(&minute)
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap()
        .center;
    let scene = ui.render_shared();
    let wheel = xrack_runtime::Tumbler::from_node(scene.at_path(&minute).unwrap());
    let committed = ui.get_selected();
    assert!(ui.control_at(&scene, &minute, wheel.select(24).unwrap()));
    let after = capture(&ui, &mut renderer);
    assert!((area.y as u32..(area.y + area.height) as u32).any(|y| {
        (area.x as u32..(area.x + area.width) as u32)
            .any(|x| before.pixel(x, y) != after.pixel(x, y))
    }));
    assert_eq!(ui.get_selected(), committed);
}

#[test]
fn combo_option_artwork_matches_between_backends_and_reflects_popup_state() {
    use selection_ui::RecordComboDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        RecordComboDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(472.0, 296.0),
    );
    let mut interpreted = UiDriver::new(
        interpret_example("examples/selection/selection.xr")
            .create("RecordComboDemo")
            .unwrap(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(472.0, 296.0),
    );
    ui.click("choice");
    interpreted.click("choice");
    ui.choice_key(ChoiceKey::End);
    interpreted.choice_key(ChoiceKey::End);
    let disabled = renderer
        .snapshot(ui.scene(), 472, 296, 1.0, ui.input())
        .unwrap();
    let counterpart = renderer
        .snapshot(interpreted.scene(), 472, 296, 1.0, interpreted.input())
        .unwrap();
    assert_same_pixels(&disabled, &counterpart);
    let (row, plain) = {
        let menu = ui
            .input()
            .choice_menu(ui.scene(), &disabled.layout)
            .unwrap();
        let index = menu
            .rows
            .iter()
            .position(|label| label == "Build archive")
            .unwrap();
        assert!(!menu.row_enabled(index));
        let pixel_at = |index| {
            let row = menu.row_bounds(index);
            disabled.pixel(row.x as u32 + 3, row.y as u32 + 12)
        };
        assert_eq!(pixel_at(0), Some([0x29, 0x4c, 0x65, 0xff]));
        assert_eq!(pixel_at(5), Some([0x24, 0x6a, 0x79, 0xff]));
        (menu.row_bounds(index), menu.row_bounds(4))
    };
    ui.update(|ui| {
        let options = ui.model_options();
        let mut row = options.row(3).unwrap();
        row.access.available = true;
        assert!(options.set_row(3, row));
    });
    let enabled = renderer
        .snapshot(ui.scene(), 472, 296, 1.0, ui.input())
        .unwrap();
    let x = row.x as u32;
    let y = row.y as u32;
    assert_eq!(
        disabled.pixel(x + 4, y + 12),
        Some([0x43, 0x37, 0x46, 0xff])
    );
    assert_eq!(enabled.pixel(x + 4, y + 12), Some([0x20, 0x31, 0x4a, 0xff]));
    let accent = xrack_runtime::Color(0x79513fff);
    ui.update(|ui| ui.set_option_fill(accent));
    interpreted.update(|ui| ui.set("option-fill", accent.into()).unwrap());
    assert!(ui.input().choice_artwork_dirty(ui.scene(), &enabled.layout));
    assert!(
        interpreted
            .input()
            .choice_artwork_dirty(interpreted.scene(), &counterpart.layout)
    );
    let sample = |renderer: &mut Renderer, scene: &xrack_runtime::Node, input: &Interaction| {
        renderer
            .snapshot(scene, 472, 296, 1.0, input)
            .unwrap()
            .pixel(plain.x as u32 + 3, plain.y as u32 + 12)
    };
    assert_eq!(
        sample(&mut renderer, ui.scene(), ui.input()),
        Some([0x79, 0x51, 0x3f, 0xff])
    );
    assert_eq!(
        sample(&mut renderer, interpreted.scene(), interpreted.input()),
        Some([0x79, 0x51, 0x3f, 0xff])
    );
    assert!(!ui.input().choice_artwork_dirty(ui.scene(), &enabled.layout));
    ui.update(|ui| {
        let model = ui.model_options();
        let mut row = model.row(4).unwrap();
        row.notes = "Urgent".into();
        assert!(model.set_row(4, row));
    });
    interpreted.update(|ui| {
        let options = ui.record_model("options").unwrap();
        let model = options.model();
        let row = model
            .row(4)
            .unwrap()
            .with_field(&["notes".into()], "Urgent".to_owned().into())
            .unwrap();
        assert!(model.set_row(4, row));
    });
    assert!(ui.input().choice_artwork_dirty(ui.scene(), &enabled.layout));
    assert!(
        interpreted
            .input()
            .choice_artwork_dirty(interpreted.scene(), &counterpart.layout)
    );
    assert_eq!(
        sample(&mut renderer, ui.scene(), ui.input()),
        Some([0x9b, 0x4d, 0x42, 0xff])
    );
    assert_eq!(
        sample(&mut renderer, interpreted.scene(), interpreted.input()),
        Some([0x9b, 0x4d, 0x42, 0xff])
    );
    ui.choice_key(ChoiceKey::Accept);
    interpreted.choice_key(ChoiceKey::Accept);
    assert_eq!(ui.component().get_code(), 600);
    assert_eq!(
        interpreted.component().get("code").unwrap(),
        xrack_runtime::Value::Int(600)
    );
    let display = renderer
        .snapshot(ui.scene(), 472, 296, 1.0, ui.input())
        .unwrap();
    let area = display.layout.at_path(&[1, 0]).unwrap().bounds;
    let pixel = ((area.x + area.width - 8.0) as u32, (area.y + 8.0) as u32);
    assert_eq!(
        display.pixel(pixel.0, pixel.1),
        Some([0x2b, 0x46, 0x59, 0xff])
    );
    for choice in [
        ui.scene().child_at(1).unwrap(),
        interpreted.scene().child_at(1).unwrap(),
    ] {
        let caption = choice
            .combo_content()
            .unwrap()
            .child_at(0)
            .unwrap()
            .child_at(1)
            .unwrap();
        assert_eq!(caption.text("text"), Some("Board"));
    }
    ui.click("enable-editing");
    interpreted.click("enable-editing");
    let editor = renderer
        .snapshot(ui.scene(), 472, 296, 1.0, ui.input())
        .unwrap();
    let interpreted_editor = renderer
        .snapshot(interpreted.scene(), 472, 296, 1.0, interpreted.input())
        .unwrap();
    assert_same_pixels(&editor, &interpreted_editor);
    assert_ne!(
        display.pixel(pixel.0, pixel.1),
        editor.pixel(pixel.0, pixel.1)
    );
    assert_eq!(
        xrack_runtime::text_input_value(ui.scene().child_at(1).unwrap()),
        "Board"
    );
}

#[test]
fn fill_split_keeps_the_side_divider_in_place_after_window_resize() {
    use split_ui::FillSplitDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = FillSplitDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(680.0, 320.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let work = [0, 2];
    let handle = layout
        .at_path(&work)
        .unwrap()
        .split
        .as_ref()
        .unwrap()
        .handles[0]
        .bounds;
    let point = Point {
        x: handle.x - 4.0,
        y: handle.y + 56.0,
    };
    assert!(!handle.contains(point));
    input.pointer_move(&scene, &layout, point);
    input.pointer_press();
    input.split_press(&scene, &layout);
    let active = renderer
        .snapshot(&ui.render_shared(), 680, 320, 1.0, &input)
        .unwrap();
    assert_eq!(
        active.pixel(handle.x as u32 + 4, point.y as u32),
        Some([0xff, 0xbf, 0x69, 255])
    );
    assert_eq!(
        active.pixel(point.x as u32, point.y as u32),
        Some([0x26, 0x37, 0x4e, 255])
    );
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: point.x + 32.0,
            ..point
        },
    );
    let resize = input.split_drag(&scene, &layout).unwrap();
    assert!(ui.resize_split_sizes_at(&scene, &resize.path, resize.sizes.as_deref().unwrap()));
    assert!(input.finish_split_resize());

    let scene = ui.render_shared();
    let normal = renderer.snapshot(&scene, 680, 320, 1.0, &input).unwrap();
    let wide = renderer.snapshot(&scene, 880, 320, 1.0, &input).unwrap();
    for snapshot in [&normal, &wide] {
        let work = snapshot.layout.at_path(&work).unwrap();
        let after = work.split.as_ref().unwrap().handles[0].bounds;
        assert_eq!(after.x, handle.x + 32.0);
        assert_eq!(work.children[2].bounds.width, 160.0);
        assert_eq!(
            snapshot.pixel(point.x as u32 + 16, point.y as u32),
            Some([0x26, 0x37, 0x4e, 255])
        );
        assert_eq!(
            snapshot.pixel(handle.x as u32 + 54, point.y as u32),
            Some([0x30, 0x46, 0x63, 255])
        );
        assert_eq!(
            snapshot.pixel(after.x as u32 + 4, point.y as u32),
            Some([0x81, 0xa6, 0xe1, 255])
        );
    }
}

#[test]
fn tooltip_overlay_renders_custom_content_inside_the_window() {
    let mut renderer = test_renderer().unwrap();
    let ui = TooltipDemo::new();
    let viewport = Size::new(510.0, 260.0);
    let mut input = Interaction::default();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&scene, 510, 260, 1.0, &input).unwrap();
    input.pointer_move(&scene, &layout, Point { x: 480.0, y: 225.0 });
    let now = std::time::Instant::now();
    assert!(!input.update_tooltip(&scene, &layout, now));
    assert!(input.update_tooltip(&scene, &layout, now + std::time::Duration::from_millis(300)));
    let view = xrack_layout::Rect::new(0.0, 0.0, viewport.width, viewport.height);
    let (_, overlay) = xrack_layout::layout_tooltip(
        input.tooltip_popup(&scene, &layout).unwrap(),
        view,
        &mut renderer.text,
    );
    assert!(overlay.bounds.y + overlay.bounds.height < 225.0);
    // Test containment directly. Subtracting the origin again when
    // intersecting fractional text bounds can change the height by one ULP.
    assert!(overlay.bounds.x >= view.x && overlay.bounds.y >= view.y);
    assert!(overlay.bounds.x + overlay.bounds.width <= view.x + view.width);
    assert!(overlay.bounds.y + overlay.bounds.height <= view.y + view.height);
    let frame = renderer.snapshot(&scene, 510, 260, 1.0, &input).unwrap();
    let sample = (
        (overlay.bounds.x + 4.0) as u32,
        (overlay.bounds.y + 6.0) as u32,
    );
    assert_eq!(
        frame.pixel(sample.0, sample.1),
        Some([0x25, 0x33, 0x4b, 255])
    );
    assert_ne!(
        before.pixel(sample.0, sample.1),
        frame.pixel(sample.0, sample.1)
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("tooltip-overlay.png"))
            .unwrap();
    }
    assert!(input.dismiss_tooltip());
    let after = renderer.snapshot(&scene, 510, 260, 1.0, &input).unwrap();
    assert_same_pixels(&after, &before);
}

#[test]
fn anchored_popup_flips_above_near_the_window_edge_and_only_dims_when_modal() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = PopupDemo::new();
    let input = Interaction::default();
    let capture = |ui: &PopupDemo, renderer: &mut Renderer| {
        renderer
            .snapshot(&ui.render(), 480, 300, 1.0, &input)
            .unwrap()
    };
    let initial = capture(&ui, &mut renderer);
    ui.set_filters_open(true);
    let popup = capture(&ui, &mut renderer);
    assert_eq!(popup.layout.overlay_paths(), &[vec![3, 0]]);
    assert!(popup.layout.dialog_paths().is_empty());
    assert_eq!(
        popup.layout.at_path(&[3, 0]).unwrap().bounds,
        xrack_layout::Rect::new(260.0, 76.0, 212.0, 136.0)
    );
    assert_eq!(popup.pixel(270, 84), Some([0x2b, 0x4e, 0x58, 255]));
    assert_eq!(popup.pixel(24, 240), initial.pixel(24, 240));
    ui.set_modal(true);
    let modal = capture(&ui, &mut renderer);
    assert_eq!(modal.layout.dialog_paths(), &[vec![3, 0]]);
    assert_ne!(modal.pixel(24, 240), initial.pixel(24, 240));
    assert_eq!(modal.pixel(270, 84), popup.pixel(270, 84));
}

#[test]
fn standard_dialog_button_box_wraps_and_distinguishes_danger_on_gpu() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = StandardDialogDemo::new();
    ui.set_settings_open(true);
    let scene = ui.render_shared();
    let input = Interaction::default();
    let wide = renderer.snapshot(&scene, 620, 380, 1.0, &input).unwrap();
    // At 350px some fonts fit the same number of rows as the wide dialog.
    let narrow = renderer.snapshot(&scene, 300, 380, 1.0, &input).unwrap();
    let box_path = [3, 2];
    let wide_box = wide.layout.at_path(&box_path).unwrap();
    let narrow_box = narrow.layout.at_path(&box_path).unwrap();
    let order =
        xrack_layout::child_reading_order(scene.at_path(&box_path).unwrap()).collect::<Vec<_>>();
    assert_eq!(order[0], 5);
    assert_eq!(order.last(), Some(&0));
    let positions: Vec<_> = order
        .iter()
        .map(|&index| narrow_box.children[index].bounds)
        .collect();
    assert!(
        positions
            .windows(2)
            .all(|pair| pair[0].y < pair[1].y || pair[0].y == pair[1].y && pair[0].x < pair[1].x)
    );
    assert!(positions.last().unwrap().y > positions[0].y);
    assert!(narrow_box.bounds.height > wide_box.bounds.height);
    let bottom = narrow_box.bounds.y + narrow_box.bounds.height;
    assert!(positions.iter().all(|b| b.y + b.height <= bottom + 0.01));
    let pixel = |index: usize| {
        let bounds = wide_box.children[index].bounds;
        wide.pixel(bounds.x as u32 + 8, bounds.y as u32 + 8)
    };
    assert_eq!(pixel(0), Some([0x53, 0x6d, 0xfe, 255]));
    assert_eq!(pixel(1), Some([0x38, 0x49, 0x66, 255]));
    assert_eq!(pixel(3), Some([0xa6, 0x38, 0x43, 255]));
}

#[test]
fn table_drag_selection_previews_only_the_clipped_table_body() {
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;

    let mut renderer = test_renderer().unwrap();
    let mut ui = TableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_records(["first", "second", "third"].map(str::to_owned).to_vec());
    let mut input = Interaction::default();
    let viewport = Size::new(560.0, 370.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let path = [0, 2];
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    let x = table.columns[0].x + 75.0;
    let start = Point {
        x,
        y: item.children[0].bounds.y + 16.0,
    };
    let end = Point {
        x,
        y: item.children[1].bounds.y + 16.0,
    };
    let header = (x as u32, (table.header.y + 5.0) as u32);
    let outside = (x as u32, (item.children[2].bounds.y + 12.0) as u32);
    for device in ["mouse", "touch"] {
        let now = Instant::now();
        if device == "touch" {
            assert!(input.begin_scroll_gesture(
                &scene,
                &layout,
                start,
                now,
                ScrollGestureKind::Touch
            ));
            let hold = now + Duration::from_millis(500);
            assert!(input.advance_table_touch_hold(&scene, &layout, hold));
            assert!(input.move_scroll_gesture(&scene, &layout, end, hold));
        } else {
            input.pointer_move(&scene, &layout, start);
            input.pointer_press_in_scene(&scene, &layout);
            assert!(input.arm_table_drag_selection(&scene, &layout, false));
            input.pointer_move(&scene, &layout, end);
            assert!(input.move_table_drag_selection(&layout, now));
        }
        let preview = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
        assert!(input.cancel_table_drag_selection());
        let cancelled = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
        assert_ne!(
            preview.pixel(x as u32, start.y as u32),
            cancelled.pixel(x as u32, start.y as u32),
            "{device}"
        );
        assert_eq!(
            preview.pixel(header.0, header.1),
            cancelled.pixel(header.0, header.1),
            "{device}"
        );
        assert_eq!(
            preview.pixel(outside.0, outside.1),
            cancelled.pixel(outside.0, outside.1),
            "{device}"
        );
        if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
            preview
                .save_png(
                    std::path::Path::new(&path).join(format!("table-drag-selection-{device}.png")),
                )
                .unwrap();
        }
    }

    assert!(ui.control_at(
        &scene,
        &path,
        xrack_runtime::ControlAction::TableSelection(
            xrack_runtime::TableSelectionAction::DragRange {
                anchor: (0, 0),
                end: (1, 0),
                additive: false,
            }
        ),
    ));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let with_handles = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    let without_handles = renderer
        .snapshot(&scene, 560, 370, 1.0, &Interaction::default())
        .unwrap();
    let handles = input
        .table_selection_handles(
            &path,
            scene.at_path(&path).unwrap(),
            layout.at_path(&path).unwrap(),
        )
        .collect::<Vec<_>>();
    assert_eq!(handles.len(), 2);
    for rect in handles {
        let x = (rect.x + rect.width * 0.5) as u32;
        let y = (rect.y + rect.height * 0.5) as u32;
        assert_ne!(with_handles.pixel(x, y), without_handles.pixel(x, y));
    }
}

#[test]
fn modal_dialogs_capture_input_and_restore_focus_in_order() {
    fn press(
        input: &mut Interaction,
        scene: &Node,
        layout: &xrack_layout::LayoutNode,
        path: &[usize],
    ) {
        let item = layout.at_path(path).unwrap();
        let rect = item.bounds.intersect(item.clip);
        input.pointer_move(
            scene,
            layout,
            Point {
                x: rect.x + rect.width * 0.5,
                y: rect.y + rect.height * 0.5,
            },
        );
        input.pointer_press();
        assert_eq!(input.pointer_release_target().unwrap().path, path);
    }
    let mut renderer = test_renderer().unwrap();
    let mut ui = DialogDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(640.0, 390.0);
    let opener = [0, 1, 0];
    let dialog = [0, 2, 1];
    let field = [0, 2, 1, 1];
    let help_button = [0, 2, 1, 2];
    let help = [0, 2, 1, 4];
    let accept = [0, 2, 1, 3, 1];
    let closed = ui.render_shared();
    assert!(closed.at_path(&dialog).unwrap().children.is_empty());
    let closed_layout = renderer.layout_with_input(&closed, viewport, &input);
    assert!(closed_layout.dialog_paths().is_empty());
    let before = renderer.snapshot(&closed, 640, 390, 1.0, &input).unwrap();
    press(&mut input, &closed, &closed_layout, &opener);
    assert!(ui.dispatch_at(&closed, &opener, "clicked"));

    let opened = ui.render_shared();
    let layout = renderer.layout_with_input(&opened, viewport, &input);
    input.reconcile(&opened, &layout);
    assert_eq!(layout.dialog_paths(), [dialog.to_vec()]);
    assert_eq!(input.focused.as_ref().unwrap().path, field);
    assert_eq!(layout.at_path(&dialog).unwrap().clip, layout.bounds);
    assert_eq!(
        layout.at_path(&[0, 2]).unwrap().bounds,
        closed_layout.at_path(&[0, 2]).unwrap().bounds
    );
    let frame = renderer.snapshot(&opened, 640, 390, 1.0, &input).unwrap();
    assert_ne!(&frame.rgba[..4], &before.rgba[..4]);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("dialog-demo.png"))
            .unwrap();
    }

    let backdrop = Point { x: 22.0, y: 63.0 };
    input.pointer_move(&opened, &layout, backdrop);
    assert!(input.hovered.is_none());
    assert!(input.dialog_pointer_press(&layout));
    assert_eq!(input.focused.as_ref().unwrap().path, field);
    let body = layout.at_path(&field).unwrap().bounds;
    input.pointer_move(
        &opened,
        &layout,
        Point {
            x: body.x + 8.0,
            y: body.y + 8.0,
        },
    );
    assert!(input.dialog_pointer_release(&opened, &layout).is_none());
    assert!(input.pointer_release_target().is_none());
    for _ in 0..6 {
        input.focus_next(&opened, &layout, false);
        assert!(input.focused.as_ref().unwrap().path.starts_with(&dialog));
    }

    press(&mut input, &opened, &layout, &help_button);
    assert!(ui.dispatch_at(&opened, &help_button, "clicked"));
    let stacked = ui.render_shared();
    let layout = renderer.layout_with_input(&stacked, viewport, &input);
    input.reconcile(&stacked, &layout);
    assert_eq!(input.dialog_layers(&layout).last(), Some(help.as_slice()));
    assert!(input.focused.as_ref().unwrap().path.starts_with(&help));
    let escape = input.dialog_escape(&stacked, &layout).unwrap();
    assert_eq!(escape.path, help);
    assert!(ui.control_at(&stacked, &escape.path, escape.action));
    let opened = ui.render_shared();
    let layout = renderer.layout_with_input(&opened, viewport, &input);
    input.reconcile(&opened, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, help_button);

    assert!(ui.edit_at(&opened, &field, "已重命名".into()));
    let edited = ui.render_shared();
    let layout = renderer.layout_with_input(&edited, viewport, &input);
    input.reconcile(&edited, &layout);
    press(&mut input, &edited, &layout, &accept);
    let action = input
        .dialog_button(&edited, &layout, input.focused.as_ref().unwrap())
        .unwrap();
    assert_eq!(action.action, ControlAction::Dialog(DialogRole::Accept));
    assert!(ui.control_at(&edited, &action.path, action.action));
    assert!(!ui.control_at(&edited, &action.path, action.action));
    assert_eq!(ui.get_saved(), "已重命名");
    assert_eq!(ui.get_accepted_count(), 1);
    let closed = ui.render_shared();
    let layout = renderer.layout_with_input(&closed, viewport, &input);
    input.reconcile(&closed, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, opener);

    ui.set_rename_open(true);
    ui.set_outside_closes(false);
    for enabled in [false, true] {
        ui.set_outside_closes(enabled);
        let opened = ui.render_shared();
        let layout = renderer.layout_with_input(&opened, viewport, &input);
        input.reconcile(&opened, &layout);
        input.pointer_move(&opened, &layout, backdrop);
        assert!(input.dialog_pointer_press(&layout));
        let action = input.dialog_pointer_release(&opened, &layout);
        assert_eq!(action.is_some(), enabled);
        if let Some(action) = action {
            assert!(ui.control_at(&opened, &action.path, action.action));
        }
    }
    assert_eq!(ui.get_rejected_count(), 1);
    assert_eq!(ui.get_background_clicks(), 0);
}

#[test]
fn drawer_swipe_opens_the_panel_and_shades_the_window() {
    use std::time::{Duration, Instant};
    use xrack_layout::{Rect, ScrollGestureKind};

    let mut renderer = test_renderer().unwrap();
    let mut ui = DialogDemo::new();
    let viewport = Size::new(640.0, 390.0);
    let mut input = Interaction::default();
    let path = [0, 4];
    let scene = ui.render_shared();
    assert!(scene.at_path(&path).unwrap().children.is_empty());
    let before = renderer.snapshot(&scene, 640, 390, 1.0, &input).unwrap();
    let now = Instant::now();
    let from = Point { x: 4.0, y: 120.0 };
    let short = Point { x: 44.0, y: 120.0 };
    assert!(input.begin_scroll_gesture(
        &scene,
        &before.layout,
        from,
        now,
        ScrollGestureKind::Touch
    ));
    assert!(input.move_scroll_gesture(
        &scene,
        &before.layout,
        short,
        now + Duration::from_millis(30)
    ));
    let opening = renderer.snapshot(&scene, 640, 390, 1.0, &input).unwrap();
    assert!(opening.layout.dialog_paths().is_empty());
    assert_eq!(ui.get_drawer_opens(), 0);
    assert_ne!(opening.pixel(8, 376), before.pixel(8, 376));
    assert_ne!(opening.pixel(630, 376), before.pixel(630, 376));
    let cancelled = input.end_scroll_gesture(
        &scene,
        &opening.layout,
        short,
        now + Duration::from_millis(50),
    );
    assert!(cancelled.scrolled && !cancelled.tap && cancelled.control.is_none());
    let restored = renderer.snapshot(&scene, 640, 390, 1.0, &input).unwrap();
    assert_same_pixels(&restored, &before);
    assert!(input.begin_scroll_gesture(
        &scene,
        &before.layout,
        from,
        now,
        ScrollGestureKind::MousePan
    ));
    let action = input
        .end_scroll_gesture(
            &scene,
            &before.layout,
            Point { x: 115.0, y: 120.0 },
            now + Duration::from_millis(50),
        )
        .control
        .unwrap();
    assert_eq!(action.path, path);
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_drawer_opens(), 1);
    let opened = ui.render_shared();
    let layout = renderer.layout_with_input(&opened, viewport, &input);
    input.reconcile(&opened, &layout);
    assert_eq!(
        layout.at_path(&path).unwrap().bounds,
        Rect::new(0.0, 0.0, 320.0, 390.0)
    );
    assert_eq!(input.focused.as_ref().unwrap().id, Some("drawer-rename"));
    let frame = renderer.snapshot(&opened, 640, 390, 1.0, &input).unwrap();
    assert_eq!(frame.pixel(8, 376), Some([0x27, 0x37, 0x51, 255]));
    assert_eq!(opening.pixel(8, 376), frame.pixel(8, 376));
    assert_ne!(frame.pixel(630, 376), before.pixel(630, 376));
    assert_ne!(frame.pixel(630, 376), opening.pixel(630, 376));
    let from = Point { x: 314.0, y: 120.0 };
    let short = Point { x: 284.0, y: 120.0 };
    assert!(input.begin_scroll_gesture(&opened, &layout, from, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&opened, &layout, short, now + Duration::from_millis(30)));
    let closing = renderer.snapshot(&opened, 640, 390, 1.0, &input).unwrap();
    assert_eq!(closing.layout.at_path(&path).unwrap().bounds.x, -30.0);
    assert_ne!(closing.pixel(306, 376), frame.pixel(306, 376));
    assert_eq!(ui.get_drawer_closes(), 0);
    input.cancel_scroll_gesture();
    let restored = renderer.snapshot(&opened, 640, 390, 1.0, &input).unwrap();
    assert_same_pixels(&restored, &frame);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("drawer.png"))
            .unwrap();
    }
    input.pointer_move(&opened, &layout, Point { x: 605.0, y: 340.0 });
    assert!(input.dialog_pointer_press(&layout));
    let close = input.dialog_pointer_release(&opened, &layout).unwrap();
    assert_eq!(close.action, ControlAction::Drawer(false));
    assert!(ui.control_at(&opened, &close.path, close.action));
    assert_eq!(ui.get_drawer_closes(), 1);
    assert!(
        ui.render_shared()
            .at_path(&path)
            .unwrap()
            .children
            .is_empty()
    );
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn mixed_instanced_rounded_fills_preserve_overlapping_siblings()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut painter = Renderer::with_device(gpu)?;
    painter.set_rectangle_optimization_enabled(false);
    let input = Interaction::default();
    // Reverse draw order on alternating rows while keeping their geometry.
    for spacing in [21, 14, 9] {
        let mut scene = Node::new("Window", None);
        scene.write_input("background", Color(0xffffffff));
        for index in 0..600 {
            if index == 300 && spacing == 9 {
                // Exercise the normal paint bindings between two palette draws.
                let mut path = Node::new("Path", None);
                for (name, value) in [("x", 8.0), ("y", 450.0), ("width", 32.0), ("height", 24.0)] {
                    path.write_input(name, Length(value));
                }
                path.write_input("commands", "M2 2 H30 V10 H13 V20 H2 Z".to_owned());
                path.write_input("fill", Color(0x5678adff));
                scene.push_child(path);
            }
            let mut tile = Node::new("Rectangle", None);
            let row = index / 30;
            let column = if row % 2 == 0 {
                index % 30
            } else {
                29 - index % 30
            };
            let slot = row * 30 + column;
            let overlap = if spacing == 21 && slot % 37 == 8 && column != 0 {
                12.0
            } else {
                0.0
            };
            let shift = (slot * 27 % 1000) as f64 / 1000.0;
            for (name, value) in [
                (
                    "x",
                    (column * spacing + 3 + slot % 5) as f64 + shift - overlap,
                ),
                ("y", (row * 22 + 3 + (slot * 3) % 5) as f64 + shift),
                ("width", 12.0 + (slot % 3) as f64),
                ("height", 14.0 + (slot / 3 % 2) as f64),
                ("border-radius", 1.5 + (slot % 2) as f64),
            ] {
                tile.write_input(name, Length(value));
            }
            let colors = [0x2868_d4c8, 0xb83c_5ade, 0x25a7_6aff, 0xdd9b_28e6];
            tile.write_input("background", Color(colors[index % 4]));
            scene.push_child(tile);
        }

        for fading in [false, true] {
            if fading {
                for (index, tile) in scene.children_mut().iter_mut().enumerate() {
                    if tile.kind != ItemKind::Rectangle {
                        continue;
                    }
                    tile.write_input("opacity", (0.50 + (index % 8) as f64 * 0.05));
                }
            }
            let [width, height] = [1280, 960];
            let mut output = None;
            let profile = xrack_runtime::update_profile::measure(|| {
                output = Some(renderer.snapshot(&scene, width, height, 2.0, &input));
            })
            .ok_or("missing profile of mixed rounded fills")?;
            let output = output.ok_or("missing mixed rounded frame")??;
            assert_batched_fills(&profile, scene.children.len());
            let reference = painter.snapshot(&scene, width, height, 2.0, &input)?;
            assert_eq!(output.layout, reference.layout);
            assert_eq!(output.rgba.len(), reference.rgba.len());
            for (index, (&actual, &expected)) in output.rgba.iter().zip(&reference.rgba).enumerate()
            {
                assert!(
                    actual.abs_diff(expected) <= 2,
                    "mixed rounded fill with spacing {spacing} at ({}, {}), channel {}: {actual} vs {expected}",
                    index / 4 % width as usize,
                    index / 4 / width as usize,
                    index % 4,
                );
            }
        }
    }

    Ok(())
}

#[test]
fn opaque_window_background_clear_matches_the_regular_painter() {
    use xrack_runtime::{Brush, Color, Length, Node};

    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    let mut child = Node::new("Rectangle", None);
    child.write_input("x", Length(8.0));
    child.write_input("y", Length(4.0));
    child.write_input("width", Length(24.0));
    child.write_input("height", Length(18.0));
    child.write_input("background", Color(0x33dd_6677));
    scene.push_child(child);
    for (color, opacity, radius, viewport) in [
        (Color(0x2255_88ff), 1.0, 0.0, Size::new(80.0, 48.0)),
        (Color(0x2255_8880), 1.0, 0.0, Size::new(80.0, 48.0)),
        (Color(0x2255_88ff), 0.6, 0.0, Size::new(80.0, 48.0)),
        (Color(0x2255_88ff), 1.0, 10.0, Size::new(80.0, 48.0)),
        (Color(0x2255_88ff), 1.0, 0.0, Size::new(60.0, 40.0)),
    ] {
        scene.write_input("opacity", opacity);
        scene.write_input("border-radius", Length(radius));
        scene.write_input("background", Brush::Solid(color));
        let mut layout = renderer.layout_with_input(&scene, viewport, &input);
        let solid = renderer
            .snapshot_prepared(&scene, layout.clone(), 160, 96, 2.0, &input)
            .unwrap();

        // Clipping one device-pixel column makes the same brush use the
        // regular painter and leaves the rest of the frame comparable.
        layout.clip.width = layout.clip.width.min(79.5);
        let reference = renderer
            .snapshot_prepared(&scene, layout, 160, 96, 2.0, &input)
            .unwrap();
        let backdrop = xrack_renderer_wgpu::Theme::default().window.0.to_be_bytes();
        assert_eq!(reference.pixel(159, 50), Some(backdrop));
        for (actual, expected) in solid
            .rgba
            .chunks_exact(640)
            .zip(reference.rgba.chunks_exact(640))
        {
            assert_eq!(&actual[..636], &expected[..636]);
        }
        if opacity == 1.0 && color.0 & 0xff == 0xff && radius == 0.0 && viewport.width == 80.0 {
            assert_eq!(solid.pixel(159, 50), Some(color.0.to_be_bytes()));
        }
    }
}

#[test]
fn preview_drag_commits_deferred_numeric_values_only_on_release() {
    use controls_ui::SnapSlidersDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{Component, Orientation};

    let ui = SnapSlidersDemo::new();
    let mut renderer = test_renderer().unwrap();
    let (_, layout) = renderer.prepare_scene(
        &ui,
        ui.render_shared(),
        Size::new(500.0, 290.0),
        &Interaction::default(),
    );
    let geometry = SliderGeometry::new(
        layout.at_path(&[0, 3]).unwrap().bounds,
        Orientation::Horizontal,
    );
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    let original = preview.render_animated(&mut renderer).unwrap().to_vec();
    assert!(preview.begin_pointer(geometry.position(0.2)));
    assert!(preview.move_pointer(geometry.position(0.46)));
    let draft = preview.render_animated(&mut renderer).unwrap();
    assert_ne!(draft, original);
    assert_eq!(ui.get_level(), 20.0);
    assert_eq!(ui.get_level_changes(), 0);
    assert!(preview.release_pointer(geometry.position(0.46), false));
    assert_eq!(ui.get_level(), 50.0);
    assert_eq!(ui.get_level_releases(), 1);
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.begin_pointer(geometry.position(0.5)));
    assert!(preview.move_pointer(geometry.position(0.85)));
    assert!(preview.cancel_pointer());
    assert!(!preview.release_pointer(geometry.position(0.85), false));
    assert_eq!(ui.get_level(), 50.0);
    assert_eq!(ui.get_level_releases(), 1);
}

#[test]
fn deferred_slider_paints_the_snapped_preview_before_the_model_changes() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = SnapSlidersDemo::new();
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    let viewport = Size::new(500.0, 290.0);
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    let path = [0, 3];
    let geometry = SliderGeometry::new(
        layout.at_path(&path).unwrap().bounds,
        Orientation::Horizontal,
    );
    let before = renderer.snapshot(&scene, 500, 290, 1.0, &input).unwrap();
    input.pointer_move(&scene, &layout, geometry.position(0.46));
    input.pointer_press_in_scene(&scene, &layout);
    assert!(input.slider_press(&scene, &layout).is_none());
    let preview = renderer.snapshot(&scene, 500, 290, 1.0, &input).unwrap();
    let snapped = geometry.position(0.5);
    assert_ne!(
        before.pixel(snapped.x as u32, snapped.y as u32),
        preview.pixel(snapped.x as u32, snapped.y as u32),
    );
    assert_eq!(ui.get_level(), 20.0);
    assert!(std::rc::Rc::ptr_eq(&scene, &ui.render_shared()));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        preview
            .save_png(std::path::Path::new(&path).join("slider-snap-preview.png"))
            .unwrap();
    }
    let release = input.slider_release(&scene, &layout).unwrap();
    assert!(ui.adjust_range_at(&scene, &release.path, release.action));
    assert_eq!(ui.get_level(), 50.0);
}

#[test]
fn preview_range_gesture_mouse_and_touch_match_in_both_backends() {
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{PointerEvent, Value};

    let mut renderer = test_renderer().unwrap();
    let mut exercise = |mut preview: PreviewScene| {
        let mut frames = Vec::new();
        // Deliver queued gestures on the preview clock before comparing
        // the settled pictures independently of the wall-clock frame rate.
        let mut capture = |preview: &mut PreviewScene| {
            preview.advance(&mut renderer);
            frames.push(preview.render(&mut renderer).unwrap().to_vec());
        };
        let mouse = PointerContact {
            id: 1,
            primary: true,
            event: PointerEvent::default(),
        };
        let touch = PointerContact {
            event: PointerEvent {
                is_touch: true,
                ..Default::default()
            },
            ..mouse
        };
        let start = Point { x: 125., y: 294. };
        let end = Point { x: 471., y: 294. };
        let back = Point { x: 332., y: 294. };
        let up = Point { x: 254., y: 174. };
        capture(&mut preview);
        assert!(preview.press_contact(mouse, start, false));
        assert!(preview.move_contact(mouse, end));
        capture(&mut preview);
        assert!(preview.move_contact(mouse, back));
        assert!(preview.finish_contact(mouse, back, true, false));
        capture(&mut preview);
        let selected = Point { x: 254., y: 280. };
        assert!(preview.press_contact(touch, selected, false));
        assert!(preview.move_contact(touch, up));
        capture(&mut preview);
        assert!(preview.finish_contact(touch, up, false, false));
        capture(&mut preview);
        frames
    };
    let hand = gestures_ui::HandGesturesDemo::new();
    let aot = exercise(PreviewScene::new(Box::new(
        hand.as_weak().upgrade().unwrap(),
    )));
    let live = interpret_example("examples/layout/gestures.xr")
        .create("HandGesturesDemo")
        .unwrap();
    let interpreted = exercise(PreviewScene::new(Box::new(live.clone())));
    for (index, name) in ["initial", "sweep", "selected", "armed", "played"]
        .iter()
        .enumerate()
    {
        if let Ok(output) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::Path::new(&output).join(format!("gesture-{name}.png")),
                &aot[index],
            )
            .unwrap();
        }
        assert!(aot[index] == interpreted[index], "preview mismatch: {name}");
        if index > 0 {
            assert!(aot[index] != aot[index - 1], "unchanged preview: {name}");
        }
    }
    // The top of an armed card must remain visible above its resting strip.
    let armed = xrack_assets::decode_png(&aot[3]).unwrap();
    let corner = (armed.size[0] as usize * 192 + 150) * 4;
    assert_eq!(&armed.rgba[corner..corner + 4], &[0xff, 0xde, 0x91, 0xff]);
    assert_eq!(hand.get_played(), "4    5    6    7");
    assert_eq!(hand.get_submissions(), 1);
    assert_eq!(hand.get_taps(), 0);
    assert_eq!(
        live.get("played").unwrap(),
        Value::String(hand.get_played())
    );
    assert_eq!(live.get("submissions").unwrap(), Value::Int(1));
    assert_eq!(live.get("taps").unwrap(), Value::Int(0));
    assert_eq!(live.take_error(), None);
}

#[test]
fn preview_uses_shared_internal_and_file_drop_routing() {
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{DragAction, KeyModifiers, PointerEvent};

    let mut renderer = test_renderer().unwrap();
    let card = DragDropDemo::new();
    let mut preview = PreviewScene::new(Box::new(card.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            modifiers: KeyModifiers {
                control: true,
                ..Default::default()
            },
            ..Default::default()
        },
    };
    let start = Point { x: 102.0, y: 117.0 };
    let target = Point { x: 420.0, y: 117.0 };
    preview.press_contact(contact, start, false);
    assert!(preview.move_contact(contact, target));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(card.get_trace(), "start-enter");
    assert!(preview.finish_contact(contact, target, false, false));
    assert_eq!(card.get_received(), "XR-42");
    assert_eq!(card.get_result(), DragAction::Copy);
    assert_eq!(card.get_trace(), "start-enter-drop-finish");

    let files = FileDropDemo::new();
    let mut preview = PreviewScene::new(Box::new(files.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    let point = Point { x: 120.0, y: 110.0 };
    let path = std::env::temp_dir()
        .join("photo.png")
        .to_string_lossy()
        .into_owned();
    assert!(preview.file_drag(1, point, vec![path.clone()], false));
    assert_eq!(files.get_preview(), std::slice::from_ref(&path));
    assert!(preview.file_drag(1, point, vec![path.clone()], true));
    assert_eq!(files.get_paths(), [path]);
    assert_eq!(files.get_batches(), 1);
    assert!(files.get_preview().is_empty());
}

#[test]
fn preview_table_range_drag_supports_copy_and_followup_keyboard_selection() {
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{Component, KeyEvent, KeyModifiers, PointerEvent, SelectionTarget};

    let mut ui = TableDemo::new();
    ui.set_records(["first", "second", "third"].map(str::to_owned).to_vec());
    ui.set_target(SelectionTarget::Cells);
    let mut renderer = test_renderer().unwrap();
    let (_, layout) = renderer.prepare_scene(
        &ui,
        ui.render_shared(),
        Size::new(560.0, 370.0),
        &Interaction::default(),
    );
    let table = layout.at_path(&[0, 2]).unwrap();
    let x = table.table.as_ref().unwrap().columns[0].x + 75.0;
    let start = Point {
        x,
        y: table.children[0].bounds.y + 16.0,
    };
    let end = Point {
        x,
        y: table.children[1].bounds.y + 16.0,
    };
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent::default(),
    };
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.press_contact(contact, start, false));
    assert!(preview.move_contact(contact, end));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_count(), 0);
    assert!(preview.finish_contact(contact, end, false, false));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_count(), 2);

    let control = KeyModifiers {
        control: true,
        ..Default::default()
    };
    let key = |name: &str, modifiers| KeyEvent {
        key: name.into(),
        modifiers,
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &key("c", control), true));
    assert_eq!(
        preview.take_clipboard_request().unwrap().text.as_deref(),
        Some("first\nsecond")
    );
    assert!(preview.keyboard(&mut renderer, &key("a", control), true));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_count(), 6);

    assert!(preview.keyboard(&mut renderer, &key("Escape", KeyModifiers::default()), true));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_count(), 0);
    assert!(preview.keyboard(
        &mut renderer,
        &key("ArrowDown", KeyModifiers::default()),
        true
    ));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_count(), 1);
}

#[test]
fn preview_scrollbar_keeps_capture_until_release_and_uses_keyboard_focus() {
    use list_ui::StandaloneScrollDemo;
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{KeyEvent, PointerEvent};

    let mut ui = StandaloneScrollDemo::new();
    ui.set_snap_on_release(true);
    let mut renderer = test_renderer().unwrap();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent::default(),
    };
    preview.render_animated(&mut renderer).unwrap();
    let start = Point { x: 295.0, y: 34.0 };
    let end = Point { x: 330.0, y: 97.0 };
    assert!(preview.press_contact(contact, start, false));
    assert_eq!(ui.get_position(), 0.0);
    assert!(preview.move_contact(contact, end));
    let drag_position = ui.get_position();
    assert!(drag_position > 0.3 && drag_position < 0.7);
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.finish_contact(contact, end, false, false));
    let snapped = ui.get_position() / 0.125;
    assert_eq!(snapped, snapped.round());
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.keyboard(
        &mut renderer,
        &KeyEvent {
            key: "End".into(),
            ..Default::default()
        },
        true
    ));
    assert_eq!(ui.get_position(), 0.75);
}

#[test]
fn preview_table_column_resize_updates_the_live_layout_after_pointer_capture() {
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{Component, PointerEvent};

    let mut ui = TableDemo::new();
    ui.set_records((0..20).map(|row| format!("Row {row}")).collect());
    let mut renderer = test_renderer().unwrap();
    let viewport = Size::new(560.0, 370.0);
    let input = Interaction::default();
    let (_, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let table = layout.at_path(&[0, 2]).unwrap().table.as_ref().unwrap();
    let before = table.columns[0].width;
    let start = Point {
        x: table.columns[0].x + before - 1.0,
        y: table.header.y + 10.0,
    };
    let end = Point {
        x: start.x + 42.0,
        y: start.y,
    };
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent::default(),
    };
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.press_contact(contact, start, false));
    assert!(preview.move_contact(contact, end));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.finish_contact(contact, end, false, false));
    preview.render_animated(&mut renderer).unwrap();
    let (_, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = layout
        .at_path(&[0, 2])
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .columns[0]
        .width;
    assert_eq!(after, before + 42.0);
    assert_eq!(ui.get_selected_count(), 0);
}

#[test]
fn preview_table_header_reorder_keeps_unclaimed_clicks_and_alt_sort() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{Component, KeyModifiers, PointerEvent, SelectionTarget};

    let mut ui = TableDemo::new();
    ui.set_records(vec!["first".into(), "second".into()]);
    ui.set_target(SelectionTarget::Columns);
    let sorts = Rc::new(RefCell::new(Vec::new()));
    ui.on_sort_requested({
        let sorts = sorts.clone();
        move |column, descending| sorts.borrow_mut().push((column, descending))
    });
    let mut renderer = test_renderer().unwrap();
    let size = Size::new(560.0, 370.0);
    let input = Interaction::default();
    let path = [0, 2];
    let prepare = |renderer: &mut Renderer, ui: &TableDemo| {
        renderer.prepare_scene(ui, ui.render_shared(), size, &input)
    };
    let (_, layout) = prepare(&mut renderer, &ui);
    let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let header_point =
        |geometry: &xrack_layout::TableGeometry, index: usize, fraction: f32| Point {
            x: geometry.columns[index].x + geometry.columns[index].width * fraction,
            y: geometry.header.y + geometry.header.height * 0.5,
        };
    let start = header_point(table, 0, 0.5);
    let end = header_point(table, 1, 0.85);
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent::default(),
    };
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.press_contact(contact, start, false));
    assert!(preview.move_contact(contact, end));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.finish_contact(contact, end, false, false));
    preview.render_animated(&mut renderer).unwrap();

    let (scene, layout) = prepare(&mut renderer, &ui);
    assert_eq!(
        scene
            .at_path(&path)
            .unwrap()
            .table_columns()
            .order
            .visual_index(2, 0),
        Some(1)
    );
    assert!(sorts.borrow().is_empty());
    let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let sortable = header_point(table, 0, 0.5);
    assert!(preview.press_contact(contact, sortable, false));
    assert!(preview.finish_contact(contact, sortable, true, false));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_selected_count(), 1);
    assert!(sorts.borrow().is_empty());

    let alt = PointerContact {
        event: PointerEvent {
            modifiers: KeyModifiers {
                alt: true,
                ..Default::default()
            },
            ..Default::default()
        },
        ..contact
    };
    assert!(preview.press_contact(alt, sortable, false));
    assert!(preview.finish_contact(alt, sortable, true, false));
    assert_eq!(sorts.borrow().as_slice(), &[(0, false)]);
}

#[test]
fn preview_table_row_reorder_keeps_the_moved_key_and_cancels_without_reordering() {
    use table_ui::{InventoryRow, StandardTableDemo};
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{Component, KeyEvent, KeyModifiers, Length, PointerEvent};

    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        (0..8)
            .map(|row| InventoryRow {
                name: format!("Row {row}"),
                ..Default::default()
            })
            .collect(),
    );
    ui.set_row_header_size(Length(36.0));
    ui.set_move_rows(true);
    ui.set_current(0);
    let first = ui.model_inventory().row_key(0).unwrap();
    let mut renderer = test_renderer().unwrap();
    let size = Size::new(620.0, 380.0);
    let input = Interaction::default();
    let path = [0, 1];
    let prepare = |renderer: &mut Renderer, ui: &StandardTableDemo| {
        renderer.prepare_scene(ui, ui.render_shared(), size, &input)
    };
    let row_point = |layout: &xrack_layout::LayoutNode, row: usize, fraction: f32| {
        let item = layout.at_path(&path).unwrap();
        let gutter = item.table.as_ref().unwrap().row_header;
        let row = item.children[row].bounds;
        Point {
            x: gutter.x + 16.0,
            y: row.y + row.height * fraction,
        }
    };

    let (_, layout) = prepare(&mut renderer, &ui);
    let start = row_point(&layout, 0, 0.5);
    let end = row_point(&layout, 2, 0.85);
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent::default(),
    };
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.press_contact(contact, start, false));
    assert!(preview.move_contact(contact, end));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get_moved_row_to(), -1);
    assert!(preview.finish_contact(contact, end, false, false));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!((ui.get_moved_row_from(), ui.get_moved_row_to()), (0, 2));

    let (scene, layout) = prepare(&mut renderer, &ui);
    let row_keys = |scene: &xrack_runtime::Node| {
        scene
            .at_path(&path)
            .unwrap()
            .children
            .iter()
            .map(|row| row.row_key)
            .collect::<Vec<_>>()
    };
    let after = row_keys(&scene);
    assert_eq!(after[2], Some(first));
    let start = row_point(&layout, 0, 0.5);
    let end = row_point(&layout, 3, 0.85);
    assert!(preview.press_contact(contact, start, false));
    assert!(preview.move_contact(contact, end));
    assert!(preview.finish_contact(contact, end, false, true));
    preview.render_animated(&mut renderer).unwrap();
    let (scene, _) = prepare(&mut renderer, &ui);
    assert_eq!(row_keys(&scene), after);

    let key = KeyEvent {
        key: "ArrowUp".into(),
        modifiers: KeyModifiers {
            alt: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &key, true));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!((ui.get_moved_row_from(), ui.get_moved_row_to()), (2, 1));
    let (scene, _) = prepare(&mut renderer, &ui);
    assert_eq!(row_keys(&scene)[1], Some(first));
}

#[test]
fn preview_multiline_editor_uses_shaped_vertical_navigation_and_wheel_scroll() {
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{Component, KeyEvent, KeyModifiers, Length, WheelEvent};

    let mut ui = BidiEditorDemo::new();
    ui.set_document("same\nsame\nlast".into());
    let mut renderer = test_renderer().unwrap();
    let path = [0, 3];
    let point_at = |renderer: &mut Renderer, ui: &BidiEditorDemo, offset| {
        let input = Interaction::default();
        let (scene, layout) =
            renderer.prepare_scene(ui, ui.render_shared(), Size::new(520.0, 300.0), &input);
        let bounds = layout.at_path(&path).unwrap().bounds;
        let node = scene.at_path(&path).unwrap();
        let value = node.text("text").unwrap();
        let geometry = renderer.text.text_area_layout(node, bounds, value);
        let caret = geometry.caret_point(
            value,
            TextPosition {
                offset,
                trailing: false,
            },
            |text| renderer.text.advance_node(node, text),
        );
        Point {
            x: geometry.area.x + caret.x,
            y: geometry.area.y + caret.y + geometry.line_height * 0.5,
        }
    };
    let point = point_at(&mut renderer, &ui, 1);
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(point);
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.control_navigation_enabled());
    let down = KeyEvent {
        key: "ArrowDown".into(),
        modifiers: KeyModifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let copy = KeyEvent {
        key: "c".into(),
        modifiers: KeyModifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &down, true));
    assert!(preview.keyboard(&mut renderer, &copy, true));
    assert_eq!(
        preview.take_clipboard_request().unwrap().text.as_deref(),
        Some("ame\ns")
    );

    let long = (0..40)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    ui.set_document(long.clone());
    preview.render_animated(&mut renderer).unwrap();
    let top = point_at(&mut renderer, &ui, 0);
    preview.wheel_event_with_renderer(
        &mut renderer,
        top,
        WheelEvent {
            delta_y: Length(180.0),
            ..Default::default()
        },
    );
    preview.render_animated(&mut renderer).unwrap();
    preview.click(top);
    assert!(preview.keyboard(
        &mut renderer,
        &KeyEvent {
            key: "X".into(),
            text: "X".into(),
            ..Default::default()
        },
        true
    ));
    let edited = ui.get_document();
    let insertion = edited.find('X').expect("text inserted");
    assert!(insertion > 0 && insertion < long.len());
    assert_eq!(edited.replacen('X', "", 1), long);
}

#[test]
fn preview_renames_the_selected_rtl_tree_record_with_f2() {
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::KeyEvent;

    let mut renderer = test_renderer().unwrap();
    let ui = interpret_example("examples/tree/tree.xr")
        .create("DirectionalTreeDemo")
        .unwrap();
    let mut preview = PreviewScene::new(Box::new(ui.clone()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(Point { x: 208.0, y: 67.0 });
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("current"), Ok(Value::Int(1)));
    for (key, text) in [("F2", ""), ("s", "s"), ("Enter", "")] {
        assert!(preview.keyboard(
            &mut renderer,
            &KeyEvent {
                key: key.into(),
                text: text.into(),
                ..Default::default()
            },
            true
        ));
        preview.render_animated(&mut renderer).unwrap();
    }
    let Value::RecordList(model) = ui.get("branches").unwrap() else {
        panic!("expected tree model");
    };
    let record = model.model().row(0).unwrap();
    assert_eq!(record.field("label"), Some(&Value::String("s".into())));
}

#[cfg(feature = "media_backend")]
#[test]
fn preview_plays_nonvisual_sound_effect_from_click_and_shortcut() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::KeyEvent;

    xrack_media::install();
    let mut renderer = test_renderer().unwrap();
    let ui = interpret_example("examples/sound_effect/sound_effect.xr")
        .create("SoundDemo")
        .unwrap();
    let mut preview = PreviewScene::new(Box::new(ui.clone()));
    preview.render_animated(&mut renderer).unwrap();
    let (scene, layout, _) = preview.inspect_frame().unwrap();
    assert!(scene.find("confirmation").is_none());
    let column = scene
        .children
        .iter()
        .position(|child| child.kind == ItemKind::VerticalLayout)
        .unwrap();
    let path = [column, 0];
    assert_eq!(scene.at_path(&path).unwrap().element_id(), Some("confirm"));
    let bounds = layout.at_path(&path).unwrap().bounds;
    let point = Point {
        x: bounds.x + bounds.width / 2.0,
        y: bounds.y + bounds.height / 2.0,
    };

    let wait = |preview: &mut PreviewScene, renderer: &mut Renderer, playing| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            preview.advance(renderer);
            assert_eq!(ui.get("sound-error"), Ok(Value::String(String::new())));
            if ui.get("sound-ready") == Ok(Value::Bool(true))
                && ui.get("sound-playing") == Ok(Value::Bool(playing))
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected sound-playing={playing}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&mut preview, &mut renderer, false);
    preview.click(point);
    wait(&mut preview, &mut renderer, true);
    wait(&mut preview, &mut renderer, false);
    assert!(preview.keyboard(
        &mut renderer,
        &KeyEvent {
            key: "F2".into(),
            ..Default::default()
        },
        true
    ));
    wait(&mut preview, &mut renderer, true);
}

#[test]
fn preview_grid_keeps_modifier_selection_separate_from_item_activation() {
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{KeyEvent, KeyModifiers, PointerButton, PointerEvent};

    let mut renderer = test_renderer().unwrap();
    let ui = interpret_example("examples/list/list.xr")
        .create("MultiSelectDemo")
        .unwrap();
    let mut preview = PreviewScene::new(Box::new(ui.clone()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(Point { x: 280.0, y: 92.0 });
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("tile-key"), Ok(Value::Int(10)));
    assert_eq!(ui.get("opened"), Ok(Value::Int(1)));
    let second = Point { x: 426.0, y: 92.0 };
    let contact = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            modifiers: KeyModifiers {
                control: true,
                ..Default::default()
            },
            ..Default::default()
        },
    };
    preview.press_contact(contact, second, false);
    preview.finish_contact(contact, second, true, false);
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("tile-key"), Ok(Value::Int(30)));
    assert_eq!(ui.get("grid-selection"), Ok(Value::Int(2)));
    assert_eq!(ui.get("opened"), Ok(Value::Int(1)));

    let key = KeyEvent {
        key: "ArrowDown".into(),
        modifiers: KeyModifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &key, true));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("tile-key"), Ok(Value::Int(50)));
    assert_eq!(ui.get("grid-selection"), Ok(Value::Int(3)));
    assert_eq!(ui.get("opened"), Ok(Value::Int(1)));
    preview.click(Point { x: 270.0, y: 51.0 });
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("actual-grid-selection"), Ok(Value::Int(6)));
    assert_eq!(ui.get("actual-list-selection"), Ok(Value::Int(6)));
    preview.click(Point { x: 404.0, y: 51.0 });
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("actual-grid-selection"), Ok(Value::Int(0)));
    assert_eq!(ui.get("actual-list-selection"), Ok(Value::Int(0)));
    assert_eq!(ui.get("tile-key"), Ok(Value::Int(50)));
}
