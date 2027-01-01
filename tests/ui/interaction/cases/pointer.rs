use crate::*;

#[test]
fn wheel_handlers_use_local_coordinates_bubble_and_keep_default_scrolling() {
    use layout_ui::WheelDemo;
    use xrack_runtime::{EventResult, KeyModifiers, Length, WheelEvent};
    let mut ui = WheelDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(460.0, 300.0);
    let prepare = |ui: &WheelDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    let bounds = layout.at_path(&[1, 0, 0]).unwrap().bounds;
    let point = Point {
        x: bounds.x + 80.0,
        y: bounds.y + 60.0,
    };
    input.pointer_move(&scene, &layout, point);
    let zoom = WheelEvent {
        delta_y: Length(-120.0),
        modifiers: KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
        ..WheelEvent::default()
    };
    let route = input.wheel_route(&scene, &layout, zoom).unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Accept);
    assert_eq!((ui.get_inner_events(), ui.get_outer_events()), (1, 0));
    assert_eq!(
        (ui.get_last_x(), ui.get_last_y()),
        (Length(80.0), Length(60.0))
    );
    assert_eq!(ui.get_zoom(), 1.5);
    assert_eq!(ui.get_pan_x(), Length(-40.0));
    assert_eq!(ui.get_pan_y(), Length(-30.0));
    assert!(input.scroll_offsets().is_empty());

    let (scene, layout) = prepare(&ui, &input);
    let scroll = WheelEvent {
        delta_y: Length(28.0),
        lines_y: 1.0,
        is_line: true,
        ..WheelEvent::default()
    };
    let route = input.wheel_route(&scene, &layout, scroll).unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Reject);
    assert_eq!(ui.get_last_lines(), 1.0);
    assert_eq!((ui.get_inner_events(), ui.get_outer_events()), (2, 1));
    assert!(input.scroll_wheel(&layout, Point { x: 0.0, y: 28.0 }, false));
    assert_eq!(input.scroll_offsets().get(&[1][..]), Some(&28.0));

    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, point);
    let horizontal = WheelEvent {
        delta_x: Length(20.0),
        ..WheelEvent::default()
    };
    let route = input.wheel_route(&scene, &layout, horizontal).unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Reject);
    assert_eq!((ui.get_inner_events(), ui.get_outer_events()), (2, 2));
    ui.set_zoom_enabled(false);
    let (scene, layout) = prepare(&ui, &input);
    let route = input.wheel_route(&scene, &layout, zoom).unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Reject);
    assert_eq!((ui.get_inner_events(), ui.get_outer_events()), (2, 3));

    let mut modal_scene = (*scene).clone();
    let mut dialog = xrack_runtime::Node::new("Dialog", Some("modal"));
    dialog.write_input("open", true);
    dialog.write_input("width", Length(100.0));
    dialog.write_input("height", Length(100.0));
    modal_scene.push_child(dialog);
    let layout = xrack_layout::layout_with_input(&modal_scene, size, &mut FixedText, &input);
    assert!(input.wheel_route(&modal_scene, &layout, zoom).is_none());
}

#[test]
fn touch_area_scroll_routes_to_the_outer_handler_then_default_scroll() {
    use layout_ui::PointerDemo;
    use xrack_runtime::{EventResult, KeyModifiers, Length, WheelEvent};

    let mut ui = PointerDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(420.0, 270.0);
    let prepare = |ui: &PointerDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    let area = layout.at_path(&[1, 0, 0]).unwrap().bounds;
    let point = Point {
        x: area.x + 70.0,
        y: area.y + 35.0,
    };
    input.pointer_move(&scene, &layout, point);
    let event = WheelEvent {
        delta_y: Length(28.0),
        ..Default::default()
    };
    let control = WheelEvent {
        modifiers: KeyModifiers {
            control: true,
            ..Default::default()
        },
        ..event
    };
    let shift = WheelEvent {
        modifiers: KeyModifiers {
            shift: true,
            ..Default::default()
        },
        ..event
    };
    for (payload, expected, inner, outer) in [
        (control, EventResult::Accept, 1, 0),
        (shift, EventResult::Accept, 2, 1),
        (event, EventResult::Reject, 3, 2),
    ] {
        let route = input.wheel_route(&scene, &layout, payload).unwrap();
        assert_eq!(route.dispatch(&mut ui, &scene), expected);
        assert_eq!(
            (ui.get_scroll_events(), ui.get_outer_wheel_events()),
            (inner, outer)
        );
        assert_eq!(
            (ui.get_wheel_x(), ui.get_wheel_y()),
            (Length(70.0), Length(35.0))
        );
    }
    assert!(ui.get_wheel_tint());
    assert!(input.scroll_offsets().is_empty());
    assert!(input.scroll_wheel(&layout, Point { x: 0.0, y: 28.0 }, false));
    assert_eq!(input.scroll_offsets().get(&[1][..]), Some(&28.0));

    let (scene, layout) = prepare(&ui, &input);
    let viewport = layout.at_path(&[1]).unwrap().bounds;
    let clipped = Point {
        x: point.x,
        y: viewport.y - 4.0,
    };
    assert!(layout.at_path(&[1, 0, 0]).unwrap().bounds.contains(clipped));
    input.pointer_move(&scene, &layout, clipped);
    assert!(input.wheel_route(&scene, &layout, control).is_none());

    ui.set_area_enabled(false);
    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, point);
    let route = input.wheel_route(&scene, &layout, control).unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Reject);
    assert_eq!(
        (ui.get_scroll_events(), ui.get_outer_wheel_events()),
        (3, 3)
    );

    ui.set_area_enabled(true);
    let (scene, _) = prepare(&ui, &input);
    let mut scene = scene.as_ref().clone();
    scene.children_mut()[1].children_mut()[0].children_mut()[0]
        .write_input("transform-scale", 1.25);
    let layout = xrack_layout::layout_with_input(&scene, size, &mut FixedText, &input);
    let area = layout.at_path(&[1, 0, 0]).unwrap();
    let local = Point {
        x: area.bounds.x + 72.0,
        y: area.bounds.y + 36.0,
    };
    let transformed = area.map_to_window(local);
    assert_ne!(transformed, local);
    input.pointer_move(&scene, &layout, transformed);
    let route = input.wheel_route(&scene, &layout, control).unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Accept);
    assert!((ui.get_wheel_x().0 - 72.0).abs() < 0.001);
    assert!((ui.get_wheel_y().0 - 36.0).abs() < 0.001);
}

#[test]
fn touch_area_button_filter_routes_press_without_changing_hover_and_wheel() {
    use layout_ui::PointerPassThroughDemo;
    use xrack_layout::HoverObservers;
    use xrack_runtime::{
        CursorShape, EventResult, Length, PointerButton, PointerEvent, PointerEventKind, WheelEvent,
    };

    let size = Size::new(420.0, 210.0);
    let mut driver = UiDriver::new(PointerPassThroughDemo::new(), FixedText, size);
    driver.click("only-secondary");
    driver.click("lower-button");
    assert_eq!(driver.component().get_lower_clicks(), 1);
    assert_eq!(driver.component().get_overlay_clicks(), 0);

    let mut ui = PointerPassThroughDemo::new();
    let mut input = Interaction::default();
    let prepare = |ui: &PointerPassThroughDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    let point = Point { x: 156.0, y: 100.0 };
    let now = Instant::now();
    let (pressed, down) = input
        .begin_pointer_sequence(&scene, &layout, point, PointerEvent::default(), now)
        .unwrap();
    assert!(down.apply(&mut ui, &scene));
    ui.set_secondary_only(true);
    let (scene, layout) = prepare(&ui, &input);
    assert!(!pressed.is_live(&input, &scene, &layout));
    assert!(pressed.cancel(Default::default()).apply(&mut ui, &scene));

    input.pointer_move(&scene, &layout, point);
    let mut hover = HoverObservers::default();
    hover.sync(&input, &scene, &layout, Some(point));
    assert!(ui.get_overlay_hovered());
    assert_eq!(hover.cursor_shape(), CursorShape::Grab);
    let wheel = WheelEvent {
        delta_y: Length(28.0),
        ..Default::default()
    };
    assert_eq!(
        input
            .wheel_route(&scene, &layout, wheel)
            .unwrap()
            .dispatch(&mut ui, &scene),
        EventResult::Accept
    );
    assert_eq!(ui.get_overlay_wheel_events(), 1);
    for button in [PointerButton::Primary, PointerButton::Middle] {
        assert!(
            input
                .begin_pointer_sequence(
                    &scene,
                    &layout,
                    point,
                    PointerEvent {
                        button,
                        ..Default::default()
                    },
                    now
                )
                .is_none()
        );
    }
    let (mut secondary, down) = input
        .begin_pointer_sequence(
            &scene,
            &layout,
            point,
            PointerEvent {
                button: PointerButton::Secondary,
                ..Default::default()
            },
            now,
        )
        .unwrap();
    assert_eq!(secondary.target().id, Some("overlay"));
    assert!(down.apply(&mut ui, &scene));
    let up = secondary
        .sample(
            &input,
            &scene,
            &layout,
            point,
            PointerEventKind::Up,
            Default::default(),
        )
        .unwrap();
    assert!(up.apply(&mut ui, &scene));
    assert_eq!(ui.get_secondary_releases(), 1);

    assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
    assert!(input.end_scroll_gesture(&scene, &layout, point, now).tap);
    input.pointer_move(&scene, &layout, point);
    input.pointer_press_in_scene(&scene, &layout);
    assert_eq!(
        input.pointer_release_target().unwrap().id,
        Some("lower-button")
    );
}

