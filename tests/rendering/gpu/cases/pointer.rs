use crate::*;

#[test]
fn disabled_touch_area_keeps_its_border_and_the_child_buttons_enabled_style() {
    use layout_ui::PointerPassThroughDemo;
    use xrack_runtime::Component;

    let mut renderer = test_renderer().unwrap();
    let mut ui = PointerPassThroughDemo::new();
    let input = Interaction::default();
    let (scene, _) =
        renderer.prepare_scene(&ui, ui.render_shared(), Size::new(420.0, 210.0), &input);
    let enabled = renderer.snapshot(&scene, 420, 210, 1.0, &input).unwrap();
    ui.set_overlay_enabled(false);
    let (scene, _) =
        renderer.prepare_scene(&ui, ui.render_shared(), Size::new(420.0, 210.0), &input);
    let disabled = renderer.snapshot(&scene, 420, 210, 1.0, &input).unwrap();
    assert_eq!(enabled.pixel(64, 69), Some([0x81, 0xb5, 0xf3, 255]));
    assert_eq!(disabled.pixel(64, 69), Some([0x9c, 0xdb, 0xbd, 255]));
    assert_eq!(enabled.pixel(298, 96), disabled.pixel(298, 96));
}

#[test]
fn touch_area_paints_hover_press_and_release_from_reactive_state() {
    use layout_ui::PointerDemo;
    use xrack_layout::HoverObservers;
    use xrack_runtime::{
        Component, EventResult, KeyModifiers, Length, PointerEvent, PointerEventKind, WheelEvent,
    };

    let mut renderer = test_renderer().unwrap();
    let mut ui = PointerDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(420.0, 270.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let area = layout.at_path(&[1, 0, 0]).unwrap().bounds;
    let point = Point {
        x: area.x + 70.0,
        y: area.y + 35.0,
    };
    let before = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    let mut hover = HoverObservers::default();
    hover.sync(&input, &scene, &layout, Some(point));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let hovered = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    let now = std::time::Instant::now();
    let (mut sequence, down) = input
        .begin_pointer_sequence(&scene, &layout, point, PointerEvent::default(), now)
        .unwrap();
    assert!(down.apply(&mut ui, &scene));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let after = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    let (x, y) = (point.x as u32, point.y as u32);
    assert_eq!(before.pixel(x + 18, y), Some([0x25, 0x37, 0x4c, 255]));
    assert_eq!(hovered.pixel(x + 18, y), Some([0x2c, 0x42, 0x5b, 255]));
    assert_eq!(after.pixel(x + 18, y), Some([0x25, 0x44, 0x6a, 255]));
    assert_eq!(after.pixel(x, y), Some([0x9c, 0xdb, 0xbd, 255]));
    let deadline = now + std::time::Duration::from_millis(800);
    assert!(!sequence.advance_press_and_hold(
        &input,
        &scene,
        &layout,
        &mut ui,
        deadline - std::time::Duration::from_millis(1)
    ));
    assert!(sequence.advance_press_and_hold(&input, &scene, &layout, &mut ui, deadline));
    assert!(!sequence.advance_press_and_hold(&input, &scene, &layout, &mut ui, deadline));
    assert_eq!(ui.get_holds(), 1);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let held = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    assert_eq!(held.pixel(x + 18, y), Some([0x60, 0x42, 0x77, 255]));
    let up = sequence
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
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let released = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    assert_eq!(released.pixel(x + 18, y), hovered.pixel(x + 18, y));
    assert_eq!(released.pixel(x, y), hovered.pixel(x, y));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    input.pointer_move(&scene, &layout, point);
    let route = input
        .wheel_route(
            &scene,
            &layout,
            WheelEvent {
                delta_y: Length(28.0),
                modifiers: KeyModifiers {
                    control: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Accept);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let tinted = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    assert_eq!(tinted.pixel(x + 18, y), Some([0x32, 0x54, 0x49, 255]));
    assert!(input.scroll_offsets().is_empty());
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("pointer-event.png"))
            .unwrap();
    }
}

#[test]
fn hover_bindings_change_painted_controls_without_replacing_their_geometry() {
    use layout_ui::HoverDemo;
    use xrack_layout::HoverObservers;
    use xrack_runtime::Component;
    let mut renderer = test_renderer().unwrap();
    let mut ui = HoverDemo::new();
    let input = Interaction::default();
    let size = Size::new(420.0, 240.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let area = layout.at_path(&[1]).unwrap().bounds;
    let button = layout.at_path(&[1, 0, 0, 0]).unwrap().bounds;
    let point = Point {
        x: button.x + 30.0,
        y: button.y + 15.0,
    };
    let before = renderer.snapshot(&scene, 420, 240, 1.0, &input).unwrap();
    for event in HoverObservers::default().sync(&input, &scene, &layout, Some(point)) {
        event.apply(&mut ui, &scene);
    }
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    assert_eq!(layout.at_path(&[1, 0, 0, 0]).unwrap().bounds, button);
    let after = renderer.snapshot(&scene, 420, 240, 1.0, &input).unwrap();
    let sample = ((area.x + 12.0) as u32, (area.y + 40.0) as u32);
    assert_eq!(
        before.pixel(sample.0, sample.1),
        Some([0x25, 0x37, 0x4c, 255])
    );
    assert_eq!(
        after.pixel(sample.0, sample.1),
        Some([0x25, 0x44, 0x6a, 255])
    );
    assert_eq!(
        after.pixel(point.x as u32, point.y as u32),
        Some([0x9c, 0xdb, 0xbd, 255])
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("hover-handler.png"))
            .unwrap();
    }
}

#[test]
fn flickable_mouse_pan_moves_pixels_and_preserves_wheel_and_child_taps() {
    use layout_ui::FlickableDemo;
    use xrack_runtime::{FlickDirection, Length};

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        FlickableDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(360.0, 280.0),
    );
    let before = renderer
        .snapshot(ui.scene(), 360, 280, 1.0, ui.input())
        .unwrap();
    assert!(ui.drag_viewport_from("canvas", Point { x: -80.0, y: 0.0 }));
    assert_eq!(ui.component().get_x_offset(), Length(-72.0));
    assert_eq!(ui.component().get_flicks(), 1);
    assert!(!ui.component().get_moving());
    let moved = renderer
        .snapshot(ui.scene(), 360, 280, 1.0, ui.input())
        .unwrap();
    assert_eq!(before.pixel(100, 90), Some([0x25, 0x33, 0x4c, 0xff]));
    assert_eq!(moved.pixel(100, 90), Some([0x77, 0xd6, 0xb3, 0xff]));

    ui.update(|component| component.set_pan_direction(FlickDirection::Vertical));
    assert!(!ui.drag_viewport_from("canvas", Point { x: -40.0, y: 0.0 }));
    assert_eq!(ui.component().get_x_offset(), Length(-72.0));
    assert!(ui.scroll("canvas", Point { x: 20.0, y: 0.0 }));
    assert_eq!(ui.component().get_x_offset(), Length(-92.0));
    ui.update(|component| {
        component.invoke_reset();
        component.set_pan_enabled(false);
    });
    assert_eq!(ui.component().get_x_offset(), Length(0.0));
    assert!(!ui.drag_viewport_from("canvas", Point { x: 0.0, y: -50.0 }));
    ui.click("tap");
    assert_eq!(ui.component().get_taps(), 1);
    assert!(ui.scroll("canvas", Point { x: 0.0, y: 30.0 }));
    assert_eq!(ui.component().get_y_offset(), Length(-30.0));
    assert_eq!(ui.component().get_flicks(), 3);
}

