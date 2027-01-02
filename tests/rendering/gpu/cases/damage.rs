use crate::*;

#[test]
fn standalone_scroll_controls_repaint_clipped_content_before_and_after_snap() {
    use list_ui::StandaloneScrollDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        StandaloneScrollDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(352.0, 272.0),
    );
    let before = renderer
        .snapshot(ui.scene(), 352, 272, 1.0, ui.input())
        .unwrap();
    ui.click("snap-toggle");
    assert!(ui.drag_scroll_bar_with("bar", 0.94, false, |ui| {
        let dragging = renderer
            .snapshot(ui.scene(), 352, 272, 1.0, ui.input())
            .unwrap();
        assert_eq!(dragging.pixel(60, 70), Some([0x26, 0x37, 0x50, 0xff]));
        true
    }));
    let after = renderer
        .snapshot(ui.scene(), 352, 272, 1.0, ui.input())
        .unwrap();
    assert_eq!(before.pixel(60, 70), Some([0x59, 0xbf, 0x94, 0xff]));
    assert_eq!(after.pixel(60, 70), Some([0x72, 0xa9, 0xee, 0xff]));
    assert_ne!(before.pixel(320, 35), after.pixel(320, 35));
    assert_eq!(before.pixel(320, 35), after.pixel(320, 190));
}

#[test]
fn external_scroll_bar_and_indicator_repaint_with_the_canvas() {
    use list_ui::ScrollBarsDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        ScrollBarsDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(352.0, 272.0),
    );
    ui.update(|_| {});
    let before = renderer
        .snapshot(ui.scene(), 352, 272, 1.0, ui.input())
        .unwrap();
    assert!(ui.drag_scroll_bar("vertical-bar", 1.0, false));
    let after = renderer
        .snapshot(ui.scene(), 352, 272, 1.0, ui.input())
        .unwrap();
    assert_eq!(before.pixel(60, 70), Some([0x59, 0xbf, 0x94, 0xff]));
    assert_eq!(after.pixel(60, 70), Some([0x72, 0xa9, 0xee, 0xff]));
    assert_ne!(before.pixel(295, 190), after.pixel(295, 190));
    assert_ne!(before.pixel(320, 35), after.pixel(320, 35));
    assert_eq!(before.pixel(320, 35), after.pixel(320, 190));
    assert_ne!(before.pixel(52, 252), after.pixel(52, 252));
    assert_eq!(before.pixel(52, 252), after.pixel(242, 252));
}

#[test]
fn scroll_position_repaints_the_requested_content_and_virtual_rows() {
    use list_ui::ScrollPositionDemo;

    let mut renderer = test_renderer().unwrap();
    let mut driver = UiDriver::new(
        ScrollPositionDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(540.0, 300.0),
    );
    let first = renderer
        .snapshot(driver.scene(), 540, 300, 1.0, driver.input())
        .unwrap();
    driver.click("jump");
    let jumped = renderer
        .snapshot(driver.scene(), 540, 300, 1.0, driver.input())
        .unwrap();
    assert_eq!(first.pixel(60, 96), Some([0x26, 0x37, 0x50, 0xff]));
    assert_eq!(jumped.pixel(60, 96), Some([0x46, 0x87, 0xda, 0xff]));
    let rows = driver.node("records");
    assert_eq!(rows.list_view().metrics.unwrap().first_row, 8_998);
    assert!(
        rows.children
            .iter()
            .any(|row| { row.children[0].children[0].text("text") == Some("History 9000") })
    );
    driver.click("reset");
    assert!(driver.drag_viewport_from("canvas-button", Point { x: -96.0, y: -60.0 }));
    let user_scrolled = renderer
        .snapshot(driver.scene(), 540, 300, 1.0, driver.input())
        .unwrap();
    assert_eq!(user_scrolled.pixel(60, 96), Some([0x49, 0xb9, 0x89, 0xff]));
}

#[test]
fn linked_scroll_repaints_both_viewports_from_one_gesture() {
    use list_ui::LinkedScrollDemo;

    let mut renderer = test_renderer().unwrap();
    let mut driver = UiDriver::new(
        LinkedScrollDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(540.0, 270.0),
    );
    let before = renderer
        .snapshot(driver.scene(), 540, 270, 1.0, driver.input())
        .unwrap();
    assert!(driver.scroll("large", Point { x: 0.0, y: 20.0 }));
    let after = renderer
        .snapshot(driver.scene(), 540, 270, 1.0, driver.input())
        .unwrap();
    assert_eq!(before.pixel(80, 123), Some([0x26, 0x37, 0x50, 0xff]));
    assert_eq!(after.pixel(80, 123), Some([0x49, 0xb9, 0x89, 0xff]));
    assert_eq!(before.pixel(245, 102), Some([0x30, 0x45, 0x65, 0xff]));
    assert_eq!(after.pixel(245, 102), Some([0xef, 0xab, 0x56, 0xff]));
}

#[test]
fn focus_observation_repaints_the_active_scope_and_clears_on_window_blur() {
    use layout_ui::FocusScopesDemo;
    use xrack_layout::FocusObservers;

    let mut renderer = test_renderer().unwrap();
    let mut ui = FocusScopesDemo::new();
    let mut input = Interaction::default();
    let mut observers = FocusObservers::default();
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 492, 272, 1.0, &input).unwrap();
    input.focus_next(&scene, &before.layout, false);
    for event in observers.sync(&input, &scene, &before.layout, true) {
        event.apply(&mut ui, &scene);
    }
    let active = ui.render_shared();
    let focused = renderer.snapshot(&active, 492, 272, 1.0, &input).unwrap();
    assert_eq!(before.pixel(25, 55), Some([0x26, 0x36, 0x4e, 0xff]));
    assert_eq!(focused.pixel(25, 55), Some([0x35, 0x53, 0x72, 0xff]));
    assert_eq!(focused.pixel(263, 55), before.pixel(263, 55));
    for event in observers.sync(&input, &active, &focused.layout, false) {
        event.apply(&mut ui, &active);
    }
    let blurred = renderer
        .snapshot(&ui.render(), 492, 272, 1.0, &input)
        .unwrap();
    assert_eq!(blurred.pixel(25, 55), before.pixel(25, 55));
}

#[test]
fn a_state_animates_instance_layout_and_repaints_the_component_input() {
    use layout_ui::ComponentStatesDemo;
    use std::time::Duration;
    use xrack_runtime::SceneTransition;

    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let mut ui = ComponentStatesDemo::new();
    let start = ui.render();
    let banner = [start
        .children
        .iter()
        .position(|node| node.element_id() == Some("banner"))
        .unwrap()];
    let normal = renderer.snapshot(&start, 520, 306, 1.0, &input).unwrap();
    ui.set_warning(true);
    let warning = ui.render();
    let timeline = SceneTransition::between(&start, &warning);
    let frame = timeline.frame(&warning, Duration::from_millis(130));
    let halfway = renderer.snapshot(&frame, 520, 306, 1.0, &input).unwrap();
    assert_eq!(halfway.layout.at_path(&banner).unwrap().bounds.width, 250.0);
    assert_eq!(normal.pixel(260, 53), Some([0x14, 0x1d, 0x2c, 0xff]));
    assert_eq!(halfway.pixel(260, 53), Some([0xba, 0x4b, 0x5d, 0xff]));
    assert_eq!(halfway.pixel(300, 53), normal.pixel(300, 53));
}