#[test]
fn overlapping_touch_areas_route_middle_and_secondary_to_different_targets() {
    use xrack_runtime::{Length, Node, PointerButton, PointerButtons, PointerEvent};

    let mut scene = Node::new("Window", None);
    let mut editor = Node::new("LineEdit", Some("editor"));
    editor.write_input("width", Length(140.0));
    editor.write_input("height", Length(45.0));
    editor.write_input("text", "hello".to_owned());
    scene.push_child(editor);
    for (id, button) in [
        ("middle", PointerButton::Middle),
        ("right", PointerButton::Secondary),
    ] {
        let mut area = Node::new("TouchArea", Some(id));
        area.write_input("width", Length(140.0));
        area.write_input("height", Length(45.0));
        area.write_input("accepted-buttons", PointerButtons::from([button]));
        area.set_pointer_handle(Some(Default::default()));
        scene.push_child(area);
    }
    let mut input = Interaction::default();
    let size = Size::new(160.0, 100.0);
    let layout = xrack_layout::layout_with_input(&scene, size, &mut FixedText, &input);
    let point = Point { x: 40.0, y: 20.0 };
    let now = Instant::now();
    for (button, id) in [
        (PointerButton::Secondary, "right"),
        (PointerButton::Middle, "middle"),
    ] {
        let event = PointerEvent {
            button,
            ..Default::default()
        };
        let (sequence, _) = input
            .begin_pointer_sequence(&scene, &layout, point, event, now)
            .unwrap();
        assert_eq!(sequence.target().id, Some(id));
    }
    input.pointer_move(&scene, &layout, point);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("editor"));
    assert_eq!(
        input.pointer_hover_target(&scene, &layout).unwrap().id,
        Some("right")
    );
    assert!(!input.open_context_menu(&scene, &layout, false));

    scene.children_mut()[2].write_input(
        "accepted-buttons",
        PointerButtons::from([PointerButton::Primary]),
    );
    let layout = xrack_layout::layout_with_input(&scene, size, &mut FixedText, &input);
    input.pointer_move(&scene, &layout, point);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("right"));
    assert!(input.pointer_context_menu_changes_focus(&scene, &layout));
    assert!(input.open_context_menu(&scene, &layout, false));
    assert_eq!(input.focused.as_ref().unwrap().id, Some("editor"));
}

#[test]
fn hit_test_uses_each_touch_areas_local_coordinates_even_with_a_shared_handle() {
    use xrack_runtime::{Length, Node, PointerButton, PointerEvent, PointerHandle, PointerHitTest};

    let mut scene = Node::new("Window", None);
    let shared = PointerHandle::default();
    for (id, x) in [("lower", 0.0), ("upper", 20.0)] {
        let mut area = Node::new("TouchArea", Some(id));
        area.write_input("x", Length(x));
        area.write_input("width", Length(120.0));
        area.write_input("height", Length(40.0));
        area.set_pointer_handle(Some(shared.clone()));
        area.set_pointer_hit_test(PointerHitTest::new(move |point| {
            if id == "upper" {
                point.x.0 < 40.0
            } else {
                point.x.0 >= 20.0
            }
        }));
        scene.push_child(area);
    }
    let input = Interaction::default();
    let layout =
        xrack_layout::layout_with_input(&scene, Size::new(160.0, 80.0), &mut FixedText, &input);
    let event = PointerEvent {
        button: PointerButton::Primary,
        ..Default::default()
    };
    for (x, expected) in [(10.0, None), (50.0, Some("upper")), (75.0, Some("lower"))] {
        let point = Point { x, y: 20.0 };
        let target = input
            .begin_pointer_sequence(&scene, &layout, point, event, Instant::now())
            .and_then(|(sequence, _)| sequence.target().id);
        assert_eq!(target, expected);
    }
}

#[test]
fn disabled_touch_area_passes_input_to_siblings_and_keeps_children_active() {
    use layout_ui::PointerPassThroughDemo;
    use xrack_layout::HoverObservers;
    use xrack_runtime::{EventResult, Length, WheelEvent};

    let size = Size::new(420.0, 210.0);
    let mut driver = UiDriver::new(PointerPassThroughDemo::new(), FixedText, size);
    driver.click("overlay");
    assert_eq!(driver.component().get_overlay_clicks(), 1);
    assert_eq!(driver.component().get_lower_clicks(), 0);
    driver.click("enable-overlay");
    assert!(!driver.component().get_overlay_enabled());
    driver.click("lower-button");
    driver.click("child-button");
    assert_eq!(driver.component().get_overlay_clicks(), 1);
    assert_eq!(driver.component().get_lower_clicks(), 1);
    assert_eq!(driver.component().get_child_clicks(), 1);

    let mut ui = PointerPassThroughDemo::new();
    let mut input = Interaction::default();
    let mut observers = HoverObservers::default();
    let point = Point { x: 156.0, y: 100.0 };
    let event = WheelEvent {
        delta_y: Length(28.0),
        ..Default::default()
    };
    for enabled in [true, false] {
        ui.set_overlay_enabled(enabled);
        let (scene, layout) =
            prepare_scene_with_input(&ui, ui.render_shared(), size, &mut FixedText, &input);
        input.pointer_move(&scene, &layout, point);
        for delivery in observers.sync(&input, &scene, &layout, Some(point)) {
            delivery.apply(&mut ui, &scene);
        }
        assert_eq!(ui.get_overlay_hovered(), enabled);
        assert_eq!(ui.get_lower_hovered(), !enabled);
        assert_eq!(
            input
                .wheel_route(&scene, &layout, event)
                .unwrap()
                .dispatch(&mut ui, &scene),
            EventResult::Accept
        );
        let now = Instant::now();
        assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
        assert!(input.end_scroll_gesture(&scene, &layout, point, now).tap);
        input.pointer_move(&scene, &layout, point);
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert_eq!(
            target.id,
            Some(if enabled { "overlay" } else { "lower-button" })
        );
    }
    assert_eq!(ui.get_overlay_wheel_events(), 1);
    assert_eq!(ui.get_lower_wheel_events(), 1);
}

#[test]
fn hover_state_tracks_nested_geometry_and_leaves_click_delivery_to_children() {
    use layout_ui::HoverDemo;
    use xrack_layout::HoverObservers;
    use xrack_runtime::{CursorShape, Length};
    let mut ui = HoverDemo::new();
    let mut input = Interaction::default();
    let mut observers = HoverObservers::default();
    let size = Size::new(420.0, 240.0);
    let prepare = |ui: &HoverDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input)
    };
    let (_, layout) = prepare(&ui, &input);
    let button = layout.at_path(&[1, 0, 0, 0]).unwrap().bounds;
    let point = Point {
        x: button.x + 30.0,
        y: button.y + 15.0,
    };
    let sync = |ui: &mut HoverDemo, input: &Interaction, observers: &mut HoverObservers, point| {
        let (scene, layout) = prepare(ui, input);
        for delivery in observers.sync(input, &scene, &layout, point) {
            delivery.apply(ui, &scene);
        }
    };

    sync(&mut ui, &input, &mut observers, Some(point));
    assert!(ui.get_area_hovered() && ui.get_button_hovered());
    assert_eq!(observers.cursor_shape(), CursorShape::Pointer);
    assert!(ui.get_both_on_entry());
    assert_eq!((ui.get_area_entries(), ui.get_button_entries()), (1, 1));
    assert_eq!(
        (ui.get_position_x(), ui.get_position_y()),
        (Length(56.0), Length(79.0))
    );
    sync(&mut ui, &input, &mut observers, Some(point));
    assert_eq!(ui.get_button_moves(), 0);
    let point = Point {
        x: point.x + 8.0,
        y: point.y,
    };
    sync(&mut ui, &input, &mut observers, Some(point));
    assert_eq!(ui.get_button_moves(), 1);

    ui.set_block_inner(true);
    sync(&mut ui, &input, &mut observers, Some(point));
    assert!(!ui.get_area_hovered() && ui.get_button_hovered());
    assert_eq!(ui.get_area_exits(), 1);
    assert_eq!(ui.get_position_x(), Length(0.0));
    ui.set_block_inner(false);
    ui.set_inner_offset(Length(150.0));
    sync(&mut ui, &input, &mut observers, Some(point));
    assert!(ui.get_area_hovered() && !ui.get_button_hovered());
    assert_eq!(ui.get_button_exits(), 1);
    ui.set_inner_offset(Length(0.0));
    sync(&mut ui, &input, &mut observers, Some(point));
    assert_eq!(ui.get_button_entries(), 2);
    ui.set_inner_enabled(false);
    sync(&mut ui, &input, &mut observers, Some(point));
    assert!(!ui.get_button_hovered());
    assert_eq!(ui.get_button_exits(), 2);
    assert_eq!(observers.cursor_shape(), CursorShape::Crosshair);

    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, point);
    input.pointer_press_in_scene(&scene, &layout);
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.id, Some("preview"));
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert_eq!(ui.get_clicks(), 1);
    assert!(ui.get_preview_open());
    sync(&mut ui, &input, &mut observers, Some(point));
    assert!(!ui.get_area_hovered());
    assert_eq!(ui.get_area_exits(), 2);
    ui.set_preview_open(false);
    sync(&mut ui, &input, &mut observers, Some(point));
    assert!(ui.get_area_hovered());
    sync(&mut ui, &input, &mut observers, None);
    assert!(!ui.get_area_hovered());
    assert_eq!(ui.get_area_exits(), 3);
    assert_eq!(observers.cursor_shape(), CursorShape::Auto);
}

