use crate::*;

#[test]
fn retained_button_hint_draws_live_pointer_focus_and_synthetic_states() -> Result<(), String> {
    use std::rc::Rc;
    use xrack_layout::Target;
    use xrack_runtime::{ButtonPressHandle, Color, Length, Node};

    let device = test_device()?;
    let mut optimized = Renderer::with_device(device.clone())?;
    let mut direct = Renderer::with_device(device)?;
    direct.set_layer_budget(0);
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xffffffff));
    let mut strip = Node::new("Rectangle", None);
    strip.write_input("width", Length(144.0));
    strip.write_input("height", Length(56.0));
    strip.write_input("cache-rendering-hint", true);
    let mut button = Node::new("Button", Some("replay"));
    button.write_input("x", Length(12.0));
    button.write_input("y", Length(8.0));
    button.write_input("width", Length(108.0));
    button.write_input("height", Length(36.0));
    button.write_input("background", Color(0x8bd5b5ff));
    button.write_input("text", String::from("Replay"));
    let press = ButtonPressHandle::animated();
    button.set_button_press_handle(Some(press.clone()));
    let target = Target::from_node(vec![0, 0], &button, true, None);
    strip.push_child(button);
    // A conditional child with no visible output must not block the idle layer.
    strip.push_child(Node::hidden());
    scene.push_child(strip);

    let mut input = Interaction::default();
    let idle = optimized.snapshot(&scene, 160, 84, 1.0, &input)?;
    assert_eq!(optimized.opacity_layer_stats().rasterized, 0);
    optimized.snapshot(&scene, 160, 84, 1.0, &input)?;
    optimized.snapshot(&scene, 160, 84, 1.0, &input)?;
    let reused = optimized.opacity_layer_stats().reused;
    assert!(reused > 0);

    let mut check_live = |input: &Interaction| -> Result<(), String> {
        let actual = optimized.snapshot(&scene, 160, 84, 1.0, input)?;
        let expected = direct.snapshot(&scene, 160, 84, 1.0, input)?;
        assert_same_pixels(&actual, &expected);
        assert_ne!(actual.rgba, idle.rgba);
        assert_eq!(optimized.opacity_layer_stats().reused, reused);
        Ok(())
    };
    input.hovered = Some(target.clone());
    check_live(&input)?;
    input.pressed = Some(target.clone());
    check_live(&input)?;
    input.hovered = None;
    input.pressed = None;
    input.focused = Some(target);
    check_live(&input)?;
    input.focused = None;
    let armed = Rc::new(scene.clone());
    press.try_animate_click(|| armed.clone(), |_, _, _| Ok::<_, String>(true))?;
    assert!(press.is_synthetic_pressed());
    check_live(&input)?;
    assert!(press.cancel_animation());

    optimized.snapshot(&scene, 160, 84, 1.0, &input)?;
    assert!(optimized.opacity_layer_stats().reused > reused);
    Ok(())
}

#[test]
fn touch_point_model_draws_each_contact_at_its_coordinates() {
    use layout_ui::PointerDemo;
    use xrack_runtime::{Component, PointerEvent, PointerEventKind};

    let mut renderer = test_renderer().unwrap();
    let mut ui = PointerDemo::new();
    let input = Interaction::default();
    let size = Size::new(420.0, 270.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let begin = |touch_finger_id, point| {
        input
            .begin_pointer_sequence(
                &scene,
                &layout,
                point,
                PointerEvent {
                    is_touch: true,
                    touch_finger_id,
                    ..Default::default()
                },
                std::time::Instant::now(),
            )
            .unwrap()
    };
    let (first, down) = begin(101, Point { x: 100.0, y: 100.0 });
    assert!(down.apply(&mut ui, &scene));
    let point = Point { x: 215.0, y: 125.0 };
    let (mut second, down) = begin(102, point);
    assert!(down.apply(&mut ui, &scene));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let both = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    assert_eq!(both.pixel(125, 100), Some([0x3a, 0x56, 0x76, 255]));
    assert_eq!(both.pixel(100, 100), Some([0xf6, 0xce, 0x83, 255]));
    assert_eq!(both.pixel(215, 125), Some([0xf6, 0xce, 0x83, 255]));
    let up = second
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
    let one = renderer.snapshot(&scene, 420, 270, 1.0, &input).unwrap();
    assert_eq!(one.pixel(125, 100), Some([0x25, 0x44, 0x6a, 255]));
    assert_eq!(one.pixel(100, 100), both.pixel(100, 100));
    assert_eq!(one.pixel(215, 125), one.pixel(125, 100));
    assert!(first.cancel(Default::default()).apply(&mut ui, &scene));
}

#[test]
fn retained_selection_is_painted_after_editor_focus_moves() {
    let mut renderer = test_renderer().unwrap();
    let ui = form_ui::PersistentSelectionDemo::new();
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    let initial = renderer.snapshot(&scene, 480, 264, 1.0, &input).unwrap();
    let toolbar = input
        .accessibility_target(&scene, &initial.layout, &[2])
        .unwrap();
    input.focus_target(&scene, &initial.layout, toolbar.clone());
    let without = renderer.snapshot(&scene, 480, 264, 1.0, &input).unwrap();
    let editor = input
        .accessibility_target(&scene, &initial.layout, &[0])
        .unwrap();
    input.focus_target(&scene, &initial.layout, editor);
    input.sync_editor(&scene);
    input.apply_text_selection(&scene, xrack_runtime::TextCommand::SelectAll);
    input.focus_target(&scene, &initial.layout, toolbar);
    let retained = renderer.snapshot(&scene, 480, 264, 1.0, &input).unwrap();
    let changed = retained
        .rgba
        .chunks_exact(4)
        .zip(without.rgba.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 100,
        "retained selection changed only {changed} pixels"
    );
}

#[test]
fn frameless_title_area_covers_the_resized_client_width() {
    use layout_ui::FramelessDemo;

    let mut renderer = test_renderer().unwrap();
    let scene = FramelessDemo::new().render();
    let input = Interaction::default();
    for width in [540, 720] {
        let frame = renderer.snapshot(&scene, width, 320, 1.0, &input).unwrap();
        assert_eq!(frame.pixel(width - 2, 12), Some([0x22, 0x36, 0x50, 0xff]));
        assert_eq!(frame.pixel(width - 2, 64), Some([0x14, 0x1d, 0x2c, 0xff]));
    }
}

#[test]
fn state_exit_retargets_from_the_current_frame_and_restores_the_live_base() {
    use std::time::Duration;
    use xrack_runtime::{Length, SceneTransition};

    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    let mut ui = StatesDemo::new();
    let start = ui.render();
    let tile = [start
        .children
        .iter()
        .position(|node| node.element_id() == Some("tile"))
        .unwrap()];
    ui.set_level(2);
    let alarm = ui.render();
    let mut timeline = SceneTransition::between(&start, &alarm);
    let time = Duration::from_millis;
    let inside = renderer
        .snapshot(&timeline.frame(&alarm, time(200)), 518, 234, 1.0, &input)
        .unwrap();
    assert_eq!(inside.layout.at_path(&tile).unwrap().bounds.width, 188.0);
    assert_eq!(inside.pixel(36, 70), Some([0xba, 0x4b, 0x5d, 0xff]));
    ui.set_baseline(Length(124.0));
    ui.set_level(0);
    let normal = ui.render();
    timeline.retarget(&alarm, &normal, time(200));
    assert_eq!(
        timeline
            .frame(&normal, time(200))
            .find("tile")
            .unwrap()
            .length("width"),
        Some(188.0)
    );
    let exit = renderer
        .snapshot(&timeline.frame(&normal, time(300)), 518, 234, 1.0, &input)
        .unwrap();
    assert_eq!(exit.layout.at_path(&tile).unwrap().bounds.width, 156.0);
    assert_eq!(
        timeline
            .frame(&normal, time(400))
            .find("tile")
            .unwrap()
            .length("width"),
        Some(124.0)
    );
    assert!(!timeline.running(time(400)));
}

#[test]
fn easing_delay_and_independent_updates_render_on_one_scene_clock() {
    use std::time::Duration;
    use xrack_runtime::SceneTransition;

    let mut renderer = test_renderer().unwrap();
    let mut ui = AnimationsDemo::new();
    let input = Interaction::default();
    let start = ui.render();
    let find = |id| {
        [start
            .children
            .iter()
            .position(|node| node.element_id() == Some(id))
            .unwrap()]
    };
    let linear = find("linear");
    let eased = find("eased");
    ui.set_expanded(true);
    let expanded = ui.render();
    let mut timeline = SceneTransition::between(&start, &expanded);
    let time = Duration::from_millis;
    let delayed = renderer
        .snapshot(&timeline.frame(&expanded, time(100)), 546, 288, 1.0, &input)
        .unwrap();
    assert_eq!(delayed.layout.at_path(&eased).unwrap().bounds.width, 80.0);
    assert!((delayed.layout.at_path(&linear).unwrap().bounds.width - 120.0).abs() < 0.01);

    ui.set_changes(1);
    let updated = ui.render();
    timeline.retarget(&expanded, &updated, time(250));
    let middle = renderer
        .snapshot(&timeline.frame(&updated, time(420)), 546, 288, 1.0, &input)
        .unwrap();
    let bounds = middle.layout.at_path(&eased).unwrap().bounds;
    assert!((bounds.width - 254.0).abs() < 0.01);
    assert!((bounds.x - 53.0).abs() < 0.01);
    assert_ne!(middle.pixel(73, 160), delayed.pixel(73, 160));

    ui.set_expanded(false);
    let reversed = ui.render();
    timeline.retarget(&updated, &reversed, time(420));
    let immediate = timeline.frame(&reversed, time(420));
    assert!(
        (immediate.find("eased").unwrap().length("width").unwrap() - bounds.width).abs() < 0.01
    );
    ui.set_motion(false);
    let disabled = ui.render();
    timeline.retarget(&reversed, &disabled, time(450));
    assert!(!timeline.running(time(450)));
    assert_eq!(
        timeline
            .frame(&disabled, time(450))
            .find("eased")
            .unwrap()
            .length("width"),
        Some(80.0)
    );
}

#[test]
fn grid_view_paints_selection_and_reuses_frames_for_offscreen_value_changes() {
    use std::rc::Rc;
    use xrack_runtime::Property;

    let mut renderer = test_renderer().unwrap();
    let mut demo = GridDemo::new();
    demo.set_records(
        (0..50_000)
            .map(|rank| DirectoryItem {
                label: format!("Tile {rank}"),
                rank,
            })
            .collect(),
    );
    let viewport = Size::new(620.0, 420.0);
    let input = Interaction::default();
    let prepared = Property::default();
    let prepare = |demo: &GridDemo, renderer: &mut Renderer| {
        prepared
            .get(|| Rc::new(renderer.prepare_scene(demo, demo.render_shared(), viewport, &input)))
    };
    let first = prepare(&demo, &mut renderer);
    let model = demo.model_records();
    assert!(model.set_row(
        49_999,
        DirectoryItem {
            label: "Offscreen edit".into(),
            rank: 49_999
        }
    ));
    assert!(Rc::ptr_eq(&first, &prepare(&demo, &mut renderer)));
    let before = renderer.snapshot(&first.0, 620, 420, 1.0, &input).unwrap();
    let cells = &first.1.at_path(&[0, 1]).unwrap().children;
    let cell = cells[1].bounds;
    let point = ((cell.x + 110.0) as u32, (cell.y + 24.0) as u32);
    let gap = ((cell.x - 4.0) as u32, point.1);
    assert_eq!(
        before.pixel(point.0, point.1),
        Some([0x30, 0x45, 0x65, 255])
    );
    assert_eq!(before.pixel(gap.0, gap.1), Some([0x27, 0x35, 0x4d, 255]));
    demo.set_current(1);
    let selected = prepare(&demo, &mut renderer);
    let after = renderer
        .snapshot(&selected.0, 620, 420, 1.0, &input)
        .unwrap();
    assert_ne!(
        before.pixel(point.0, point.1),
        after.pixel(point.0, point.1)
    );
    assert_eq!(before.pixel(gap.0, gap.1), after.pixel(gap.0, gap.1));
}

#[test]
fn indicators_use_explicit_snapshot_time_and_stop_requesting_frames_when_static() {
    use std::time::Duration;
    use xrack_renderer_wgpu::Snapshot;

    let mut renderer = test_renderer().unwrap();
    let mut ui = IndicatorsDemo::new();
    let input = Interaction::default();
    let scene = ui.render_shared();
    let sample = |renderer: &mut Renderer, scene: &xrack_runtime::Node, time| {
        renderer
            .snapshot_at(scene, 452, 286, 1.0, &input, time)
            .unwrap()
    };
    let zero = Duration::ZERO;
    let later = Duration::from_millis(350);
    let first = sample(&mut renderer, &scene, zero);
    assert!(renderer.needs_redraw());
    let next = sample(&mut renderer, &scene, later);
    let changed = |id: &str, first: &Snapshot, next: &Snapshot| {
        let index = scene
            .children
            .iter()
            .position(|node| node.element_id() == Some(id))
            .unwrap();
        let area = first.layout.children[index].bounds;
        (area.y as u32..(area.y + area.height) as u32).any(|y| {
            (area.x as u32..(area.x + area.width) as u32)
                .any(|x| first.pixel(x, y) != next.pixel(x, y))
        })
    };
    assert!(changed("busy", &first, &next));
    assert!(changed("hybrid-ring", &first, &next));
    assert!(changed("activity-bar", &first, &next));
    assert!(!changed("progress-ring", &first, &next));

    ui.set_animated(false);
    let paused = ui.render_shared();
    let still = sample(&mut renderer, &paused, zero);
    assert!(!renderer.needs_redraw());
    assert_eq!(still.rgba, sample(&mut renderer, &paused, later).rgba);
    let busy = scene
        .children
        .iter()
        .position(|node| node.element_id() == Some("busy"))
        .unwrap();
    assert!(still.layout.children[busy].visible);
    ui.set_running(false);
    ui.set_animated(true);
    let stopped = sample(&mut renderer, &ui.render(), later);
    assert!(!renderer.needs_redraw());
    assert!(!stopped.layout.children[busy].visible);
    assert_eq!(
        stopped.layout.children[busy].bounds,
        first.layout.children[busy].bounds
    );
    assert!(changed("busy", &still, &stopped));

    let mut offscreen = xrack_runtime::Node::new("Window", None);
    let mut indicator = scene.children[busy].clone();
    indicator.write_input("x", xrack_runtime::Length(900.0));
    offscreen.push_child(indicator);
    sample(&mut renderer, &offscreen, later);
    assert!(!renderer.needs_redraw());
}

#[test]
fn pane_and_frame_paint_their_surfaces_and_clip_children_to_rounded_bounds() {
    use controls_ui::PaneFrameDemo;
    use xrack_runtime::{Length, Node};

    let mut renderer = test_renderer().unwrap();
    let ui = PaneFrameDemo::new();
    let input = Interaction::default();
    let scene = ui.render();
    let before = renderer.snapshot(&scene, 460, 270, 1.0, &input).unwrap();
    assert_eq!(before.pixel(408, 178), Some([0x27, 0x35, 0x4d, 255]));
    assert_eq!(before.pixel(110, 74), Some([0x75, 0x85, 0x9a, 255]));
    assert_eq!(before.pixel(52, 102), Some([0x30, 0x3d, 0x52, 255]));

    let mut scene = scene;
    let mut swatch = Node::new("Rectangle", None);
    for (name, value) in [("x", -8.0), ("y", -8.0), ("width", 22.0), ("height", 18.0)] {
        swatch.write_input(name, Length(value));
    }
    swatch.write_input("background", xrack_runtime::Color(0xd76555ff));
    scene.children_mut()[2].children_mut()[0].push_child(swatch);
    let clipped = renderer.snapshot(&scene, 460, 270, 1.0, &input).unwrap();
    assert_eq!(clipped.pixel(49, 75), before.pixel(49, 75));
    assert_eq!(clipped.pixel(60, 83), Some([0xd7, 0x65, 0x55, 255]));
}

#[test]
fn disabled_group_preserves_the_content_geometry_and_draws_disabled_text() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = GroupBoxDemo::new();
    let input = Interaction::default();
    let scene = ui.render_shared();
    let group = scene
        .children
        .iter()
        .position(|node| node.element_id() == Some("delivery"))
        .unwrap();
    let path = [group, 0];
    let before = renderer.snapshot(&scene, 470, 376, 1.0, &input).unwrap();
    let area = before.layout.at_path(&path).unwrap().bounds;
    ui.set_active(false);
    let disabled = renderer
        .snapshot(&ui.render(), 470, 376, 1.0, &input)
        .unwrap();
    assert_eq!(disabled.layout.at_path(&path).unwrap().bounds, area);
    assert!((area.y as u32..(area.y + area.height) as u32).any(|y| {
        (area.x as u32..(area.x + area.width) as u32)
            .any(|x| before.pixel(x, y) != disabled.pixel(x, y))
    }));
    assert_eq!(ui.get_address(), "notify@example.invalid");
}

