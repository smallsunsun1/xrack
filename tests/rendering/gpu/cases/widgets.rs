use crate::*;

#[test]
fn slotted_content_and_replacement_controls_paint_identically_in_both_backends() {
    use xrack_runtime::Component;

    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let size = Size::new(480.0, 270.0);
    let aot = slots_ui::SlotDemo::new();
    let interpreter = interpret_example("examples/slots/slots.xr")
        .create("SlotDemo")
        .unwrap();
    let (scene, _) = renderer.prepare_scene(&aot, aot.render_shared(), size, &input);
    let aot = renderer.snapshot(&scene, 480, 270, 1.0, &input).unwrap();
    let (scene, _) =
        renderer.prepare_scene(&interpreter, interpreter.render_shared(), size, &input);
    let interpreted = renderer.snapshot(&scene, 480, 270, 1.0, &input).unwrap();
    assert_same_pixels(&interpreted, &aot);
    assert!(
        aot.rgba
            .chunks_exact(4)
            .any(|pixel| pixel == [0xfd, 0x9f, 0x58, 0xff])
    );
    for color in [[0x26, 0x67, 0x5a, 0xff], [0x6d, 0xda, 0xc5, 0xff]] {
        assert!(
            aot.rgba.chunks_exact(4).any(|pixel| pixel == color),
            "{color:?}"
        );
    }
}

#[test]
fn custom_spin_indicators_paint_identically_and_keep_the_other_default_arrow() {
    use xrack_runtime::Component;

    let mut renderer = test_renderer().unwrap();
    let size = Size::new(440.0, 250.0);
    let mut aot = slots_ui::SpinIndicatorDemo::new();
    let interpreter = interpret_example("examples/slots/slots.xr")
        .create("SpinIndicatorDemo")
        .unwrap();
    let text = xrack_renderer_wgpu::TextSystem::system().unwrap();

    for rtl in [false, true] {
        aot.set_rtl(rtl);
        interpreter.set("rtl", rtl.into()).unwrap();
        let mut input = Interaction::default();
        let (scene, layout) = renderer.prepare_scene(&aot, aot.render_shared(), size, &input);
        let path = [0, 2];
        let price = layout.at_path(&path).unwrap();
        let node = scene.at_path(&path).unwrap();
        let geometry = SpinGeometry::for_layout(price, node);
        let snapshot = renderer.snapshot(&scene, 440, 250, 1.0, &input).unwrap();
        let (interpreted_scene, _) =
            renderer.prepare_scene(&interpreter, interpreter.render_shared(), size, &input);
        let interpreted = renderer
            .snapshot(&interpreted_scene, 440, 250, 1.0, &input)
            .unwrap();
        assert_same_pixels(&interpreted, &snapshot);

        let paint_at = |rect: xrack_layout::Rect| {
            snapshot.pixel((rect.x + 10.0) as u32, (rect.y + 8.0) as u32)
        };
        assert_eq!(paint_at(geometry.up), Some([0x26, 0x3d, 0x50, 0xff]));
        assert_ne!(paint_at(geometry.down), paint_at(geometry.up));
        let target = input.accessibility_target(&scene, &layout, &path).unwrap();
        input.accessibility_focus(target.clone());
        input.sync_editor(&scene);
        let caret = text
            .editor_ime_area(&mut input, &scene, &layout, true)
            .unwrap();
        assert_eq!(caret.x > geometry.text.x + geometry.text.width * 0.5, rtl);
        assert!(
            caret.x >= geometry.text.x
                && caret.x + caret.width <= geometry.text.x + geometry.text.width
        );
        let button = Point {
            x: geometry.up.x + 4.0,
            y: geometry.up.y + 4.0,
        };
        assert!(
            xrack_renderer_wgpu::PointerCaret::new(
                &input, &scene, &layout, &target, button, button, false
            )
            .is_none()
        );
        let entry = Point {
            x: caret.x,
            y: caret.y + caret.height * 0.5,
        };
        let caret_hit = xrack_renderer_wgpu::PointerCaret::new(
            &input, &scene, &layout, &target, entry, entry, false,
        )
        .unwrap();
        assert!(caret_hit.place(&text, &mut input, &scene, &layout));
    }
}