#[test]
fn generated_flickable_cancel_flick_stops_its_pending_inertia() {
    use layout_ui::FlickableDemo;
    use xrack_runtime::ScrollRequests;

    let mut ui = FlickableDemo::new();
    let scene = ui.render_shared();
    let viewport = Size::new(360.0, 280.0);
    let now = Instant::now();
    let mut input = Interaction::default();
    let frame = xrack_layout::layout(&scene, viewport, &mut FixedText);
    let start = Point { x: 140.0, y: 122.0 };
    let end = Point { x: 140.0, y: 66.0 };
    assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(20)));
    assert!(ui.get_dragging() && ui.get_moving() && !ui.get_flicking());
    let frame = xrack_layout::layout_with_input(&scene, viewport, &mut FixedText, &input);
    input.end_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(28));
    assert!(!ui.get_dragging() && ui.get_flicking() && ui.get_moving());
    let requests = ScrollRequests::default();
    let _context = requests.enter();
    ui.invoke_stop();
    assert!(input.apply_scroll_requests(&scene, &frame, requests.drain()));
    assert!(!ui.get_flicking() && !ui.get_moving());
    assert!(!input.advance_scroll_motion(&scene, &frame, now + Duration::from_millis(60)));
}

#[test]
fn attached_scroll_bar_snaps_live_and_keeps_nondivisible_endpoints_reachable() {
    use list_ui::ScrollBarsDemo;
    use xrack_runtime::{Length, ScrollSnapMode};

    let mut ui = UiDriver::new(ScrollBarsDemo::new(), FixedText, Size::new(352.0, 272.0));
    ui.update(|component| component.set_snap_mode(ScrollSnapMode::Always));
    assert!(ui.drag_scroll_bar_with("vertical-bar", 0.34, false, |ui| {
        assert!((ui.component().get_vertical().0 + 117.6).abs() < 0.001);
        assert_eq!(ui.component().get_scrolls(), 1);
        true
    }));
    assert_eq!(ui.component().get_scrolls(), 1);
    assert!(ui.drag_scroll_bar("vertical-bar", 0.98, true));
    assert_eq!(ui.component().get_vertical(), Length(-392.0));
    assert_eq!(ui.component().get_scrolls(), 2);
    assert_eq!(ui.scroll_bar_key(NavigationKey::Up), Some(true));
    assert!((ui.component().get_vertical().0 + 215.6).abs() < 0.001);
}

#[test]
fn numeric_controls_adjust_by_wheel_and_yield_to_the_viewport_at_boundaries() {
    use controls_ui::WheelControlsDemo;
    use xrack_layout::WheelAdjustment;
    use xrack_runtime::{KeyModifiers, Length, WheelEvent};

    let mut ui = WheelControlsDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(460.0, 310.0);
    let now = Instant::now();
    let prepare = |ui: &WheelControlsDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input)
    };
    let mut time = now;
    let mut send = |ui: &mut WheelControlsDemo,
                    input: &mut Interaction,
                    path: &[usize],
                    x: f32,
                    event: WheelEvent| {
        let (scene, layout) = prepare(ui, input);
        let bounds = layout.at_path(path).unwrap().bounds;
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: bounds.x + bounds.width * x,
                y: bounds.y + bounds.height * 0.5,
            },
        );
        let adjustment = input.wheel_adjustment(&scene, &layout, event, time);
        time += Duration::from_millis(10);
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
    };
    let slider = [1, 0, 1];
    let half = WheelEvent {
        delta_y: Length(-14.0),
        ..Default::default()
    };
    assert!(matches!(
        send(&mut ui, &mut input, &slider, 0.5, half),
        Some(WheelAdjustment::Pending)
    ));
    assert_eq!(ui.get_slider_value(), 4.0);
    assert!(matches!(
        send(&mut ui, &mut input, &slider, 0.5, half),
        Some(WheelAdjustment::Range(_))
    ));
    assert_eq!(ui.get_slider_value(), 5.0);
    assert_eq!((ui.get_changes(), ui.get_releases()), (1, 0));
    assert!(send(&mut ui, &mut input, &slider, 0.5, half).is_none());

    let lines = |count: f64| WheelEvent {
        is_line: true,
        lines_y: -count,
        delta_y: Length(-28.0 * count),
        ..Default::default()
    };
    let interval = [1, 0, 3];
    let adjusted = send(&mut ui, &mut input, &interval, 0.8, lines(-1.0));
    assert!(
        matches!(adjusted, Some(WheelAdjustment::Range(input)) if input.path.last() == Some(&1))
    );
    assert_eq!((ui.get_interval_start(), ui.get_interval_end()), (2.0, 7.0));
    send(&mut ui, &mut input, &[1, 0, 4], 0.5, lines(3.0));
    assert_eq!(ui.get_dial_value(), 1.0);
    send(&mut ui, &mut input, &[1, 0, 5], 0.5, lines(2.0));
    assert_eq!(ui.get_spin_value(), 14);
    send(&mut ui, &mut input, &[1, 0, 6], 0.5, lines(2.0));
    assert_eq!(ui.get_decimal_value(), 0.0);
    assert_eq!(ui.get_edits(), 2);
    ui.set_spin_read_only(true);
    assert!(send(&mut ui, &mut input, &[1, 0, 5], 0.5, lines(1.0)).is_none());
    assert!(
        send(
            &mut ui,
            &mut input,
            &slider,
            0.5,
            WheelEvent {
                modifiers: KeyModifiers {
                    shift: true,
                    ..Default::default()
                },
                ..lines(-1.0)
            }
        )
        .is_none()
    );
    ui.set_slider_value(0.0);
    assert!(send(&mut ui, &mut input, &slider, 0.5, lines(-1.0)).is_none());
    let (_, layout) = prepare(&ui, &input);
    assert!(input.scroll_wheel(&layout, Point { x: 0.0, y: 28.0 }, false));
    assert_eq!(input.scroll_offsets().get(&[1][..]), Some(&28.0));

    ui.set_wheel_enabled(false);
    assert!(send(&mut ui, &mut input, &interval, 0.8, lines(1.0)).is_none());
}

#[test]
fn release_snapping_respects_touch_cancellation_and_live_control_state() {
    use list_ui::StandaloneScrollDemo;

    let mut ui = UiDriver::new(
        StandaloneScrollDemo::new(),
        FixedText,
        Size::new(352.0, 272.0),
    );
    ui.click("snap-toggle");
    assert!(ui.drag_scroll_bar_with("bar", 0.36, true, |ui| {
        assert!((ui.component().get_position() - 0.27).abs() < 0.000001);
        assert_eq!(ui.component().get_changes(), 1);
        true
    }));
    assert_eq!(ui.component().get_position(), 0.28125);
    assert_eq!(ui.component().get_changes(), 2);

    assert!(ui.drag_scroll_bar_with("bar", 0.18, true, |_| false));
    assert!((ui.component().get_position() - 0.135).abs() < 0.000001);
    assert_eq!(ui.component().get_changes(), 3);
    assert!(ui.drag_scroll_bar_with("bar", 0.64, false, |ui| {
        ui.update(|component| component.set_interactive(false));
        true
    }));
    assert!((ui.component().get_position() - 0.48).abs() < 0.000001);
    assert_eq!(ui.component().get_changes(), 4);
    assert!(!ui.input().scroll_bar_captured());
}

#[test]
fn external_scroll_bars_share_offsets_with_passive_indicators_and_the_viewport() {
    use list_ui::ScrollBarsDemo;
    use xrack_runtime::Length;

    let mut ui = UiDriver::new(ScrollBarsDemo::new(), FixedText, Size::new(352.0, 272.0));
    assert!((ui.component().get_vertical_size() - 1.0 / 3.0).abs() < 1e-12);
    assert_eq!(ui.component().get_vertical_position(), 0.0);
    ui.tab();
    assert_eq!(ui.focused(), Some("vertical-bar"));
    assert!(!ui.drag_scroll_bar("vertical-indicator", 1.0, true));
    assert_eq!(ui.component().get_vertical(), Length(0.0));

    assert!(ui.drag_scroll_bar("vertical-bar", 1.0, false));
    assert_eq!(ui.component().get_vertical(), Length(-392.0));
    assert_eq!(ui.component().get_scrolls(), 1);
    assert!((ui.component().get_vertical_position() - 2.0 / 3.0).abs() < 1e-12);
    assert_eq!(
        ui.component().get_last_scroll_position(),
        ui.component().get_vertical_position()
    );
    let bar = ui.scroll_bar("vertical-bar").unwrap();
    let indicator = ui.scroll_bar("vertical-indicator").unwrap();
    assert_eq!(bar.scroll, indicator.scroll);
    assert_eq!(bar.thumb.y, indicator.thumb.y);
    assert_eq!(ui.scroll_bar_key(NavigationKey::PageUp), Some(true));
    assert_eq!(ui.component().get_vertical(), Length(-196.0));
    assert_eq!(ui.component().get_scrolls(), 2);

    assert!(ui.drag_scroll_bar("horizontal-bar", 1.0, true));
    assert_eq!(ui.focused(), Some("horizontal-bar"));
    assert_eq!(ui.component().get_horizontal(), Length(-260.0));
    assert_eq!(ui.component().get_vertical(), Length(-196.0));
    assert_eq!(ui.component().get_scrolls(), 3);
    ui.update(|component| component.set_readout_axis(Orientation::Horizontal));
    assert_eq!(ui.component().get_readout_size(), 0.5);
    assert_eq!(ui.component().get_readout_position(), 0.5);
    assert!(ui.scroll("canvas", Point { x: 0.0, y: 36.0 }));
    assert_eq!(
        ui.scroll_bar("vertical-indicator").unwrap().scroll.offset,
        232.0
    );
    assert!((ui.component().get_vertical_position() - 232.0 / 588.0).abs() < 1e-12);
    assert_eq!(ui.component().get_readout_position(), 0.5);

    ui.update(|component| component.set_scroll_enabled(false));
    assert!(!ui.drag_scroll_bar("vertical-bar", 1.0, false));
    ui.update(|component| {
        component.set_scroll_enabled(true);
        component.set_canvas_height(Length(196.0));
    });
    assert!(ui.scroll_bar("vertical-bar").is_none());
    assert!(ui.scroll_bar("vertical-indicator").is_none());
    assert!(ui.scroll_bar("horizontal-bar").is_some());
    assert_eq!(ui.component().get_vertical_size(), 1.0);
    assert_eq!(ui.component().get_vertical_position(), 0.0);
    ui.update(|component| component.set_canvas_visible(false));
    assert_eq!(ui.component().get_readout_size(), 0.0);
    assert_eq!(ui.component().get_readout_position(), 0.0);
    ui.update(|component| component.set_canvas_visible(true));
    assert_eq!(ui.component().get_readout_size(), 0.5);
    assert_eq!(ui.component().get_readout_position(), 0.5);
}