#[test]
fn calendar_draws_the_selected_leap_day_using_its_hit_geometry() {
    use xrack_layout::CalendarGeometry;
    use xrack_runtime::{CalendarAction, Date};

    let mut renderer = test_renderer().unwrap();
    let mut ui = CalendarDemo::new();
    let input = Interaction::default();
    let scene = ui.render();
    let before = renderer.snapshot(&scene, 440, 460, 1.0, &input).unwrap();
    let geometry = CalendarGeometry::new(
        scene.at_path(&[1]).unwrap(),
        before.layout.children[1].bounds,
    );
    let pixel = |date| {
        let bounds = geometry
            .action_bounds(CalendarAction::Select(date))
            .unwrap();
        (bounds.x as u32 + 8, bounds.y as u32 + 8)
    };
    let (previous_x, previous_y) = pixel(ui.get_selected());
    let leap_day = Date::new(2024, 2, 29).unwrap();
    let (x, y) = pixel(leap_day);
    let selected = before.pixel(previous_x, previous_y).unwrap();
    assert_ne!(selected, before.pixel(x, y).unwrap());
    ui.set_selected(leap_day);
    let after = renderer
        .snapshot(&ui.render(), 440, 460, 1.0, &input)
        .unwrap();
    assert_eq!(after.pixel(x, y), Some(selected));
    assert_ne!(after.pixel(previous_x, previous_y), Some(selected));
    let mut highlighted = ui.render();
    let calendar = &mut highlighted.children_mut()[1];
    let start = Date::new(2024, 2, 26).unwrap();
    calendar.write_input("highlight-start", start);
    calendar.write_input("highlight-end", leap_day);
    let highlighted = renderer
        .snapshot(&highlighted, 440, 460, 1.0, &input)
        .unwrap();
    let (x, y) = pixel(Date::new(2024, 2, 27).unwrap());
    assert_ne!(highlighted.pixel(x, y), after.pixel(x, y));
}

#[test]
fn filtered_list_and_grid_draw_the_next_visible_record_in_the_freed_slot() {
    use list_ui::ListVisibilityDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = ListVisibilityDemo::new();
    let viewport = Size::new(660.0, 320.0);
    let input = Interaction::default();
    let model = ui.model_records();
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&scene, 660, 320, 1.0, &input).unwrap();
    assert!(ui.dispatch_at(&scene, &[1, 0, 0], "clicked"));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scene, 660, 320, 1.0, &input).unwrap();
    for view in 1..=3 {
        assert_eq!(scene.at_path(&[view, 0]).unwrap().row_key, model.row_key(2));
        let bounds = layout.at_path(&[view, 0, 0]).unwrap().bounds;
        assert!(
            (bounds.y as u32..(bounds.y + bounds.height) as u32).any(|y| {
                (bounds.x as u32..(bounds.x + bounds.width) as u32)
                    .any(|x| before.pixel(x, y) != after.pixel(x, y))
            })
        );
    }
}