#[test]
fn touch_selection_handles_autoscroll_until_the_finger_leaves_or_lifts() {
    use form_ui::LongTextSelectionDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{FocusObservers, Rect, TextPosition, layout};
    use xrack_renderer_wgpu::{PointerCaret, TextSystem};
    use xrack_runtime::{MouseSelectionMode, text_input_value};

    fn exercise(app: impl Component, selected: impl Fn(bool) -> String) {
        let mut text = TextSystem::system().unwrap();
        let scene = app.render_shared();
        let layout = layout(&scene, Size::new(496.0, 342.0), &mut text);
        for (path, horizontal) in [([0], false), ([1], true)] {
            let mut input = Interaction::default();
            let mut focus = FocusObservers::default();
            let target = input.accessibility_target(&scene, &layout, &path).unwrap();
            input.focus_target(&scene, &layout, target.clone());
            input.sync_editor(&scene);
            let value = text_input_value(target.node_in(&scene).unwrap());
            input.editor.as_mut().unwrap().set_selection(
                value,
                0,
                TextPosition {
                    offset: 2,
                    trailing: true,
                },
            );
            input.set_touch_selection_handles(true);
            let handle = text
                .touch_selection_handles(&scene, &layout, &input)
                .pop()
                .unwrap();
            let Rect {
                x,
                y,
                width,
                height,
            } = layout.at_path(&path).unwrap().bounds;
            let edge = if horizontal {
                Point {
                    x: x + width + 75.0,
                    y: handle.caret.y,
                }
            } else {
                Point {
                    x: x + width / 2.0,
                    y: y + height + 75.0,
                }
            };
            let place = |input: &mut Interaction, point| {
                PointerCaret::new(input, &scene, &layout, &target, handle.caret, point, true)
                    .unwrap()
                    .during_touch_drag()
                    .place(&text, input, &scene, &layout)
            };
            assert!(input.pressed.is_none());
            assert!(place(&mut input, edge));
            focus.sync(&input, &scene, &layout, true);
            let initial = selected(horizontal);
            for _ in 0..5 {
                let now =
                    input.text_selection_scroll_deadline().unwrap() + Duration::from_millis(15);
                assert!(PointerCaret::advance_drag_scroll(
                    &text, &mut input, &scene, &layout, now
                ));
            }
            focus.sync(&input, &scene, &layout, true);
            let extended = selected(horizontal);
            assert!(extended.len() > initial.len() && extended.starts_with(&initial));
            assert_eq!(extended.contains('\n'), !horizontal);
            if horizontal {
                assert!(place(&mut input, handle.caret));
                assert!(input.text_selection_scroll_deadline().is_none());
                assert!(place(&mut input, edge));
            }
            input.finish_touch_selection_scroll();
            focus.sync(&input, &scene, &layout, true);
            let released = selected(horizontal);
            assert!(!PointerCaret::advance_drag_scroll(
                &text,
                &mut input,
                &scene,
                &layout,
                Instant::now() + Duration::from_secs(1)
            ));
            focus.sync(&input, &scene, &layout, true);
            assert_eq!(selected(horizontal), released);
        }
    }

    let mut generated = LongTextSelectionDemo::new();
    generated.set_mouse_mode(MouseSelectionMode::Caret);
    let component = generated.as_weak().upgrade().unwrap();
    exercise(generated, |line| {
        if line {
            component.get_line_selected()
        } else {
            component.get_selected()
        }
    });
    let module = interpret_example("examples/form/form.xr");
    let interpreted = module.create("LongTextSelectionDemo").unwrap();
    interpreted
        .set("mouse-mode", MouseSelectionMode::Caret.into())
        .unwrap();
    let state = interpreted.clone();
    exercise(interpreted, |line| {
        match state
            .get(if line { "line-selected" } else { "selected" })
            .unwrap()
        {
            Value::String(value) => value,
            value => panic!("expected selected text, got {value:?}"),
        }
    });
}