#[test]
fn left_drag_claims_the_viewport_only_after_the_click_threshold() {
    use xrack_runtime::Length;

    let mut driver = UiDriver::new(
        ScrollPositionDemo::new(),
        FixedText,
        Size::new(540.0, 300.0),
    );
    assert!(!driver.drag_viewport_from("canvas-button", Point { x: 0.0, y: -3.0 }));
    assert_eq!(driver.component().get_preview_clicks(), 1);
    assert_eq!(driver.component().get_preview_y(), Length(0.0));
    assert!(driver.drag_viewport_from("canvas-button", Point { x: 0.0, y: -48.0 }));
    assert_eq!(driver.component().get_preview_clicks(), 1);
    assert_eq!(driver.component().get_preview_y(), Length(-40.0));
    assert_eq!(driver.component().get_preview_scrolls(), 1);

    driver.click("reset");
    assert!(driver.drag_viewport_from("canvas-button", Point { x: 0.0, y: 40.0 }));
    assert_eq!(driver.component().get_preview_y(), Length(0.0));
    assert_eq!(driver.component().get_preview_scrolls(), 1);
    driver.update(|ui| ui.set_pan_enabled(false));
    assert!(!driver.drag_viewport_from("canvas-button", Point { x: 0.0, y: -48.0 }));
    assert_eq!(driver.component().get_preview_y(), Length(0.0));
    assert_eq!(driver.component().get_preview_clicks(), 1);
}

#[test]
fn shared_scroll_bindings_preserve_requested_position_across_independent_clamps() {
    use list_ui::LinkedScrollDemo;
    use xrack_runtime::Length;

    let mut driver = UiDriver::new(LinkedScrollDemo::new(), FixedText, Size::new(540.0, 270.0));
    assert_eq!(driver.component().get_large_y(), Length(-36.0));
    assert_eq!(driver.component().get_small_y(), Length(-36.0));
    assert_eq!(driver.component().get_follower_y(), Length(-36.0));

    assert!(driver.scroll("large", Point { x: 30.0, y: 20.0 }));
    assert_eq!(driver.component().get_horizontal(), Length(-30.0));
    assert_eq!(driver.component().get_vertical(), Length(-56.0));
    assert_eq!(driver.component().get_small_y(), Length(-56.0));
    assert_eq!(driver.component().get_large_writeback(), Length(-56.0));
    assert_eq!(driver.component().get_large_scrolls(), 1);
    assert_eq!(driver.component().get_small_scrolls(), 0);

    assert!(driver.scroll("follower", Point { x: 0.0, y: 30.0 }));
    assert_eq!(driver.component().get_follower_y(), Length(-56.0));
    assert_eq!(driver.component().get_vertical(), Length(-56.0));
    driver.click("set-deep");
    assert_eq!(driver.component().get_large_y(), Length(-170.0));
    assert_eq!(driver.component().get_small_y(), Length(-60.0));
    assert_eq!(driver.component().get_follower_y(), Length(-170.0));
    assert_eq!(driver.component().get_vertical(), Length(-170.0));

    driver.update(|ui| ui.set_small_content(Length(120.0)));
    assert_eq!(driver.component().get_small_y(), Length(0.0));
    assert_eq!(driver.component().get_vertical(), Length(-170.0));
    driver.update(|ui| ui.set_small_content(Length(300.0)));
    assert_eq!(driver.component().get_small_y(), Length(-170.0));
    assert!(driver.scroll("small", Point { x: 0.0, y: -12.0 }));
    assert_eq!(driver.component().get_large_y(), Length(-158.0));
    assert_eq!(driver.component().get_small_scrolls(), 1);
    driver.click("move-small");
    assert_eq!(driver.component().get_vertical(), Length(-40.0));
    assert_eq!(driver.component().get_large_y(), Length(-40.0));
    assert_eq!(driver.component().get_small_y(), Length(-40.0));
    assert_eq!(driver.component().get_horizontal(), Length(-30.0));
    assert_eq!(driver.component().get_large_scrolls(), 1);
    assert_eq!(driver.component().get_small_scrolls(), 1);
}

#[test]
fn scrolled_observes_the_committed_position_once_for_both_axes() {
    use xrack_runtime::Length;

    let mut driver = UiDriver::new(
        ScrollPositionDemo::new(),
        FixedText,
        Size::new(540.0, 300.0),
    );
    assert_eq!(driver.component().get_preview_scrolls(), 0);
    driver.click("jump");
    assert_eq!(driver.component().get_preview_scrolls(), 0);
    assert_eq!(driver.component().get_records_scrolls(), 0);
    driver.click("reset");
    assert!(driver.scroll("preview", Point { x: 45.0, y: 25.0 }));
    assert_eq!(driver.component().get_preview_scrolls(), 1);
    assert_eq!(driver.component().get_last_preview_x(), Length(-45.0));
    assert_eq!(driver.component().get_last_preview_y(), Length(-25.0));
    assert!(driver.scroll("preview", Point { x: 500.0, y: 500.0 }));
    assert_eq!(driver.component().get_preview_scrolls(), 2);
    assert_eq!(driver.component().get_last_preview_x(), Length(-160.0));
    assert_eq!(driver.component().get_last_preview_y(), Length(-120.0));
    assert!(!driver.scroll("preview", Point { x: 5.0, y: 5.0 }));
    driver.update(|ui| ui.set_preview_enabled(false));
    assert!(!driver.scroll("preview", Point { x: -45.0, y: -25.0 }));
    assert_eq!(driver.component().get_preview_scrolls(), 2);
    assert!(driver.scroll("records", Point { x: 0.0, y: 64.0 }));
    assert_eq!(driver.component().get_records_y(), Length(-64.0));
    assert_eq!(driver.component().get_records_scrolls(), 1);
    assert_eq!(driver.component().get_current(), 0);
}

#[test]
fn pane_and_frame_fit_their_content_and_block_clicks_to_underlying_items() {
    use controls_ui::PaneFrameDemo;
    use xrack_layout::LayoutObservers;
    use xrack_runtime::Length;

    let size = Size::new(460.0, 270.0);
    let mut ui = PaneFrameDemo::new();
    let mut input = Interaction::default();
    let mut geometry = LayoutObservers::default();
    let prepare = |ui: &PaneFrameDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input)
    };
    assert_eq!(ui.get_pane_inner_width(), Length(0.0));
    let (scene, layout) = prepare(&ui, &input);
    geometry.sync(&scene, &layout);
    let pane = [2];
    let frame = [2, 0];
    let button = [2, 0, 0];
    assert_eq!(
        layout.at_path(&pane).unwrap().bounds,
        Rect::new(20.0, 50.0, 420.0, 164.0)
    );
    assert_eq!(
        layout.at_path(&frame).unwrap().bounds,
        Rect::new(48.0, 74.0, 142.0, 60.0)
    );
    assert_eq!(
        layout.at_path(&button).unwrap().bounds,
        Rect::new(60.0, 88.0, 122.0, 38.0)
    );
    assert_eq!(ui.get_pane_inner_width(), Length(390.0));
    assert_eq!(
        (ui.get_frame_inner_width(), ui.get_frame_inner_height()),
        (Length(126.0), Length(44.0))
    );
    for (point, expected) in [
        (Point { x: 78.0, y: 104.0 }, Some("action")),
        (Point { x: 393.0, y: 155.0 }, None),
        (Point { x: 445.0, y: 155.0 }, Some("underlying")),
    ] {
        input.pointer_move(&scene, &layout, point);
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target();
        assert_eq!(target.and_then(|target| target.id), expected);
    }
    ui.set_left_padding(Length(32.0));
    ui.set_content_size(Length(350.0));
    let (scene, layout) = prepare(&ui, &input);
    geometry.sync(&scene, &layout);
    assert_eq!(layout.at_path(&pane).unwrap().bounds.width, 392.0);
    assert_eq!(layout.at_path(&button).unwrap().bounds.x, 72.0);
    assert_eq!(ui.get_pane_inner_width(), Length(350.0));

    let mut driver = UiDriver::new(PaneFrameDemo::new(), FixedText, size);
    driver.click("action");
    assert_eq!(driver.component().get_inner_clicks(), 1);
    ui.set_content_enabled(false);
    let (scene, layout) = prepare(&ui, &input);
    assert!(!layout.at_path(&button).unwrap().enabled);
    input.pointer_move(&scene, &layout, Point { x: 83.0, y: 104.0 });
    input.pointer_press_in_scene(&scene, &layout);
    assert!(input.pointer_release_target().is_none());
}