#[test]
fn wide_table_draws_newly_materialized_columns_beside_its_frozen_column() {
    use table_ui::WideTableDemo;
    use xrack_runtime::Orientation;

    let mut renderer = test_renderer().unwrap();
    let ui = WideTableDemo::new();
    let viewport = Size::new(620.0, 320.0);
    let mut input = Interaction::default();
    let (initial, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let geometry = layout.at_path(&[1]).unwrap().table.as_ref().unwrap();
    assert!(initial.at_path(&[1, 0, 0, 11]).is_none());
    let before = renderer.snapshot(&initial, 620, 320, 1.0, &input).unwrap();
    assert!(input.accessibility_scroll_to(
        &layout,
        &[1],
        Orientation::Horizontal,
        geometry.horizontal.max_offset,
    ));
    let (scrolled, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let end = scrolled.at_path(&[1, 0, 0, 11]).unwrap();
    assert_eq!(end.text("text"), Some("1 / 12"));
    let after = renderer.snapshot(&scrolled, 620, 320, 1.0, &input).unwrap();
    renderer.set_display_batching_enabled(false);
    let direct = renderer.snapshot(&scrolled, 620, 320, 1.0, &input).unwrap();
    assert_recomposited(&renderer, &after, &direct, "after vs direct");
    let fixed = layout.at_path(&[1, 0, 0, 0]).unwrap().bounds;
    let moving = layout.at_path(&[1, 0, 0, 11]).unwrap().bounds;
    let changes = |bounds| changed_table_region(&renderer, &before, &after, bounds);
    assert!(!changes(fixed));
    assert!(changes(moving));
}

#[test]
fn cascaded_menu_panels_render_and_stay_inside_the_viewport() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        MenuDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(620.0, 366.0),
    );
    let before = renderer
        .snapshot(ui.scene(), 620, 366, 1.0, ui.input())
        .unwrap();
    ui.click("file-menu");
    ui.menu_key(MenuKey::Down);
    ui.menu_key(MenuKey::Right);
    let panels = ui.menus();
    assert_eq!(panels.len(), 2);
    let shortcut_label = if cfg!(target_os = "macos") {
        "Cmd+N"
    } else {
        "Ctrl+N"
    };
    assert_eq!(panels[0].rows[0].shortcut.as_deref(), Some(shortcut_label));
    let shortcut_row = panels[0].row_bounds(0);
    for panel in panels {
        assert!(panel.bounds.x >= 0.0 && panel.bounds.y >= 0.0);
        assert!(panel.bounds.x + panel.bounds.width <= 620.0);
        assert!(panel.bounds.y + panel.bounds.height <= 366.0);
    }
    let frame = renderer
        .snapshot(ui.scene(), 620, 366, 1.0, ui.input())
        .unwrap();
    assert_ne!(before.rgba, frame.rgba);
    let right = (shortcut_row.x + shortcut_row.width) as u32;
    let top = shortcut_row.y as u32;
    let glyph_pixels = (top + 5..top + 23)
        .flat_map(|y| (right - 66..right - 12).map(move |x| (x, y)))
        .filter(|&(x, y)| frame.pixel(x, y) != Some([0x25, 0x33, 0x4b, 255]))
        .count();
    assert!(glyph_pixels > 20, "shortcut column has no visible glyphs");
    let grid = before.layout.at_path(&[0, 2, 0]).unwrap().bounds;
    let sample = ((grid.x + 10.0) as u32, (grid.y + 10.0) as u32);
    assert!(ui.menu_shortcut("Primary+G".parse().unwrap()));
    let checked = renderer
        .snapshot(ui.scene(), 620, 366, 1.0, ui.input())
        .unwrap();
    assert_ne!(
        before.pixel(sample.0, sample.1),
        checked.pixel(sample.0, sample.1)
    );
    let has_icon = |frame: &xrack_renderer_wgpu::Snapshot, rect: xrack_layout::Rect| {
        let x = rect.x as u32..(rect.x + rect.width) as u32;
        let y = rect.y as u32..(rect.y + rect.height) as u32;
        y.flat_map(|y| x.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| frame.pixel(x, y) == Some([0xff, 0xb4, 0x54, 255]))
            .count()
            > 4
    };
    assert!(has_icon(&checked, grid));
    ui.click("view-menu");
    let panels = ui.menus();
    let panel = &panels[0];
    assert_eq!(
        panel.rows[0].icon,
        ui.node("grid-button").image_asset("icon")
    );
    assert_eq!(panel.rows[0].checked, Some(true));
    let icon = panel.icon_bounds(0);
    let menu_frame = renderer
        .snapshot(ui.scene(), 620, 366, 1.0, ui.input())
        .unwrap();
    assert!(has_icon(&menu_frame, icon));
    ui.menu_key(MenuKey::Escape);
    let narrow = renderer
        .snapshot(ui.scene(), 220, 366, 1.0, ui.input())
        .unwrap();
    let bar = narrow.layout.at_path(&[0, 2]).unwrap();
    assert!(bar.children[2].bounds.y > bar.children[0].bounds.y);
    assert!(bar.bounds.height > checked.layout.at_path(&[0, 2]).unwrap().bounds.height);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("menu-demo.png"))
            .unwrap();
    }
}

#[test]
fn split_view_renders_the_dragged_divider_and_nested_panels() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = SplitDemo::new();
    let viewport = Size::new(760.0, 420.0);
    let work = [0, 2];
    let mut input = Interaction::default();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let handle = layout
        .at_path(&work)
        .unwrap()
        .split
        .as_ref()
        .unwrap()
        .handles[0]
        .bounds;
    let before = renderer.snapshot(&scene, 760, 420, 1.0, &input).unwrap();
    let point = Point {
        x: handle.x + 5.0,
        y: handle.y + 60.0,
    };
    assert_eq!(
        before.pixel(point.x as u32 + 20, point.y as u32),
        Some([0x30, 0x46, 0x63, 255])
    );
    input.pointer_move(&scene, &layout, point);
    input.pointer_press();
    input.split_press(&scene, &layout);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: point.x + 45.0,
            y: point.y,
        },
    );
    let resize = input.split_drag(&scene, &layout).unwrap();
    assert!(ui.resize_split_at(&scene, &resize.path, &resize.weights));
    assert!(input.finish_split_resize());
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&scene, &layout);
    let frame = renderer.snapshot(&scene, 760, 420, 1.0, &input).unwrap();
    let item = layout.at_path(&work).unwrap();
    let handle = item.split.as_ref().unwrap().handles[0].bounds;
    assert!((handle.x + 5.0 - (point.x + 45.0)).abs() < 0.05);
    assert_eq!(
        frame.pixel(point.x as u32 + 20, point.y as u32),
        Some([0x22, 0x32, 0x49, 255])
    );
    let nested = item.children[2].split.as_ref().unwrap().handles[0].bounds;
    assert_eq!(
        frame.pixel(
            (nested.x + 30.0) as u32,
            (nested.y + nested.height * 0.5) as u32
        ),
        Some([0x82, 0xa3, 0xe4, 255])
    );
    let saved = ui.save_split_state("work").unwrap();
    let mut restored = SplitDemo::new();
    restored.set_saved_layout(saved.clone());
    assert!(restored.restore_split_state("work", &saved));
    let restored_frame = renderer
        .snapshot(
            &restored.render_shared(),
            760,
            420,
            1.0,
            &Interaction::default(),
        )
        .unwrap();
    assert_eq!(
        restored_frame
            .layout
            .at_path(&work)
            .unwrap()
            .split
            .as_ref()
            .unwrap()
            .handles[0]
            .bounds,
        handle,
    );
    assert_eq!(
        restored_frame.pixel(point.x as u32 + 20, point.y as u32),
        frame.pixel(point.x as u32 + 20, point.y as u32),
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        restored_frame
            .save_png(std::path::Path::new(&path).join("split-workspace.png"))
            .unwrap();
    }
}

#[test]
fn tree_view_renders_disclosures_and_indents_expanded_rows() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = TreeDemo::new();
    let viewport = Size::new(600.0, 370.0);
    let path = [0, 1];
    let mut input = Interaction::default();
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&scene, 600, 370, 1.0, &input).unwrap();
    for slot in [0, 1] {
        let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
        let row_path = [0, 1, slot];
        let bounds = layout.at_path(&row_path).unwrap().bounds;
        let geometry =
            xrack_layout::TreeRowGeometry::new(scene.at_path(&row_path).unwrap(), bounds).unwrap();
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: geometry.indicator.x + 10.0,
                y: geometry.indicator.y + 10.0,
            },
        );
        input.pointer_press();
        let target = input.pointer_release_target().unwrap();
        let action = input.tree_pointer_action(&scene, &layout, &target).unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
    }
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let tree = layout.at_path(&path).unwrap();
    assert_eq!(scene.at_path(&path).unwrap().children.len(), 5);
    for index in 0..2 {
        let left = tree.children[index].children[0].bounds.x;
        let next = tree.children[index + 1].children[0].bounds.x;
        assert_eq!(next - left, 18.0);
    }
    let frame = renderer.snapshot(&scene, 600, 370, 1.0, &input).unwrap();
    assert_ne!(frame.rgba, before.rgba);
    let root = [0, 1, 0];
    let geometry = xrack_layout::TreeRowGeometry::new(
        scene.at_path(&root).unwrap(),
        layout.at_path(&root).unwrap().bounds,
    )
    .unwrap();
    let center = (
        (geometry.indicator.x + 11.0) as u32,
        (geometry.indicator.y + 16.0) as u32,
    );
    assert_eq!(
        frame.pixel(center.0, center.1),
        Some([0xc0, 0xd1, 0xea, 255])
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("tree-directory.png"))
            .unwrap();
    }
    assert!(ui.control_at(&scene, &path, ControlAction::Select(1)));
    let leaf = scene
        .at_path(&path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .rows()[2];
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::Tree(TreeAction::Selection(TreeSelectionAction::Row {
            key: leaf.key,
            row: leaf.row,
            operation: RowSelection::Toggle,
        }))
    ));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let selected = renderer.snapshot(&scene, 600, 370, 1.0, &input).unwrap();
    let branch = layout.at_path(&[0, 1, 1]).unwrap().bounds;
    assert_eq!(
        selected.pixel((branch.x + 1.0) as u32, (branch.y + 6.0) as u32),
        Some([0x9a, 0xad, 0xff, 255])
    );
    let detail = layout.at_path(&[0, 1, 2, 0, 0, 1]).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: detail.x + 8.0,
            y: detail.y + 12.0,
        },
    );
    input.pointer_press();
    assert_eq!(input.pointer_release_target().unwrap().path, [0, 1, 2]);
    assert_eq!(input.focused.as_ref().unwrap().path, path);
    assert!(input.begin_table_edit(&scene, &layout));
    let original = renderer.snapshot(&scene, 600, 370, 1.0, &input).unwrap();
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("应用入口.rs"),
        EditSource::Atomic,
        std::time::Instant::now(),
    ));
    let draft = renderer.snapshot(&scene, 600, 370, 1.0, &input).unwrap();
    assert_ne!(draft.rgba, original.rgba);
    assert_eq!(
        ui.model_records().row(leaf.model_index).unwrap().label,
        "main.rs"
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        draft
            .save_png(std::path::Path::new(&path).join("tree-rename.png"))
            .unwrap();
    }
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(
        ui.model_records().row(leaf.model_index).unwrap().label,
        "应用入口.rs"
    );

    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let original = renderer.snapshot(&scene, 600, 370, 1.0, &input).unwrap();
    let active = [0, 1, 2, 0, 0, 2];
    let quota = [0, 1, 2, 0, 0, 3];
    let load = [0, 1, 2, 0, 0, 4];
    assert!(ui.control_at(&scene, &quota, ControlAction::Spin(SpinAction::Commit(17))));
    assert!(ui.adjust_range_at(&scene, &load, RangeAction::SetFraction(0.8)));
    assert!(ui.dispatch_at(&scene, &active, "clicked"));
    let record = ui.model_records().row(leaf.model_index).unwrap();
    assert_eq!(record.quota, 17);
    assert!((record.load - 0.8).abs() < 1e-9);
    assert!(!record.active);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let edited = renderer.snapshot(&scene, 600, 370, 1.0, &input).unwrap();
    for path in [active, quota, load] {
        let rect = layout.at_path(&path).unwrap().bounds;
        let changed = (rect.y as u32..(rect.y + rect.height) as u32).any(|y| {
            (rect.x as u32..(rect.x + rect.width) as u32)
                .any(|x| original.pixel(x, y) != edited.pixel(x, y))
        });
        assert!(
            changed,
            "expected the edited control to repaint at {path:?}"
        );
    }
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        edited
            .save_png(std::path::Path::new(&path).join("tree-editors.png"))
            .unwrap();
    }
}