#[test]
fn moving_hand_draws_and_picks_the_same_card_in_both_backends() {
    use std::time::Duration;
    use xrack_runtime::{Component, SceneTransition};

    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let mut exercise = |ui: &mut dyn Component, backend: &str| {
        let start = ui.render_shared();
        assert!(ui.dispatch("play", "clicked"));
        let end = ui.render_shared();
        let transition = SceneTransition::between(&start, &end);
        let half = transition.frame(&end, Duration::from_millis(150));
        let image = renderer.snapshot(&half, 612, 322, 1.0, &input).unwrap();
        let destination = renderer.snapshot(&end, 612, 322, 1.0, &input).unwrap();
        if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
            image
                .save_png(std::path::Path::new(&path).join(format!("hand-{backend}.png")))
                .unwrap();
        }
        // Halfway through closing the gap, card 4 covers this point. At
        // rest the same point belongs to card 5.
        let point = Point { x: 120., y: 156. };
        let hit = input.target_at(&half, &image.layout, point).unwrap();
        assert_eq!(half.at_path(&hit.path).unwrap().text("text"), Some("4"));
        let settled = input.target_at(&end, &destination.layout, point).unwrap();
        assert_eq!(end.at_path(&settled.path).unwrap().text("text"), Some("5"));
        assert_ne!(image.pixel(50, 156), destination.pixel(50, 156));
        assert!(ui.dispatch_at(&half, &hit.path, "clicked"));
        assert!(ui.dispatch("cut", "clicked"));
        let cut = ui.render_shared();
        let hand = cut.find("hand").unwrap();
        let last = hand.children[0].children.last().unwrap();
        assert_eq!(last.text("text"), Some("4"));
        assert_eq!(last.length("y"), Some(0.));
    };
    exercise(&mut layout_ui::HandDemo::new(), "aot");
    let program = interpret_example("examples/layout/layout.xr");
    exercise(&mut program.create("HandDemo").unwrap(), "interpreter");
}

#[test]
fn hiding_a_frozen_column_repaints_the_next_visible_column_at_the_left_edge() {
    use table_ui::WideTableDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = WideTableDemo::new();
    let viewport = Size::new(620.0, 320.0);
    let input = Interaction::default();
    let (initial, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&initial, 620, 320, 1.0, &input).unwrap();
    let first = layout.at_path(&[1, 0, 0, 0]).unwrap().bounds;
    ui.set_show_number(false);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scene, 620, 320, 1.0, &input).unwrap();
    assert!(scene.at_path(&[1, 0, 0, 0]).is_none());
    assert!(
        layout
            .at_path(&[1])
            .unwrap()
            .table
            .as_ref()
            .unwrap()
            .is_frozen(1)
    );
    let next = layout.at_path(&[1, 0, 0, 1]).unwrap().bounds;
    assert_eq!(next.x, first.x);
    let changed = (first.y as u32..(first.y + first.height) as u32).any(|y| {
        (first.x as u32..(first.x + first.width) as u32)
            .any(|x| before.pixel(x, y) != after.pixel(x, y))
    });
    assert!(changed);
}

#[test]
fn nested_virtual_list_scroll_repaints_only_its_own_viewport() {
    use list_ui::NestedListsDemo;
    use xrack_runtime::{Component, Orientation};

    let mut renderer = test_renderer().unwrap();
    let ui = NestedListsDemo::new();
    let interpreted = interpret_example("examples/list/list.xr")
        .create("NestedListsDemo")
        .unwrap();
    let viewport = Size::new(580.0, 330.0);
    let mut input = Interaction::default();
    let mut interpreted_input = Interaction::default();
    let a = [1, 0, 0, 1];
    let b = [1, 1, 0, 1];
    let (initial, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer
        .snapshot_prepared(&initial, layout.clone(), 580, 330, 1.0, &input)
        .unwrap();
    let (initial, interpreted_layout) = renderer.prepare_scene(
        &interpreted,
        interpreted.try_render().unwrap(),
        viewport,
        &interpreted_input,
    );
    let interpreted_before = renderer
        .snapshot_prepared(
            &initial,
            interpreted_layout.clone(),
            580,
            330,
            1.0,
            &interpreted_input,
        )
        .unwrap();
    assert_same_pixels(&interpreted_before, &before);
    assert!(input.accessibility_scroll_to(&layout, &a, Orientation::Vertical, 48.0));
    assert!(interpreted_input.accessibility_scroll_to(
        &interpreted_layout,
        &a,
        Orientation::Vertical,
        48.0
    ));
    let (scrolled, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer
        .snapshot_prepared(&scrolled, layout.clone(), 580, 330, 1.0, &input)
        .unwrap();
    let (interpreted_scrolled, interpreted_layout) = renderer.prepare_scene(
        &interpreted,
        interpreted.render_shared(),
        viewport,
        &interpreted_input,
    );
    let interpreted_after = renderer
        .snapshot_prepared(
            &interpreted_scrolled,
            interpreted_layout,
            580,
            330,
            1.0,
            &interpreted_input,
        )
        .unwrap();
    assert_same_pixels(&interpreted_after, &after);
    for scene in [&scrolled, &interpreted_scrolled] {
        assert_eq!(
            scene
                .at_path(&a)
                .unwrap()
                .list_view()
                .metrics
                .unwrap()
                .first_row,
            2
        );
        assert_eq!(
            scene
                .at_path(&b)
                .unwrap()
                .list_view()
                .metrics
                .unwrap()
                .first_row,
            0
        );
    }
    assert_eq!(interpreted.take_error(), None);
    let changed = |path: &[usize]| {
        let bounds = layout.at_path(path).unwrap().bounds;
        (bounds.y as u32..(bounds.y + bounds.height) as u32).any(|y| {
            (bounds.x as u32..(bounds.x + bounds.width) as u32)
                .any(|x| before.pixel(x, y) != after.pixel(x, y))
        })
    };
    assert!(changed(&a));
    assert!(!changed(&b));
}

#[test]
fn check_group_master_repaints_mixed_and_checked_marks() {
    use controls_ui::CheckGroupDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        CheckGroupDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(520.0, 266.0),
    );
    let mixed = renderer
        .snapshot(ui.scene(), 520, 266, 1.0, ui.input())
        .unwrap();
    let rect = mixed.layout.at_path(&[0, 1]).unwrap().bounds;
    ui.click("select-all");
    let checked = renderer
        .snapshot(ui.scene(), 520, 266, 1.0, ui.input())
        .unwrap();
    let x = rect.x as u32;
    let y = (rect.y + rect.height * 0.5) as u32;
    assert!(
        (y.saturating_sub(8)..y + 8)
            .any(|y| (x + 8..x + 25).any(|x| mixed.pixel(x, y) != checked.pixel(x, y)))
    );
    assert_eq!(
        ui.node("run-validation").check_state(),
        xrack_runtime::CheckState::Checked
    );
    assert!(ui.node("use-background").boolean("checked", false));
}

#[test]
fn exclusive_action_group_repaints_both_toolbar_choices_after_a_shortcut() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        ActionGroupDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(620.0, 300.0),
    );
    let before = renderer
        .snapshot(ui.scene(), 620, 300, 1.0, ui.input())
        .unwrap();
    assert!(ui.menu_shortcut("Primary+2".parse().unwrap()));
    let after = renderer
        .snapshot(ui.scene(), 620, 300, 1.0, ui.input())
        .unwrap();
    for slot in 0..2 {
        let button = before.layout.at_path(&[0, 2, slot]).unwrap().bounds;
        let (x, y) = ((button.x + 8.0) as u32, (button.y + 8.0) as u32);
        assert_ne!(before.pixel(x, y), after.pixel(x, y));
    }
    ui.click("modes-menu");
    let panel = ui.menus();
    assert_eq!(panel[0].rows[0].checked, Some(false));
    assert_eq!(panel[0].rows[1].checked, Some(true));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("action-group.png"))
            .unwrap();
    }
}

#[test]
fn resizing_a_table_row_repaints_the_new_boundary() {
    let mut ui = TableDemo::new();
    ui.set_resize_rows(true);
    ui.set_pinned(1);
    ui.set_records(vec!["A".into(), "B".into(), "C".into()]);
    let mut renderer = test_renderer().unwrap();
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let mut input = Interaction::default();
    let (scene, frame) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let row = frame.at_path(&[0, 2, 0]).unwrap().bounds;
    let sample = ((row.x + 120.0) as u32, (row.y + 45.0) as u32);
    let before = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        before.pixel(sample.0, sample.1),
        Some([0x22, 0x32, 0x49, 0xff])
    );
    let start = Point {
        x: row.x + 100.0,
        y: row.y + 31.0,
    };
    input.pointer_move(&scene, &frame, start);
    input.pointer_press_in_scene(&scene, &frame);
    input.pointer_move(
        &scene,
        &frame,
        Point {
            x: start.x,
            y: start.y + 40.0,
        },
    );
    let action = input.table_row_resize_drag(&scene, &frame).unwrap();
    assert_eq!(action.path, path);
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert!(input.finish_table_resize());
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        after.pixel(sample.0, sample.1),
        Some([0x26, 0x37, 0x50, 0xff])
    );
    assert_eq!(
        after.layout.at_path(&[0, 2, 0]).unwrap().bounds.height,
        72.0
    );
}