#[test]
fn custom_window_chrome_routes_background_drags_and_keeps_controls_interactive() {
    use xrack_layout::WindowResizeEdge;

    let mut ui = FramelessDemo::new();
    let viewport = Size::new(540.0, 320.0);
    let frame = |ui: &FramelessDemo| {
        prepare_scene(
            ui,
            ui.render_shared(),
            viewport,
            &mut FixedText,
            &Default::default(),
        )
    };
    let (scene, layout) = frame(&ui);
    let mut input = Interaction::default();
    let title = Point { x: 60.0, y: 30.0 };
    let corner = Point { x: 539.0, y: 319.0 };
    input.pointer_move(&scene, &layout, corner);
    assert_eq!(
        input.window_resize_edge(&scene, &layout),
        Some(WindowResizeEdge::SouthEast)
    );
    input.pointer_move(&scene, &layout, Point { x: 1.0, y: 1.0 });
    assert_eq!(
        input.window_resize_edge(&scene, &layout),
        Some(WindowResizeEdge::NorthWest)
    );
    input.pointer_move(&scene, &layout, title);
    assert_eq!(input.window_resize_edge(&scene, &layout), None);
    assert!(input.arm_window_move(&scene, &layout));
    assert!(!input.take_window_move(&scene, &layout, Point { x: 62.0, y: 31.0 }));
    assert!(input.take_window_move(&scene, &layout, Point { x: 68.0, y: 31.0 }));
    assert!(!input.take_window_move(&scene, &layout, Point { x: 78.0, y: 31.0 }));

    input.pointer_move(&scene, &layout, title);
    assert!(input.arm_window_move(&scene, &layout));
    ui.set_can_move(false);
    let (scene, layout) = frame(&ui);
    assert!(!input.take_window_move(&scene, &layout, Point { x: 78.0, y: 31.0 }));
    assert!(!input.arm_window_move(&scene, &layout));
    let mut driver = UiDriver::new(ui, FixedText, viewport);
    driver.click("header-action");
    assert_eq!(driver.component().get_header_clicks(), 1);
    driver.update(|ui| ui.set_can_move(true));
    driver.click("header-action");
    assert_eq!(driver.component().get_header_clicks(), 2);

    let mut ui = FramelessDemo::new();
    for (frameless, resizable, modal) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        ui.set_frameless(frameless);
        ui.set_can_resize(resizable);
        ui.set_modal(modal);
        let (scene, layout) = frame(&ui);
        input.reconcile(&scene, &layout);
        input.pointer_move(&scene, &layout, corner);
        assert_eq!(input.window_resize_edge(&scene, &layout), None);
        if modal {
            input.pointer_move(&scene, &layout, title);
            assert!(!input.arm_window_move(&scene, &layout));
        }
    }
}

#[test]
fn native_file_drop_filters_a_whole_batch_and_revalidates_the_release_route() {
    use std::sync::Arc;
    use xrack_layout::FileDragInput;

    let path = |name| std::env::temp_dir().join(name).to_str().unwrap().to_owned();
    let paths: Arc<[String]> = [path("照片 1.PNG"), path("two.jpg")].into();
    let mixed = [paths[0].clone(), path("notes.txt")];
    let images = Point { x: 100.0, y: 110.0 };
    let documents = Point { x: 330.0, y: 110.0 };
    let mut ui = FileDropDemo::new();
    let mut input = Interaction::default();
    let prepare = |ui: &FileDropDemo| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(536.0, 310.0), &mut FixedText);
        (scene, layout)
    };
    let dispatch =
        |ui: &mut FileDropDemo, scene: &xrack_runtime::Node, update: xrack_layout::DragUpdate| {
            for event in update.events {
                assert!(event.apply(ui, scene));
            }
        };
    let (scene, layout) = prepare(&ui);
    let scope = input.file_drop_scope(&layout);
    assert!(scope.target(&scene, &layout, images, &mixed).is_none());
    assert!(
        scope
            .target(&scene, &layout, images, &["relative.png".into()])
            .is_none()
    );
    let target = scope.target(&scene, &layout, images, &paths).unwrap();
    assert_eq!(target.id, Some("images"));
    assert!(scope.target(&scene, &layout, documents, &paths).is_none());

    let move_to = |sequence, point| FileDragInput::Moved {
        sequence,
        point,
        paths: paths.clone(),
    };
    let drop_at = |sequence| FileDragInput::Dropped {
        sequence,
        point: images,
        paths: paths.clone(),
        target: target.clone(),
    };
    dispatch(
        &mut ui,
        &scene,
        input.file_drag_event(&scene, &layout, move_to(1, images)),
    );
    assert_eq!(ui.get_preview(), paths.as_ref());
    dispatch(
        &mut ui,
        &scene,
        input.file_drag_event(&scene, &layout, move_to(1, documents)),
    );
    assert!(ui.get_preview().is_empty());
    dispatch(
        &mut ui,
        &scene,
        input.file_drag_event(&scene, &layout, move_to(1, images)),
    );
    dispatch(
        &mut ui,
        &scene,
        input.file_drag_event(&scene, &layout, drop_at(1)),
    );
    assert!(
        input
            .file_drag_event(&scene, &layout, drop_at(1))
            .events
            .is_empty()
    );
    assert_eq!(ui.get_paths(), paths.as_ref());
    assert_eq!(ui.get_zone(), "Image");
    assert_eq!(ui.get_batches(), 1);
    assert!(ui.get_preview().is_empty());

    dispatch(
        &mut ui,
        &scene,
        input.file_drag_event(&scene, &layout, move_to(2, images)),
    );
    ui.set_images_enabled(false);
    let (current, layout) = prepare(&ui);
    dispatch(
        &mut ui,
        &current,
        input.file_drag_event(&current, &layout, drop_at(2)),
    );
    assert_eq!(ui.get_batches(), 1);
    assert!(ui.get_preview().is_empty());
}

#[test]
fn dragging_preserves_clicks_negotiates_targets_and_freezes_the_payload() {
    use xrack_runtime::DragAction;

    let mut ui = DragDropDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(560.0, 258.0);
    let start = Point { x: 102.0, y: 117.0 };
    let tiny = Point { x: 105.0, ..start };
    let target = Point { x: 420.0, y: 117.0 };
    let prepare = |ui: &DragDropDemo| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
        (scene, layout)
    };
    let dispatch =
        |ui: &mut DragDropDemo, scene: &xrack_runtime::Node, update: xrack_layout::DragUpdate| {
            assert!(update.captured);
            for event in update.events {
                assert!(event.apply(ui, scene));
            }
        };
    let (scene, layout) = prepare(&ui);
    input.pointer_move(&scene, &layout, start);
    input.pointer_press();
    input.arm_drag(&scene, &layout, start);
    assert!(!input.drag_motion(&scene, &layout, tiny, None).captured);
    input.pointer_move(&scene, &layout, tiny);
    assert!(!input.finish_drag(&scene, &layout, tiny, None).captured);
    let clicked = input.pointer_release_target().unwrap();
    assert!(ui.dispatch_at(&scene, &clicked.path, "clicked"));
    assert_eq!(ui.get_clicks(), 1);

    input.pointer_move(&scene, &layout, start);
    input.pointer_press();
    input.arm_drag(&scene, &layout, start);
    dispatch(
        &mut ui,
        &scene,
        input.drag_motion(&scene, &layout, target, Some(DragAction::Copy)),
    );
    assert_eq!(ui.get_trace(), "start-enter");
    assert_eq!(ui.get_last_x().0, 94.0);
    assert!(input.pressed.is_none());
    ui.set_payload("new value".into());
    let (scene, layout) = prepare(&ui);
    dispatch(
        &mut ui,
        &scene,
        input.finish_drag(&scene, &layout, target, Some(DragAction::Copy)),
    );
    assert_eq!(ui.get_trace(), "start-enter-drop-finish");
    assert_eq!(ui.get_received(), "XR-42");
    assert_eq!(ui.get_result(), DragAction::Copy);
    assert!(ui.get_card_present());

    input.arm_drag(&scene, &layout, start);
    dispatch(
        &mut ui,
        &scene,
        input.drag_motion(&scene, &layout, target, Some(DragAction::Link)),
    );
    assert_eq!(input.drag_action(), Some(DragAction::None));
    assert_eq!(ui.get_trace(), "start");
    dispatch(
        &mut ui,
        &scene,
        input.drag_motion(&scene, &layout, target, None),
    );
    dispatch(&mut ui, &scene, input.cancel_drag());
    assert_eq!(ui.get_result(), DragAction::None);
    assert_eq!(ui.get_trace(), "start-enter-exit-finish");
    assert_eq!(ui.get_received(), "XR-42");

    input.arm_drag(&scene, &layout, start);
    dispatch(
        &mut ui,
        &scene,
        input.drag_motion(&scene, &layout, target, None),
    );
    ui.set_target_enabled(false);
    let (scene, layout) = prepare(&ui);
    let leaving = input.reconcile_drag(&scene, &layout, None);
    assert_eq!(leaving.events.len(), 1);
    assert!(
        leaving
            .events
            .into_iter()
            .next()
            .unwrap()
            .apply(&mut ui, &scene)
    );
    dispatch(
        &mut ui,
        &scene,
        input.finish_drag(&scene, &layout, target, None),
    );
    assert_eq!(ui.get_trace(), "start-enter-exit-finish");
    assert_eq!(ui.get_result(), DragAction::None);

    ui.set_source_enabled(false);
    let (scene, layout) = prepare(&ui);
    input.arm_drag(&scene, &layout, start);
    assert!(input.drag_position().is_none());
    let mut driver = UiDriver::new(ui, FixedText, viewport);
    driver.click("card");
    assert_eq!(driver.component().get_clicks(), 2);
}