#[test]
fn timer_tick_updates_the_progress_indicator_in_the_next_gpu_frame() {
    use std::time::{Duration, Instant};
    use xrack_runtime::TimerQueue;

    let mut renderer = test_renderer().unwrap();
    let ui = TimerDemo::new();
    let scene = ui.render_shared();
    let input = Interaction::default();
    let before = renderer.snapshot(&scene, 460, 240, 1.0, &input).unwrap();
    let mut queue = TimerQueue::default();
    let start = Instant::now();
    queue.sync(start, &scene.timers());
    assert!(
        queue
            .next_due(start + Duration::from_millis(250))
            .unwrap()
            .fire()
    );
    let after = renderer
        .snapshot(&ui.render_shared(), 460, 240, 1.0, &input)
        .unwrap();
    let bar = before.layout.at_path(&[0, 1]).unwrap().bounds;
    let x = (bar.x + bar.width * 0.875) as u32;
    let y = (bar.y + bar.height * 0.5) as u32;
    assert_ne!(before.pixel(x, y), after.pixel(x, y));
}

#[test]
fn table_cell_draft_draws_before_the_model_changes() {
    use std::time::Instant;

    let mut renderer = test_renderer().unwrap();
    let mut ui = TableDemo::new();
    ui.set_records(vec!["待编辑的名称".into(), "另一条记录".into()]);
    let mut input = Interaction::default();
    let (scene, layout) =
        renderer.prepare_scene(&ui, ui.render_shared(), Size::new(560.0, 370.0), &input);
    let path = [0, 2, 0, 0, 0];
    let cell = layout.at_path(&path).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: cell.x + 40.0,
            y: cell.y + 16.0,
        },
    );
    input.pointer_press();
    assert!(input.pointer_release_target().is_some());
    assert!(input.begin_table_edit(&scene, &layout));
    let before = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("新的名称"),
        EditSource::Atomic,
        Instant::now()
    ));
    assert_eq!(ui.model_records().row(0).as_deref(), Some("待编辑的名称"));
    let frame = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_ne!(frame.rgba, before.rgba);
    assert_eq!(
        input.editor_value(scene.at_path(&path).unwrap()),
        "新的名称"
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-edit.png"))
            .unwrap();
    }
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(ui.model_records().row(0).as_deref(), Some("新的名称"));
}

#[test]
fn record_table_renders_field_updates_and_draft_independently() {
    use xrack_runtime::FocusRequests;

    let mut renderer = test_renderer().unwrap();
    let mut ui = RecordTableDemo::new();
    ui.set_editing_tools(true);
    let model = ui.model_records();
    let viewport = Size::new(650.0, 330.0);
    let mut input = Interaction::default();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let owner = [0, 1, 0, 0, 1];
    let requests = FocusRequests::default();
    let _focus = requests.enter();
    ui.invoke_start_edit(0, 1);
    input.apply_focus_requests(&scene, &layout, requests.drain());
    assert!(input.table_cell_editing(&owner));
    let before = renderer.snapshot(&scene, 650, 330, 1.0, &input).unwrap();
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("基础设施组"),
        EditSource::Atomic,
        std::time::Instant::now()
    ));
    let mut row = model.row(0).unwrap();
    row.units = 17;
    assert!(model.set_row(0, row));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&scene, &layout);
    assert!(input.table_cell_editing(&owner));
    assert_eq!(
        scene.at_path(&[0, 1, 0, 0, 2]).unwrap().int("value"),
        Some(17)
    );
    assert_eq!(model.row(0).unwrap().owner, "Network team");
    let frame = renderer.snapshot(&scene, 650, 330, 1.0, &input).unwrap();
    assert_ne!(frame.rgba, before.rgba);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-record-edit.png"))
            .unwrap();
    }
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.row(0).unwrap().owner, "基础设施组");
    assert_eq!(model.row(0).unwrap().units, 17);
}

#[test]
fn record_table_renders_numeric_toggle_and_range_edits() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = RecordTableDemo::new();
    let viewport = Size::new(760.0, 330.0);
    let input = Interaction::default();
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&scene, 760, 330, 1.0, &input).unwrap();
    let units = [0, 1, 0, 0, 2];
    let available = [0, 1, 0, 0, 3];
    let load = [0, 1, 0, 0, 4];
    assert!(ui.control_at(&scene, &units, ControlAction::Spin(SpinAction::Commit(26))));
    assert!(ui.dispatch_at(&scene, &available, "clicked"));
    assert!(ui.adjust_range_at(&scene, &load, RangeAction::SetFraction(0.75)));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert_eq!(scene.at_path(&units).unwrap().int("value"), Some(26));
    assert!(!scene.at_path(&available).unwrap().boolean("checked", true));
    assert_eq!(scene.at_path(&load).unwrap().number("value"), Some(0.75));
    let frame = renderer.snapshot(&scene, 760, 330, 1.0, &input).unwrap();
    for path in [&units[..], &available[..], &load[..]] {
        let bounds = layout.at_path(path).unwrap().bounds;
        assert!(
            (bounds.x as u32..(bounds.x + bounds.width) as u32).any(|x| {
                (bounds.y as u32..(bounds.y + bounds.height) as u32)
                    .any(|y| frame.pixel(x, y) != before.pixel(x, y))
            })
        );
    }
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-record-editors.png"))
            .unwrap();
    }
}

#[test]
fn counter_click_updates_both_bindings_and_the_frame() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        Counter::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(320.0, 180.0),
    );
    assert_eq!(ui.node("label").text("text"), Some("Count: 0"));
    let before = renderer
        .snapshot(ui.scene(), 320, 180, 1.0, ui.input())
        .unwrap();
    ui.click("add");
    ui.click("add");
    assert_eq!(ui.node("label").text("text"), Some("Count: 2"));
    assert_eq!(ui.node("status").text("text"), Some("Double: 4"));
    assert_eq!(ui.focused(), Some("add"));
    let after = renderer
        .snapshot(ui.scene(), 320, 180, 1.0, ui.input())
        .unwrap();
    assert_ne!(before.rgba, after.rgba);
}

#[test]
fn multiline_editor_draws_selection_and_preedit_then_commits_text() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = NotesDemo::new();
    let note = format!("{}\n{}", ui.get_note(), "文档还有下一行。\n".repeat(18));
    ui.set_note(note.clone());
    let scene = ui.render_shared();
    let path = [0, 2];
    let node = scene.at_path(&path).unwrap();
    let viewport = Size::new(590.0, 376.0);
    let mut input = Interaction::default();
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    let bounds = layout.at_path(&path).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + 20.0,
            y: bounds.y + 14.0,
        },
    );
    input.pointer_press();
    input.sync_editor(&scene);
    let target = input.focused.clone().unwrap();
    assert_eq!(target.path, path);
    let area = renderer.text.text_area_layout(node, bounds, &note);
    let cached = renderer.text.text_area_layout(node, bounds, &note);
    assert!(std::sync::Arc::ptr_eq(&area.lines, &cached.lines));
    let advance = |text: &str| renderer.text.advance(text, font_size(node));
    assert!(area.max_scroll.y > 0.0);
    let hit = area.hit(
        &note,
        Point {
            x: area.area.x,
            y: area.area.y,
        },
        Point::default(),
        advance,
    );
    assert_eq!(hit.offset, 0);
    let editor = input.editor.as_mut().unwrap();
    editor.place_caret(&note, hit, false);
    area.move_caret(&note, editor, TextAreaMotion::Down, true, advance);
    area.move_caret(&note, editor, TextAreaMotion::Down, true, advance);
    assert!(editor.selection(&note).end > "Project notes\n".len());
    let selected = renderer.snapshot(&scene, 590, 376, 1.0, &input).unwrap();
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        selected
            .save_png(std::path::Path::new(&path).join("notes-demo.png"))
            .unwrap();
    }

    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("中文预编辑".into(), Some((6, 6)));
    let (composition_layout, caret) =
        renderer
            .text
            .text_area_caret(node, bounds, input.editor.as_ref());
    assert_eq!(caret.unwrap().y, 0.0);
    assert!(composition_layout.max_scroll.y > 0.0);
    let composing = renderer.snapshot(&scene, 590, 376, 1.0, &input).unwrap();
    assert_ne!(selected.rgba, composing.rgba);
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("中文预编辑".into(), Some((6, 12)));
    let marked = renderer.snapshot(&scene, 590, 376, 1.0, &input).unwrap();
    assert!(
        marked.rgba != composing.rgba,
        "the native marked selection must be visible"
    );
    assert_eq!(ui.get_note(), note);
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("已提交\r\n新一行"),
        EditSource::Atomic,
        std::time::Instant::now()
    ));
    let committed = ui.get_note();
    assert!(ui.get_note().starts_with("已提交\n新一行"));
    assert_eq!(ui.get_last_edit(), committed);
    assert_eq!(ui.get_edits(), 1);

    let edited = ui.render_shared();
    let edited_node = edited.at_path(&path).unwrap();
    let editor = input.editor.as_mut().unwrap();
    editor.place_caret(
        &committed,
        TextPosition {
            offset: committed.len(),
            trailing: false,
        },
        false,
    );
    let (editor_layout, caret) =
        renderer
            .text
            .text_area_caret(edited_node, bounds, input.editor.as_ref());
    let scroll = editor_layout.keep_visible(Point::default(), caret.unwrap());
    assert_eq!(scroll.y, editor_layout.max_scroll.y);
    input.set_text_scroll(&target, scroll);
    let scrolled = renderer.snapshot(&edited, 590, 376, 1.0, &input).unwrap();
    assert_ne!(selected.rgba, scrolled.rgba);
    assert!(input.replay_text_edit(&mut ui, &edited, false));
    assert_eq!(ui.get_note(), note);
    assert_eq!(ui.get_last_edit(), note);
    let undone = ui.render_shared();
    assert!(input.replay_text_edit(&mut ui, &undone, true));
    assert_eq!(ui.get_note(), committed);

    ui.set_wrap_mode(TextWrap::NoWrap);
    ui.set_locked(true);
    let locked = ui.render_shared();
    assert_eq!(locked.at_path(&path).unwrap().text_wrap(), TextWrap::NoWrap);
    assert!(!ui.edit_at(&locked, &path, "拒绝编辑".into()));
    assert!(!input.replay_text_edit(&mut ui, &locked, false));
    assert_eq!(ui.get_edits(), 3);
}