#[test]
fn pattern_validation_preserves_prefixes_and_rechecks_dynamic_rules_in_both_backends() {
    use form_ui::PatternValidationDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{InputValidity, InputValidity::*, KeyEvent};

    fn exercise(
        renderer: &mut Renderer,
        ui: Box<dyn Component>,
        read: impl Fn() -> (String, bool, i64, InputValidity),
        mut set_pattern: impl FnMut(&str),
    ) {
        let mut preview = PreviewScene::new(ui);
        preview.advance(renderer);
        preview.click(Point { x: 35.0, y: 72.0 });
        preview.advance(renderer);
        let enter = KeyEvent {
            key: "Enter".into(),
            ..Default::default()
        };
        preview.edit(EditAction::Insert("AB-12"));
        preview.advance(renderer);
        assert_eq!(read(), ("AB-12".into(), false, 0, Intermediate));
        preview.keyboard_for_platform(renderer, &enter, true, false);
        preview.advance(renderer);
        assert_eq!(read(), ("AB-12".into(), false, 0, Intermediate));
        preview.edit(EditAction::Insert("x"));
        preview.advance(renderer);
        assert_eq!(read().0, "AB-12");

        assert!(preview.begin_text_composition(renderer, 91));
        assert!(preview.update_text_composition(91, "3".into()));
        preview.advance(renderer);
        assert!(!read().1);
        assert!(preview.finish_text_composition(91, "3"));
        preview.advance(renderer);
        assert_eq!(read(), ("AB-123".into(), true, 0, Acceptable));
        assert!(preview.keyboard_for_platform(renderer, &enter, true, false));
        preview.advance(renderer);
        assert_eq!(read(), ("AB-123".into(), true, 1, Acceptable));

        set_pattern("[甲乙]{2}-[0-9]{3}");
        preview.advance(renderer);
        assert_eq!(read(), ("AB-123".into(), false, 1, Invalid));
        preview.edit(EditAction::SelectAll);
        preview.paste("甲乙-304");
        preview.advance(renderer);
        assert_eq!(read(), ("甲乙-304".into(), true, 1, Acceptable));
        set_pattern("[");
        preview.advance(renderer);
        assert_eq!(read(), ("甲乙-304".into(), false, 1, Invalid));
        set_pattern("");
        preview.advance(renderer);
        assert_eq!(read(), ("甲乙-304".into(), true, 1, Acceptable));
    }

    let mut renderer = test_renderer().unwrap();
    let aot = PatternValidationDemo::new();
    let control = aot.as_weak().upgrade().unwrap();
    let mut setter = aot.as_weak().upgrade().unwrap();
    exercise(
        &mut renderer,
        Box::new(aot),
        || {
            (
                control.get_code(),
                control.get_ready(),
                control.get_submissions(),
                control.get_validation(),
            )
        },
        |pattern| setter.set_pattern(pattern.into()),
    );
    let interpreted = interpret_example("examples/form/form.xr")
        .create("PatternValidationDemo")
        .unwrap();
    let control = interpreted.clone();
    exercise(
        &mut renderer,
        Box::new(interpreted),
        || {
            let Value::String(code) = control.get("code").unwrap() else {
                panic!("expected code")
            };
            let Value::Bool(ready) = control.get("ready").unwrap() else {
                panic!("expected readiness")
            };
            let Value::Int(submissions) = control.get("submissions").unwrap() else {
                panic!("expected count")
            };
            let Value::InputValidity(validity) = control.get("validation").unwrap() else {
                panic!("expected validity")
            };
            (code, ready, submissions, validity)
        },
        |pattern| control.set("pattern", pattern.to_owned().into()).unwrap(),
    );
}