#[test]
fn single_line_drag_scrolls_ltr_and_rtl_in_both_backends() {
    use form_ui::LongTextSelectionDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{KeyEvent, MouseSelectionMode, PointerButton, PointerEvent};

    fn exercise(
        renderer: &mut Renderer,
        ui: Box<dyn Component>,
        selected: impl Fn() -> String,
        rtl: bool,
    ) {
        let mut preview = PreviewScene::new(ui);
        preview.advance(renderer);
        let bounds = preview
            .inspect_frame()
            .unwrap()
            .1
            .at_path(&[1])
            .unwrap()
            .bounds;
        let y = bounds.y + bounds.height * 0.5;
        let right = bounds.x + bounds.width;
        if rtl {
            preview.click(Point {
                x: (bounds.x + right) * 0.5,
                y,
            });
            preview.advance(renderer);
            let home = KeyEvent {
                key: "Home".into(),
                ..Default::default()
            };
            assert!(preview.keyboard_for_platform(renderer, &home, true, false));
            preview.advance(renderer);
        }

        let start = Point {
            x: if rtl { right - 7.0 } else { bounds.x + 7.0 },
            y,
        };
        let outside = Point {
            x: if rtl { bounds.x - 104.0 } else { right + 104.0 },
            y,
        };
        let contact = PointerContact {
            id: 39,
            primary: true,
            event: PointerEvent {
                button: PointerButton::Primary,
                ..Default::default()
            },
        };
        let clock = Instant::now();
        assert!(preview.press_contact(contact, start, false));
        preview.advance_at(renderer, clock);
        assert!(preview.move_contact(contact, outside));
        preview.advance_at(renderer, clock);
        let first = selected();
        assert!(!first.is_empty());
        if !rtl {
            assert!(first.starts_with("Project Atlas"), "{first:?}");
        }
        assert!(preview.next_frame_delay().is_some());
        for i in 1..=6 {
            preview.advance_at(renderer, clock + Duration::from_millis(i * 28));
        }
        let expanded = selected();
        assert!(
            expanded.len() > first.len(),
            "rtl={rtl}: {first:?} -> {expanded:?}"
        );
        assert!(expanded.starts_with(&first));
        let caret = preview.ime_area().unwrap();
        preview.finish_contact(contact, outside, false, false);
        preview.advance_at(renderer, clock + Duration::from_millis(220));
        assert_eq!(preview.ime_area(), Some(caret));
        assert_eq!(selected(), expanded);
        preview.advance_at(renderer, clock + Duration::from_millis(280));
        assert_eq!(selected(), expanded);
    }

    let mut renderer = test_renderer().unwrap();
    let program = interpret_example("examples/form/form.xr");
    let arabic = "نص عربي طويل لاختبار التحديد عند حافة حقل النص ".repeat(12);
    for rtl in [false, true] {
        let mut aot = LongTextSelectionDemo::new();
        let interpreted = program.create("LongTextSelectionDemo").unwrap();
        if rtl {
            aot.set_mouse_mode(MouseSelectionMode::Words);
            aot.set_line(arabic.clone());
            interpreted
                .set("mouse-mode", MouseSelectionMode::Words.into())
                .unwrap();
            interpreted.set("line", arabic.clone().into()).unwrap();
        }
        let control = aot.as_weak().upgrade().unwrap();
        exercise(
            &mut renderer,
            Box::new(aot),
            || control.get_line_selected(),
            rtl,
        );
        let control = interpreted.clone();
        exercise(
            &mut renderer,
            Box::new(interpreted),
            || match control.get("line-selected").unwrap() {
                Value::String(value) => value,
                value => panic!("expected the selected string, got {value:?}"),
            },
            rtl,
        );
    }
}