#[test]
fn stack_slide_rebases_on_the_presented_frame_and_preserves_keyboard_navigation() {
    use std::{
        cell::RefCell,
        rc::Rc,
        time::{Duration, Instant},
    };
    use xrack_layout::{ScrollGestureKind, StackTransitions};
    use xrack_runtime::StackNavigation;

    let mut renderer = test_renderer().unwrap();
    let mut ui = StackDemo::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let capture = calls.clone();
    ui.on_visit_route(move |route| {
        capture.borrow_mut().push(route.clone());
        route
    });
    let mut input = Interaction::default();
    let mut slides = StackTransitions::default();
    let stack = [0, 2];
    let overview = ui.render_shared();
    assert_eq!(
        overview.at_path(&stack).unwrap().int("transition-duration"),
        Some(220)
    );
    let layout = renderer.layout_with_input(&overview, Size::new(590.0, 324.0), &input);
    let bounds = layout.at_path(&stack).unwrap().bounds;
    let button = layout.at_path(&[0, 2, 0, 0, 1]).unwrap().bounds;
    let point = Point {
        x: button.x + 10.0,
        y: button.y + 10.0,
    };
    input.pointer_move(&overview, &layout, point);
    input.pointer_press();
    assert_eq!(input.pointer_release(), Some("overview-next"));

    let start = Instant::now();
    assert!(ui.navigate_stack("navigation", StackNavigation::Push("details")));
    let details = ui.render_shared();
    let detail_layout = renderer.layout_with_input(&details, Size::new(590.0, 324.0), &input);
    slides.update((&overview, &layout), (&details, &detail_layout), start);
    assert!(input.sync_stack_transitions(&slides));
    input.reconcile(&details, &detail_layout);
    assert!(input.pointer_on_stack_slide());
    let detail_focus = input.focused.clone().unwrap();
    assert!(detail_focus.path.starts_with(&[0, 2, 1]));
    input.pointer_press();
    assert!(input.pointer_release().is_none());
    assert_eq!(input.focused.as_ref(), Some(&detail_focus));
    assert!(!input.begin_scroll_gesture(
        &details,
        &detail_layout,
        point,
        start,
        ScrollGestureKind::Touch
    ));

    let middle = start + Duration::from_millis(45);
    slides.advance(middle);
    let outgoing = [0x26, 0x37, 0x50, 255];
    let incoming = [0x25, 0x3f, 0x51, 255];
    let before = renderer
        .snapshot_with_transitions(&details, 1180, 648, 2.0, &input, &slides)
        .unwrap();
    let y = ((bounds.y + bounds.height - 20.0) * 2.0) as u32;
    let left = ((bounds.x + bounds.width * 0.2) * 2.0) as u32;
    let right = ((bounds.x + bounds.width * 0.8) * 2.0) as u32;
    assert_eq!(before.pixel(left, y), Some(outgoing));
    assert_eq!(before.pixel(right, y), Some(incoming));
    assert_eq!(&*calls.borrow(), &["overview", "details"]);
    assert_eq!(renderer.stack_layer_stats().rasterized, 1);
    let repeated = renderer
        .snapshot_with_transitions(&details, 1180, 648, 2.0, &input, &slides)
        .unwrap();
    assert_eq!(before.pixel(left, y), repeated.pixel(left, y));
    assert_eq!(renderer.stack_layer_stats().rasterized, 1);
    assert_eq!(renderer.stack_layer_stats().reused, 1);

    let back = input.stack_back(&details, &detail_layout).unwrap();
    assert!(ui.control_at(&details, &back.path, back.action));
    let restored = ui.render_shared();
    let restored_layout = renderer.layout_with_input(&restored, Size::new(590.0, 324.0), &input);
    slides.update(
        (&details, &detail_layout),
        (&restored, &restored_layout),
        middle,
    );
    assert_eq!(slides.at(&stack).unwrap().incoming_offset(), -1.0);
    input.reconcile(&restored, &restored_layout);
    assert_eq!(
        input.focused.as_ref().and_then(|target| target.id),
        Some("overview-next")
    );
    let rebased = renderer
        .snapshot_with_transitions(&restored, 1180, 648, 2.0, &input, &slides)
        .unwrap();
    for x in ((bounds.x * 2.0) as u32)..(((bounds.x + bounds.width) * 2.0) as u32) {
        assert_eq!(before.pixel(x, y), rebased.pixel(x, y), "x={x}");
    }
    let outside = (bounds.x * 2.0) as u32 - 2;
    let settled = renderer
        .snapshot(&restored, 1180, 648, 2.0, &input)
        .unwrap();
    assert_eq!(before.pixel(outside, y), settled.pixel(outside, y));
    assert_eq!(rebased.pixel(outside, y), settled.pixel(outside, y));

    slides.advance(middle + Duration::from_millis(220));
    assert!(!slides.is_active());
    assert!(input.sync_stack_transitions(&slides));
    input.reconcile(&restored, &restored_layout);
    assert!(!input.pointer_on_stack_slide());
    input.pointer_press();
    assert_eq!(input.pointer_release(), Some("overview-next"));
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn compute_lane_outlives_the_render_device() -> Result<(), Box<dyn std::error::Error>> {
    // Do not retain a separate instance. On DX12 that would mask a backend
    // unload while the last native compute queue is still being released.
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let (gpu, lane) = pollster::block_on(RenderDevice::request_with_compute(instance, None))?;
    let backend = gpu.adapter_info().backend;
    drop(gpu);
    let (device, queue) = lane.gpu();
    assert_eq!(device.adapter_info().backend, backend);
    let index = queue.submit([]);
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(std::time::Duration::from_secs(30)),
    })?;
    drop(lane);
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn renderers_share_live_pipelines_only_within_one_device() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_runtime::{Color, Length, Node};

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let gpu = pollster::block_on(RenderDevice::request(instance.clone(), None))?;
    let pipelines = || {
        instance
            .generate_report()
            .map(|report| report.hub.render_pipelines.num_kept_from_user)
            .ok_or("missing GPU resource report")
    };
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xffff_ffff));
    let mut shape = Node::new("Path", None);
    shape.write_input("commands", "M1 1 H22 V10 H10 V22 H1 Z".to_owned());
    shape.write_input("width", Length(48.0));
    shape.write_input("height", Length(48.0));
    shape.write_input("viewbox-width", 24.0_f64);
    shape.write_input("viewbox-height", 24.0_f64);
    shape.write_input("fill", Color(0x3856_8aff));
    shape.write_input("stroke", Color(0x2020_20ff));
    shape.write_input("stroke-width", Length(1.0));
    scene.push_child(shape);
    let mut label = Node::new("Label", None);
    for (name, value) in [
        ("x", 4.0),
        ("y", 46.0),
        ("width", 50.0),
        ("height", 16.0),
        ("font-size", 11.0),
    ] {
        label.write_input(name, Length(value));
    }
    label.write_input("text", "GPU".to_owned());
    scene.push_child(label);

    let mut first = Renderer::with_device(gpu.clone())?;
    let expected = first.snapshot(&scene, 64, 64, 1.0, &input)?;
    assert_eq!(expected.pixel(8, 8), Some([0x38, 0x56, 0x8a, 0xff]));
    let label_start = 48 * 64 * 4;
    assert!(
        expected.rgba[label_start..]
            .chunks_exact(4)
            .any(|pixel| pixel != [255; 4])
    );
    let first_pipelines = pipelines()?;
    assert!(first_pipelines > 0);

    let mut second = Renderer::with_device(gpu)?;
    scene.children_mut()[0].write_input("fill", Color(0x347c_51ff));
    let recolored = second.snapshot(&scene, 64, 64, 1.0, &input)?;
    assert_eq!(recolored.pixel(8, 8), Some([0x34, 0x7c, 0x51, 0xff]));
    assert_eq!(recolored.rgba[label_start..], expected.rgba[label_start..]);
    let shared_pipelines = pipelines()?;
    assert_eq!(shared_pipelines, first_pipelines);
    drop(first);
    let remaining_pipelines = pipelines()?;
    assert_eq!(remaining_pipelines, shared_pipelines);

    let separate = pollster::block_on(RenderDevice::request(instance.clone(), None))?;
    let mut separate = Renderer::with_device(separate)?;
    let reference = separate.snapshot(&scene, 64, 64, 1.0, &input)?;
    assert_same_pixels(&recolored, &reference);
    assert!(pipelines()? > remaining_pipelines);
    drop(separate);
    // Separate wgpu instances may assign the same IDs to unrelated devices.
    let independent =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let gpu = pollster::block_on(RenderDevice::request(independent, None))?;
    let mut separate = Renderer::with_device(gpu)?;
    let reference = separate.snapshot(&scene, 64, 64, 1.0, &input)?;
    assert_same_pixels(&recolored, &reference);
    assert_eq!(pipelines()?, remaining_pipelines);
    drop(separate);
    drop(second);
    assert_eq!(pipelines()?, 0);
    Ok(())
}