#[test]
#[ignore = "Manual 60 fps frame export for the deal example"]
fn deal_sequence_record_forward_and_reverse() {
    let mut renderer = test_renderer().unwrap();
    let output = std::path::PathBuf::from(std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR").unwrap());
    let mut app = deal_ui::DealDemo::new();
    app.set_automatic(false);
    let input = Interaction::default();
    for (pass, command) in ["restart", "backwards"].into_iter().enumerate() {
        assert!(app.dispatch(command, "clicked"));
        for frame in 0..200 {
            if frame > 0 && app.get_running() {
                assert!(app.invoke_advance(1. / 60.));
            }
            renderer
                .snapshot(&app.render(), 768, 444, 1., &input)
                .unwrap()
                .save_png(output.join(format!("deal-{:03}.png", pass * 200 + frame)))
                .unwrap();
        }
        assert!(!app.get_running());
        assert_eq!(
            app.get_status(),
            if pass == 0 { "Complete" } else { "Ready" }
        );
    }
}

#[test]
fn round_toolbar_paints_the_button_cutout_and_both_separator_orientations() {
    use menu_ui::RoundToolbarDemo;

    let mut renderer = test_renderer().unwrap();
    let scene = RoundToolbarDemo::new().render();
    let input = Interaction::default();
    let frame = renderer.snapshot(&scene, 480, 280, 1.0, &input).unwrap();
    assert_eq!(frame.pixel(25, 57), Some([0x38, 0x49, 0x60, 255]));
    assert_eq!(frame.pixel(51, 69), Some([0x49, 0x69, 0xdf, 255]));
    let line = |toolbar| {
        let parent = scene
            .children
            .iter()
            .position(|node| node.element_id() == Some(toolbar))
            .unwrap();
        frame.layout.at_path(&[parent, 1]).unwrap().bounds
    };
    let vertical = line("horizontal");
    let horizontal = line("vertical");
    assert_eq!(vertical.width, 12.0);
    assert_eq!(horizontal.height, 12.0);
    let x = (vertical.x + vertical.width * 0.5) as u32;
    let y = (vertical.y + vertical.height * 0.5) as u32;
    assert_eq!(frame.pixel(x, y), Some([0xe4, 0xb6, 0x78, 255]));
    assert_ne!(frame.pixel(x, vertical.y as u32 + 1), frame.pixel(x, y));
    let x = (horizontal.x + horizontal.width * 0.5) as u32;
    let y = (horizontal.y + horizontal.height * 0.5) as u32;
    assert_eq!(frame.pixel(x, y), Some([0x9c, 0xdb, 0xbd, 255]));
    assert_ne!(frame.pixel(horizontal.x as u32 + 1, y), frame.pixel(x, y));
}

#[test]
fn checkbox_paints_distinct_unchecked_partial_and_checked_marks() {
    use xrack_runtime::CheckState;
    let mut renderer = test_renderer().unwrap();
    let mut ui = CheckStateDemo::new();
    let input = Interaction::default();
    let unchecked = renderer
        .snapshot(&ui.render(), 452, 350, 1.0, &input)
        .unwrap();
    ui.set_cycle_state(CheckState::PartiallyChecked);
    let partial = renderer
        .snapshot(&ui.render(), 452, 350, 1.0, &input)
        .unwrap();
    ui.set_cycle_state(CheckState::Checked);
    let checked = renderer
        .snapshot(&ui.render(), 452, 350, 1.0, &input)
        .unwrap();
    let different_mark = |a: &xrack_renderer_wgpu::Snapshot, b: &xrack_renderer_wgpu::Snapshot| {
        (174..192).any(|y| (30..48).any(|x| a.pixel(x, y) != b.pixel(x, y)))
    };
    assert!(different_mark(&unchecked, &partial));
    assert!(different_mark(&partial, &checked));
}

#[test]
fn decimal_spin_box_paints_its_configured_decimal_separator() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = DecimalSpinDemo::new();
    let input = Interaction::default();
    let before = renderer
        .snapshot(&ui.render(), 480, 306, 1.0, &input)
        .unwrap();
    ui.set_use_comma(false);
    let after = renderer
        .snapshot(&ui.render(), 480, 306, 1.0, &input)
        .unwrap();
    let area = SpinGeometry::new(before.layout.at_path(&[1]).unwrap().bounds).text;
    assert!((area.y as u32..(area.y + area.height) as u32).any(|y| {
        (area.x as u32..(area.x + area.width) as u32)
            .any(|x| before.pixel(x, y) != after.pixel(x, y))
    }));
    assert_eq!(ui.get_level(), 0.2);
}

#[test]
fn custom_calendar_content_paints_and_updates_the_corresponding_date() {
    use xrack_layout::CalendarGeometry;
    use xrack_runtime::Date;
    let mut renderer = test_renderer().unwrap();
    let mut ui = CalendarAgendaDemo::new();
    let input = Interaction::default();
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 576, 478, 1.0, &input).unwrap();
    let path = [6];
    let geometry = CalendarGeometry::new(
        scene.at_path(&path).unwrap(),
        before.layout.at_path(&path).unwrap().bounds,
    );
    let chip = |day| {
        let rect = geometry
            .days()
            .find(|cell| cell.date == Date::new(2026, 11, day).unwrap())
            .unwrap()
            .bounds;
        ((rect.x + 12.0) as u32, (rect.y + 34.0) as u32)
    };
    let review = chip(12);
    let release = chip(19);
    assert_ne!(
        before.pixel(review.0, review.1),
        before.pixel(release.0, release.1)
    );
    let slot = geometry
        .days()
        .find(|day| day.date == ui.get_review_date())
        .unwrap()
        .slot;
    let mut oversized = scene.clone();
    let month = &mut std::rc::Rc::make_mut(&mut oversized).children_mut()[6];
    let marker = &mut month.children_mut()[0].children_mut()[slot].children_mut()[1];
    marker.write_input("x", xrack_runtime::Length(-140.0));
    marker.write_input("width", xrack_runtime::Length(210.0));
    let clipped = renderer
        .snapshot(&oversized, 576, 478, 1.0, &input)
        .unwrap();
    let neighbor = chip(11);
    assert_eq!(
        before.pixel(neighbor.0, neighbor.1),
        clipped.pixel(neighbor.0, neighbor.1)
    );
    ui.set_review_date(Date::new(2027, 1, 1).unwrap());
    let after = renderer
        .snapshot(&ui.render_shared(), 576, 478, 1.0, &input)
        .unwrap();
    assert_ne!(
        before.pixel(review.0, review.1),
        after.pixel(review.0, review.1)
    );
    assert_eq!(
        before.pixel(release.0, release.1),
        after.pixel(release.0, release.1)
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        before
            .save_png(std::path::Path::new(&path).join("calendar-agenda.png"))
            .unwrap();
    }
}