#[test]
fn moved_table_columns_repaint_their_cells_below_the_new_header_positions() {
    let mut ui = TableDemo::new();
    ui.set_records(vec!["A".into(), "B".into()]);
    let mut renderer = test_renderer().unwrap();
    let path = [0, 2];
    let mut input = Interaction::default();
    let viewport = Size::new(560.0, 370.0);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    let table = before
        .layout
        .at_path(&path)
        .unwrap()
        .table
        .as_ref()
        .unwrap();
    let start = Point {
        x: table.columns[0].x + 40.0,
        y: table.header.y + 12.0,
    };
    let end = Point {
        x: table.columns[1].x + 120.0,
        y: start.y,
    };
    let pixel = ((table.body.x + 120.0) as u32, (table.body.y + 26.0) as u32);
    assert_eq!(
        before.pixel(pixel.0, pixel.1),
        Some([0x26, 0x37, 0x50, 0xff])
    );
    input.pointer_move(&scene, &before.layout, start);
    input.pointer_press_in_scene(&scene, &before.layout);
    input.pointer_move(&scene, &before.layout, end);
    assert!(input.table_column_move_drag(&before.layout, std::time::Instant::now()));
    let action = input
        .finish_table_column_move(&scene, &before.layout)
        .unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        after.pixel(pixel.0, pixel.1),
        Some([0x2b, 0x3c, 0x57, 0xff])
    );
    let table = after.layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert_eq!(table.visual_columns().collect::<Vec<_>>(), [1, 0]);
}

#[test]
fn moving_card_groups_keep_clip_stack_and_overlapping_text_pixels()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};
    let mut renderer = test_renderer()?;
    let input = Interaction::default();
    let mut window = Node::new("Window", None);
    window.write_input("background", Color(0xf2f5ffff));
    for i in 0..12 {
        let mut panel = Node::new("Rectangle", None);
        for (key, value) in [
            ("x", 7.0),
            ("y", i as f64 * 27.0 - 8.0),
            ("width", 171.0),
            ("height", 31.0),
            ("border-radius", 8.0),
        ] {
            panel.write_input(key, Length(value));
        }
        panel.write_input("background", Color(0x155a85e8));
        let mut label = Node::new("Text", None);
        label.write_input("x", Length(6.0));
        label.write_input("y", Length(7.0));
        label.write_input("color", Color(0xffffffff));
        label.write_input("text", format!("Dispatch {i}"));
        panel.push_child(label);
        if i == 2 {
            // A late unsupported child must roll back the partially collected panel.
            let mut stroke = Node::new("Rectangle", None);
            stroke.write_input("width", Length(20.0));
            stroke.write_input("height", Length(14.0));
            stroke.write_input("border-width", Length(2.0));
            stroke.write_input("border-color", Color(0xea7020ff));
            panel.push_child(stroke);
        } else if i == 4 {
            panel.write_input("clip", true);
        } else if i == 6 {
            panel.write_input("opacity", 0.75);
        }
        window.push_child(panel);
    }
    for (scale, x) in [(1.0, 7.0), (1.5, -2.25), (2.0, 19.125), (3.0, 7.5)] {
        window.children_mut()[1].write_input("x", Length(x));
        renderer.set_display_batching_enabled(false);
        let reference = renderer.snapshot(&window, 194, 276, scale, &input)?;
        renderer.set_display_batching_enabled(true);
        let frame = renderer.snapshot(&window, 194, 276, scale, &input)?;
        assert_eq!(reference.layout, frame.layout);
        let mismatch = reference
            .rgba
            .iter()
            .zip(&frame.rgba)
            .position(|(a, b)| a != b);
        assert_eq!(mismatch, None, "mismatched channel at scale {scale}, x={x}");
    }
    Ok(())
}

#[test]
fn window_rectangle_instances_grow_and_keep_the_unchanged_prefix()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, update_profile};

    let gpu = test_device()?;
    let mut compositor = Renderer::with_device(gpu.clone())?;
    let mut palette = Renderer::with_device(gpu)?;
    compositor.set_opaque_layer_caching_enabled(false);
    palette.set_opaque_layer_caching_enabled(false);
    palette.set_cached_layer_compositing_enabled(false);
    let mut window = Node::new("Window", None);
    window.write_input("background", Color(0x172539ff));
    let mut group = Node::new("Rectangle", None);
    for index in 0..2048 {
        let mut rectangle = Node::new("Rectangle", None);
        for (name, value) in [
            ("x", 2.0 + f64::from(index % 32) * 5.125),
            ("y", 2.0 + f64::from(index / 32) * 3.125),
            ("width", 4.75),
            ("height", 2.75),
        ] {
            rectangle.write_input(name, Length(value));
        }
        let tint = [0xf28b52ff, 0x44b48bff, 0x678ae4ff][index as usize % 3];
        rectangle.write_input("background", Color(tint));
        group.push_child(rectangle);
    }
    window.push_child(group);
    let all_rectangles = window.children[0].children.clone();
    let input = Interaction::default();

    for (count, expect_upload) in [
        (768, true),
        (1536, true),
        (640, false),
        (1536, false),
        (2048, true),
    ] {
        let group = &mut window.children_mut()[0];
        group.truncate_children(0);
        group.extend_children(all_rectangles[..count].iter().cloned());
        let mut actual = None;
        let sample = update_profile::measure(|| {
            actual = Some(compositor.snapshot(&window, 384, 448, 2.0, &input));
        })
        .ok_or("missing compositor profile")?;
        let actual = actual.ok_or("missing compositor frame")??;
        let expected = palette.snapshot(&window, 384, 448, 2.0, &input)?;
        assert_eq!(sample.quad_batches, 1, "count {count}");
        assert_eq!(compositor.rectangle_palette_uploads(), 0, "count {count}");
        assert_eq!(sample.vertex_bytes != 0, expect_upload, "count {count}");
        assert!(
            actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .all(|(a, b)| a.abs_diff(*b) <= 1),
            "covered rectangle output differs at count {count}"
        );
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn uncached_fractional_rounded_rectangles_share_an_opacity_atlas()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device()?;
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x314567ff));
    for index in 0..80 {
        let repeated = index % 4 == 0;
        let phase = if repeated {
            0.125
        } else {
            (index % 63 + 1) as f64 / 64.0
        };
        let mut rectangle = Node::new("Rectangle", None);
        for (name, value) in [
            ("x", 7.0 + (index % 10) as f64 * 14.0 + phase),
            ("y", 6.0 + (index / 10) as f64 * 12.0 + phase),
            ("width", 17.0),
            ("height", 15.0),
            ("border-radius", 3.0),
        ] {
            rectangle.write_input(name, Length(value));
        }
        let color = if repeated { 0x467ec9ff } else { 0xe5a664ba };
        rectangle.write_input("background", Color(color));
        let opacity = if repeated {
            0.46
        } else {
            0.41 + (index % 7) as f64 * 0.07
        };
        rectangle.write_input("opacity", opacity);
        scene.push_child(rectangle);
    }

    for scale in [1.0, 1.25, 2.0] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_direct_rounded_fills_enabled(false);
        let mut isolated = Renderer::with_device(gpu.clone())?;
        isolated.set_opacity_atlas_enabled(false);
        let [width, height] = [160, 112].map(|pixels| (pixels as f32 * scale) as u32);
        let expected = isolated.snapshot(&scene, width, height, scale, &input)?;
        let mut actual = None;
        let profile = xrack_runtime::update_profile::measure(|| {
            actual = Some(renderer.snapshot(&scene, width, height, scale, &input));
        })
        .ok_or("missing rectangle profile")?;
        let actual = actual.ok_or("missing rounded frame")??;
        assert_batched_fills(&profile, scene.children.len());
        let atlas = renderer.opacity_atlas_stats();
        assert!(atlas.groups > 1);
        assert_eq!(atlas.submissions, 1);
        assert_eq!(actual.layout, expected.layout);
        let mut direct = Renderer::with_device(gpu.clone())?;
        let output = direct.snapshot(&scene, width, height, scale, &input)?;
        assert_eq!(output.layout, actual.layout);
        compare_direct_opacity_pixels(&output.rgba, &actual.rgba, width, scale);

        for (index, (&actual, &expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(expected) <= 1,
                "RGBA error at {scale}x, pixel ({}, {}), channel {}: {actual} vs {expected}",
                index / 4 % width as usize,
                index / 4 / width as usize,
                index % 4
            );
        }
    }
    // This set of distinct tiles needs more pixels than the retained atlas.
    // A fresh renderer should use one transient capture without seeding tiles
    // that cannot cover the current batch.
    for (index, rectangle) in scene.children_mut().iter_mut().enumerate() {
        let mut phase = rectangle.length("x").unwrap().fract();
        if (phase * 2.0).fract() == 0.0 {
            phase += 1.0 / 64.0;
        }
        for (name, value) in [
            ("x", 7.0 + (index % 10) as f64 * 34.0 + f64::from(phase)),
            ("y", 6.0 + (index / 10) as f64 * 30.0 + f64::from(phase)),
            ("width", 32.0),
            ("height", 28.0),
        ] {
            rectangle.write_input(name, Length(value));
        }
    }
    let mut renderer = Renderer::with_device(gpu.clone())?;
    renderer.set_direct_rounded_fills_enabled(false);
    let mut direct = Renderer::with_device(gpu.clone())?;
    let mut isolated = Renderer::with_device(gpu.clone())?;
    isolated.set_opacity_atlas_enabled(false);
    let actual = renderer.snapshot(&scene, 724, 508, 2.0, &input)?;
    let expected = isolated.snapshot(&scene, 724, 508, 2.0, &input)?;
    assert_eq!(actual.layout, expected.layout);
    assert!(
        actual
            .rgba
            .iter()
            .zip(&expected.rgba)
            .all(|(a, b)| a.abs_diff(*b) <= 1),
        "transient atlas output differs from isolated painting",
    );
    let output = direct.snapshot(&scene, 724, 508, 2.0, &input)?;
    assert_eq!(output.layout, actual.layout);
    compare_direct_opacity_pixels(&output.rgba, &actual.rgba, 724, 2.0);

    // Distinct colors exceed the rounded atlas capacity and exercise direct
    // batches with full group opacity and translucent source fills.
    for (index, rectangle) in scene.children_mut().iter_mut().enumerate() {
        let color = Color(0x207e_c9ba + ((index as u32) << 24));
        rectangle.write_input("opacity", 1.0);
        rectangle.write_input("background", color);
    }
    for scale in [1.0, 1.25, 2.0] {
        let mut direct = Renderer::with_device(gpu.clone())?;
        let mut painter = Renderer::with_device(gpu.clone())?;
        direct.set_cached_layer_compositing_enabled(false);
        painter.set_cached_layer_compositing_enabled(false);
        painter.set_rectangle_optimization_enabled(false);
        let [width, height] = [362, 254].map(|pixels| (pixels as f32 * scale) as u32);
        let output = direct.snapshot(&scene, width, height, scale, &input)?;
        let expected = painter.snapshot(&scene, width, height, scale, &input)?;
        assert_eq!(output.layout, expected.layout);
        compare_direct_opacity_pixels(&output.rgba, &expected.rgba, width, scale);
    }
    Ok(())
}