#[test]
fn rounded_atlas_reuses_fractional_tiles_across_frames() -> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::RectangleAnimation;
    use xrack_runtime::{Component, Length};

    let gpu = test_device()?;
    let mut retained = Renderer::with_device(gpu.clone())?;
    let mut reset = Renderer::with_device(gpu)?;
    reset.set_fractional_rounded_tile_retention_enabled(false);
    let mut aot = RectangleAnimation::new();
    aot.set_rounded(true);
    aot.set_group_opacity(0.64);
    let input = Interaction::default();
    for phase in [0, 0].into_iter().chain(1..16).chain([12, 15, 15]) {
        aot.set_round_offset(Length(f64::from(2 * phase + 1) / 64.0));
        let scene = aot.render_shared();
        let actual = retained.snapshot(&scene, 192, 144, 2.0, &input)?;
        let expected = reset.snapshot(&scene, 192, 144, 2.0, &input)?;
        assert_eq!(
            (actual.width, actual.height),
            (expected.width, expected.height)
        );
        assert_composite(
            software_vulkan(&retained),
            &actual.rgba,
            &expected.rgba,
            0,
            format_args!("rounded tile phase {phase}"),
        );
    }
    assert!(reset.rounded_tile_rasterizations() > 0);
    assert_eq!(retained.rounded_tile_rasterizations(), 0);
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn label_bands_with_hard_pixel_coverage_share_a_draw() {
    use xrack_runtime::{Color, Length, Node, TextHorizontalAlignment};

    let mut renderer = pollster::block_on(Renderer::with_text(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        xrack_renderer_wgpu::TextSystem::bundled_only(),
    ))
    .unwrap();
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    scene.write_input("default-font-family", "XRack Demo".to_owned());
    // At scale 2 the third row still needs the half-covered pixel. The
    // integer and quarter-pixel edges can use the same cropped mask batch.
    for y in [4.0, 16.125, 28.25, 40.375] {
        for column in 0..12 {
            let mut label = Node::new("Label", None);
            for (name, value) in [
                ("x", 4.0 + f64::from(column) * 24.0),
                ("y", y),
                ("width", 20.0),
                ("height", 5.5),
                ("font-size", 10.0),
            ] {
                label.write_input(name, Length(value));
            }
            label.write_input("text", "W".to_owned());
            label.write_input("color", Color(0x70db57cc));
            label.write_input("horizontal-alignment", TextHorizontalAlignment::Center);
            scene.push_child(label);
        }
    }
    for _ in 0..2 {
        renderer.snapshot(&scene, 600, 104, 2.0, &input).unwrap();
    }
    let before = renderer.display_batch_stats();
    let batched = renderer.snapshot(&scene, 600, 104, 2.0, &input).unwrap();
    let after = renderer.display_batch_stats();
    assert_eq!(after.glyph_batches - before.glyph_batches, 2);
    assert_eq!(after.clipped_text_runs - before.clipped_text_runs, 48);
    renderer.set_display_batching_enabled(false);
    let direct = renderer.snapshot(&scene, 600, 104, 2.0, &input).unwrap();
    assert_same_pixels(&batched, &direct);
}

#[test]
fn full_image_atlas_recycles_retired_tiles_without_overwriting_current_draws() {
    check_image_atlas_recycling([0.0, 0.0]);
    check_image_atlas_recycling([0.768, 0.734]);
}

#[test]
fn shadowed_groups_reuse_filtered_pixels_and_track_visible_changes()
-> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::LayerMotion;
    use xrack_runtime::{Color, Component, Length};

    let gpu = test_device()?;
    let mut compiled_renderer = Renderer::with_device(gpu.clone())?;
    let mut interpreter_renderer = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_layer_budget(0);
    let input = Interaction::default();
    let mut compiled = LayerMotion::new();
    compiled.set_shadowed(true);
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let interpreter = program.create("LayerMotion")?;
    interpreter.set("shadowed", true.into())?;

    for (x, width, fade, tint, edited, rasterized, reused, masks) in [
        (22.0, 49.0, 1.0, 0x1017_2666, false, 1, 0, 1),
        (23.0, 49.0, 0.61, 0x1017_2666, false, 0, 1, 1),
        (26.0, 49.0, 1.0, 0x1017_2666, false, 0, 1, 1),
        (26.0, 49.0, 0.77, 0x7f70_2e66, false, 0, 0, 1),
        (24.0, 49.0, 0.78, 0x7f70_2e66, false, 1, 0, 1),
        (-3.0, 49.0, 0.71, 0x7f70_2e66, false, 1, 0, 1),
        (22.0, 49.0, 0.64, 0x7f70_2e66, true, 0, 0, 1),
        (24.0, 49.0, 0.72, 0x7f70_2e66, false, 0, 0, 1),
        (25.25, 49.0, 0.72, 0x7f70_2e66, true, 0, 0, 1),
        (26.173, 49.0, 0.72, 0x7f70_2e66, true, 0, 0, 1),
        (23.0, 49.0, 0.88, 0x7f70_2e66, true, 1, 0, 1),
        (24.0, 53.0, 0.88, 0x7f70_2e66, true, 0, 0, 2),
        (26.0, 53.0, 0.72, 0x7f70_2e66, true, 1, 0, 2),
    ] {
        compiled.set_offset(Length(x));
        compiled.set_card_width(Length(width));
        compiled.set_fade(fade);
        compiled.set_edited(edited);
        compiled.set_shadow_tint(Color(tint));
        interpreter.set("offset", Length(x).into())?;
        interpreter.set("card-width", Length(width).into())?;
        interpreter.set("fade", fade.into())?;
        interpreter.set("edited", edited.into())?;
        interpreter.set("shadow-tint", Color(tint).into())?;
        let scene = compiled.render_shared();
        let (pixel_width, pixel_height) = (248, 192);
        let before = compiled_renderer.opacity_layer_stats();
        let actual = compiled_renderer.snapshot(&scene, pixel_width, pixel_height, 2.0, &input)?;
        let after = compiled_renderer.opacity_layer_stats();
        assert_eq!(after.rasterized - before.rasterized, rasterized, "x={x}");
        assert_eq!(after.reused - before.reused, reused, "x={x}");
        assert_eq!(
            compiled_renderer.shadow_mask_stats().rasterized,
            masks,
            "x={x}"
        );
        let interpreted = interpreter_renderer.snapshot(
            &interpreter.render(),
            pixel_width,
            pixel_height,
            2.0,
            &input,
        )?;
        assert_same_pixels(&actual, &interpreted);

        let expected = direct.snapshot(&scene, pixel_width, pixel_height, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        for (index, (a, b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                a.abs_diff(*b) <= 2,
                "x={x} pixel ({}, {}) channel {}: {a} vs {b}",
                (index / 4) % pixel_width as usize,
                (index / 4) / pixel_width as usize,
                index % 4,
            );
        }
    }
    Ok(())
}

#[test]
fn navigation_stack_renders_only_the_top_and_rejects_a_stale_back_action() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::StackNavigation;

    let mut renderer = test_renderer().unwrap();
    let mut ui = StackDemo::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let capture = calls.clone();
    ui.on_visit_route(move |route| {
        capture.borrow_mut().push(route.clone());
        format!("Current page · {route}")
    });
    let initial = ui.render_shared();
    let input = Interaction::default();
    let initial_frame = renderer.snapshot(&initial, 590, 324, 1.0, &input).unwrap();
    assert_eq!(&*calls.borrow(), &["overview"]);
    let bad = ["overview", "details", "missing"].map(str::to_owned);
    assert!(!ui.navigate_stack("navigation", StackNavigation::ResetTo(&bad)));
    assert!(Rc::ptr_eq(&initial, &ui.render_shared()));
    let path_to_review = ["overview", "details", "review"].map(str::to_owned);
    assert!(ui.navigate_stack("navigation", StackNavigation::ResetTo(&path_to_review)));
    assert_eq!(ui.get_navigations(), 1);
    let scene = ui.render_shared();
    let path = [0, 2];
    let snapshot = scene
        .at_path(&path)
        .unwrap()
        .stack_view()
        .snapshot
        .as_ref()
        .unwrap();
    assert_eq!(snapshot.routes(), ["overview", "details", "review"]);
    assert_eq!(&*calls.borrow(), &["overview", "review"]);
    let stale = ControlAction::StackBack {
        revision: snapshot.revision(),
    };
    assert!(ui.dispatch_at(&scene, &[0, 2, 2, 0, 1], "clicked"));
    assert!(!ui.control_at(&scene, &path, stale));
    assert_eq!(ui.get_navigations(), 2);

    let summary = ui.render_shared();
    let stack = ui.stack_snapshot("navigation").unwrap();
    assert_eq!(stack.routes(), ["overview", "details", "summary"]);
    assert_eq!(&*calls.borrow(), &["overview", "review", "summary"]);
    let frame = renderer.snapshot(&summary, 590, 324, 1.0, &input).unwrap();
    assert_ne!(initial_frame.rgba, frame.rgba);
    let bounds = frame.layout.at_path(&path).unwrap().bounds;
    assert_eq!(
        frame.pixel(
            (bounds.x + 12.0) as u32,
            (bounds.y + bounds.height - 12.0) as u32
        ),
        Some([0x2b, 0x48, 0x55, 255])
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("stack-view.png"))
            .unwrap();
    }
    assert!(ui.control_at(
        &summary,
        &path,
        ControlAction::StackBack {
            revision: stack.revision()
        }
    ));
    let details = ui.render_shared();
    assert_eq!(
        details
            .at_path(&path)
            .unwrap()
            .stack_view()
            .snapshot
            .as_ref()
            .unwrap()
            .current(),
        Some("details")
    );
    assert_eq!(calls.borrow().last().map(String::as_str), Some("details"));
    assert!(!ui.navigate_stack("navigation", StackNavigation::PopTo("review")));
    assert!(ui.navigate_stack("navigation", StackNavigation::Reset("overview")));
    assert_eq!(
        ui.stack_snapshot("navigation").unwrap().routes(),
        ["overview"]
    );
}