#[test]
fn system_choice_marks_separate_the_selection_from_keyboard_highlight_in_both_directions() {
    let mut renderer = test_renderer().unwrap();
    let program = interpret_example("examples/selection/selection.xr");
    for rtl in [false, true] {
        let viewport = Size::new(420.0, 304.0);
        let mut native = selection_ui::ComboPopupStyleDemo::new();
        native.set_rtl(rtl);
        let interpreted = program.create("ComboPopupStyleDemo").unwrap();
        interpreted.set("rtl", rtl.into()).unwrap();
        let mut native = UiDriver::headless(native, viewport);
        let mut interpreted = UiDriver::headless(interpreted, viewport);
        native.click("popup-choice");
        interpreted.click("popup-choice");
        native.choice_key(ChoiceKey::Down);
        interpreted.choice_key(ChoiceKey::Down);
        let snapshot = |renderer: &mut Renderer| {
            renderer
                .snapshot(native.scene(), 420, 304, 1.0, native.input())
                .unwrap()
        };
        let plain = snapshot(&mut renderer);
        let menu = native
            .input()
            .choice_menu(native.scene(), &plain.layout)
            .unwrap();
        assert_eq!((menu.selected, menu.highlighted), (Some(0), Some(1)));
        let selected = menu.row_bounds(0);
        let highlighted = menu.row_bounds(1);

        assert!(renderer.set_system_differentiate_without_color(true));
        let marked = snapshot(&mut renderer);
        assert_eq!(plain.layout, marked.layout);
        assert_same_pixels(
            &marked,
            &renderer
                .snapshot(interpreted.scene(), 420, 304, 1.0, interpreted.input())
                .unwrap(),
        );
        let mark_x = if rtl {
            selected.x + 10.0
        } else {
            selected.x + selected.width - 10.0
        } as u32;
        let changed_at_mark = |row: xrack_layout::Rect| {
            let center_y = (row.y + row.height * 0.5) as u32;
            (center_y - 4..center_y + 5).any(|y| plain.pixel(mark_x, y) != marked.pixel(mark_x, y))
        };
        assert!(changed_at_mark(selected));
        assert!(!changed_at_mark(highlighted));
        let center = (highlighted.x + highlighted.width * 0.5) as u32;
        let edge = (highlighted.y + 2.0) as u32;
        assert_ne!(plain.pixel(center, edge), marked.pixel(center, edge));

        assert!(renderer.set_system_differentiate_without_color(false));
        assert_same_pixels(&plain, &snapshot(&mut renderer));
    }
}