#[test]
fn moving_opacity_layers_match_fresh_rasters_and_refresh_after_changes()
-> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::LayerMotion;
    use xrack_runtime::{Component, Length};

    let gpu = test_device()?;
    let mut aot_renderer = Renderer::with_device(gpu.clone())?;
    let mut interpreter_renderer = Renderer::with_device(gpu.clone())?;
    let mut fresh = Renderer::with_device(gpu)?;
    let input = Interaction::default();
    let mut aot = LayerMotion::new();
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let interpreter = program.create("LayerMotion")?;

    for (offset, width, fade, edited, rasterized, reused) in [
        (8.0, 49.0, 0.61, false, true, false),
        (13.5, 49.0, 0.73, false, false, true),
        (21.0, 49.0, 0.56, false, false, true),
        (21.25, 49.0, 0.66, false, true, false),
        (24.25, 49.0, 0.58, false, false, true),
        (-4.0, 49.0, 0.75, false, true, false),
        (9.0, 49.0, 0.73, false, true, false),
        (10.0, 51.0, 0.61, false, false, false),
        (17.0, 51.0, 0.66, false, true, false),
        (20.0, 51.0, 0.66, true, false, false),
        (14.0, 51.0, 0.78, true, true, false),
    ] {
        let mobile = cfg!(any(target_os = "ios", target_os = "android"));
        let reused = reused || mobile && matches!(offset, 17.0 | 14.0);
        let rasterized = !reused && (mobile || rasterized);
        aot.set_offset(Length(offset));
        aot.set_card_width(Length(width));
        aot.set_fade(fade);
        aot.set_edited(edited);
        interpreter.set("offset", Length(offset).into())?;
        interpreter.set("card-width", Length(width).into())?;
        interpreter.set("fade", fade.into())?;
        interpreter.set("edited", edited.into())?;
        let viewport = Size::new(96.0, 72.0);
        let (scene, prepared) =
            aot_renderer.prepare_scene(&aot, aot.render_shared(), viewport, &input);
        let before = aot_renderer.opacity_layer_stats();
        let actual = aot_renderer.snapshot(&scene, 192, 144, 2.0, &input)?;
        assert_eq!(prepared, actual.layout);
        let after = aot_renderer.opacity_layer_stats();
        assert_eq!(
            after.reused - before.reused,
            u64::from(reused),
            "x={offset}"
        );
        assert_eq!(
            after.rasterized - before.rasterized,
            u64::from(rasterized),
            "x={offset}"
        );
        let (interpreted_scene, interpreted_layout) = interpreter_renderer.prepare_scene(
            &interpreter,
            interpreter.render_shared(),
            viewport,
            &input,
        );
        let interpreted =
            interpreter_renderer.snapshot(&interpreted_scene, 192, 144, 2.0, &input)?;
        assert_eq!(interpreted_layout, interpreted.layout);
        assert_eq!(
            interpreter_renderer.opacity_layer_stats().reused,
            after.reused
        );
        assert_same_pixels(&actual, &interpreted);

        fresh.set_layer_budget(32 * 1024 * 1024);
        let expected = fresh.snapshot(&scene, 192, 144, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        assert_same_pixels(&actual, &expected);
    }
    Ok(())
}