#[test]
fn nonmodal_popup_restores_focus_and_passes_through_the_outside_press() {
    let mut driver = UiDriver::new(PopupDemo::new(), FixedText, Size::new(480.0, 300.0));
    driver.click("filter-anchor");
    assert!(driver.component().get_filters_open());
    assert_eq!(driver.component().get_opens(), 1);
    assert_eq!(driver.focused(), Some("query-field"));
    driver.fill_focused("network");
    driver.tab();
    assert_eq!(driver.focused(), Some("finish-filter"));
    driver.tab();
    assert_eq!(driver.focused(), Some("query-field"));
    driver.click("finish-filter");
    assert_eq!(driver.component().get_query(), "network");
    assert!(!driver.component().get_filters_open());
    assert_eq!(driver.focused(), Some("filter-anchor"));
    assert_eq!(driver.component().get_closes(), 1);

    driver.click("filter-anchor");
    driver.click("filter-anchor");
    assert_eq!(driver.component().get_opens(), 2);
    assert!(driver.component().get_filters_open());
    driver.click("background-action");
    assert_eq!(driver.component().get_closes(), 2);
    assert_eq!(driver.component().get_background_clicks(), 1);
    assert_eq!(driver.focused(), Some("background-action"));
}

#[test]
fn destructive_button_requires_explicit_focus_and_rejects_a_changed_pressed_kind() {
    let mut ui = StandardDialogDemo::new();
    ui.set_settings_open(true);
    ui.set_danger_only(true);
    let prepare = |ui: &StandardDialogDemo| {
        let scene = ui.render_shared();
        let frame = xrack_layout::layout(&scene, Size::new(620.0, 380.0), &mut FixedText);
        (scene, frame)
    };
    let mut input = Interaction::default();
    let (scene, frame) = prepare(&ui);
    input.reconcile(&scene, &frame);
    assert!(input.is_focused(&[3]));
    assert!(input.dialog_accept(&scene, &frame).is_none());
    input.focus_next(&scene, &frame, false);
    assert_eq!(
        input.focused.as_ref().and_then(|target| target.id),
        Some("discard")
    );

    ui.set_danger_only(false);
    ui.set_show_editor(false);
    let mut input = Interaction::default();
    let mut keyboard = Interaction::default();
    let (scene, frame) = prepare(&ui);
    input.reconcile(&scene, &frame);
    keyboard.reconcile(&scene, &frame);
    assert_eq!(
        keyboard.focused.as_ref().and_then(|target| target.id),
        Some("save")
    );
    keyboard.key_press_with_scene(&scene, ActivationKey::Enter);
    let save = [3, 2, 0];
    let bounds = frame.at_path(&save).unwrap().bounds;
    let point = Point {
        x: bounds.x + bounds.width * 0.5,
        y: bounds.y + bounds.height * 0.5,
    };
    input.pointer_move(&scene, &frame, point);
    input.pointer_press();
    ui.set_preferred_kind(StandardButtonKind::Discard);
    let (scene, frame) = prepare(&ui);
    input.reconcile(&scene, &frame);
    assert!(input.is_hovered(&save));
    assert!(input.pointer_release_target().is_none());
    assert!(
        keyboard
            .key_release_with_scene(&scene, ActivationKey::Enter)
            .is_none()
    );
    assert!(input.dialog_accept(&scene, &frame).is_none());
    assert_eq!(ui.get_discards(), 0);
    assert!(ui.get_settings_open());

    ui.set_preferred_kind(StandardButtonKind::Save);
    ui.set_save_enabled(false);
    let (scene, frame) = prepare(&ui);
    input.reconcile(&scene, &frame);
    assert!(input.dialog_accept(&scene, &frame).is_none());
}

#[test]
fn projected_check_state_follows_its_children_after_a_user_click() {
    let mut driver = UiDriver::new(CheckStateDemo::new(), FixedText, Size::new(452.0, 350.0));
    assert_eq!(
        driver.node("master").check_state(),
        CheckState::PartiallyChecked
    );
    driver.click("master");
    assert!(driver.component().get_first() && driver.component().get_second());
    assert_eq!(driver.node("master").check_state(), CheckState::Checked);
    assert_eq!(driver.component().get_proposals(), 1);

    driver.click("first-item");
    assert!(!driver.component().get_first());
    assert_eq!(driver.component().get_first_edits(), 1);
    assert_eq!(
        driver.component().get_last_first_state(),
        CheckState::Unchecked
    );
    assert_eq!(
        driver.node("master").check_state(),
        CheckState::PartiallyChecked
    );
    driver.click("first-item");
    assert_eq!(
        driver.component().get_last_first_state(),
        CheckState::Checked
    );
    assert_eq!(driver.component().get_first_edits(), 2);

    for state in [
        CheckState::PartiallyChecked,
        CheckState::Checked,
        CheckState::Unchecked,
    ] {
        driver.click("cycle");
        assert_eq!(driver.component().get_cycle_state(), state);
        assert_eq!(driver.node("cycle").check_state(), state);
    }
    assert_eq!(driver.component().get_cycle_edits(), 3);
}

#[test]
fn delay_button_cancels_when_disabled_and_suppresses_touch_taps_after_activation() {
    use xrack_layout::ScrollGestureKind;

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
    let now = Instant::now();
    let complete = now + Duration::from_millis(800);
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    input.key_press(ActivationKey::Space);
    input.begin_key_delay(&scene, &layout, ActivationKey::Space, now);
    ui.set_allow_confirm(false);
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.advance_delay(&scene, &layout, complete).is_none());
    assert!(input.key_release_target(ActivationKey::Space).is_none());
    assert_eq!(ui.get_activations(), 0);

    ui.set_allow_confirm(true);
    let point = Point { x: 56.0, y: 82.0 };
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
    let touch_up = input.end_scroll_gesture(&scene, &layout, point, complete);
    assert!(touch_up.control.is_none() && !touch_up.tap);
    assert!(input.advance_delay(&scene, &layout, complete).is_none());

    assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
    let action = input.advance_delay(&scene, &layout, complete).unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    let (scene, layout) = prepare(&ui, &input);
    let touch_up =
        input.end_scroll_gesture(&scene, &layout, point, complete + Duration::from_millis(1));
    assert!(touch_up.control.is_none() && !touch_up.tap);
    assert!(ui.get_confirmed());
    assert_eq!(ui.get_activations(), 1);

    ui.set_confirmed(false);
    let (scene, layout) = prepare(&ui, &input);
    input.key_press(ActivationKey::Enter);
    input.begin_key_delay(&scene, &layout, ActivationKey::Enter, now);
    let action = input.advance_delay(&scene, &layout, complete).unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert!(input.key_release_target(ActivationKey::Enter).is_none());
    assert_eq!(ui.get_activations(), 2);
}

#[test]
fn decimal_spin_box_uses_the_same_precision_for_clicks_drafts_and_commits() {
    let mut ui = DecimalSpinDemo::new();
    let mut input = Interaction::default();
    let path = [1];
    let prepare = |ui: &DecimalSpinDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(480.0, 306.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    let up = SpinGeometry::new(layout.at_path(&path).unwrap().bounds).up;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: up.x + 6.0,
            y: up.y + 6.0,
        },
    );
    input.pointer_press();
    input.spin_press(&scene, &layout);
    let step = input.spin_release(&scene, &layout).unwrap();
    assert!(ui.control_at(&scene, &step.path, step.action));
    assert_eq!(ui.get_level(), 0.3);

    let (scene, _) = prepare(&ui, &input);
    let spin = scene.at_path(&path).unwrap();
    assert_eq!(input.editor_value(spin), "0,30");
    input.edit_spin(spin, EditAction::SelectAll);
    input.edit_spin(spin, EditAction::Insert("1.25"));
    assert_eq!(input.editor_value(spin), "0,30");
    input.edit_spin(spin, EditAction::Insert("-1,236"));
    assert_eq!(input.editor_value(spin), "-1,236");
    assert_eq!(ui.get_level(), 0.3);
    let commit = input.commit_spin_draft().unwrap();
    assert!(ui.control_at(&scene, &commit.path, commit.action));
    assert_eq!(ui.get_level(), -1.24);
    assert_eq!(ui.get_edits(), 2);

    let (scene, _) = prepare(&ui, &input);
    let spin = scene.at_path(&path).unwrap();
    input.edit_spin(spin, EditAction::SelectAll);
    input.edit_spin(spin, EditAction::Insert("1,5"));
    let stale = input.commit_spin_draft().unwrap();
    ui.set_level(1.1);
    assert!(!ui.control_at(&scene, &stale.path, stale.action));
    assert_eq!(ui.get_level(), 1.1);
    ui.set_locked(true);
    let (scene, _) = prepare(&ui, &input);
    assert!(!ui.control_at(&scene, &path, ControlAction::Spin(SpinAction::Increase)));
}