#[test]
fn numeric_drafts_and_choice_overlays_reach_generated_bindings() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = SelectionDemo::new();
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 560, 350, 1.0, &input).unwrap();
    let spin = [2, 1];
    let combo = [3, 1];
    let layout = &before.layout;
    let bounds = layout.at_path(&spin).unwrap().bounds;
    let up = SpinGeometry::new(bounds).up;
    input.pointer_move(
        &scene,
        layout,
        Point {
            x: up.x + 4.0,
            y: up.y + 4.0,
        },
    );
    input.pointer_press();
    input.spin_press(&scene, layout);
    let step = input.spin_release(&scene, layout).unwrap();
    assert!(ui.control_at(&scene, &step.path, step.action));
    assert_eq!(ui.get_quantity(), 15);
    assert_eq!(ui.get_edit_count(), 1);

    let scene = ui.render_shared();
    let node = scene.at_path(&spin).unwrap();
    input.sync_editor(&scene);
    input.edit_spin(node, EditAction::SelectAll);
    input.edit_spin(node, EditAction::Insert("-"));
    input.edit_spin(node, EditAction::Insert("oops"));
    assert_eq!(input.editor_value(node), "-");
    input.edit_spin(node, EditAction::Insert("18"));
    assert_eq!(ui.get_quantity(), 15);
    let commit = input.commit_spin_draft().unwrap();
    assert!(ui.control_at(&scene, &commit.path, commit.action));
    assert_eq!(ui.get_quantity(), -18);
    assert_eq!(ui.get_edit_count(), 2);
    ui.set_quantity(98);
    assert!(ui.control_at(
        &ui.render_shared(),
        &spin,
        ControlAction::Spin(SpinAction::Increase)
    ));
    assert_eq!(ui.get_quantity(), -20);

    let bounds = layout.at_path(&combo).unwrap().bounds;
    let anchor = Point {
        x: bounds.x + 12.0,
        y: bounds.y + 12.0,
    };
    let open = |input: &mut Interaction, scene: &Node| {
        input.pointer_move(scene, layout, anchor);
        input.pointer_press();
        let target = input.pointer_release_target().unwrap();
        assert!(input.open_choice(scene, layout, target));
    };
    let scene = ui.render_shared();
    open(&mut input, &scene);
    let popup = input.choice_menu(&scene, layout).unwrap();
    assert_eq!(popup.selected, Some(1));
    assert!(popup.rows.len() < scene.at_path(&combo).unwrap().strings("model").len());
    assert!(popup.bounds.y + popup.bounds.height > layout.at_path(&[3]).unwrap().bounds.y + 118.0);
    let overlay = renderer.snapshot(&scene, 560, 350, 1.0, &input).unwrap();
    assert_ne!(overlay.pixel(516, 244), before.pixel(516, 244));
    let compact = renderer.layout_with_input(&scene, xrack_layout::Size::new(560.0, 230.0), &input);
    let above = input.choice_menu(&scene, &compact).unwrap().bounds;
    assert!(above.y + above.height <= compact.at_path(&combo).unwrap().bounds.y);
    assert!(input.choice_scroll(&scene, layout, 6));
    let menu = input.choice_menu(&scene, layout).unwrap();
    let row = menu.row_bounds(2);
    input.pointer_move(
        &scene,
        layout,
        Point {
            x: row.x + 9.0,
            y: row.y + 9.0,
        },
    );
    assert!(input.choice_press(&scene, layout));
    let selected = input.choice_release(&scene, layout).unwrap();
    assert!(ui.control_at(&scene, &selected.path, selected.action));
    assert_eq!(ui.get_choice(), 8);
    assert_eq!(ui.get_selected_label(), "Feedback");
    assert_eq!(ui.get_underlay_clicks(), 0);

    let scene = ui.render_shared();
    open(&mut input, &scene);
    input.pointer_move(&scene, layout, Point { x: 292.0, y: 240.0 });
    assert!(input.choice_press(&scene, layout));
    assert!(!input.choice_open());
    assert!(input.pointer_release_target().is_none());
    assert_eq!(ui.get_underlay_clicks(), 0);
    open(&mut input, &scene);
    let menu = input.choice_menu(&scene, layout).unwrap();
    let row = menu.row_bounds(0);
    input.pointer_move(
        &scene,
        layout,
        Point {
            x: row.x + 9.0,
            y: row.y + 9.0,
        },
    );
    assert!(input.choice_press(&scene, layout));
    let mut model = ui.get_workspaces();
    model[menu.first] = "更新后的选项".into();
    ui.set_workspaces(model);
    let scene = ui.render_shared();
    assert!(input.choice_release(&scene, layout).is_none());
    assert_eq!(ui.get_choice(), 8);
    assert!(input.choice_key(&scene, layout, ChoiceKey::End).is_none());
    let selected = input.choice_key(&scene, layout, ChoiceKey::Accept).unwrap();
    assert!(ui.control_at(&scene, &selected.path, selected.action));
    assert_eq!(ui.get_selected_label(), "Help");

    open(&mut input, &ui.render_shared());
    ui.set_locked(true);
    let locked = ui.render_shared();
    let locked_layout =
        renderer.layout_with_input(&locked, xrack_layout::Size::new(560.0, 350.0), &input);
    input.reconcile(&locked, &locked_layout);
    assert!(!input.choice_open());
    assert!(!ui.control_at(&locked, &spin, ControlAction::Spin(SpinAction::Increase)));
    assert!(!ui.control_at(&locked, &combo, ControlAction::Select(0)));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        overlay
            .save_png(std::path::Path::new(&path).join("selection-demo.png"))
            .unwrap();
    }
}