#[test]
fn opaque_rectangle_composition_matches_the_palette_without_uploading_it()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, update_profile};

    let device = test_device()?;
    let mut composed = Renderer::with_device(device.clone())?;
    let mut palette = Renderer::with_device(device)?;
    palette.set_cached_layer_compositing_enabled(false);

    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xdecdefff));
    for index in 0..72 {
        let mut item = Node::new("Rectangle", None);
        for (name, value) in [
            ("x", f64::from(index % 9 * 12 - 3)),
            ("y", f64::from(index / 9 * 10 + 1)),
            ("width", 16.0),
            ("height", 13.0),
        ] {
            item.write_input(name, Length(value));
        }
        let fill = [0x683786ff, 0xd6513bff, 0x2175acff][index as usize % 3];
        item.write_input("background", Color(fill));
        scene.push_child(item);
    }

    let input = Interaction::default();
    let rectangles = scene.children.clone();
    let mut full_upload = 0;
    for (count, z) in [(72, 0.0), (72, 2.0), (72, -2.0), (18, 2.0), (72, 2.0)] {
        scene.truncate_children(0);
        scene.extend_children(rectangles[..count].iter().cloned());
        scene.children_mut()[0].write_input("z", z);
        let mut actual = None;
        let profile = update_profile::measure(|| {
            actual = Some(composed.snapshot(&scene, 208, 160, 2.0, &input));
        })
        .ok_or("missing compositor profile")?;
        let actual = actual.ok_or("missing compositor frame")??;
        let expected = palette.snapshot(&scene, 208, 160, 2.0, &input)?;
        assert_same_pixels(&actual, &expected);
        assert_eq!(profile.quad_batches, 1);
        assert_eq!(composed.rectangle_palette_uploads(), 0);
        if z == 0.0 {
            full_upload = profile.vertex_bytes;
            assert!(full_upload > 0);
        }
        if count == 18 {
            assert!(profile.vertex_bytes <= full_upload / 4);
        }
    }
    assert!(palette.rectangle_palette_uploads() > 0);
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn moving_opacity_tiles_require_equal_paint_and_pixel_phase() {
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device().unwrap();
    let mut shared = Renderer::with_device(gpu.clone()).unwrap();
    let mut separate = Renderer::with_device(gpu).unwrap();
    // This test isolates sharing within one temporary atlas submission.
    shared.set_cached_layer_compositing_enabled(false);
    separate.set_cached_layer_compositing_enabled(false);
    separate.set_opacity_tile_sharing_enabled(false);
    let input = Interaction::default();
    let rect = |kind, [x, y, width, height]: [f64; 4]| {
        let mut node = Node::new(kind, None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node
    };
    for (frame, x) in [8.0, 8.25, 8.375, 8.0625, 8.4375].into_iter().enumerate() {
        let mut scene = Node::new("Window", None);
        scene.write_input("background", Color(0xe7e9eeff));
        let mut a = rect("Rectangle", [x, 7.0, 49.0, 43.0]);
        a.write_input("background", Color(0x263854ff));
        a.write_input("border-radius", Length(5.0));
        a.write_input("opacity", 0.61_f64);
        let mut text = rect("Text", [6.0, 4.0, 38.0, 14.0]);
        text.write_input("text", "Load".to_owned());
        text.write_input("color", Color(0xffffffff));
        text.write_input("font-size", Length(10.0));
        a.push_child(text);
        let mut b = a.clone();
        let phase_shift = if frame == 4 { 0.125 } else { 0.0 };
        b.write_input("x", Length(x + 22.0 + phase_shift));
        b.write_input("y", Length(25.0));
        b.write_input("opacity", 0.72_f64);
        if frame == 3 {
            b.children_mut()[0].write_input("text", "Busy".to_owned());
        }
        scene.set_children(vec![a, b]);
        let before = shared.opacity_atlas_stats();
        let actual = shared.snapshot(&scene, 192, 144, 2.0, &input).unwrap();
        let expected = separate.snapshot(&scene, 192, 144, 2.0, &input).unwrap();
        let after = shared.opacity_atlas_stats();
        assert_eq!(
            after.reused_tiles - before.reused_tiles,
            u64::from(frame == 2),
            "frame {frame}"
        );
        if frame >= 2 {
            assert_eq!(after.groups - before.groups, 2);
        }
        assert_eq!(actual.layout, expected.layout);
        assert_composite_stages(
            software_vulkan(&shared),
            &actual.rgba,
            &expected.rgba,
            1,
            2,
            format_args!("opacity tile frame {frame}"),
        );
    }
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn fractional_rectangles_share_the_transient_opacity_atlas() {
    use xrack_runtime::{Color, Length, Node};

    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x314567ff));
    for index in 0u32..12 {
        let mut rectangle = Node::new("Rectangle", None);
        for (name, value) in [
            ("x", 12.125 + f64::from(index % 4) * 22.25),
            ("y", 10.375 + f64::from(index / 4) * 19.125),
            ("width", 25.125),
            ("height", 17.625),
        ] {
            rectangle.write_input(name, Length(value));
        }
        rectangle.write_input(
            "background",
            Color([0x2a68d6ff, 0xec7847b9, 0x62d439ff][index as usize % 3]),
        );
        rectangle.write_input("opacity", 0.47 + f64::from(index % 3) * 0.18);
        scene.push_child(rectangle);
    }
    let mut clipped = Node::builder("Window", None).inputs_from(&scene).build();
    let mut viewport = Node::new("Rectangle", None);
    for (name, value) in [
        ("x", 4.375),
        ("y", 3.625),
        ("width", 100.3125),
        ("height", 60.1875),
    ] {
        viewport.write_input(name, Length(value));
    }
    viewport.write_input("clip", true);
    assert!(viewport.set_children(scene.children.as_slice().to_vec()));
    clipped.push_child(viewport);
    for scale in [1.0, 1.25, 2.0, 3.0] {
        let mut renderer = test_renderer().unwrap();
        let width = (124.0 * scale) as u32;
        let height = (84.0 * scale) as u32;
        let input = Interaction::default();
        renderer.set_rectangle_optimization_enabled(false);
        renderer.set_opacity_atlas_enabled(false);
        let original = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        renderer.set_opacity_atlas_enabled(true);
        let before = renderer.opacity_atlas_stats().groups;
        let shortcut = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        assert!(renderer.opacity_atlas_stats().groups >= before + 2);
        let max_error = original
            .rgba
            .iter()
            .zip(&shortcut.rgba)
            .map(|(&first, &second)| first.abs_diff(second))
            .max()
            .unwrap();
        assert!(max_error <= 1, "RGBA error at {scale}x: {max_error}");

        renderer.set_rectangle_optimization_enabled(true);
        let before = renderer.rectangle_batch_draws();
        let groups = renderer.opacity_atlas_stats().groups;
        let batched = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        assert_eq!(renderer.rectangle_batch_draws() - before, 1);
        assert_eq!(renderer.opacity_atlas_stats().groups, groups);
        let software = software_vulkan(&renderer);
        let check = |actual: &xrack_renderer_wgpu::Snapshot,
                     expected: &xrack_renderer_wgpu::Snapshot| {
            assert_eq!(actual.layout, expected.layout);
            assert_composite(
                software,
                &actual.rgba,
                &expected.rgba,
                1,
                format_args!("batched opacity scale={scale}"),
            );
        };
        check(&batched, &original);

        renderer.set_rectangle_optimization_enabled(false);
        let clipped_original = renderer
            .snapshot(&clipped, width, height, scale, &input)
            .unwrap();
        renderer.set_rectangle_optimization_enabled(true);
        let before = renderer.rectangle_batch_draws();
        let clipped_batch = renderer
            .snapshot(&clipped, width, height, scale, &input)
            .unwrap();
        assert!(renderer.rectangle_batch_draws() > before);
        check(&clipped_batch, &clipped_original);
    }
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn moving_groups_share_an_opacity_atlas_under_a_rounded_viewport()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, Orientation};

    let gpu = test_device()?;
    let mut optimized = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    optimized.set_cached_layer_compositing_enabled(false);
    reference.set_cached_layer_compositing_enabled(false);
    reference.set_opacity_atlas_enabled(false);

    let place = |kind, [x, y, width, height]: [f64; 4]| {
        let mut node = Node::new(kind, None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node
    };
    let mut viewport = place("Rectangle", [6.0, 8.0, 160.0, 96.0]);
    viewport.write_input("clip", true);
    viewport.write_input("border-radius", Length(28.0));
    let mut scroll = place("Flickable", [0.0, 0.0, 160.0, 96.0]);
    scroll.write_input("content-height", Length(144.0));
    for index in 0..9 {
        let x = (index % 3 * 45) as f64;
        let y = (index / 3 * 39) as f64;
        let mut card = place("Rectangle", [x, y, 49.0, 34.0]);
        card.write_input("opacity", 0.55 + (index % 3) as f64 * 0.1);
        let color = [0x263854ff, 0x6b2434ff, 0x226241ff][index % 3];
        card.write_input("background", Color(color));
        if index == 4 {
            // This card has an active shaped clip even in the capture.
            card.write_input("clip", true);
            card.write_input("border-radius", Length(8.0));
        }
        for slot in 0..12 {
            let mut swatch = place(
                "Rectangle",
                [
                    4.0 + (slot % 4 * 10) as f64,
                    4.0 + (slot / 4 * 8) as f64,
                    7.0,
                    5.0,
                ],
            );
            swatch.write_input("border-radius", Length(1.5));
            swatch.write_input("background", Color(0x86dbbcff));
            card.push_child(swatch);
        }
        scroll.push_child(card);
    }
    viewport.push_child(scroll);
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xffffffff));
    scene.push_child(viewport);

    let mut input = Interaction::default();
    let mut layout = optimized.layout_with_input(&scene, Size::new(172.0, 112.0), &input);
    let mut batched = false;
    let mut used_mesh = false;
    let offsets = [0.0, 0.25, 0.5, 0.75, 1.5, 2.25, 2.0, 0.0, 0.5];
    for (frame, offset) in offsets.into_iter().enumerate() {
        let changes_paint = frame + 1 == offsets.len();
        if changes_paint {
            // Keep the same device-pixel phase as earlier while changing
            // one fully visible card's paint.
            scene.children_mut()[0].children_mut()[0].children_mut()[3].children_mut()[0]
                .write_input("background", Color(0xfe8240ff));
            scene.children_mut()[0].children_mut()[0].children_mut()[4]
                .write_input("border-radius", Length(12.0));
        }
        input.accessibility_scroll_to(&layout, &[0, 0], Orientation::Vertical, offset);
        let before = optimized.opacity_atlas_stats();
        let layers_before = optimized.opacity_layer_stats();
        let mut actual = None;
        let sample = xrack_runtime::update_profile::measure(|| {
            actual = Some(optimized.snapshot(&scene, 344, 224, 2.0, &input));
        })
        .ok_or("missing capture profile")?;
        let actual = actual.ok_or("missing capture frame")??;
        used_mesh |= sample.geometry_upload_bytes > 0;
        let expected = reference.snapshot(&scene, 344, 224, 2.0, &input)?;
        if frame == 0 {
            // Two fully covered cards can share captures with the row above.
            // The inner rounded clip on the middle card keeps its own image.
            assert_eq!(
                optimized.opacity_layer_stats().rasterized + 2,
                reference.opacity_layer_stats().rasterized
            );
        }
        let after = optimized.opacity_atlas_stats();
        if !changes_paint && offset == 0.5 {
            // The three fully covered cards return to their initial phase.
            // Their textures remain reusable even with the center card's clip.
            let reused = optimized.opacity_layer_stats().reused - layers_before.reused;
            assert!(reused >= 3, "only {reused} exact captures reused");
        }
        if !changes_paint && after.groups > before.groups {
            batched = true;
            assert_eq!(after.submissions - before.submissions, 1, "offset={offset}");
        }
        assert_eq!(actual.layout, expected.layout);
        assert_eq!(
            actual
                .layout
                .at_path(&[0, 0])
                .unwrap()
                .scroll
                .unwrap()
                .offset,
            offset
        );
        assert_eq!(actual.pixel(12, 16), Some([255; 4]));
        assert_ne!(actual.pixel(60, 50), Some([255; 4]));
        for (byte, (&a, &b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                a.abs_diff(b) <= 1,
                "offset={offset} byte={byte}: {a} vs {b}"
            );
        }
        layout = actual.layout;
    }
    assert!(batched && used_mesh, "batched={batched}, mesh={used_mesh}");

    // The text input keeps the window on the normal painter. Its cards still
    // use the retained atlas while the ancestor's shape is applied live.
    scene.push_child(place("TextInput", [20.0, 106.0, 72.0, 6.0]));
    optimized.set_cached_layer_compositing_enabled(true);
    let retained = optimized.opacity_atlas_stats().retained_hits;
    let mut replayed = 0;
    let offsets = [0.0, 0.25, 0.5, 0.75, 1.5, 2.25, 2.0];
    for (frame, offset) in offsets.repeat(3).into_iter().enumerate() {
        input.accessibility_scroll_to(&layout, &[0, 0], Orientation::Vertical, offset);
        let captures = optimized.opacity_layer_stats().rasterized;
        let actual = optimized.snapshot(&scene, 344, 224, 2.0, &input)?;
        if frame >= offsets.len() && optimized.opacity_layer_stats().rasterized == captures {
            replayed += 1;
        }
        let expected = reference.snapshot(&scene, 344, 224, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        for (byte, (&a, &b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                a.abs_diff(b) <= 1,
                "offset={offset} byte={byte}: {a} vs {b}"
            );
        }
        layout = actual.layout;
    }

    assert!(optimized.opacity_atlas_stats().retained_hits > retained);
    assert!(
        replayed > 0,
        "every return to a known scroll offset repainted cards"
    );

    // Changing every card's paint invalidates the retained captures. The
    // ordinary painter can still capture those groups together, then replay
    // them through the rounded viewport and its fractional scroll clip.
    for hinted in [false, true] {
        if hinted {
            for card in scene.children_mut()[0].children_mut()[0].children_mut() {
                card.write_input("cache-rendering-hint", true);
            }
        }
        let mut live_batches = 0;
        for (frame, offset) in [0.25, 2.0, 1.5, 0.75, 2.25, 0.0].into_iter().enumerate() {
            for (index, card) in scene.children_mut()[0].children_mut()[0]
                .children_mut()
                .iter_mut()
                .enumerate()
            {
                let red = ((frame * 41 + index * 17) % 256) as u32;
                card.children_mut()[0].write_input("background", Color((red << 24) | 0x8240ff));
            }
            input.accessibility_scroll_to(&layout, &[0, 0], Orientation::Vertical, offset);
            let before = optimized.opacity_atlas_stats();
            let actual = optimized.snapshot(&scene, 344, 224, 2.0, &input)?;
            let expected = reference.snapshot(&scene, 344, 224, 2.0, &input)?;
            let after = optimized.opacity_atlas_stats();
            if after.groups > before.groups {
                live_batches += 1;
                assert_eq!(
                    after.submissions - before.submissions,
                    1,
                    "hinted={hinted} frame={frame}"
                );
            }
            assert_eq!(actual.layout, expected.layout);
            for (byte, (&a, &b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
                assert!(
                    a.abs_diff(b) <= 2,
                    "hinted={hinted} frame={frame} byte={byte}: {a} vs {b}"
                );
            }
            layout = actual.layout;
        }
        assert!(
            live_batches > 0,
            "no live captures were batched with hint={hinted}"
        );
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
fn retained_styled_text_paints_selection_and_replays_a_prepared_frame()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{ControlAction, Length, StyledText, TextCommand};

    let mut renderer = test_renderer()?;
    assert!(renderer.set_retained_styled_text_enabled(true));
    let text = "**Bold** [long link](#target), éclair and `code`.\n\nمرحبا XRack 🌐";
    let document = StyledText::from_markdown(text)?;
    let mut native = layout_ui::StyledTextDemo::new();
    native.set_selectable(true);
    native.set_body(document.clone());
    let mut interpreted =
        interpret_example("examples/layout/layout.xr").create("StyledTextDemo")?;
    interpreted.set("selectable", true.into())?;
    interpreted.set("body", document.clone().into())?;

    let mut scenes = [
        (*native.render_shared()).clone(),
        (*interpreted.try_render()?).clone(),
    ];
    let mut input = Interaction::default();
    let mut snapshots = Vec::new();
    for scene in &mut scenes {
        let body = &mut scene.children_mut()[1];
        body.remove_input("max-lines");
        body.remove_input("overflow");
        body.write_input("selected-text-color", xrack_runtime::Color(0xffffffff));
        let layout = renderer.layout_with_input(scene, Size::new(460.0, 268.0), &input);
        let body = layout.at_path(&[1]).ok_or("missing styled text bounds")?;
        let plan = body
            .styled_text
            .as_ref()
            .ok_or("missing styled text plan")?;
        assert!(
            plan.fragments
                .iter()
                .all(|fragment| fragment.shaped_run().is_some())
        );
        let (_, link) = body
            .text_link_regions()
            .next()
            .ok_or("missing link geometry")?;
        assert!(
            plan.selection_hit(Point {
                x: link.x - body.bounds.x + link.width * 0.5,
                y: link.y - body.bounds.y + link.height * 0.5,
            })
            .is_some()
        );
        let target = input
            .accessibility_target(scene, &layout, &[1])
            .ok_or("missing selection target")?;
        input.focus_target(scene, &layout, target);
        input.sync_editor(scene);
        input.apply_text_selection(
            scene,
            TextCommand::SetSelection {
                anchor: 0,
                focus: document.text().len() as i64,
            },
        );
        snapshots.push(renderer.snapshot_prepared(scene, layout, 920, 536, 2.0, &input)?);
    }
    assert_same_pixels(&snapshots[0], &snapshots[1]);
    let action = ControlAction::ActivateTextLink(0);
    assert!(native.control_at(&scenes[0], &[1], action));
    assert!(interpreted.control_at(&scenes[1], &[1], action));
    assert_eq!(native.get_last_link(), "#target");
    assert_eq!(interpreted.get("last-link")?, "#target".to_owned().into());

    let mut narrow = scenes[0].clone();
    narrow.children_mut()[1].write_input("width", Length(145.0));
    let resized = renderer.snapshot(&narrow, 920, 536, 2.0, &input)?;
    assert_ne!(snapshots[0].rgba, resized.rgba);
    let replay = renderer.snapshot_prepared(
        &scenes[0],
        snapshots[0].layout.clone(),
        920,
        536,
        2.0,
        &input,
    )?;
    assert_same_pixels(&snapshots[0], &replay);

    let mut deferred_scene = scenes[0].clone();
    deferred_scene.children_mut()[1].write_input("width", Length(302.0));
    let deferred = renderer.layout_with_input(&deferred_scene, Size::new(460.0, 268.0), &input);
    renderer.layout_with_input(&narrow, Size::new(460.0, 268.0), &input);
    let delayed = renderer.snapshot_prepared(&deferred_scene, deferred, 920, 536, 2.0, &input)?;
    let freshly_laid_out = renderer.snapshot(&deferred_scene, 920, 536, 2.0, &input)?;
    assert_same_pixels(&delayed, &freshly_laid_out);
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
fn retained_styled_text_reuses_prefix_and_replays_an_edited_tail()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Length, MarkdownStream, Orientation, ViewportHandle};

    let viewport = Size::new(640.0, 480.0);
    let prefix = long_styled_text_markdown(190)?;
    let mut stream = MarkdownStream::default();
    let mut before = long_styled_text_scene(viewport, 190)?;
    let handle = ViewportHandle::default();
    handle.bind_offset(
        Orientation::Vertical,
        || Length(-f64::from(f32::MAX)),
        |_| {},
    );
    before.children_mut()[0].set_viewport_handle(&handle);
    let replace_text = |scene: &mut xrack_runtime::Node, text: xrack_runtime::StyledText| {
        scene.children_mut()[0].children_mut()[0].write_input("text", text);
    };
    replace_text(
        &mut before,
        stream.update(&format!("{prefix}**Before** [old tail](old.xr) שלום"))?,
    );
    let mut after = before.clone();
    replace_text(
        &mut after,
        stream.update(&format!(
            "{prefix}*After* [new tail](new.xr) 界面\n\n**Next**"
        ))?,
    );

    let device = test_device()?;
    let mut renderer = Renderer::with_device(device.clone())?;
    renderer.set_retained_styled_text_enabled(true);
    let input = Interaction::default();
    let before_layout = renderer.layout_with_input(&before, viewport, &input);
    let after_layout = renderer.layout_with_input(&after, viewport, &input);
    fn first(layout: &xrack_layout::LayoutNode) -> Option<&xrack_layout::StyledFragment> {
        let fragments = &layout.at_path(&[0, 0])?.styled_text.as_ref()?.fragments;
        assert!(fragments.has_shaped_runs());
        fragments.placed().next().map(|(fragment, _)| fragment)
    }
    assert!(std::ptr::eq(
        first(&before_layout).ok_or("missing old paragraph")?,
        first(&after_layout).ok_or("missing retained paragraph")?,
    ));

    // Paint the old, still-deferred tail after preparing its replacement.
    let old = renderer.snapshot_prepared(&before, before_layout, 1280, 960, 2.0, &input)?;
    let new = renderer.snapshot_prepared(&after, after_layout, 1280, 960, 2.0, &input)?;
    assert_ne!(old.rgba, new.rgba);
    for (scene, actual) in [(&before, old), (&after, new)] {
        let mut fresh = Renderer::with_device(device.clone())?;
        fresh.set_retained_styled_text_enabled(true);
        let expected = fresh.snapshot(scene, 1280, 960, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        assert_same_pixels(&actual, &expected);
    }
    Ok(())
}

#[test]
fn rectangle_shadows_respect_alpha_rounding_and_ancestor_clips() {
    use layout_ui::RectangleShadowDemo;
    use xrack_runtime::{Brush, Color, GradientStop, Length};

    let mut renderer = test_renderer().unwrap();
    let mut ui = RectangleShadowDemo::new();
    let input = Interaction::default();
    let capture = |renderer: &mut Renderer, ui: &RectangleShadowDemo| {
        renderer
            .snapshot(&ui.render_shared(), 460, 268, 1.0, &input)
            .unwrap()
    };
    let panel = Some([38, 54, 83, 255]);
    let window = Some([16, 23, 37, 255]);
    let teal = Some([57, 214, 188, 255]);
    let surface = Some([224, 232, 255, 255]);
    let inset = Some([32, 48, 86, 255]);

    let scene = ui.render_shared();
    let hard = capture(&mut renderer, &ui);
    assert_eq!(hard.pixel(90, 100), surface);
    assert_eq!(hard.pixel(175, 133), teal);
    assert_eq!(hard.pixel(185, 133), panel);
    assert_eq!(hard.pixel(267, 90), inset);
    assert_eq!(hard.pixel(320, 108), surface);
    assert_eq!(hard.pixel(263, 73), panel, "rounded inner clip");
    ui.set_inset_spread(Length(6.0));
    assert_eq!(capture(&mut renderer, &ui).pixel(278, 110), inset);
    ui.set_inset_spread(Length(-6.0));
    assert_eq!(capture(&mut renderer, &ui).pixel(272, 110), surface);
    ui.set_inset_spread(Length(0.0));
    let mut pointer = Interaction::default();
    pointer.pointer_move(&scene, &hard.layout, Point { x: 175.0, y: 133.0 });
    assert!(
        pointer.hovered.is_none(),
        "shadow pixels are outside the hit box"
    );
    pointer.pointer_move(&scene, &hard.layout, Point { x: 103.0, y: 108.0 });
    assert_eq!(pointer.hovered.as_ref().unwrap().id, Some("hit-card"));

    ui.set_shift(Length(48.0));
    let shifted = capture(&mut renderer, &ui);
    assert_eq!(shifted.pixel(205, 133), teal);
    assert_eq!(shifted.pixel(211, 133), window);
    assert_eq!(shifted.layout, hard.layout);
    assert!(
        scene
            .find("card")
            .unwrap()
            .same_frame_inputs(ui.render_shared().find("card").unwrap())
    );

    ui.set_shift(Length(16.0));
    ui.set_spread(Length(5.0));
    assert_eq!(capture(&mut renderer, &ui).pixel(183, 133), teal);
    ui.set_spread(Length(-6.0));
    assert_eq!(capture(&mut renderer, &ui).pixel(176, 133), panel);
    ui.set_spread(Length(0.0));

    ui.set_surface(Brush::Solid(Color(0xe0e8ff80)));
    let translucent = capture(&mut renderer, &ui);
    let translucent_shadow = translucent.pixel(175, 133).unwrap();
    for (channel, expected) in translucent_shadow.into_iter().zip([48u8, 134, 136, 255]) {
        assert!(channel.abs_diff(expected) <= 1, "{translucent_shadow:?}");
    }
    ui.set_surface(Brush::Linear {
        angle_degrees: 180.0,
        stops: [
            GradientStop {
                offset: 0.0,
                color: Color(0xe0e8ff00),
            },
            GradientStop {
                offset: 1.0,
                color: Color(0xe0e8ffff),
            },
        ]
        .into(),
    });
    let gradient = capture(&mut renderer, &ui);
    let top = gradient.pixel(175, 103).unwrap();
    let bottom = gradient.pixel(175, 151).unwrap();
    assert!(
        bottom[1] > top[1] + 50,
        "source alpha gradient: {top:?}, {bottom:?}"
    );
    ui.set_surface(Brush::default());
    assert_eq!(capture(&mut renderer, &ui).pixel(175, 133), panel);
    ui.set_outline(Length(4.0));
    let border_only = capture(&mut renderer, &ui);
    assert_eq!(border_only.pixel(178, 133), teal);
    assert_eq!(border_only.pixel(171, 133), panel);
    ui.set_outline(Length(0.0));
    ui.set_surface(Brush::Solid(Color(0xe0e8ffff)));

    let mut outside = ui.render();
    let offscreen = outside.stored_at_mut(&[2, 0]).unwrap();
    offscreen.write_input("x", Length(190.0));
    offscreen.write_input("drop-shadow-offset-x", Length(-40.0));
    let shadow_only = renderer.snapshot(&outside, 460, 268, 1.0, &input).unwrap();
    assert_eq!(shadow_only.pixel(200, 133), teal);
    assert_eq!(shadow_only.pixel(211, 133), window);

    ui.set_blur(Length(12.0));
    ui.set_inset_blur(Length(12.0));
    let blurred = capture(&mut renderer, &ui);
    let near = blurred.pixel(182, 123).unwrap();
    let far = blurred.pixel(193, 123).unwrap();
    assert!(
        near[1] > far[1] && far[1] >= 54 && near[1] < 214,
        "{near:?}, {far:?}"
    );
    let soft_inset = blurred.pixel(274, 100).unwrap();
    assert!(soft_inset[0] > 32 && soft_inset[0] < 224, "{soft_inset:?}");
    assert_eq!(blurred.pixel(263, 73), panel);

    ui.set_card_alpha(0.5);
    let faded = capture(&mut renderer, &ui);
    let halo = faded.pixel(175, 123).unwrap();
    let opaque_halo = blurred.pixel(175, 123).unwrap();
    assert!(halo[1] > 54 && halo[1] < opaque_halo[1]);
    let hidpi = renderer
        .snapshot(&ui.render_shared(), 920, 536, 2.0, &input)
        .unwrap();
    assert_eq!(hidpi.pixel(526, 146), panel);
    assert!(hidpi.pixel(350, 246).unwrap()[1] > 54);
}

#[test]
fn rectangle_clip_and_overflow_share_geometry_with_pointer_routing() {
    use layout_ui::ClippingDemo;
    use xrack_runtime::Length;

    let mut renderer = test_renderer().unwrap();
    let mut ui = ClippingDemo::new();
    let mut input = Interaction::default();
    let frame = |renderer: &mut Renderer, scene: &xrack_runtime::Node| {
        renderer
            .snapshot(scene, 468, 264, 1.0, &Interaction::default())
            .unwrap()
    };
    let bg = Some([16, 23, 37, 255]);
    let rim = Some([119, 141, 171, 255]);
    let teal = Some([57, 214, 188, 255]);
    let gold = Some([255, 209, 119, 255]);

    let scene = ui.render_shared();
    let clipped = frame(&mut renderer, &scene);
    assert_eq!(clipped.pixel(154, 109), teal);
    assert_eq!(clipped.pixel(176, 109), rim);
    assert_eq!(clipped.pixel(218, 109), bg);
    assert_eq!(clipped.pixel(60, 72), rim);
    assert_eq!(clipped.pixel(409, 109), Some([124, 147, 247, 255]));
    assert_eq!(clipped.pixel(425, 109), bg);
    let corner = Point { x: 60.0, y: 72.0 };
    input.pointer_move(&scene, &clipped.layout, corner);
    assert!(input.hovered.is_none());
    let outside = Point { x: 218.0, y: 109.0 };
    input.pointer_move(&scene, &clipped.layout, outside);
    assert!(input.hovered.is_none());

    ui.set_clipped(false);
    let scene = ui.render_shared();
    let open = frame(&mut renderer, &scene);
    assert_eq!(open.pixel(218, 109), teal);
    assert_eq!(open.pixel(60, 72), gold);
    input.reconcile(&scene, &open.layout);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("spill"));
    input.pointer_press_in_scene(&scene, &open.layout);
    let target = input.pointer_release_target().unwrap();
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert_eq!(ui.get_hits(), 1);

    input.pointer_move(&scene, &open.layout, corner);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("corner"));

    ui.set_fade(0.5);
    let faded = frame(&mut renderer, &ui.render_shared());
    let pixel = faded.pixel(218, 109).unwrap();
    assert!(
        pixel
            .into_iter()
            .zip([37u8, 119, 113, 255])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "{pixel:?}"
    );

    // The parent itself is offscreen, but its overflow remains paintable and interactive.
    let mut offscreen = ui.render();
    let clipper = &mut offscreen.children_mut()[1];
    clipper.write_input("x", Length(-200.0));
    clipper.children_mut()[0].write_input("x", Length(230.0));
    let overflow_only = frame(&mut renderer, &offscreen);
    assert_ne!(overflow_only.pixel(55, 109), bg);
    input.pointer_move(
        &offscreen,
        &overflow_only.layout,
        Point { x: 55.0, y: 109.0 },
    );
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("spill"));
}