#[test]
fn wheel_adjustment_moves_the_numeric_thumb_in_the_rendered_frame() {
    use controls_ui::WheelControlsDemo;
    use xrack_layout::WheelAdjustment;
    use xrack_runtime::{Length, WheelEvent};

    let mut renderer = test_renderer().unwrap();
    let mut ui = WheelControlsDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(460.0, 310.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let bounds = layout.at_path(&[1, 0, 1]).unwrap().bounds;
    let geometry = SliderGeometry::new(bounds, Orientation::Horizontal);
    let old = geometry.position(0.8);
    let next = geometry.position(1.0);
    input.pointer_move(&scene, &layout, old);
    let before = renderer.snapshot(&scene, 460, 310, 1.0, &input).unwrap();
    let Some(WheelAdjustment::Range(change)) = input.wheel_adjustment(
        &scene,
        &layout,
        WheelEvent {
            delta_y: Length(-28.0),
            is_line: true,
            lines_y: -1.0,
            ..Default::default()
        },
        std::time::Instant::now(),
    ) else {
        panic!("wheel must reach the slider");
    };
    assert!(ui.adjust_range_at(&scene, &change.path, change.action));
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let after = renderer.snapshot(&scene, 460, 310, 1.0, &input).unwrap();
    let old = (old.x as u32, old.y as u32);
    let next = (next.x as u32, next.y as u32);
    assert_eq!(before.pixel(old.0, old.1), after.pixel(next.0, next.1));
    assert_ne!(before.pixel(next.0, next.1), after.pixel(next.0, next.1));
    assert_ne!(before.pixel(old.0, old.1), after.pixel(old.0, old.1));
}

#[test]
fn range_controls_share_pointer_keyboard_and_rendering() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = ControlsDemo::new();
    let mut input = Interaction::default();
    let scene = ui.render();
    let before = renderer.snapshot(&scene, 540, 376, 1.0, &input).unwrap();
    let horizontal = [2, 1];
    let vertical = [3, 1];
    assert_eq!(before.pixel(70, 248), Some([0x53, 0x6d, 0xfe, 255]));
    assert_eq!(before.pixel(220, 248), Some([0x35, 0x41, 0x5b, 255]));
    assert!(!renderer.needs_redraw());

    let apply = |ui: &mut ControlsDemo, event: RangeInput| {
        ui.adjust_range_at(&ui.render(), &event.path, event.action)
    };
    let bounds = before.layout.at_path(&horizontal).unwrap().bounds;
    let thumb = SliderGeometry::new(bounds, Orientation::Horizontal).position(0.25);
    input.pointer_move(
        &scene,
        &before.layout,
        Point {
            x: thumb.x + 4.0,
            y: thumb.y,
        },
    );
    input.pointer_press();
    assert!(input.slider_press(&scene, &before.layout).is_none());
    assert!(!apply(
        &mut ui,
        input.slider_drag(&scene, &before.layout).unwrap()
    ));
    input.pointer_move(
        &scene,
        &before.layout,
        Point {
            x: bounds.x + bounds.width + 10.0,
            y: thumb.y,
        },
    );
    assert!(input.hovered.is_none());
    assert!(apply(
        &mut ui,
        input.slider_drag(&scene, &before.layout).unwrap()
    ));
    assert_eq!(ui.get_volume(), 100.0);
    assert_eq!(ui.get_changes(), 1);
    assert_eq!(ui.get_releases(), 0);
    let released = input.slider_release(&ui.render(), &before.layout).unwrap();
    assert!(apply(&mut ui, released));
    assert_eq!(ui.get_releases(), 1);
    assert_eq!(ui.get_last_release(), 100.0);

    for _ in 0..2 {
        let key = input
            .slider_key(&ui.render(), &before.layout, SliderKey::Left, true)
            .unwrap();
        assert!(apply(&mut ui, key));
    }
    assert_eq!(ui.get_volume(), 90.0);
    assert_eq!(ui.get_changes(), 3);
    let released = input
        .slider_key(&ui.render(), &before.layout, SliderKey::Left, false)
        .unwrap();
    assert!(apply(&mut ui, released));
    assert!(
        input
            .slider_key(&ui.render(), &before.layout, SliderKey::Left, false)
            .is_none()
    );
    assert_eq!(ui.get_releases(), 2);
    assert_eq!(ui.get_last_release(), 90.0);

    let bounds = before.layout.at_path(&vertical).unwrap().bounds;
    let top = SliderGeometry::new(bounds, Orientation::Vertical).position(1.0);
    input.pointer_move(&ui.render(), &before.layout, top);
    input.pointer_press();
    let press = input.slider_press(&ui.render(), &before.layout).unwrap();
    assert!(apply(&mut ui, press));
    assert_eq!(ui.get_level(), 100.0);
    assert!(
        input
            .slider_key(&ui.render(), &before.layout, SliderKey::Left, true)
            .is_none()
    );
    input.slider_release(&ui.render(), &before.layout).unwrap();
    assert!(ui.dispatch_at(&ui.render(), &[2, 2], "clicked"));
    assert!(ui.get_muted());
    assert!(!ui.adjust_range_at(&ui.render(), &horizontal, RangeAction::Minimum));

    assert!(ui.dispatch_at(&ui.render(), &[2, 5], "clicked"));
    renderer
        .snapshot(&ui.render(), 540, 376, 1.0, &input)
        .unwrap();
    assert!(renderer.needs_redraw());
    ui.set_busy(false);
    renderer
        .snapshot(&ui.render(), 540, 376, 1.0, &input)
        .unwrap();
    assert!(!renderer.needs_redraw());
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        before
            .save_png(std::path::Path::new(&path).join("controls-demo.png"))
            .unwrap();
    }
}

#[test]
fn real_gpu_rendering_unicode_clicks_dpi_and_clipping() {
    let mut renderer = test_renderer().expect("GPU test requires an adapter and installed fonts");
    eprintln!("GPU adapter: {:?}", renderer.adapter.get_info());
    let shaped = renderer.text.shape("XRack 中文计数", 20.0).unwrap();
    assert!(!shaped.glyphs.is_empty());
    assert!(
        shaped.glyphs.iter().all(|g| g.glyph_id != 0),
        "font fallback must provide real glyphs, not tofu boxes"
    );
    let mut ui = Counter::new();
    let scene = ui.render();
    let mut input = Interaction::default();
    let before = renderer.snapshot(&scene, 320, 180, 1.0, &input).unwrap();
    assert_eq!(before.pixel(1, 1), Some([0x18, 0x20, 0x2b, 255]));
    let button = &before.layout.children[0].children[2];
    assert!(button.bounds.height >= 40.0);
    let p = Point {
        x: button.bounds.x + 12.0,
        y: button.bounds.y + button.bounds.height * 0.5,
    };
    assert_eq!(
        before.pixel(p.x as u32, p.y as u32),
        Some([0x53, 0x6d, 0xfe, 255])
    );
    input.pointer_move(&scene, &before.layout, p);
    input.pointer_press();
    assert!(ui.dispatch(input.pointer_release().unwrap(), "clicked"));
    assert_eq!(ui.get_count(), 1);
    assert_eq!(ui.get_doubled(), 2);
    let after = renderer
        .snapshot(&ui.render(), 320, 180, 1.0, &input)
        .unwrap();
    assert_ne!(
        before.rgba, after.rgba,
        "the generated binding must change actual pixels"
    );
    let hidpi = renderer
        .snapshot(&ui.render(), 640, 360, 2.0, &input)
        .unwrap();
    assert_eq!(hidpi.layout.bounds, after.layout.bounds);
    assert_eq!(
        hidpi.layout.children[0].children[2].bounds,
        after.layout.children[0].children[2].bounds
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        before
            .save_png(std::path::Path::new(&path).join("counter-before.png"))
            .unwrap();
        after
            .save_png(std::path::Path::new(&path).join("counter-after.png"))
            .unwrap();
        hidpi
            .save_png(std::path::Path::new(&path).join("counter-hidpi.png"))
            .unwrap();
    }
    let mut root = Node::new("Window", Some("root"));
    let mut panel = Node::new("Rectangle", Some("clip"));
    panel.write_input("width", Length(30.0));
    panel.write_input("height", Length(20.0));
    let mut child = Node::new("Rectangle", Some("overflow"));
    for (key, n) in [("x", 20.0), ("width", 30.0), ("height", 20.0)] {
        child.write_input(key, Length(n));
    }
    child.write_input("background", Color(0x00ff00ff));
    panel.push_child(child);
    root.push_child(panel);
    let clipped = renderer
        .snapshot(&root, 128, 64, 1.0, &Interaction::default())
        .unwrap();
    assert_eq!(clipped.pixel(25, 10), Some([0, 255, 0, 255]));
    assert_eq!(clipped.pixel(35, 10), Some([0x18, 0x20, 0x2b, 255]));
    assert!(renderer.snapshot(&root, 0, 1, 1.0, &input).is_err());
    assert!(renderer.snapshot(&root, 10, 10, f32::NAN, &input).is_err());
}