#[test]
fn accepting_drop_area_paints_above_its_child_and_clears_on_cancel() {
    let mut renderer = test_renderer().unwrap();
    let component = DragDropDemo::new();
    let scene = component.render();
    let mut input = Interaction::default();
    let before = renderer.snapshot(&scene, 560, 258, 1.0, &input).unwrap();
    input.arm_drag(&scene, &before.layout, Point { x: 100.0, y: 117.0 });
    assert!(
        input
            .drag_motion(&scene, &before.layout, Point { x: 420.0, y: 117.0 }, None)
            .captured
    );
    let hover = renderer.snapshot(&scene, 560, 258, 1.0, &input).unwrap();
    assert_ne!(hover.pixel(328, 110), before.pixel(328, 110));
    assert_eq!(hover.pixel(520, 140), before.pixel(520, 140));
    assert!(input.cancel_drag().captured);
    let after = renderer.snapshot(&scene, 560, 258, 1.0, &input).unwrap();
    assert_same_pixels(&before, &after);
}

#[test]
fn file_drag_highlight_tracks_the_accepting_area() {
    use std::sync::Arc;
    use xrack_layout::FileDragInput;

    let mut renderer = test_renderer().unwrap();
    let component = FileDropDemo::new();
    let scene = component.render();
    let mut input = Interaction::default();
    let initial = renderer.snapshot(&scene, 536, 310, 1.0, &input).unwrap();
    let paths: Arc<[String]> = [std::env::temp_dir()
        .join("photo.png")
        .to_str()
        .unwrap()
        .into()]
    .into();
    let movement = |x| FileDragInput::Moved {
        sequence: 1,
        point: Point { x, y: 110.0 },
        paths: paths.clone(),
    };
    assert!(
        !input
            .file_drag_event(&scene, &initial.layout, movement(120.0))
            .events
            .is_empty()
    );
    let accepted = renderer.snapshot(&scene, 536, 310, 1.0, &input).unwrap();
    assert_ne!(accepted.pixel(26, 110), initial.pixel(26, 110));
    assert_eq!(accepted.pixel(280, 110), initial.pixel(280, 110));
    assert!(
        !input
            .file_drag_event(&scene, &initial.layout, movement(330.0))
            .events
            .is_empty()
    );
    let rejected = renderer.snapshot(&scene, 536, 310, 1.0, &input).unwrap();
    assert_same_pixels(&rejected, &initial);
}