#[test]
fn tree_disclosure_replaces_the_native_triangle_and_repaints_on_expansion() {
    fn snapshot(
        renderer: &mut Renderer,
        ui: &impl Component,
        expected: [u8; 4],
    ) -> (std::rc::Rc<Node>, xrack_renderer_wgpu::Snapshot) {
        let input = Interaction::default();
        let size = Size::new(360.0, 214.0);
        let (scene, layout) = renderer.prepare_scene(ui, ui.render_shared(), size, &input);
        let bounds = layout.at_path(&[2, 0, 0, 0, 0]).unwrap().bounds;
        let frame = renderer
            .snapshot_prepared(&scene, layout, 360, 214, 1.0, &input)
            .unwrap();
        assert_eq!(
            frame.pixel((bounds.x + 4.0) as u32, (bounds.y + 6.0) as u32),
            Some(expected)
        );
        (scene, frame)
    }

    let mut renderer = test_renderer().unwrap();
    let mut native = tree_ui::TreeDisclosureDemo::new();
    let mut interpreted = interpret_example("examples/tree/tree.xr")
        .create("TreeDisclosureDemo")
        .unwrap();
    let (native_scene, native_frame) = snapshot(&mut renderer, &native, [0xb1, 0x5d, 0x1e, 255]);
    let (interpreted_scene, interpreted_frame) =
        snapshot(&mut renderer, &interpreted, [0xb1, 0x5d, 0x1e, 255]);
    assert_same_pixels(&interpreted_frame, &native_frame);

    let path = [2, 0];
    let action = |scene: &Node| {
        let tree = scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap();
        let row = tree.rows()[0];
        ControlAction::Tree(TreeAction::SetExpanded {
            key: row.key,
            row: row.row,
            expanded: true,
        })
    };
    assert!(native.control_at(&native_scene, &path, action(&native_scene)));
    assert!(interpreted.control_at(&interpreted_scene, &path, action(&interpreted_scene)));
    let (_, native) = snapshot(&mut renderer, &native, [0, 0x7d, 0x66, 255]);
    let (_, interpreted) = snapshot(&mut renderer, &interpreted, [0, 0x7d, 0x66, 255]);
    assert_same_pixels(&interpreted, &native);
}

#[test]
fn custom_scroll_thumb_repaints_while_captured() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        list_ui::ScrollVisualMetricsDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(332.0, 180.0),
    );
    let thumb_pixel = |renderer: &mut Renderer, ui: &UiDriver<_, _>| {
        let geometry = ui.scroll_bar("bar").unwrap();
        let image = renderer
            .snapshot(ui.scene(), 332, 180, 1.0, ui.input())
            .unwrap();
        image.pixel(geometry.thumb.x as u32 + 10, 88)
    };
    assert_eq!(
        thumb_pixel(&mut renderer, &ui),
        Some([0x59, 0xbf, 0x94, 0xff])
    );
    assert!(ui.drag_scroll_bar_with("bar", 0.55, true, |ui| {
        assert_eq!(
            thumb_pixel(&mut renderer, ui),
            Some([0x72, 0xa9, 0xee, 0xff])
        );
        true
    }));
    ui.update(|_| {});
    assert_eq!(
        thumb_pixel(&mut renderer, &ui),
        Some([0x59, 0xbf, 0x94, 0xff])
    );
}