#[test]
fn range_slider_keeps_order_and_lets_overlapping_handles_separate() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = ControlsDemo::new();
    ui.on_interval_caption(|lower, upper| format!("Range {lower:.1} – {upper:.1}"));
    let mut input = Interaction::default();
    let path = [5, 1];
    let lower = [5, 1, 0];
    let upper = [5, 1, 1];
    let vertical = [6, 1];
    let scene = ui.render();
    let before = renderer.snapshot(&scene, 540, 510, 1.0, &input).unwrap();
    let geometry = SliderGeometry::new(
        before.layout.at_path(&path).unwrap().bounds,
        Orientation::Horizontal,
    );
    let sample = |frame: &xrack_renderer_wgpu::Snapshot, fraction| {
        let p = geometry.position(fraction);
        frame.pixel(p.x as u32, p.y as u32)
    };
    assert_eq!(sample(&before, 0.5), Some([0x53, 0x6d, 0xfe, 255]));
    assert_eq!(sample(&before, 0.1), Some([0x35, 0x41, 0x5b, 255]));

    for _ in 0..5 {
        input.focus_next(&scene, &before.layout, false);
    }
    assert_eq!(input.focused.as_ref().unwrap().path, lower);
    input.focus_next(&scene, &before.layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, upper);
    input.focus_next(&scene, &before.layout, true);
    let key = input
        .slider_key(&scene, &before.layout, SliderKey::End, true)
        .unwrap();
    assert_eq!(key.path, lower);
    assert!(ui.adjust_range_at(&scene, &key.path, key.action));
    assert_eq!([ui.get_lower(), ui.get_upper()], [75.0, 75.0]);
    let scene = ui.render();
    let layout = renderer.layout_with_input(&scene, Size::new(540.0, 510.0), &input);
    let release = input
        .slider_key(&scene, &layout, SliderKey::End, false)
        .unwrap();
    assert!(ui.adjust_range_at(&scene, &release.path, release.action));
    assert_eq!(
        [ui.get_released_lower(), ui.get_released_upper()],
        [75.0, 75.0]
    );

    input.pointer_move(&scene, &layout, geometry.position(0.75));
    input.pointer_press();
    assert!(input.slider_press(&scene, &layout).is_none());
    input.pointer_move(&scene, &layout, geometry.position(0.25));
    let drag = input.slider_drag(&scene, &layout).unwrap();
    assert_eq!(drag.path, lower);
    assert!(ui.adjust_range_at(&scene, &drag.path, drag.action));
    assert!((ui.get_lower() - 25.0).abs() < 1e-5);
    assert_eq!(ui.get_upper(), 75.0);
    let release = input.slider_release(&ui.render(), &layout).unwrap();
    assert!(ui.adjust_range_at(&ui.render(), &release.path, release.action));
    assert_eq!(ui.get_interval_changes(), 2);
    assert_eq!(ui.get_interval_releases(), 2);

    let scene = ui.render();
    let layout = renderer.layout_with_input(&scene, Size::new(540.0, 510.0), &input);
    input.pointer_move(&scene, &layout, geometry.position(0.9));
    input.pointer_press();
    let click = input.slider_press(&scene, &layout).unwrap();
    assert_eq!(click.path, upper);
    assert!(ui.adjust_range_at(&scene, &click.path, click.action));
    assert!((ui.get_upper() - 90.0).abs() < 1e-5);
    assert!((ui.get_lower() - 25.0).abs() < 1e-5);
    let release = input.slider_release(&ui.render(), &layout).unwrap();
    assert!(ui.adjust_range_at(&ui.render(), &release.path, release.action));

    let scene = ui.render();
    let layout = renderer.layout_with_input(&scene, Size::new(540.0, 510.0), &input);
    let vertical_geometry = SliderGeometry::new(
        layout.at_path(&vertical).unwrap().bounds,
        Orientation::Vertical,
    );
    input.pointer_move(&scene, &layout, vertical_geometry.position(0.7));
    input.pointer_press();
    assert!(input.slider_press(&scene, &layout).is_none());
    assert!(input.slider_release(&scene, &layout).is_some());
    let key = input
        .slider_key(&scene, &layout, SliderKey::Up, true)
        .unwrap();
    assert_eq!(key.path, [6, 1, 1]);
    assert!(ui.adjust_range_at(&scene, &key.path, key.action));
    let scene = ui.render();
    let node = scene.at_path(&vertical).unwrap();
    assert_eq!(
        [node.number("lower-value"), node.number("upper-value")],
        [Some(30.0), Some(80.0)]
    );
    let frame = renderer.snapshot(&scene, 540, 510, 1.0, &input).unwrap();
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("range-slider.png"))
            .unwrap();
    }

    ui.set_lower(90.0);
    ui.set_upper(20.0);
    assert!(ui.adjust_range_at(&ui.render(), &upper, RangeAction::Increase));
    assert_eq!([ui.get_lower(), ui.get_upper()], [20.0, 25.0]);
    ui.set_muted(true);
    assert!(!ui.adjust_range_at(&ui.render(), &upper, RangeAction::Maximum));
}

#[test]
fn input_backspace_preserves_unicode_grapheme_boundaries() {
    let text = "搜👩‍💻";
    let mut editor = TextEdit::at_end(text);
    assert_eq!(
        editor.apply(text, EditAction::Backspace).as_deref(),
        Some("搜")
    );
}

#[test]
fn switch_thumb_paints_above_its_custom_track_in_both_backends() {
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;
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
    let thumb = [1, 7, 0];
    let bounds = before.layout.at_path(&thumb).unwrap().bounds;
    let start = Point {
        x: bounds.x + bounds.width * 0.5,
        y: bounds.y + bounds.height * 0.5,
    };
    let end = Point {
        x: start.x - 24.0,
        ..start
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
        assert!(input.move_scroll_gesture(scene, layout, end, now + Duration::from_millis(30)));
    };
    drag(&scene, &before.layout, &mut input);
    let moved = renderer.snapshot(&scene, 464, 310, 1.0, &input).unwrap();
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
    let interpreted = renderer
        .snapshot(&interpreted_scene, 464, 310, 1.0, &interpreted_input)
        .unwrap();
    assert_same_pixels(&interpreted, &moved);
    assert_eq!(
        moved.layout.at_path(&thumb).unwrap().bounds.x,
        bounds.x - 24.0
    );
    let thumb_fill = Some([0xf6, 0xad, 0x55, 0xff]);
    let track_fill = Some([0x41, 0x4f, 0x65, 0xff]);
    assert_eq!(before.pixel(start.x as u32, start.y as u32), thumb_fill);
    assert_eq!(moved.pixel(end.x as u32, end.y as u32), thumb_fill);
    assert_eq!(moved.pixel(start.x as u32, start.y as u32), track_fill);
    assert!(!native.get_custom_enabled());

    input.cancel_scroll_gesture();
    let restored = renderer.snapshot(&scene, 464, 310, 1.0, &input).unwrap();
    assert_recomposited(&renderer, &restored, &before, "restored vs before");
}