#[test]
fn color_plane_keeps_hue_through_black_and_drags_both_axes() {
    use xrack_layout::ColorPlaneGeometry;

    let mut ui = ColorDemo::new();
    ui.set_selected(Color(0x00000040));
    ui.set_picker_open(true);
    ui.set_plane_visible(true);
    ui.set_alpha_visible(false);
    let viewport = Size::new(478.0, 540.0);
    let plane = [5, 0, 0, 5, 0];
    let hue = [5, 0, 0, 5, 1];
    let preview = [5, 0, 0, 0, 0];
    let before = ui.render_shared();
    assert!(ui.adjust_range_at(&before, &hue, RangeAction::SetFraction(1.0 / 3.0)));
    let scene = ui.render_shared();
    assert_eq!(
        scene.at_path(&preview).unwrap().color("color"),
        Some(Color(0x00000040))
    );

    let mut input = Interaction::default();
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    let geometry = ColorPlaneGeometry::new(layout.at_path(&plane).unwrap().bounds);
    input.reconcile(&scene, &layout);
    input.pointer_move(&scene, &layout, geometry.point(1.0, 1.0));
    input.pointer_press_in_scene(&scene, &layout);
    let action = input.slider_press(&scene, &layout).unwrap();
    assert_eq!(action.path, plane);
    assert!(ui.adjust_range_at(&scene, &action.path, action.action));
    assert!(!ui.adjust_range_at(&scene, &plane, RangeAction::SetPoint { x: 0.5, y: 0.5 }));
    let green = ui.render_shared();
    assert_eq!(
        green.at_path(&preview).unwrap().color("color"),
        Some(Color(0x00ff0040))
    );

    input.reconcile(&green, &layout);
    input.pointer_move(&green, &layout, geometry.point(1.0, 0.0));
    let drag = input.slider_drag(&green, &layout).unwrap();
    assert!(ui.adjust_range_at(&green, &drag.path, drag.action));
    let black = ui.render_shared();
    assert_eq!(
        black.at_path(&preview).unwrap().color("color"),
        Some(Color(0x00000040))
    );
    assert_eq!(
        input.slider_release(&black, &layout).unwrap().action,
        RangeAction::Release
    );
    let up = input
        .slider_key(&black, &layout, SliderKey::Up, true)
        .unwrap();
    assert!(ui.adjust_range_at(&black, &up.path, up.action));
    let draft = ui.render_shared();
    assert_eq!(
        draft.at_path(&preview).unwrap().color("color"),
        Some(Color(0x00030040))
    );
    assert_eq!(ui.get_selected(), Color(0x00000040));
    ui.set_plane_visible(false);
    assert!(!ui.adjust_range_at(&draft, &hue, RangeAction::Maximum));
}

#[test]
fn split_drag_resizes_adjacent_panes_and_persists_proportions() {
    let mut ui = SplitDemo::new();
    let viewport = Size::new(760.0, 420.0);
    let work = [0, 2];
    let mut input = Interaction::default();
    let render = |ui: &SplitDemo, viewport: Size, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let widths = |layout: &xrack_layout::LayoutNode| {
        let item = layout.at_path(&work).unwrap();
        [
            item.children[0].bounds.width,
            item.children[1].bounds.width,
            item.children[2].bounds.width,
        ]
    };
    let (scene, layout) = render(&ui, viewport, &input);
    let before = widths(&layout);
    let handle = layout
        .at_path(&work)
        .unwrap()
        .split
        .as_ref()
        .unwrap()
        .handles[0]
        .bounds;
    let point = Point {
        x: handle.x + 2.0,
        y: handle.y + 10.0,
    };
    input.pointer_move(&scene, &layout, point);
    input.pointer_press();
    input.split_press(&scene, &layout);
    assert_eq!(
        input.split_orientation(&scene),
        Some(Orientation::Horizontal)
    );
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: point.x + 40.0,
            y: -10.0,
        },
    );
    let drag = input.split_drag(&scene, &layout).unwrap();
    assert_eq!(drag.path, work);
    assert!(ui.resize_split_at(&scene, &drag.path, &drag.weights));
    assert_eq!(ui.get_edits(), 1);
    assert!(input.finish_split_resize());
    let (scene, layout) = render(&ui, viewport, &input);
    let after = widths(&layout);
    for (actual, expected) in after
        .into_iter()
        .zip([before[0] + 40.0, before[1] - 40.0, before[2]])
    {
        assert!((actual - expected).abs() < 0.05, "{actual} != {expected}");
    }
    let (_, wide) = render(&ui, Size::new(840.0, 420.0), &input);
    let wide = widths(&wide);
    let ratio = after[0] / after.iter().sum::<f32>();
    assert!((wide[0] / wide.iter().sum::<f32>() - ratio).abs() < 0.001);

    let handle = layout
        .at_path(&work)
        .unwrap()
        .split
        .as_ref()
        .unwrap()
        .handles[0]
        .bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: handle.x + 3.0,
            y: handle.y + 10.0,
        },
    );
    input.pointer_press();
    input.split_press(&scene, &layout);
    ui.set_show_preview(false);
    let (hidden, hidden_layout) = render(&ui, viewport, &input);
    input.reconcile(&hidden, &hidden_layout);
    assert!(input.split_drag(&hidden, &hidden_layout).is_none());
    assert!(!input.finish_split_resize());
    let hidden_view = hidden_layout
        .at_path(&work)
        .unwrap()
        .split
        .as_ref()
        .unwrap();
    assert_eq!(hidden_view.handles.len(), 1);
    assert_eq!(widths(&hidden_layout)[1], 0.0);
    ui.set_show_preview(true);
    let (_, restored) = render(&ui, viewport, &input);
    for (actual, expected) in widths(&restored).into_iter().zip(after) {
        assert!((actual - expected).abs() < 0.05);
    }

    let (_, cramped) = render(&ui, Size::new(220.0, 420.0), &input);
    let item = cramped.at_path(&work).unwrap();
    assert!(item.children.iter().all(
        |child| child.bounds.x + child.bounds.width <= item.bounds.x + item.bounds.width + 0.01
    ));
}

#[test]
fn custom_split_handles_keep_independent_hover_and_capture_state() {
    use split_ui::CustomSplitDemo;
    use xrack_runtime::Color;

    let mut ui = CustomSplitDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(640.0, 240.0);
    let (scene, layout) =
        prepare_scene_with_input(&ui, ui.render_shared(), viewport, &mut FixedText, &input);
    let first = [0, 3];
    let second = [0, 4];
    let point = |path: &[usize]| {
        let bounds = layout.at_path(path).unwrap().bounds;
        Point {
            x: bounds.x + 5.0,
            y: bounds.y + 32.0,
        }
    };
    let color = |slot| {
        ui.render_shared()
            .at_path(&[0, slot, 0])
            .unwrap()
            .color("background")
            .unwrap()
    };
    assert_eq!(color(3), Color(0x694b8eff));
    assert_eq!(color(4), Color(0x485e7eff));
    input.pointer_move(&scene, &layout, point(&first));
    assert!(input.is_hovered(&first));
    assert_eq!(color(3), Color(0x58c9c7ff));
    assert_eq!(color(4), Color(0x485e7eff));
    input.pointer_press_in_scene(&scene, &layout);
    input.split_press(&scene, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, first);
    assert!(ui.get_dragging());
    input.pointer_move(&scene, &layout, point(&second));
    assert_eq!(color(3), Color(0xffbf69ff));
    assert_eq!(color(4), Color(0x58c9c7ff));
    assert!(input.finish_split_resize());
    assert_eq!(color(3), Color(0x694b8eff));
    input.pointer_leave();
    assert_eq!(color(4), Color(0x485e7eff));

    input.pointer_move(&scene, &layout, point(&first));
    input.pointer_press_in_scene(&scene, &layout);
    input.split_press(&scene, &layout);
    assert!(ui.get_dragging());
    ui.set_show_center(false);
    let next = ui.render_shared();
    assert_ne!(
        next.at_path(&[0, 3, 0]).unwrap().color("background"),
        Some(Color(0xffbf69ff))
    );
    assert!(next.at_path(&[0, 4, 0]).is_none());
    let (_, next_layout) =
        prepare_scene_with_input(&ui, next.clone(), viewport, &mut FixedText, &input);
    input.reconcile(&next, &next_layout);
    assert!(!ui.get_dragging());
    assert!(input.pointer_release_target().is_none());
}

#[test]
fn split_hit_size_keeps_visual_bounds_and_tracks_the_drag_lifetime() {
    use split_ui::FillSplitDemo;

    let mut ui = FillSplitDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(680.0, 320.0);
    let prepared = |ui: &FillSplitDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let path = [0, 2, 3];
    let (scene, layout) = prepared(&ui, &input);
    let handle = layout.at_path(&path).unwrap().bounds;
    let point = Point {
        x: handle.x - 6.0,
        y: handle.y + 20.0,
    };
    assert_eq!(handle.width, 8.0);
    assert!(!handle.contains(point));
    assert!(!ui.get_dragging());
    input.pointer_move(&scene, &layout, point);
    assert!(input.is_hovered(&path));
    input.pointer_press_in_scene(&scene, &layout);
    input.split_press(&scene, &layout);
    assert!(ui.get_dragging());
    assert!(input.split_drag(&scene, &layout).is_none());

    ui.set_show_editor(false);
    let (scene, layout) = prepared(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(!ui.get_dragging());
    assert!(!input.split_resize_active());
    assert!(input.pointer_release_target().is_none());

    ui.set_show_editor(true);
    ui.set_handle_target(xrack_runtime::Length(2.0));
    let (scene, layout) = prepared(&ui, &input);
    assert_eq!(layout.at_path(&path).unwrap().bounds, handle);
    input.pointer_move(&scene, &layout, point);
    assert!(!input.is_hovered(&path));
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, target);
    assert!(
        input
            .split_key(&scene, &layout, NavigationKey::Right)
            .is_some()
    );
    assert!(!ui.get_dragging());
}