#[test]
fn switch_thumb_follows_the_drag_before_the_bound_value_changes() {
    use std::time::{Duration, Instant};
    use xrack_layout::{ScrollGestureKind, ToggleGeometry};

    let mut renderer = test_renderer().unwrap();
    let native = controls_ui::DirectionalFeedbackDemo::new();
    let source = include_str!("../../../../examples/controls/controls.xr");
    let compiled =
        xrack_compiler::prepare_preview(source, "controls.xr", Default::default()).unwrap();
    let interpreted = xrack_interpreter::Program::from_module(&compiled.module)
        .unwrap()
        .create("DirectionalFeedbackDemo")
        .unwrap();
    let mut input = Interaction::default();
    let scene = native.render();
    let before = renderer.snapshot(&scene, 464, 310, 1.0, &input).unwrap();
    let path = [1, 1];
    let item = before.layout.at_path(&path).unwrap();
    let track = ToggleGeometry::new(
        scene.at_path(&path).unwrap(),
        item.bounds,
        item.layout_direction,
    )
    .indicator;
    let y = track.y + track.height * 0.5;
    let start = Point {
        x: track.x + 18.0,
        y,
    };
    let moved = Point {
        x: start.x + 13.5,
        y,
    };
    let now = Instant::now();
    let drag = |scene: &Node, layout: &xrack_layout::LayoutNode, input: &mut Interaction| {
        assert!(input.begin_scroll_gesture(
            scene,
            layout,
            start,
            now,
            ScrollGestureKind::MouseControl
        ));
        assert!(input.move_scroll_gesture(scene, layout, moved, now + Duration::from_millis(30)));
    };
    drag(&scene, &before.layout, &mut input);

    let preview = renderer.snapshot(&scene, 464, 310, 1.0, &input).unwrap();
    let interpreted_scene = interpreted.render();
    let mut interpreted_input = Interaction::default();
    let interpreted_layout = renderer.layout_with_input(
        &interpreted_scene,
        Size::new(464.0, 310.0),
        &interpreted_input,
    );
    drag(
        &interpreted_scene,
        &interpreted_layout,
        &mut interpreted_input,
    );
    let counterpart = renderer
        .snapshot(&interpreted_scene, 464, 310, 1.0, &interpreted_input)
        .unwrap();
    assert_same_pixels(&counterpart, &preview);
    assert_eq!(
        preview.layout.at_path(&path).unwrap().switch_position,
        Some(0.25)
    );
    assert!(native.get_wireless());
    assert_eq!(native.get_wireless_changes(), 0);
    let initial = (track.x + 9.0) as u32;
    let shifted = (track.x + 22.5) as u32;
    assert_eq!(
        before.pixel(initial, y as u32),
        preview.pixel(shifted, y as u32)
    );
    assert_ne!(
        before.pixel(initial, y as u32),
        preview.pixel(initial, y as u32)
    );
    input.cancel_scroll_gesture();
    let restored = renderer.snapshot(&scene, 464, 310, 1.0, &input).unwrap();
    assert_recomposited(&renderer, &restored, &before, "restored vs before");
}

#[test]
fn animated_button_press_paints_in_the_absence_of_pointer_input() {
    use controls_ui::ProgrammaticButtonsDemo;
    use xrack_runtime::Component;

    let mut native = ProgrammaticButtonsDemo::new();
    let compiled = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/controls/controls.xr"),
        "controls.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = xrack_interpreter::Program::from_module(&compiled.module)
        .unwrap()
        .create("ProgrammaticButtonsDemo")
        .unwrap();
    let mut renderer = test_renderer().unwrap();
    fn render(
        renderer: &mut Renderer,
        ui: &impl Component,
    ) -> (xrack_renderer_wgpu::Snapshot, (u32, u32)) {
        let input = Interaction::default();
        let (scene, layout) =
            renderer.prepare_scene(ui, ui.render_shared(), Size::new(466.0, 261.0), &input);
        let content = scene
            .children
            .iter()
            .position(|child| child.kind == ItemKind::VerticalLayout)
            .unwrap();
        let target = [content, 0, 0];
        assert_eq!(scene.at_path(&target).unwrap().element_id(), Some("target"));
        let bounds = layout.at_path(&target).unwrap().bounds;
        let probe = ((bounds.x + 9.0) as u32, (bounds.y + 9.0) as u32);
        (
            renderer
                .snapshot_prepared(&scene, layout, 466, 261, 1.0, &input)
                .unwrap(),
            probe,
        )
    }
    let (idle, point) = render(&mut renderer, &native);
    native.invoke_run_animated();
    interpreted.invoke("run-animated", &[]).unwrap();
    let (held, _) = render(&mut renderer, &native);
    let (other, _) = render(&mut renderer, &interpreted);
    assert_same_pixels(&held, &other);
    assert_ne!(idle.pixel(point.0, point.1), held.pixel(point.0, point.1));
}