#[test]
fn rtl_combo_paints_inline_completions_on_each_drafts_visual_side() {
    use xrack_layout::TextEdit;
    let mut renderer = test_renderer().unwrap();
    let mut native = selection_ui::DirectionalChoiceDemo::new();
    let interpreted = interpret_example("examples/selection/selection.xr")
        .create("DirectionalChoiceDemo")
        .unwrap();
    let size = Size::new(464.0, 284.0);
    let path = [1, 0];
    for (draft, suffix, key) in [
        ("Al", "pha", NavigationKey::Right),
        ("של", "ום", NavigationKey::Left),
    ] {
        native.set_draft(draft.into());
        interpreted.set("draft", draft.to_owned().into()).unwrap();
        let scene = native.render_shared();
        let mut input = Interaction::default();
        let layout = renderer.layout_with_input(&scene, size, &input);
        let target = input.accessibility_target(&scene, &layout, &path).unwrap();
        input.accessibility_focus(target);
        input.editor = Some(TextEdit::at_end(draft));
        let frame = renderer.snapshot(&scene, 464, 284, 1.0, &input).unwrap();
        let indicator = layout.at_path(&[1, 0, 0]).unwrap().bounds;
        assert_eq!(
            frame.pixel((indicator.x + 6.0) as u32, (indicator.y + 6.0) as u32),
            Some([0x43, 0x75, 0x99, 0xff])
        );
        let painted = renderer.take_painted_combo_completion().unwrap();
        assert_eq!(painted.suffix(), suffix);
        let interpreted_scene = interpreted.render_shared();
        let mut interpreted_input = Interaction::default();
        let interpreted_layout =
            renderer.layout_with_input(&interpreted_scene, size, &interpreted_input);
        let target = interpreted_input
            .accessibility_target(&interpreted_scene, &interpreted_layout, &path)
            .unwrap();
        interpreted_input.accessibility_focus(target);
        interpreted_input.editor = Some(TextEdit::at_end(draft));
        let interpreted = renderer
            .snapshot(&interpreted_scene, 464, 284, 1.0, &interpreted_input)
            .unwrap();
        assert_same_pixels(&interpreted, &frame);
        input.set_painted_combo_completion(Some(painted));
        assert!(input.combo_completion_accepts(key));
        let opposite = if key == NavigationKey::Left {
            NavigationKey::Right
        } else {
            NavigationKey::Left
        };
        assert!(!input.combo_completion_accepts(opposite));
        assert!(input.accept_combo_completion(&mut native, &scene, std::time::Instant::now()));
        assert_eq!(native.get_draft(), format!("{draft}{suffix}"));
    }
}