#[test]
fn sibling_stacking_controls_pointer_order_without_changing_tab_order() {
    use layout_ui::CompositingDemo;

    let mut ui = UiDriver::new(CompositingDemo::new(), FixedText, Size::new(460.0, 292.0));
    ui.tab();
    assert_eq!(ui.focused(), Some("first"));
    ui.tab();
    assert_eq!(ui.focused(), Some("second"));

    assert!(ui.can_hit("first"));
    assert!(!ui.can_hit("second"));
    ui.click("first");
    assert_eq!(ui.component().get_first_clicks(), 1);
    ui.click("toggle-first");
    assert_eq!(ui.node("first").opacity(), 0.0);
    ui.click("first");
    assert_eq!(ui.component().get_first_clicks(), 2);

    ui.click("swap-order");
    assert!(!ui.can_hit("first"));
    ui.click("second");
    assert_eq!(ui.component().get_second_clicks(), 1);

    let mut tied = CompositingDemo::new();
    tied.set_first_layer(1.0);
    let mut tied = UiDriver::new(tied, FixedText, Size::new(460.0, 292.0));
    tied.click("second");
    assert_eq!(
        tied.component().get_second_clicks(),
        1,
        "declaration-order tie break"
    );
}

#[test]
fn touch_area_cancels_pending_long_press_after_motion_or_early_release() {
    use layout_ui::PointerDemo;
    use xrack_runtime::{PointerEvent, PointerEventKind};

    let mut ui = PointerDemo::new();
    let input = Interaction::default();
    let size = Size::new(420.0, 270.0);
    ui.set_hold_interval(120);
    let (scene, layout) =
        prepare_scene_with_input(&ui, ui.render_shared(), size, &mut FixedText, &input);
    let area = layout.at_path(&[1, 0, 0]).unwrap().bounds;
    let start = Point {
        x: area.x + 25.0,
        y: area.y + 20.0,
    };
    let now = Instant::now();
    let deadline = now + Duration::from_millis(120);
    for moved in [true, false] {
        let (mut sequence, down) = input
            .begin_pointer_sequence(&scene, &layout, start, PointerEvent::default(), now)
            .unwrap();
        assert!(down.apply(&mut ui, &scene));
        assert_eq!(sequence.press_and_hold_deadline(), Some(deadline));
        if moved {
            for point in [
                Point {
                    x: start.x + 7.0,
                    ..start
                },
                start,
            ] {
                let motion = sequence
                    .sample(
                        &input,
                        &scene,
                        &layout,
                        point,
                        PointerEventKind::Move,
                        Default::default(),
                    )
                    .unwrap();
                assert!(motion.apply(&mut ui, &scene));
            }
            assert!(sequence.press_and_hold_deadline().is_none());
            assert!(!sequence.advance_press_and_hold(&input, &scene, &layout, &mut ui, deadline));
        }
        let up = sequence
            .sample(
                &input,
                &scene,
                &layout,
                start,
                PointerEventKind::Up,
                Default::default(),
            )
            .unwrap();
        assert!(up.apply(&mut ui, &scene));
        assert!(sequence.press_and_hold_deadline().is_none());
        assert!(!sequence.advance_press_and_hold(&input, &scene, &layout, &mut ui, deadline));
    }
    assert_eq!(ui.get_holds(), 0);

    ui.set_hold_interval(0);
    let (scene, layout) =
        prepare_scene_with_input(&ui, ui.render_shared(), size, &mut FixedText, &input);
    let (sequence, down) = input
        .begin_pointer_sequence(&scene, &layout, start, PointerEvent::default(), now)
        .unwrap();
    assert!(down.apply(&mut ui, &scene));
    assert!(sequence.press_and_hold_deadline().is_none());
    assert!(sequence.cancel(Default::default()).apply(&mut ui, &scene));
}

#[test]
fn touch_area_keeps_pointer_coordinates_and_cancels_when_disabled() {
    use layout_ui::PointerDemo;
    use xrack_layout::HoverObservers;
    use xrack_runtime::{KeyModifiers, Length, PointerButton, PointerEvent, PointerEventKind};

    let mut ui = PointerDemo::new();
    let input = Interaction::default();
    let prepare = |ui: &PointerDemo| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(420.0, 270.0),
            &mut FixedText,
            &input,
        )
    };
    let (scene, layout) = prepare(&ui);
    let bounds = layout.at_path(&[1, 0, 0]).unwrap().bounds;
    let point = Point {
        x: bounds.x + 20.0,
        y: bounds.y + 15.0,
    };
    let mut hover = HoverObservers::default();
    assert!(!ui.get_has_hover() && !ui.get_pressed());
    hover.sync(&input, &scene, &layout, Some(point));
    assert!(ui.get_has_hover());
    assert_eq!(ui.get_mouse_x(), Length(20.0));
    assert_eq!(ui.get_mouse_y(), Length(15.0));
    assert_eq!(ui.get_pressed_x(), Length::default());
    let modifiers = KeyModifiers {
        shift: true,
        ..Default::default()
    };
    let event = PointerEvent {
        button: PointerButton::Secondary,
        modifiers,
        ..Default::default()
    };
    let (mut sequence, down) = input
        .begin_pointer_sequence(&scene, &layout, point, event, Instant::now())
        .unwrap();
    assert!(down.apply(&mut ui, &scene));
    assert_eq!(ui.get_phase(), PointerEventKind::Down);
    assert_eq!(ui.get_last_button(), PointerButton::Secondary);
    assert_eq!(ui.get_pointer_x(), Length(20.0));
    assert_eq!(ui.get_pointer_y(), Length(15.0));
    assert!(ui.get_inside() && ui.get_shift_held());
    assert!(!ui.get_touch());
    assert!(ui.get_pressed() && ui.get_contains_press() && ui.get_pressed_in_event());
    assert_eq!(ui.get_pressed_x(), Length(20.0));
    assert_eq!(ui.get_pressed_y(), Length(15.0));

    let outside = Point {
        x: bounds.x + bounds.width + 9.0,
        y: point.y,
    };
    hover.sync(&input, &scene, &layout, Some(outside));
    assert!(!ui.get_has_hover());
    assert_eq!(ui.get_mouse_x(), Length(20.0));
    for kind in [PointerEventKind::Move, PointerEventKind::Up] {
        let delivery = sequence
            .sample(&input, &scene, &layout, outside, kind, Default::default())
            .unwrap();
        assert!(delivery.apply(&mut ui, &scene));
        assert_eq!(ui.get_phase(), kind);
        assert!(!ui.get_inside() && !ui.get_shift_held());
        assert_eq!(ui.get_pointer_x(), Length(f64::from(bounds.width + 9.0)));
        assert_eq!(ui.get_mouse_x(), ui.get_pointer_x());
        assert_eq!(ui.get_pressed(), kind == PointerEventKind::Move);
        assert_eq!(ui.get_pressed_in_event(), kind == PointerEventKind::Move);
        assert!(!ui.get_contains_press());
        assert_eq!(ui.get_pressed_x(), Length(20.0));
    }
    assert_eq!(ui.get_moves(), 1);
    assert_eq!(ui.get_clicks(), 0);

    let (sequence, down) = input
        .begin_pointer_sequence(&scene, &layout, point, event, Instant::now())
        .unwrap();
    assert!(down.apply(&mut ui, &scene));
    hover.sync(&input, &scene, &layout, Some(point));
    ui.set_area_enabled(false);
    let (disabled, disabled_layout) = prepare(&ui);
    hover.sync(&input, &disabled, &disabled_layout, Some(point));
    assert!(!ui.get_has_hover());
    assert!(!sequence.is_live(&input, &disabled, &disabled_layout));
    assert!(sequence.cancel(modifiers).apply(&mut ui, &disabled));
    assert_eq!(ui.get_phase(), PointerEventKind::Cancel);
    assert!(!ui.get_pressed() && !ui.get_pressed_in_event() && !ui.get_contains_press());
    assert!(!ui.get_inside());
    assert_eq!(ui.get_events(), 5);
    assert_eq!(ui.get_clicks(), 0);

    let (sequence, _) = input
        .begin_pointer_sequence(&scene, &layout, point, event, Instant::now())
        .unwrap();
    let mut replacement = scene.as_ref().clone();
    replacement.children_mut()[1].children_mut()[0].children_mut()[0]
        .set_pointer_handle(Some(Default::default()));
    assert!(!sequence.cancel(modifiers).apply(&mut ui, &replacement));
    assert_eq!(ui.get_events(), 5);
    ui.set_area_enabled(true);
    let (enabled, _) = prepare(&ui);
    assert!(ui.dispatch_at(&enabled, &[1, 0, 0], "double-clicked"));
    assert_eq!(ui.get_double_clicks(), 1);
}
