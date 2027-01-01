use crate::*;

#[test]
fn date_exclusions_guard_live_calendar_and_picker_routes_in_both_backends() {
    use xrack_layout::CalendarGeometry;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{CalendarAction, Date, KeyEvent, VecModel};

    fn exercise(
        renderer: &mut Renderer,
        mut component: Box<dyn Component>,
        weekdays: VecModel<i64>,
        closed_dates: VecModel<Date>,
    ) {
        let date = |day| Date::new(2024, 3, day).unwrap();
        let before = component.render_shared();
        assert!(
            xrack_runtime::CalendarState::from_node(before.find("calendar").unwrap())
                .allows(date(2))
        );
        weekdays.push(6);
        weekdays.push(7);
        let saturday = ControlAction::Calendar(CalendarAction::Select(date(2)));
        assert!(!component.control_at(&before, &[1], saturday));
        let sunday = component.render_shared();
        closed_dates.push(date(4));
        let monday = ControlAction::Calendar(CalendarAction::Select(date(4)));
        assert!(!component.control_at(&sunday, &[1], monday));
        let mut preview = PreviewScene::new(component);
        preview.render_animated(renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let grid = CalendarGeometry::for_layout(
            scene.find("calendar").unwrap(),
            layout.at_path(&[1]).unwrap(),
        );
        let weekend = grid.days().find(|day| day.date == date(2)).unwrap();
        assert!(!weekend.enabled);
        preview.click(Point {
            x: weekend.bounds.x + 4.0,
            y: weekend.bounds.y + 4.0,
        });
        preview.render_animated(renderer).unwrap();
        assert_eq!(
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find("calendar")
                .unwrap()
                .date("date"),
            Some(date(1))
        );
        let press = |preview: &mut PreviewScene, renderer: &mut Renderer, key: &str, pressed| {
            assert!(preview.keyboard(
                renderer,
                &KeyEvent {
                    key: key.into(),
                    ..Default::default()
                },
                pressed
            ));
            preview.render_animated(renderer).unwrap();
        };
        // Ensure focus is on a selectable day before moving across the weekend.
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let grid = CalendarGeometry::for_layout(
            scene.find("calendar").unwrap(),
            layout.at_path(&[1]).unwrap(),
        );
        let friday = grid.action_bounds(CalendarAction::Select(date(1))).unwrap();
        preview.click(Point {
            x: friday.x + 4.0,
            y: friday.y + 4.0,
        });
        preview.render_animated(renderer).unwrap();
        press(&mut preview, renderer, "ArrowRight", true);
        assert_eq!(
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find("calendar")
                .unwrap()
                .date("date"),
            Some(date(5))
        );
        preview.click(Point { x: 40.0, y: 410.0 });
        preview.render_animated(renderer).unwrap();
        closed_dates.push(date(5));
        preview.render_animated(renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let picker = scene.find("picker").unwrap();
        assert!(picker.is_visible());
        assert!(!layout.at_path(&[3, 1, 1]).unwrap().enabled);
        assert_eq!(picker.children[0].date("date"), Some(date(5)));
        let grid =
            CalendarGeometry::for_layout(&picker.children[0], layout.at_path(&[3, 0]).unwrap());
        assert_eq!(grid.cursor(), Some(date(6)));
        // The invalid draft disables Accept. Tab must skip it in both orders.
        tab_to_picker_button(&mut preview, renderer, "picker", DialogRole::Reject);
        press(&mut preview, renderer, "Tab", true);
        let (scene, _, focus) = preview.inspect_frame().unwrap();
        assert_eq!(focus, Some(&[3, 0][..]));
        assert_eq!(scene.at_path(&[3, 0]).unwrap().date("date"), Some(date(5)));
        press(&mut preview, renderer, "ArrowRight", true);
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        assert_eq!(scene.at_path(&[3, 0]).unwrap().date("date"), Some(date(6)));
        assert_eq!(scene.find("calendar").unwrap().date("date"), Some(date(5)));
        assert!(layout.at_path(&[3, 1, 1]).unwrap().enabled);
        tab_to_picker_button(&mut preview, renderer, "picker", DialogRole::Accept);
        press(&mut preview, renderer, "Enter", true);
        press(&mut preview, renderer, "Enter", false);
        let scene = preview.inspect_frame().unwrap().0;
        assert!(!scene.find("picker").unwrap().is_visible());
        assert_eq!(scene.find("calendar").unwrap().date("date"), Some(date(6)));
    }

    let mut renderer = test_renderer().unwrap();
    let friday = Date::new(2024, 3, 1).unwrap();
    let mut aot = CalendarDemo::new();
    aot.set_selected(friday);
    aot.set_month(friday);
    let weekdays = aot.model_blocked_weekdays();
    let closed_dates = aot.model_closed_dates();
    exercise(&mut renderer, Box::new(aot), weekdays, closed_dates);
    let program = interpret_example("examples/controls/controls.xr");
    let interpreter = program.create("CalendarDemo").unwrap();
    interpreter.set("selected", friday.into()).unwrap();
    interpreter.set("month", friday.into()).unwrap();
    let weekdays = VecModel::default();
    interpreter
        .set(
            "blocked-weekdays",
            xrack_runtime::Value::IntModel(weekdays.clone()),
        )
        .unwrap();
    let closed_dates = interpreter.date_model("closed-dates").unwrap();
    exercise(&mut renderer, Box::new(interpreter), weekdays, closed_dates);
}

#[test]
fn page_paints_bands_and_clips_the_body_across_resize_and_visibility() {
    let mut renderer = test_renderer().unwrap();
    let mut demo = PageDemo::new();
    let input = Interaction::default();
    let mut scene = demo.render();
    // Oversize the compiled body and start it above its viewport. Page still
    // clips it to the content region before painting or dispatching input.
    let body = &mut scene.children_mut()[0].children_mut()[1];
    body.write_input("y", xrack_runtime::Length(-80.0));
    body.write_input("height", xrack_runtime::Length(400.0));
    let frame = renderer.snapshot(&scene, 360, 240, 1.0, &input).unwrap();
    // Sample the header padding above the glyphs, independent of font metrics.
    assert_eq!(frame.pixel(300, 4), Some([0x25, 0x32, 0x49, 255]));
    assert_eq!(frame.pixel(300, 110), Some([0x38, 0x60, 0x55, 255]));
    assert_eq!(frame.pixel(4, 110), Some([0x14, 0x1d, 0x2a, 255]));
    assert_eq!(frame.pixel(300, 230), Some([0x25, 0x3f, 0x51, 255]));

    demo.set_show_header(false);
    let frame = renderer
        .snapshot(&demo.render(), 420, 300, 1.0, &input)
        .unwrap();
    assert_eq!(frame.pixel(390, 20), Some([0x38, 0x60, 0x55, 255]));
    assert_eq!(frame.pixel(390, 290), Some([0x25, 0x3f, 0x51, 255]));
}

#[test]
fn stack_layout_paints_only_the_selected_item() {
    let mut renderer = test_renderer().unwrap();
    let mut window = xrack_runtime::Node::new("Window", None);
    let mut layers = xrack_runtime::Node::new("StackLayout", None);
    for packed in [0xc8482aff, 0x3577d0ff] {
        let mut child = xrack_runtime::Node::new("Rectangle", None);
        child.write_input("background", xrack_runtime::Color(packed));
        layers.push_child(child);
    }
    window.push_child(layers);
    for (index, expected) in [[200, 72, 42, 255], [53, 119, 208, 255]]
        .into_iter()
        .enumerate()
    {
        window.children_mut()[0].write_input("current-index", (index as i64));
        let shot = renderer
            .snapshot(&window, 114, 76, 1.0, &Interaction::default())
            .unwrap();
        let pixel = shot.pixel(55, 35).unwrap();
        assert!(
            pixel
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{pixel:?}"
        );
    }
}

#[test]
fn a_vetoed_stack_navigation_paints_the_confirmation_over_the_same_page() {
    use xrack_runtime::StackNavigation;

    let mut renderer = test_renderer().unwrap();
    let mut ui = StackGuardDemo::new();
    assert!(ui.navigate_stack("navigation", StackNavigation::Push("editor")));
    ui.set_draft("新的界面设计".into());
    let original = ui.render_shared();
    let input = Interaction::default();
    let before = renderer.snapshot(&original, 560, 360, 1.0, &input).unwrap();
    assert!(before.layout.dialog_paths().is_empty());
    let current = ui.stack_snapshot("navigation").unwrap();
    assert!(!ui.navigate_stack("navigation", StackNavigation::Pop));
    let scene = ui.render_shared();
    let blocked = renderer.snapshot(&scene, 560, 360, 1.0, &input).unwrap();
    assert_eq!(blocked.layout.dialog_paths(), &[vec![4]]);
    assert!(std::sync::Arc::ptr_eq(
        &current,
        &ui.stack_snapshot("navigation").unwrap()
    ));
    assert_eq!(
        scene.find("note-field").unwrap().text("text"),
        Some("新的界面设计")
    );
    assert_ne!(before.pixel(30, 280), blocked.pixel(30, 280));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        blocked
            .save_png(std::path::Path::new(&path).join("stack-guard.png"))
            .unwrap();
    }
}

#[test]
fn controls_state_matrix_keeps_aot_and_interpreter_pixels_and_focus_in_sync() {
    use std::time::Duration;
    use xrack_runtime::Component;

    let device = test_device().unwrap();
    let mut generated = Renderer::with_device(device.clone()).unwrap();
    let mut interpreted = Renderer::with_device(device).unwrap();
    let mut ui = ControlsDemo::new();
    let live = interpret_example("examples/controls/controls.xr")
        .create("ControlsDemo")
        .unwrap();
    let path = [2, 1];
    for dpi in [1, 2] {
        let mut inputs = [Interaction::default(), Interaction::default()];
        let mut original: Option<xrack_renderer_wgpu::Snapshot> = None;
        for state in [
            "idle", "hover", "pressed", "focused", "disabled", "restored",
        ] {
            let disabled = state == "disabled";
            ui.set_muted(disabled);
            live.set("muted", disabled.into()).unwrap();
            let draw =
                |renderer: &mut Renderer, component: &dyn Component, input: &mut Interaction| {
                    let scene = component.render_shared();
                    let layout = renderer.layout_with_input(&scene, Size::new(540., 652.), input);
                    input.reconcile(&scene, &layout);
                    let item = layout.at_path(&path).unwrap();
                    assert_eq!(item.enabled, !disabled);
                    let target = input.accessibility_target(&scene, &layout, &path);
                    assert_eq!(target.is_some(), !disabled);
                    match state {
                        "hover" => {
                            let point = SliderGeometry::new(item.bounds, Orientation::Horizontal)
                                .position(0.25);
                            input.pointer_move(&scene, &layout, point);
                            assert!(input.is_hovered(&path));
                        }
                        "pressed" => {
                            input.pointer_press();
                            assert!(input.is_pressed(&path));
                        }
                        "focused" => {
                            *input = Interaction::default();
                            input.focus_target(&scene, &layout, target.unwrap());
                            assert!(input.is_focused(&path));
                        }
                        "disabled" => assert!(!input.is_focused(&path)),
                        "restored" => *input = Interaction::default(),
                        _ => {}
                    }
                    renderer
                        .snapshot_at(
                            &scene,
                            540 * dpi,
                            652 * dpi,
                            dpi as f32,
                            input,
                            Duration::ZERO,
                        )
                        .unwrap()
                };
            let a = draw(&mut generated, &ui, &mut inputs[0]);
            let b = draw(&mut interpreted, &live, &mut inputs[1]);
            assert_same_pixels(&a, &b);
            if let Some(idle) = &original {
                if matches!(state, "focused" | "disabled") {
                    assert!(a.rgba != idle.rgba, "missing {state} appearance at {dpi}x");
                }
                if state == "restored" {
                    assert_recomposited(&generated, &a, idle, format_args!("restored at {dpi}x"));
                }
            } else {
                original = Some(a);
            }
        }
    }
}

#[test]
fn rtl_menus_paint_mirrored_icons_and_cascades_in_both_backends() {
    let mut renderer = test_renderer().unwrap();
    let size = Size::new(620.0, 366.0);
    let text = xrack_renderer_wgpu::TextSystem::system().unwrap();
    let mut native = MenuDemo::new();
    native.set_rtl(true);
    native.set_show_grid(true);
    let interpreted = interpret_example("examples/menu/menu.xr")
        .create("MenuDemo")
        .unwrap();
    interpreted.set("rtl", true.into()).unwrap();
    interpreted.set("show-grid", true.into()).unwrap();
    let mut aot = UiDriver::new(
        native,
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        size,
    );
    let mut interpreter = UiDriver::new(interpreted, text, size);
    aot.click("view-menu");
    interpreter.click("view-menu");
    let aot_frame = renderer
        .snapshot(aot.scene(), 620, 366, 1.0, aot.input())
        .unwrap();
    let interpreted_frame = renderer
        .snapshot(interpreter.scene(), 620, 366, 1.0, interpreter.input())
        .unwrap();
    assert_same_pixels(&interpreted_frame, &aot_frame);
    let panels = aot.menus();
    let panel = &panels[0];
    let icon = panel.icon_bounds(0);
    assert!(icon.x > panel.bounds.x + panel.bounds.width * 0.5);
    assert_eq!(panel.rows[0].checked, Some(true));
    assert!((icon.x as u32..(icon.x + icon.width) as u32).any(|x| {
        (icon.y as u32..(icon.y + icon.height) as u32)
            .any(|y| aot_frame.pixel(x, y) == Some([0xff, 0xb4, 0x54, 255]))
    }));

    aot.menu_key(MenuKey::Escape);
    interpreter.menu_key(MenuKey::Escape);
    aot.click("file-menu");
    interpreter.click("file-menu");
    for key in [MenuKey::Down, MenuKey::Left] {
        aot.menu_key(key);
        interpreter.menu_key(key);
    }
    let panels = aot.menus();
    assert_eq!(panels.len(), 2);
    assert_eq!(
        panels[1].bounds.x + panels[1].bounds.width,
        panels[0].bounds.x
    );
    let aot_frame = renderer
        .snapshot(aot.scene(), 620, 366, 1.0, aot.input())
        .unwrap();
    let interpreted_frame = renderer
        .snapshot(interpreter.scene(), 620, 366, 1.0, interpreter.input())
        .unwrap();
    assert_same_pixels(&interpreted_frame, &aot_frame);
}

#[test]
fn button_display_paints_stacked_tint_and_mirrors_beside_mode_in_both_backends() {
    use menu_ui::ButtonDisplayDemo;
    use xrack_runtime::Component;

    let mut native = ButtonDisplayDemo::new();
    let interpreted = interpret_example("examples/menu/menu.xr")
        .create("ButtonDisplayDemo")
        .unwrap();
    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let size = Size::new(475.0, 300.0);
    for rtl in [false, true] {
        native.set_rtl(rtl);
        interpreted.set("rtl", rtl.into()).unwrap();
        let (scene, layout) = renderer.prepare_scene(&native, native.render_shared(), size, &input);
        let bounds = |slot| layout.at_path(&[0, 0, slot]).unwrap().bounds;
        let (beside, stacked, text) = (bounds(0), bounds(1), bounds(3));
        let frame = renderer
            .snapshot_prepared(&scene, layout, 475, 300, 1.0, &input)
            .unwrap();
        let (scene, layout) =
            renderer.prepare_scene(&interpreted, interpreted.render_shared(), size, &input);
        let other = renderer
            .snapshot_prepared(&scene, layout, 475, 300, 1.0, &input)
            .unwrap();
        assert_same_pixels(&frame, &other);
        let count = |x: std::ops::Range<u32>, y: std::ops::Range<u32>, color| {
            x.flat_map(|x| y.clone().map(move |y| (x, y)))
                .filter(|&(x, y)| frame.pixel(x, y) == Some(color))
                .count()
        };
        let center = (beside.x + beside.width * 0.5) as u32;
        let vertical = beside.y.ceil() as u32..(beside.y + beside.height).floor() as u32;
        let gold = [0xff, 0xb4, 0x54, 255];
        let leading = if rtl {
            center..(beside.x + beside.width).floor() as u32
        } else {
            beside.x.ceil() as u32..center
        };
        let trailing = if rtl {
            beside.x.ceil() as u32..center
        } else {
            center..(beside.x + beside.width).floor() as u32
        };
        assert!(count(leading, vertical.clone(), gold) > 0);
        assert_eq!(count(trailing, vertical, gold), 0);
        assert!(
            count(
                stacked.x.ceil() as u32..(stacked.x + stacked.width).floor() as u32,
                stacked.y.ceil() as u32..(stacked.y + stacked.height * 0.5).floor() as u32,
                [0xe7, 0xa6, 0x46, 255]
            ) > 0
        );
        assert_eq!(
            count(
                text.x.ceil() as u32..(text.x + text.width).floor() as u32,
                text.y.ceil() as u32..(text.y + text.height).floor() as u32,
                gold
            ),
            0
        );
    }
}