#[test]
fn interpreted_and_compiled_gif_paint_the_same_frames_and_completion() {
    use media_ui::AnimatedImageDemo;
    use std::time::{Duration, Instant};
    use xrack_runtime::{Component, ImagePlaybackQueue};

    let mut renderer = test_renderer().unwrap();
    let interpreted = interpret_example("examples/media/media.xr")
        .create("AnimatedImageDemo")
        .unwrap();
    let mut generated = AnimatedImageDemo::new();
    interpreted.set("passes", 1_i64.into()).unwrap();
    generated.set_passes(1);
    let mut actual_clock = ImagePlaybackQueue::default();
    let mut expected_clock = ImagePlaybackQueue::default();
    let start = Instant::now();
    let input = Interaction::default();
    let sample = |clock: &mut ImagePlaybackQueue, scene: &xrack_runtime::Node, now| {
        let image = scene.find("pulse").unwrap();
        clock.sync(
            now,
            [(&image.image_playback().unwrap(), image.is_visible())],
        );
        clock.advance(now);
        clock.next_finished().is_some_and(|event| event.finish())
    };
    let mut previous_color = None;
    for (elapsed, completed) in [(0, false), (80, false), (200, false), (400, true)] {
        let now = start + Duration::from_millis(elapsed);
        assert_eq!(
            sample(&mut actual_clock, &interpreted.try_render().unwrap(), now),
            completed
        );
        assert_eq!(
            sample(&mut expected_clock, &generated.render_shared(), now),
            completed
        );
        assert_eq!(actual_clock.deadline(), expected_clock.deadline());
        let actual = renderer
            .snapshot(&interpreted.try_render().unwrap(), 460, 258, 1.0, &input)
            .unwrap();
        let expected = renderer
            .snapshot(&generated.render_shared(), 460, 258, 1.0, &input)
            .unwrap();
        assert_same_pixels(&actual, &expected);
        let color = actual.pixel(60, 80).unwrap();
        if elapsed < 400 {
            assert_ne!(Some(color), previous_color);
        }
        previous_color = Some(color);
    }
    assert_eq!(generated.get_completions(), 1);
    assert_eq!(interpreted.get("completions"), Ok(1_i64.into()));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn sprite_atlas_clips_before_layout_fit_and_isolates_gpu_sampling() {
    use media_ui::{NineSliceDemo, SpriteAtlasDemo};
    use xrack_runtime::{ImageFit, ImageRendering, ImageTileMode};

    let mut renderer = test_renderer().unwrap();
    let mut ui = SpriteAtlasDemo::new();
    let input = Interaction::default();
    let capture = |renderer: &mut Renderer, ui: &SpriteAtlasDemo| {
        renderer
            .snapshot(&ui.render_shared(), 460, 282, 1.0, &input)
            .unwrap()
    };
    let coral = Some([252, 136, 109, 255]);
    let gold = Some([255, 209, 119, 255]);
    let blue = Some([81, 108, 254, 255]);
    let teal = Some([57, 214, 188, 255]);
    let panel = Some([0x26, 0x36, 0x53, 255]);

    assert_eq!((ui.get_atlas_width(), ui.get_atlas_height()), (8, 8));
    let nearest = capture(&mut renderer, &ui);
    assert_eq!(nearest.layout.at_path(&[3]).unwrap().bounds.height, 48.0);
    assert_eq!(nearest.pixel(260, 90), panel, "right-aligned contain");
    assert_eq!(nearest.pixel(334, 90), coral);
    assert_eq!(nearest.pixel(399, 90), gold);

    ui.set_sampling(ImageRendering::Smooth);
    let smooth = capture(&mut renderer, &ui);
    assert_ne!(smooth.pixel(334, 90), coral);
    assert_eq!(
        smooth.pixel(399, 90),
        gold,
        "the next atlas cell cannot bleed through"
    );
    ui.set_column(1);
    let second = capture(&mut renderer, &ui);
    assert_eq!(second.pixel(280, 90), blue);
    assert_eq!(second.pixel(399, 90), teal);

    ui.set_cell_height(2);
    let shallow = capture(&mut renderer, &ui);
    assert_eq!(shallow.layout.at_path(&[3]).unwrap().bounds.height, 24.0);
    assert_eq!(shallow.pixel(260, 90), panel, "bottom-aligned contain");
    assert_eq!(shallow.pixel(260, 140), blue);
    ui.set_sampling(ImageRendering::Pixelated);
    ui.set_fit_mode(ImageFit::Cover);
    let cover = capture(&mut renderer, &ui);
    assert_eq!(cover.pixel(255, 70), blue);
    assert_eq!(cover.pixel(395, 70), teal);
    ui.set_fit_mode(ImageFit::Contain);

    ui.set_column(-1);
    let empty = capture(&mut renderer, &ui);
    assert_eq!(empty.layout.at_path(&[3]).unwrap().bounds.height, 0.0);
    assert_eq!(empty.pixel(260, 140), panel);

    ui.set_column(0);
    ui.set_cell_height(4);
    ui.set_sampling(ImageRendering::Pixelated);
    ui.set_tile_mode(ImageTileMode::Repeat);
    let repeat = capture(&mut renderer, &ui);
    assert_eq!(repeat.pixel(251, 90), coral);
    assert_eq!(repeat.pixel(253, 90), gold);
    assert_eq!(repeat.pixel(399, 90), coral);
    ui.set_tile_mode(ImageTileMode::Round);
    assert_eq!(capture(&mut renderer, &ui).pixel(399, 90), gold);

    let border = NineSliceDemo::new();
    let scene = border.render_shared();
    ui.set_tile_mode(ImageTileMode::Stretch);
    ui.set_sampling(ImageRendering::Smooth);
    ui.set_atlas(scene.children[2].image("source").unwrap());
    ui.set_column(4);
    let svg = capture(&mut renderer, &ui);
    assert_eq!(svg.pixel(290, 90), Some([0x6b, 0x3d, 0x92, 255]));
    assert_eq!(svg.pixel(390, 90), Some([0xd4, 0x4b, 0x76, 255]));

    ui.set_atlas(border.get_frame());
    ui.set_column(0);
    let sliced_corner = capture(&mut renderer, &ui);
    assert_eq!(sliced_corner.pixel(260, 140), gold);
    assert_eq!(sliced_corner.pixel(390, 140), gold);
}

#[test]
fn table_cell_positioning_draws_the_last_virtual_row_beside_a_frozen_column() {
    use xrack_layout::ViewportObservers;
    use xrack_runtime::{
        Component, Length, ScrollAlignment, ScrollRequests, SelectionTarget, Time,
    };
    let mut renderer = test_renderer().unwrap();
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        (0..50_000)
            .map(|index| InventoryRow {
                name: format!("Device {index:05}"),
                units: index,
                available: true,
                refreshed: Time {
                    hour: 9,
                    ..Time::default()
                },
            })
            .collect(),
    );
    ui.set_position_tools(true);
    ui.set_target_row(49_999);
    ui.set_window_width(Length(500.0));
    ui.set_pinned(1);
    ui.set_row_header_size(Length(56.0));
    ui.set_target(SelectionTarget::Cells);
    let viewport = Size::new(500.0, 380.0);
    let mut input = Interaction::default();
    let requests = ScrollRequests::default();
    let _scroll = requests.enter();
    let (before, before_layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before_frame = renderer.snapshot(&before, 500, 380, 1.0, &input).unwrap();
    // A request made before the next frame is resolved using that frame's geometry.
    ui.invoke_position_cell(49_999, 3, ScrollAlignment::End, ScrollAlignment::End);
    assert!(input.apply_scroll_requests(&before, &before_layout, requests.drain()));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    ViewportObservers::default().sync(&scene, &layout);
    // Publish the measured offsets before rebuilding labels that bind to them.
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let table = scene.at_path(&[0, 1]).unwrap();
    let metrics = table.list_view().metrics.unwrap();
    assert!(metrics.first_row > 49_980 && table.children.len() < 12);
    assert_eq!(metrics.first_row + table.children.len(), 50_000);
    let geometry = layout.at_path(&[0, 1]).unwrap().table.as_ref().unwrap();
    assert_eq!(geometry.columns[0].x, geometry.body.x);
    let scrolling = geometry.scrollable_body();
    assert!(geometry.columns[3].x >= scrolling.x);
    assert!(
        (geometry.columns[3].x + geometry.columns[3].width - scrolling.x - scrolling.width).abs()
            < 0.01
    );
    assert_eq!(ui.get_current(), -1);
    assert_eq!(ui.get_selected_items(), 0);
    assert!(ui.get_table_y().0 < -1_599_000.0);
    let frame = renderer.snapshot(&scene, 500, 380, 1.0, &input).unwrap();
    let changed = (geometry.body.y as u32..(geometry.body.y + geometry.body.height) as u32)
        .flat_map(|y| {
            (geometry.body.x as u32..(geometry.body.x + geometry.body.width) as u32)
                .map(move |x| (x, y))
        })
        .filter(|&(x, y)| frame.pixel(x, y) != before_frame.pixel(x, y))
        .count();
    assert!(
        changed > 100,
        "the last virtual rows must reach the rendered image"
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-position-cell.png"))
            .unwrap();
    }
}

#[test]
fn a_virtual_switch_thumb_drag_bypasses_cached_geometry_for_its_row() {
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;

    let mut renderer = test_renderer().unwrap();
    let ui = ItemDelegatesDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(644.0, 398.0);
    let root = ui.render_shared();
    let path = [0, 1, 1, 1, 0, 0];
    let thumb = [0, 1, 1, 1, 0, 0, 0];

    let (scene, before) = renderer.prepare_scene(&ui, root.clone(), size, &input);
    let bounds = before.at_path(&thumb).unwrap().bounds;
    let start = Point {
        x: bounds.x + bounds.width * 0.5,
        y: bounds.y + bounds.height * 0.5,
    };
    let checked = scene.at_path(&path).unwrap().boolean("checked", false);
    let dx = if checked { -12.0 } else { 12.0 };
    let end = Point {
        x: start.x + dx,
        ..start
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(&scene, &before, start, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&scene, &before, end, now + Duration::from_millis(30)));
    let (_, preview) = renderer.prepare_scene(&ui, root.clone(), size, &input);
    assert!(preview.at_path(&path).unwrap().switch_position.is_some());
    let moved = preview.at_path(&thumb).unwrap().bounds;
    assert!((moved.x - bounds.x - dx).abs() < 0.01);

    input.cancel_scroll_gesture();
    let (_, restored) = renderer.prepare_scene(&ui, root, size, &input);
    assert_eq!(restored.at_path(&thumb).unwrap().bounds, bounds);
}

#[test]
fn rtl_table_keeps_frozen_and_virtualized_cells_on_their_rendered_columns() {
    let mut renderer = test_renderer().unwrap();
    let native = table_ui::DirectionalTableDemo::new();
    let interpreted = interpret_example("examples/table/table.xr")
        .create("DirectionalTableDemo")
        .unwrap();
    let size = Size::new(520.0, 300.0);
    let mut input = Interaction::default();
    let path = [2, 0];
    let (scene, layout) = renderer.prepare_scene(&native, native.render_shared(), size, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    let frozen = table.columns[0];
    let point = Point {
        x: table.body.x + 24.0,
        y: table.body.y + 20.0,
    };
    input.pointer_move(&scene, &layout, point);
    assert!(input.scroll_x(&layout, -60.0));
    let (scene, layout) = renderer.prepare_scene(&native, native.render_shared(), size, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    assert_eq!(table.columns[0], frozen);
    assert!(table.row_header.x > table.body.x);
    assert_eq!(table.horizontal.offset, 60.0);
    assert_eq!(item.at_path(&[0, 0, 0]).unwrap().bounds.x, frozen.x);
    let aot = renderer
        .snapshot_prepared(&scene, layout, 520, 300, 1.0, &input)
        .unwrap();
    let (scene, layout) =
        renderer.prepare_scene(&interpreted, interpreted.render_shared(), size, &input);
    let interpreted = renderer
        .snapshot_prepared(&scene, layout, 520, 300, 1.0, &input)
        .unwrap();
    assert_same_pixels(&interpreted, &aot);
}

#[test]
fn offscreen_viewport_frames_keep_their_color_until_readers_release_them()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let device = test_device()?;
    let mut renderer = Renderer::with_device(device)?;
    let mut viewport = Node::new("SceneView3D", None);
    viewport.write_input("render-mode", "offscreen".to_owned());
    viewport.write_input("cache-rendering", true);
    viewport.write_input("width", Length(64.0));
    viewport.write_input("height", Length(64.0));
    viewport.write_input("scene-background", Color(0x9a531fff));
    let mut window = Node::new("Window", None);
    window.push_child(viewport);
    let fallback = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Offscreen viewport fallback"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let input = Interaction::default();
    let (_, first) = renderer.draw_offscreen(&window, &fallback, 1.0, &input)?;
    assert_ne!(first.texture(), &fallback);
    let first_pixel = gpu_readback::read_texture(&renderer, first.texture())?;

    window.children_mut()[0].write_input("scene-background", Color(0x135680ff));
    let (_, second) = renderer.draw_offscreen(&window, &fallback, 1.0, &input)?;
    assert_ne!(second.texture(), first.texture());
    assert_ne!(
        gpu_readback::read_texture(&renderer, second.texture())?,
        first_pixel
    );
    assert_eq!(
        gpu_readback::read_texture(&renderer, first.texture())?,
        first_pixel
    );
    assert_eq!(renderer.scene_draw_stats().viewport_frame_aliases, 2);

    window.children_mut()[0].write_input("scene-background", Color(0x13568080));
    let (_, translucent) = renderer.draw_offscreen(&window, &fallback, 1.0, &input)?;
    assert_eq!(translucent.texture(), &fallback);
    assert_eq!(renderer.scene_draw_stats().viewport_frame_aliases, 2);
    Ok(())
}