#[test]
fn rtl_calendar_templates_paint_the_same_day_on_the_mirrored_cell() {
    use xrack_layout::CalendarGeometry;
    let (mut renderer, mut preview_renderer) = parity_renderers();
    let mut native = controls_ui::DirectionalCalendarDemo::new();
    let source = include_str!("../../../../examples/controls/controls.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "controls.xr", Default::default()).unwrap();
    let interpreted = xrack_interpreter::Program::from_module(&preview.module)
        .unwrap()
        .create("DirectionalCalendarDemo")
        .unwrap();
    let input = Interaction::default();
    let path = [1, 1, 1, 1];
    for rtl in [false, true] {
        native.set_rtl(rtl);
        interpreted.set("rtl", rtl.into()).unwrap();
        let scene = native.render();
        let frame = renderer.snapshot(&scene, 724, 362, 1.0, &input).unwrap();
        let interpreted = preview_renderer
            .snapshot(&interpreted.render(), 724, 362, 1.0, &input)
            .unwrap();
        assert_same_pixels(&interpreted, &frame);
        let item = frame.layout.at_path(&path).unwrap();
        let geometry = CalendarGeometry::for_layout(scene.at_path(&path).unwrap(), item);
        let today = geometry.days().find(|day| day.selected).unwrap();
        assert_eq!(item.at_path(&[0, today.slot]).unwrap().bounds, today.bounds);
        assert_eq!(
            today.bounds.x > item.bounds.x + item.bounds.width * 0.5,
            rtl
        );
        assert_eq!(
            frame.pixel((today.bounds.x + 7.0) as u32, (today.bounds.y + 7.0) as u32),
            Some([0xd1, 0x7e, 0x42, 0xff]),
        );
    }
}

#[test]
fn button_appearance_uses_accent_neutral_and_flat_surfaces_in_both_backends() {
    use menu_ui::ButtonAppearanceDemo;
    use xrack_runtime::Component;

    let mut native = ButtonAppearanceDemo::new();
    let mut interpreted = interpret_example("examples/menu/menu.xr")
        .create("ButtonAppearanceDemo")
        .unwrap();
    let mut renderer = test_renderer().unwrap();
    let size = Size::new(440.0, 250.0);
    let mut input = Interaction::default();
    fn render(
        renderer: &mut Renderer,
        ui: &impl Component,
        input: &Interaction,
    ) -> xrack_renderer_wgpu::Snapshot {
        let size = Size::new(440.0, 250.0);
        let (scene, layout) = renderer.prepare_scene(ui, ui.render_shared(), size, input);
        renderer
            .snapshot_prepared(&scene, layout, 440, 250, 1.0, input)
            .unwrap()
    }
    let idle = render(&mut renderer, &native, &input);
    assert_same_pixels(&idle, &render(&mut renderer, &interpreted, &input));
    assert_eq!(idle.pixel(28, 30), Some([0xf2, 0xa3, 0x54, 255]));
    assert_eq!(idle.pixel(165, 30), Some([0x38, 0x49, 0x66, 255]));
    let canvas = Some([0x18, 0x23, 0x31, 255]);
    assert_eq!(idle.pixel(302, 30), canvas);

    let before = native.render_shared();
    let interpreted_before = interpreted.render_shared();
    native.set_emphasize(false);
    interpreted.set("emphasize", false.into()).unwrap();
    let neutral = render(&mut renderer, &native, &input);
    assert_same_pixels(&neutral, &render(&mut renderer, &interpreted, &input));
    assert_eq!(neutral.pixel(28, 30), Some([0x38, 0x49, 0x66, 255]));
    native.set_flat_save(true);
    interpreted.set("flat-save", true.into()).unwrap();
    assert!(
        before
            .find("save")
            .unwrap()
            .same_frame_inputs(native.render_shared().find("save").unwrap())
    );
    assert!(
        interpreted_before
            .find("save")
            .unwrap()
            .same_frame_inputs(interpreted.render_shared().find("save").unwrap())
    );
    let cleared = render(&mut renderer, &native, &input);
    assert_same_pixels(&cleared, &render(&mut renderer, &interpreted, &input));
    assert_eq!(cleared.pixel(28, 30), canvas);

    let (scene, layout) = renderer.prepare_scene(&native, native.render_shared(), size, &input);
    input.pointer_move(&scene, &layout, Point { x: 332.0, y: 44.0 });
    let hover = render(&mut renderer, &native, &input);
    assert_ne!(hover.pixel(302, 30), canvas);
    input.pointer_press_in_scene(&scene, &layout);
    let held = render(&mut renderer, &native, &input);
    assert_ne!(held.pixel(302, 30), hover.pixel(302, 30));
    let target = input.pointer_release_target().unwrap();
    assert!(native.dispatch_at(&scene, &target.path, "clicked"));
    let interpreted_scene = interpreted.render_shared();
    assert!(interpreted.dispatch_at(&interpreted_scene, &target.path, "clicked"));
    assert!(native.get_pinned());

    input.pointer_move(&scene, &layout, Point { x: 0.0, y: 0.0 });
    native.set_save_enabled(false);
    interpreted.set("save-enabled", false.into()).unwrap();
    let checked = render(&mut renderer, &native, &input);
    assert_same_pixels(&checked, &render(&mut renderer, &interpreted, &input));
    assert_eq!(checked.pixel(28, 30), canvas);
    assert_ne!(checked.pixel(302, 30), canvas);
}

#[test]
fn radio_group_title_paints_at_the_logical_start_edge() {
    use xrack_runtime::{LayoutDirection, Length, Node};

    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    let mut group = Node::new("RadioGroup", None);
    for (name, length) in [
        ("x", 10.0),
        ("y", 8.0),
        ("width", 200.0),
        ("height", 50.0),
        ("padding-left", 6.0),
        ("padding-right", 14.0),
    ] {
        group.write_input(name, Length(length));
    }
    group.write_input("title", "Title".to_owned());
    scene.push_child(group);
    for direction in [LayoutDirection::LeftToRight, LayoutDirection::RightToLeft] {
        scene.children_mut()[0].write_input("layout-direction", direction);
        let frame = renderer.snapshot(&scene, 220, 70, 1.0, &input).unwrap();
        let background = frame.pixel(5, 5);
        let ink = |xs: std::ops::Range<u32>| {
            xs.flat_map(|x| (8..32).map(move |y| (x, y)))
                .filter(|&(x, y)| frame.pixel(x, y) != background)
                .count()
        };
        let (leading, trailing) = if direction == LayoutDirection::LeftToRight {
            (ink(10..105), ink(115..210))
        } else {
            (ink(115..210), ink(10..105))
        };
        assert!(leading > 0);
        assert_eq!(trailing, 0);
    }
}
