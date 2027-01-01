use crate::*;

#[test]
fn prepending_rows_preserves_anchored_pixels_and_virtualizes_the_rest() {
    use list_ui::AnchoredListDemo;

    let mut ui = AnchoredListDemo::new();
    ui.set_records(
        (0..1000)
            .map(|rank| DirectoryItem {
                label: rank.to_string(),
                rank,
            })
            .collect(),
    );
    let model = ui.model_records();
    let mut renderer = test_renderer().unwrap();
    let mut driver = UiDriver::new(
        ui,
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(560.0, 274.0),
    );
    driver.update(|ui| ui.invoke_position(500));
    assert!(driver.scroll("anchored", Point { x: 0.0, y: 7.0 }));
    let before = renderer
        .snapshot(driver.scene(), 560, 274, 1.0, driver.input())
        .unwrap();
    driver.update(|_| {
        assert!(model.insert(
            0,
            DirectoryItem {
                label: "New row".into(),
                rank: -1
            }
        ))
    });
    let after = renderer
        .snapshot(driver.scene(), 560, 274, 1.0, driver.input())
        .unwrap();
    assert_eq!(before.pixel(190, 56), Some([0x26, 0x37, 0x50, 0xff]));
    assert_eq!(after.pixel(190, 56), before.pixel(190, 56));
    assert_eq!(
        driver
            .node("anchored")
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        501
    );
    assert!(driver.node("anchored").children.len() <= 6);
}

#[test]
fn custom_tumbler_artwork_paints_visible_rows_and_follows_drag_displacement() {
    use controls_ui::RecordTumblerDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;

    let mut renderer = test_renderer().unwrap();
    let mut ui = RecordTumblerDemo::new();
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    let frame = renderer.snapshot(&scene, 410, 294, 1.0, &input).unwrap();
    assert_eq!(frame.pixel(78, 94), Some([0x32, 0x68, 0x98, 255]));
    assert_eq!(frame.pixel(78, 20), Some([0x16, 0x20, 0x34, 255]));
    let wheel = frame
        .layout
        .at_path(&[0])
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap();
    let point = Point {
        x: wheel.center.x + 18.0,
        y: wheel.center.y + 12.0,
    };
    let moved = Point {
        y: point.y + wheel.center.height * 0.65,
        ..point
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(
        &scene,
        &frame.layout,
        point,
        now,
        ScrollGestureKind::Touch
    ));
    assert!(input.move_scroll_gesture(
        &scene,
        &frame.layout,
        moved,
        now + Duration::from_millis(25)
    ));
    let preview = renderer.snapshot(&scene, 410, 294, 1.0, &input).unwrap();
    assert_ne!(frame.rgba, preview.rgba);
    let wheel = preview
        .layout
        .at_path(&[0])
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap();
    let selected = wheel.rows.iter().find(|row| row.index == 2).unwrap();
    let (artwork, _) = selected.content().unwrap();
    assert!(selected.displacement > 0.5 && artwork.opacity() < 0.9);
    assert_eq!(ui.get_offset(), 480);
    let last = Point {
        y: point.y + wheel.center.height * 0.75,
        ..point
    };
    assert!(input.move_scroll_gesture(
        &scene,
        &preview.layout,
        last,
        now + Duration::from_millis(34)
    ));
    let release = input.end_scroll_gesture(
        &scene,
        &preview.layout,
        last,
        now + Duration::from_millis(40),
    );
    assert!(release.control.is_none());
    let coast =
        input.advance_tumbler_motion(&scene, &preview.layout, now + Duration::from_millis(90));
    assert!(coast.scrolled && coast.control.is_none());
    let moving = renderer.snapshot(&scene, 410, 294, 1.0, &input).unwrap();
    assert_ne!(preview.rgba, moving.rgba);
    assert_eq!(moving.pixel(78, 20), Some([0x16, 0x20, 0x34, 255]));
    assert_eq!(ui.get_offset(), 480);
    let settled =
        input.advance_tumbler_motion(&scene, &moving.layout, now + Duration::from_millis(700));
    let action = settled.control.unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_offset(), -300);
    assert_eq!(ui.get_reported_offset(), -300);
    assert_eq!(ui.get_commits(), 1);
}

#[test]
fn hidden_table_records_release_their_slots_in_both_gpu_views() {
    use table_ui::RowVisibilityDemo;

    let mut renderer = test_renderer().unwrap();
    let ui = RowVisibilityDemo::new();
    let viewport = Size::new(720.0, 320.0);
    let input = Interaction::default();
    let model = ui.model_records();
    let (initial, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&initial, 720, 320, 1.0, &input).unwrap();
    let first_key = model.row_key(0);
    let next_key = model.row_key(1);
    let mut first = model.row(0).unwrap();
    first.flags.shown = false;
    model.set_row(0, first);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scene, 720, 320, 1.0, &input).unwrap();
    for table in [1, 2] {
        let path = [table, 0];
        assert_eq!(initial.at_path(&path).unwrap().row_key, first_key);
        assert_eq!(scene.at_path(&path).unwrap().row_key, next_key);
        assert_eq!(
            scene
                .at_path(&[table])
                .unwrap()
                .list_view()
                .metrics
                .unwrap()
                .row_count,
            2
        );
        let bounds = layout.at_path(&[table, 0, 0, 0]).unwrap().bounds;
        assert!(
            (bounds.y as u32..(bounds.y + bounds.height) as u32).any(|y| {
                (bounds.x as u32..(bounds.x + bounds.width) as u32)
                    .any(|x| before.pixel(x, y) != after.pixel(x, y))
            })
        );
    }
    assert_eq!(model.len(), 4);
}

#[test]
fn table_heading_artwork_uses_the_column_slot_and_keeps_the_semantic_title() {
    use xrack_runtime::Component;

    let mut renderer = test_renderer().unwrap();
    let ui = table_ui::KeyedTableDemo::new();
    let interpreted = interpret_example("examples/table/table.xr")
        .create("KeyedTableDemo")
        .unwrap();
    let input = Interaction::default();
    let size = Size::new(720.0, 320.0);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let column = &scene
        .find("source-table")
        .unwrap()
        .table_view()
        .header
        .as_ref()
        .unwrap()
        .columns[1];
    assert_eq!(column.text("title"), Some("Task"));
    assert_eq!(column.children.len(), 1);
    let compiled = renderer.snapshot(&scene, 720, 320, 1.0, &input).unwrap();
    let (scene, _) =
        renderer.prepare_scene(&interpreted, interpreted.render_shared(), size, &input);
    let other = renderer.snapshot(&scene, 720, 320, 1.0, &input).unwrap();
    assert_same_pixels(&compiled, &other);
    assert!(
        compiled
            .rgba
            .chunks_exact(4)
            .any(|pixel| pixel == [0x29, 0xad, 0x91, 0xff])
    );
}

#[test]
fn table_background_clear_matches_regular_paint() {
    use xrack_runtime::{Color, Length, Node, TableHeader};

    let mut renderer = test_renderer().unwrap();
    let input = Interaction::default();
    for (wrapped, width, background) in [
        (false, 180.0, None),
        (true, 180.0, Some(Color(0x406280ff))),
        (true, 156.0, Some(Color(0x406280ff))),
        (true, 180.0, Some(Color(0x40628080))),
    ] {
        let mut table = Node::new("TableView", None);
        table.write_input("width", Length(width));
        table.write_input("height", Length(136.0));
        if let Some(background) = background {
            table.write_input("background", background);
        }
        table.table_view_mut().header = Some(TableHeader {
            columns: (0..3)
                .map(|_| {
                    let mut column = Node::new("TableColumn", None);
                    column.write_input("width", Length(64.0));
                    column
                })
                .collect(),
            sort: None,
            column_widths: Default::default(),
        });
        let scene = if wrapped {
            let mut window = Node::new("Window", None);
            window.write_input("background", Color(0xe49d65ff));
            let mut overlay = Node::new("Rectangle", None);
            for (name, value) in [("x", 14.0), ("y", 46.0), ("width", 38.0), ("height", 24.0)] {
                overlay.write_input(name, Length(value));
            }
            overlay.write_input("background", Color(0xa3d8baff));
            window.extend_children([table, overlay]);
            window
        } else {
            table
        };
        for scale in [1.0, 2.0] {
            let (width, height) = ((180.0 * scale) as u32, (136.0 * scale) as u32);
            renderer.set_display_batching_enabled(true);
            let promoted = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            renderer.set_display_batching_enabled(false);
            let direct = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            assert_same_pixels(&promoted, &direct);
        }
    }
}

#[test]
fn scrolling_a_nested_table_preserves_its_frozen_column_and_the_next_table() {
    use list_ui::NestedDataDemo;
    use xrack_runtime::Orientation;

    // Compare two second frames. The first frame also populates text and
    // layer caches, even when the application receives no scroll event.
    let (mut renderer, mut reference) = parity_renderers();
    let stationary = NestedDataDemo::new();
    let idle = Interaction::default();
    let ui = NestedDataDemo::new();
    let viewport = Size::new(720.0, 364.0);
    let mut input = Interaction::default();
    let a = [1, 0, 0, 1];
    let b = [1, 1, 0, 1];
    let (initial, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&initial, 720, 364, 1.0, &input).unwrap();
    let (control, _) =
        reference.prepare_scene(&stationary, stationary.render_shared(), viewport, &idle);
    let cold = reference.snapshot(&control, 720, 364, 1.0, &idle).unwrap();
    assert_same_pixels(&before, &cold);

    let original = layout.at_path(&a).unwrap().table.as_ref().unwrap();
    assert!(input.accessibility_scroll_to(&layout, &a, Orientation::Horizontal, 75.0));
    let (scrolled, after_layout) =
        renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scrolled, 720, 364, 1.0, &input).unwrap();
    let next = after_layout.at_path(&a).unwrap().table.as_ref().unwrap();
    assert_eq!(next.columns[0], original.columns[0]);
    assert!((original.columns[1].x - next.columns[1].x - 75.0).abs() < 0.01);
    let other = after_layout.at_path(&b).unwrap();
    assert_eq!(
        other.scroll_on(Orientation::Horizontal).unwrap().offset,
        0.0
    );
    let (control, control_layout) =
        reference.prepare_scene(&stationary, stationary.render_shared(), viewport, &idle);
    let steady = reference.snapshot(&control, 720, 364, 1.0, &idle).unwrap();
    let sibling = control_layout.at_path(&b).unwrap();
    assert_eq!(other.bounds, sibling.bounds);
    assert_eq!(other.table, sibling.table);
    assert!(changed_table_region(
        &renderer,
        &steady,
        &after,
        after_layout.at_path(&a).unwrap().bounds
    ));
    let untouched = table_region(&steady, sibling.bounds);
    let observed = table_region(&after, other.bounds);
    assert!(!untouched.is_empty());
    assert_composite(
        software_vulkan(&renderer),
        &observed,
        &untouched,
        0,
        "unscrolled sibling table",
    );
}

#[test]
fn list_view_only_builds_visible_rows_and_selects_absolute_indices() {
    use std::{cell::Cell, rc::Rc};

    let mut renderer = test_renderer().unwrap();
    let mut ui = ListDemo::new();
    let evaluations = Rc::new(Cell::new(0));
    let count = evaluations.clone();
    ui.on_row_caption(move |index| {
        count.set(count.get() + 1);
        format!("History {}", index + 1)
    });
    let mut input = Interaction::default();
    let viewport = Size::new(540.0, 380.0);
    let path = [0, 2];
    let base = ui.render_shared();
    assert!(base.at_path(&path).unwrap().children.is_empty());
    assert_eq!(evaluations.get(), 0);
    let (first, layout) = renderer.prepare_scene(&ui, base, viewport, &input);
    let records = first.at_path(&path).unwrap();
    let item = layout.at_path(&path).unwrap();
    let first_count = records.children.len();
    assert_eq!(records.list_view().metrics.unwrap().row_count, 100_000);
    assert_eq!(records.list_view().metrics.unwrap().first_row, 0);
    assert!((6..=12).contains(&first_count));
    assert_eq!(evaluations.get(), first_count);
    let point = Point {
        x: item.bounds.x + 18.0,
        y: item.bounds.y + 10.0,
    };
    input.pointer_move(&first, &layout, point);
    input.pointer_press();
    assert_eq!(input.focused.as_ref().unwrap().path, path);

    assert!(input.scroll_y(&layout, 32.0));
    let (next, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&next, &layout);
    assert_eq!(
        next.at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        1
    );
    assert_eq!(evaluations.get(), first_count + 1);
    assert!(input.pointer_release_target().is_none());

    assert!(input.scroll_y(&layout, 319_968.0));
    let (far, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&far, &layout);
    assert_eq!(
        far.at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        10_000
    );
    assert_eq!(evaluations.get(), 2 * first_count + 1);
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    let action = input.select_group_option(&far, &layout, &target).unwrap();
    assert_eq!(action.path, path);
    assert_eq!(action.action, ControlAction::Select(10_000));
    assert!(ui.control_at(&far, &action.path, action.action));
    assert_eq!(ui.get_current(), 10_000);

    let (selected, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert!(selected.at_path(&path).unwrap().children[0].boolean("selected", false));
    assert_eq!(evaluations.get(), 2 * first_count + 1);
    let action = input
        .list_key(&selected, &layout, NavigationKey::End)
        .unwrap();
    assert!(ui.control_at(&selected, &action.path, action.action));
    assert_eq!(ui.get_current(), 99_999);
    assert_eq!(ui.get_selections(), 2);
    let (last, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&last, &layout);
    let records = last.at_path(&path).unwrap();
    let last_row = records.children.last().unwrap();
    assert!(last_row.boolean("selected", false));
    assert_eq!(
        last_row.children[0].children[0].text("text"),
        Some("History 100000")
    );
    assert_eq!(
        evaluations.get(),
        2 * first_count + 1 + records.children.len()
    );

    let frame = renderer.snapshot(&last, 540, 380, 1.0, &input).unwrap();
    assert_eq!(frame.layout, layout);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("list-demo.png"))
            .unwrap();
    }

    let before = evaluations.get();
    let (clipped, _) =
        renderer.prepare_scene(&ui, ui.render_shared(), Size::new(540.0, 60.0), &input);
    assert!(clipped.at_path(&path).unwrap().children.is_empty());
    assert_eq!(evaluations.get(), before);

    ui.set_count(4);
    let (shorter, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert_eq!(layout.at_path(&path).unwrap().scroll.unwrap().offset, 0.0);
    let records = shorter.at_path(&path).unwrap();
    assert_eq!(records.list_view().metrics.unwrap().first_row, 0);
    assert_eq!(records.children.len(), 4);
}

#[test]
fn editable_combo_clips_completion_and_ime_preedit_to_its_entry() {
    use xrack_layout::ComboGeometry;

    let mut renderer = test_renderer().unwrap();
    let mut ui = EditableChoiceDemo::new();
    ui.set_draft("Re".into());
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    let layout = renderer.layout_with_input(&scene, Size::new(470.0, 278.0), &input);
    let geometry = ComboGeometry::new(layout.at_path(&[0, 1]).unwrap().bounds);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: geometry.entry.x + 12.0,
            y: geometry.entry.y + 12.0,
        },
    );
    input.pointer_press();
    input.pointer_release_target();
    input.sync_editor(&scene);
    let before = renderer.snapshot(&scene, 470, 278, 1.0, &input).unwrap();
    let painted = renderer.take_painted_combo_completion().unwrap();
    assert_eq!(painted.suffix(), "search");
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("中文预览".into(), Some((6, 6)));
    let composing = renderer.snapshot(&scene, 470, 278, 1.0, &input).unwrap();
    assert!(renderer.take_painted_combo_completion().is_none());
    let changed_pixels = |rect: xrack_layout::Rect, frame: &xrack_renderer_wgpu::Snapshot| {
        let left = rect.x as u32;
        let right = (rect.x + rect.width) as u32;
        let top = rect.y as u32;
        let bottom = (rect.y + rect.height) as u32;
        (top..bottom)
            .flat_map(|y| (left..right).map(move |x| (x, y)))
            .filter(|&(x, y)| before.pixel(x, y) != frame.pixel(x, y))
            .count()
    };
    assert!(changed_pixels(geometry.entry, &composing) > 0);
    assert_eq!(changed_pixels(geometry.trigger, &composing), 0);

    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit(String::new(), None);
    input.set_painted_combo_completion(Some(painted));
    assert!(input.dismiss_combo_completion(&scene));
    let dismissed = renderer.snapshot(&scene, 470, 278, 1.0, &input).unwrap();
    assert!(changed_pixels(geometry.entry, &dismissed) > 0);
    assert_eq!(changed_pixels(geometry.trigger, &dismissed), 0);

    let long = "研".repeat(25);
    ui.set_draft(long.clone());
    ui.bind_model_workspaces(xrack_runtime::VecModel::from(vec![format!("{long}发")]));
    input.editor = Some(TextEdit::at_end(&long));
    let scene = ui.render_shared();
    assert!(
        input
            .combo_completion(scene.at_path(&[0, 1]).unwrap(), &[0, 1])
            .is_some()
    );
    renderer.snapshot(&scene, 220, 278, 1.0, &input).unwrap();
    assert!(renderer.take_painted_combo_completion().is_none());
}

#[test]
fn radio_selection_paints_across_independent_layout_columns() {
    use selection_ui::GroupedRadiosDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        GroupedRadiosDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(540.0, 280.0),
    );
    let balanced = renderer
        .snapshot(ui.scene(), 540, 280, 1.0, ui.input())
        .unwrap();
    let dot = |path: &[usize]| {
        let rect = balanced.layout.at_path(path).unwrap().bounds;
        ((rect.x + 14.0) as u32, (rect.y + rect.height * 0.5) as u32)
    };
    let (fast_x, fast_y) = dot(&[0, 1, 0, 0]);
    let (balanced_x, balanced_y) = dot(&[0, 1, 1, 0]);
    ui.update(|ui| ui.set_mode("fast".into()));
    let fast = renderer
        .snapshot(ui.scene(), 540, 280, 1.0, ui.input())
        .unwrap();
    assert_ne!(balanced.pixel(fast_x, fast_y), fast.pixel(fast_x, fast_y));
    assert_ne!(
        balanced.pixel(balanced_x, balanced_y),
        fast.pixel(balanced_x, balanced_y)
    );
    assert_eq!(
        balanced.pixel(balanced_x, balanced_y),
        fast.pixel(fast_x, fast_y)
    );
}

#[test]
fn table_row_numbers_paint_a_fixed_gutter_and_selection_state() {
    let mut ui = TableDemo::new();
    ui.set_row_header_size(xrack_runtime::Length(64.0));
    ui.set_records(vec!["A".into(), "B".into()]);
    let mut renderer = test_renderer().unwrap();
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let mut input = Interaction::default();
    let base = ui.render_shared();
    assert!(ui.control_at(
        &base,
        &path,
        ControlAction::ResizeColumn {
            column: 0,
            width: 440
        }
    ));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let gutter = table.row_header;
    let row = &scene.at_path(&path).unwrap().children[0];
    assert_eq!(row.text("row-header-text"), Some("1"));
    let before = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert!(input.accessibility_scroll_to(
        &layout,
        &path,
        xrack_runtime::Orientation::Horizontal,
        140.0
    ));
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let scrolled = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    for y in (gutter.y + 2.0) as u32..(gutter.y + 30.0) as u32 {
        for x in (gutter.x + 1.0) as u32..(gutter.x + gutter.width - 1.0) as u32 {
            assert_eq!(scrolled.pixel(x, y), before.pixel(x, y));
        }
    }
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::TableSelection(xrack_runtime::TableSelectionAction::Row {
            index: 0,
            operation: xrack_runtime::RowSelection::Replace
        },)
    ));
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let selected = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    let x = (gutter.x + 42.0) as u32;
    let y = (gutter.y + 16.0) as u32;
    assert_ne!(selected.pixel(x, y), scrolled.pixel(x, y));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        selected
            .save_png(std::path::Path::new(&path).join("table-row-headers.png"))
            .unwrap();
    }
}

#[test]
fn row_reorder_insertion_line_spans_the_gutter_and_frozen_panes() {
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;
    let mut ui = StandardTableDemo::new();
    ui.set_row_header_size(xrack_runtime::Length(84.0));
    ui.set_move_rows(true);
    ui.set_pinned(1);
    ui.set_inventory(
        (0..4)
            .map(|units| InventoryRow {
                units,
                name: format!("Device {units}"),
                ..InventoryRow::default()
            })
            .collect(),
    );
    let mut renderer = test_renderer().unwrap();
    let path = [0, 1];
    let mut input = Interaction::default();
    let (scene, layout) =
        renderer.prepare_scene(&ui, ui.render_shared(), Size::new(540.0, 380.0), &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    let seam = table.frozen_boundary().unwrap();
    let start = Point {
        x: table.row_header.x + 20.0,
        y: item.children[0].bounds.y + 16.0,
    };
    let end = Point {
        y: item.children[2].bounds.y + 22.0,
        ..start
    };
    let baseline = renderer.snapshot(&scene, 540, 380, 1.0, &input).unwrap();
    let now = Instant::now();
    let hold = now + Duration::from_millis(500);
    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
    assert!(input.advance_table_touch_hold(&scene, &layout, hold));
    let held = renderer.snapshot(&scene, 540, 380, 1.0, &input).unwrap();
    // Row labels are clipped to a six-pixel inset. Sample the gutter padding
    // so an opaque glyph in a different system font cannot hide the highlight.
    let source = ((table.row_header.x + 3.0) as u32, start.y as u32);
    assert_ne!(
        baseline.pixel(source.0, source.1),
        held.pixel(source.0, source.1)
    );
    assert!(input.move_scroll_gesture(&scene, &layout, end, hold));
    let marker = input
        .table_row_move_marker(&path, scene.at_path(&path).unwrap(), item)
        .unwrap();
    let preview = renderer.snapshot(&scene, 540, 380, 1.0, &input).unwrap();
    assert!(input.cancel_table_touch_drag());
    let cancelled = renderer.snapshot(&scene, 540, 380, 1.0, &input).unwrap();
    assert_eq!(
        baseline.pixel(source.0, source.1),
        cancelled.pixel(source.0, source.1)
    );
    let y = (marker.y + 1.0) as u32;
    for x in [start.x, seam - 12.0, seam + 12.0] {
        assert_ne!(preview.pixel(x as u32, y), cancelled.pixel(x as u32, y));
    }
    assert_eq!(ui.get_moved_row_to(), -1);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        preview
            .save_png(std::path::Path::new(&path).join("table-row-move.png"))
            .unwrap();
    }
}

#[test]
fn standard_table_paints_projected_cells_and_ignores_offscreen_value_edits() {
    use std::rc::Rc;
    use xrack_runtime::{Property, Time};

    let mut renderer = test_renderer().unwrap();
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        (0..50_000)
            .map(|index| InventoryRow {
                name: format!("Device {index:05}"),
                units: index,
                available: true,
                refreshed: Time::default(),
            })
            .collect(),
    );
    let input = Interaction::default();
    let viewport = Size::new(620.0, 380.0);
    let prepared = Property::default();
    let prepare = |ui: &StandardTableDemo, renderer: &mut Renderer| {
        prepared.get(|| Rc::new(renderer.prepare_scene(ui, ui.render_shared(), viewport, &input)))
    };
    let first = prepare(&ui, &mut renderer);
    let model = ui.model_inventory();
    for (index, label) in [(49_999, "Offscreen"), (0, "Visible change")] {
        let mut row = model.row(index).unwrap();
        row.name = label.to_owned();
        assert!(model.set_row(index, row));
        assert_eq!(Rc::ptr_eq(&first, &prepare(&ui, &mut renderer)), index != 0);
    }
    let after = prepare(&ui, &mut renderer);
    let path = [0, 1, 0, 0, 0];
    assert_eq!(
        after.0.at_path(&path).unwrap().text("text"),
        Some("Visible change")
    );
    let before_pixels = renderer.snapshot(&first.0, 620, 380, 1.0, &input).unwrap();
    let after_pixels = renderer.snapshot(&after.0, 620, 380, 1.0, &input).unwrap();
    let cell = after.1.at_path(&path).unwrap().bounds;
    assert!((cell.y as u32..(cell.y + cell.height) as u32).any(|y| {
        (cell.x as u32..(cell.x + cell.width) as u32)
            .any(|x| before_pixels.pixel(x, y) != after_pixels.pixel(x, y))
    }));

    ui.set_filter_query(" OffSCREEN ".into());
    let filtered = prepare(&ui, &mut renderer);
    let table = filtered.0.find("inventory-table").unwrap();
    assert_eq!(table.list_view().metrics.unwrap().row_count, 1);
    assert_eq!(table.children.len(), 1);
    assert_eq!(table.children[0].row_key, model.row_key(49_999));
    assert_eq!(
        filtered.0.at_path(&path).unwrap().text("text"),
        Some("Offscreen")
    );
    let filtered_pixels = renderer
        .snapshot(&filtered.0, 620, 380, 1.0, &input)
        .unwrap();
    assert!((cell.y as u32..(cell.y + cell.height) as u32).any(|y| {
        (cell.x as u32..(cell.x + cell.width) as u32)
            .any(|x| after_pixels.pixel(x, y) != filtered_pixels.pixel(x, y))
    }));
}

#[test]
fn standard_table_shows_the_invalid_typed_draft_until_it_is_corrected() {
    use xrack_runtime::{Component, FocusRequests, ScrollRequests};
    let mut renderer = test_renderer().unwrap();
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_inventory(vec![InventoryRow {
        name: "Switch".into(),
        units: 12,
        available: true,
        ..InventoryRow::default()
    }]);
    let focus = FocusRequests::default();
    let scroll = ScrollRequests::default();
    let _focus = focus.enter();
    let _scroll = scroll.enter();
    let mut input = Interaction::default();
    let viewport = Size::new(620.0, 380.0);
    ui.invoke_edit_inventory_cell(0, 1);
    let (mut scene, mut layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    if input.apply_scroll_requests(&scene, &layout, scroll.drain()) {
        (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    }
    input.apply_focus_requests(&scene, &layout, focus.drain());
    let path = input.focused.as_ref().unwrap().path.clone();
    assert!(input.table_cell_editing(&path));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("12x"),
        EditSource::Atomic,
        std::time::Instant::now()
    ));
    let before_error = renderer.snapshot(&scene, 620, 380, 1.0, &input).unwrap();
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert_eq!(
        input
            .table_validation_popup(&scene, &layout)
            .unwrap()
            .node
            .text("text"),
        Some("Enter a whole number.")
    );
    assert_eq!(ui.model_inventory().row(0).unwrap().units, 12);
    assert!(input.table_cell_editing(&path));
    let frame = renderer.snapshot(&scene, 620, 380, 1.0, &input).unwrap();
    assert!(
        before_error.rgba != frame.rgba,
        "validation explanation did not paint"
    );
    assert!(
        frame
            .rgba
            .as_chunks::<4>()
            .0
            .contains(&[0xa6, 0x38, 0x43, 0xff])
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("standard-table-invalid-edit.png"))
            .unwrap();
    }
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::ReplaceAll("24"),
        EditSource::Atomic,
        std::time::Instant::now()
    ));
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(ui.model_inventory().row(0).unwrap().units, 24);
}

#[test]
fn shared_table_model_paints_independent_sorted_views() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = TableSortViewsDemo::new();
    ui.invoke_initialize();
    let input = Interaction::default();
    let viewport = Size::new(680.0, 370.0);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let frame = renderer.snapshot(&scene, 680, 370, 1.0, &input).unwrap();
    let quantity = scene.find("quantity-table").unwrap();
    let name = scene.find("name-table").unwrap();
    assert_eq!(quantity.children[0].row_key, name.children[1].row_key);
    assert_eq!(
        quantity.children[0].children[0].children[0].text("text"),
        Some("Beta")
    );
    assert_eq!(
        name.children[0].children[0].children[0].text("text"),
        Some("Alpha")
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-sorted-views.png"))
            .unwrap();
    }
}

#[test]
fn programmatic_sort_marks_the_same_header_after_column_reordering() {
    use xrack_runtime::Time;

    let mut renderer = test_renderer().unwrap();
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        [10, 4, 8]
            .map(|units| InventoryRow {
                name: format!("Device {units}"),
                units,
                available: true,
                refreshed: Time::default(),
            })
            .to_vec(),
    );
    ui.set_sort_tools(true);
    ui.invoke_move_visible_column(1, 0);
    let model = ui.model_inventory();
    ui.on_sort_requested(move |column, descending| {
        assert_eq!(column, 1);
        assert!(!descending);
        model.sort_by(|a, b| a.units.cmp(&b.units));
    });
    let input = Interaction::default();
    let viewport = Size::new(620.0, 380.0);
    let path = [0, 1];
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&scene, 620, 380, 1.0, &input).unwrap();
    ui.invoke_sort_rows(1, false);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let frame = renderer.snapshot(&scene, 620, 380, 1.0, &input).unwrap();
    let header = frame
        .layout
        .at_path(&path)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .columns[1];
    assert!(
        (header.y as u32..(header.y + header.height) as u32).any(|y| {
            (header.x as u32..(header.x + header.width) as u32)
                .any(|x| before.pixel(x, y) != frame.pixel(x, y))
        })
    );
    let table = scene.at_path(&path).unwrap();
    assert_eq!(table.table_columns().order.visual_index(4, 1), Some(0));
    assert_eq!(
        table.children[0].children[0].children[1].text("text"),
        Some("4")
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-sort-state.png"))
            .unwrap();
    }
}

#[test]
fn table_header_stays_above_partially_scrolled_rows_on_gpu() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = TableDemo::new();
    ui.set_records((0..100).map(|row| format!("History {row:03}")).collect());
    let viewport = Size::new(560.0, 370.0);
    let path = [0, 2];
    let mut input = Interaction::default();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let bounds = layout.at_path(&path).unwrap().bounds;
    let header_pixel = ((bounds.x + 250.0) as u32, (bounds.y + 16.0) as u32);
    let before = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        before.pixel(header_pixel.0, header_pixel.1),
        Some([0x31, 0x43, 0x63, 255])
    );
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + 30.0,
            y: bounds.y + 64.0,
        },
    );
    assert!(input.scroll_y(&layout, 145.0));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let table = scene.at_path(&path).unwrap();
    assert_eq!(table.list_view().metrics.unwrap().first_row, 4);
    let first_row = &layout.at_path(&path).unwrap().children[0];
    assert!(first_row.bounds.y < first_row.clip.y);
    let frame = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        frame.pixel(header_pixel.0, header_pixel.1),
        before.pixel(header_pixel.0, header_pixel.1)
    );
    assert_ne!(frame.rgba, before.rgba);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-demo.png"))
            .unwrap();
    }

    let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let grip = Point {
        x: table.columns[0].x + table.columns[0].width - 1.0,
        y: table.header.y + 10.0,
    };
    input.pointer_move(&scene, &layout, grip);
    input.pointer_press();
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: grip.x + 120.0,
            y: grip.y,
        },
    );
    let resize = input.table_resize_drag(&scene, &layout).unwrap();
    assert!(ui.control_at(&scene, &resize.path, resize.action));
    assert!(input.finish_table_resize());
    let (_, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert!(input.scroll_x(&layout, 64.0));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.pointer_leave();
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    assert_eq!(table.horizontal.offset, 64.0);
    assert_eq!(
        scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        4
    );
    let split = table.columns[1].x as u32;
    let row_y = (table.body.y + 6.0) as u32;
    let frame = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(frame.layout, layout);
    assert_eq!(
        frame.pixel(split - 1, header_pixel.1),
        Some([0x63, 0x7c, 0xa4, 255])
    );
    assert_eq!(frame.pixel(split - 2, row_y), Some([0x26, 0x37, 0x50, 255]));
    assert_eq!(frame.pixel(split + 2, row_y), Some([0x2b, 0x3c, 0x57, 255]));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-resized.png"))
            .unwrap();
    }

    let bars: Vec<_> = item.scroll_bars(scene.at_path(&path).unwrap()).collect();
    let [horizontal, vertical] = bars.as_slice() else {
        panic!("expected both table scroll bars")
    };
    assert_eq!(horizontal.orientation, Orientation::Horizontal);
    assert_eq!(vertical.orientation, Orientation::Vertical);
    assert!(vertical.track.y >= table.body.y);
    assert_eq!(horizontal.track.intersect(vertical.track).width, 0.0);
    let grab = |bar: &xrack_layout::ScrollBarGeometry| Point {
        x: bar.thumb.x + bar.thumb.width * 0.5,
        y: bar.thumb.y + bar.thumb.height * 0.5,
    };
    input.pointer_move(&scene, &layout, grab(horizontal));
    assert_eq!(
        input.scroll_bar_press(&scene, &layout),
        Some(xrack_layout::ScrollBarUpdate::Unchanged)
    );
    input.pointer_move(&scene, &layout, Point { x: 800.0, y: -40.0 });
    assert_eq!(
        input.scroll_bar_drag(&scene, &layout),
        Some(xrack_layout::ScrollBarUpdate::ViewportMoved)
    );
    assert!(input.finish_scroll_bar());
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    assert_eq!(table.horizontal.offset, table.horizontal.max_offset);
    assert_eq!(item.scroll.unwrap().offset, 145.0);
    for (cell, column) in item.children[0].children[0]
        .children
        .iter()
        .zip(&table.columns)
    {
        assert_eq!(cell.bounds.x, column.x);
    }
    let vertical = item
        .scroll_bars(scene.at_path(&path).unwrap())
        .find(|bar| bar.orientation == Orientation::Vertical)
        .unwrap();
    input.pointer_move(&scene, &layout, grab(&vertical));
    assert_eq!(
        input.scroll_bar_press(&scene, &layout),
        Some(xrack_layout::ScrollBarUpdate::Unchanged)
    );
    input.pointer_move(&scene, &layout, Point { x: 20.0, y: 560.0 });
    assert_eq!(
        input.scroll_bar_drag(&scene, &layout),
        Some(xrack_layout::ScrollBarUpdate::ViewportMoved)
    );
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let item = layout.at_path(&path).unwrap();
    let scroll = item.scroll.unwrap();
    assert_eq!(scroll.offset, scroll.max_offset);
    let table = scene.at_path(&path).unwrap();
    assert_eq!(
        table.list_view().metrics.unwrap().first_row + table.children.len(),
        100
    );
    assert!(table.children.len() < 12);
    let vertical = item
        .scroll_bars(table)
        .find(|bar| bar.orientation == Orientation::Vertical)
        .unwrap();
    let sample = grab(&vertical);
    let frame = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        frame.pixel(sample.x as u32, sample.y as u32),
        Some([0xad, 0xc2, 0xff, 255])
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-scroll-bars.png"))
            .unwrap();
    }
    assert!(input.finish_scroll_bar());
}

#[test]
fn table_multiselection_paints_disjoint_rows() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = TableDemo::new();
    ui.set_records(
        ["Draft", "In progress", "已审核", "Archived"]
            .map(str::to_owned)
            .to_vec(),
    );
    let viewport = Size::new(560.0, 370.0);
    let path = [0, 2];
    let mut input = Interaction::default();
    for (row, operation) in [(0, RowSelection::Replace), (2, RowSelection::Toggle)] {
        let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
        let bounds = layout.at_path(&path).unwrap().children[row].bounds;
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: bounds.x + 30.0,
                y: bounds.y + 15.0,
            },
        );
        input.pointer_press();
        let target = input.pointer_release_target().unwrap();
        let action = input
            .select_group_option_with_selection(&scene, &layout, &target, operation)
            .unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
    }
    input.pointer_leave();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let frame = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    let table = layout.at_path(&path).unwrap();
    let accent = Some([0x9a, 0xad, 0xff, 255]);
    for (row, selected) in [(0, true), (1, false), (2, true), (3, false)] {
        let bounds = table.children[row].bounds;
        let pixel = frame.pixel((bounds.x + 1.0) as u32, (bounds.y + 16.0) as u32);
        assert_eq!(pixel == accent, selected, "row {row}");
    }
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-multiselect.png"))
            .unwrap();
    }
}

#[test]
fn table_grid_selection_paints_only_the_selected_cells_and_headers() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = TableDemo::new();
    ui.set_records(["Draft", "已审核", "Archived"].map(str::to_owned).to_vec());
    let viewport = Size::new(560.0, 370.0);
    let path = [0, 2];
    let input = Interaction::default();
    let accent = Some([0x9a, 0xad, 0xff, 255]);
    for (mode, action, filename) in [
        (
            SelectionTarget::Cells,
            TableSelectionAction::Cell {
                row: 1,
                column: 1,
                operation: RowSelection::Replace,
            },
            "table-cell-selection.png",
        ),
        (
            SelectionTarget::Columns,
            TableSelectionAction::Column {
                column: 1,
                operation: RowSelection::Replace,
            },
            "table-column-selection.png",
        ),
    ] {
        ui.set_target(mode);
        let scene = ui.render_shared();
        assert!(ui.control_at(&scene, &path, ControlAction::TableSelection(action)));
        let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
        let frame = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
        let item = layout.at_path(&path).unwrap();
        let table = item.table.as_ref().unwrap();
        let x = (table.columns[1].x + 1.0) as u32;
        for (row, item) in item.children.iter().enumerate() {
            let y = (item.bounds.y + 16.0) as u32;
            assert_ne!(frame.pixel((table.columns[0].x + 1.0) as u32, y), accent);
            assert_eq!(
                frame.pixel(x, y) == accent,
                mode == SelectionTarget::Columns || row == 1
            );
        }
        assert_eq!(
            frame.pixel(x + 105, (table.header.y + 10.0) as u32),
            Some(if mode == SelectionTarget::Columns {
                [0x45, 0x5a, 0x89, 255]
            } else {
                [0x31, 0x43, 0x63, 255]
            })
        );
        if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
            frame
                .save_png(std::path::Path::new(&path).join(filename))
                .unwrap();
        }
    }
}

#[test]
fn editable_list_delegates_keep_state_by_model_row_identity() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = DelegatesDemo::new();
    ui.set_records((0..1_000).map(|i| format!("History {i}")).collect());
    let model = ui.model_records();
    let key = model.row_key(0);
    let viewport = Size::new(630.0, 396.0);
    let list = [0, 2];
    let field = [0, 2, 0, 0, 1];
    let mut input = Interaction::default();
    let (initial, initial_layout) =
        renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert_eq!(initial.row_key_at(&field), key);
    let bounds = initial_layout.at_path(&field).unwrap().bounds;
    input.pointer_move(
        &initial,
        &initial_layout,
        Point {
            x: bounds.x + 10.0,
            y: bounds.y + 8.0,
        },
    );
    input.pointer_press();
    input.sync_editor(&initial);
    let now = std::time::Instant::now();
    input.edit_text(
        &mut ui,
        &initial,
        EditAction::SelectAll,
        EditSource::Keyboard,
        now,
    );
    assert!(input.edit_text(
        &mut ui,
        &initial,
        EditAction::Insert("用户已编辑"),
        EditSource::Atomic,
        now
    ));
    assert!(ui.dispatch_at(&initial, &[0, 2, 0, 0, 2], "clicked"));
    assert!(ui.dispatch_at(&initial, &[0, 2, 0, 0, 3], "clicked"));
    let (edited, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let bounds = layout.at_path(&field).unwrap().bounds;
    input.pointer_move(
        &edited,
        &layout,
        Point {
            x: bounds.x + 10.0,
            y: bounds.y + 8.0,
        },
    );
    input.pointer_press();
    assert_eq!(input.focused.as_ref().unwrap().row_key, key);

    assert!(model.insert(0, "New record".into()));
    assert!(!ui.edit_at(&edited, &field, "过期事件".into()));
    let (shifted, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&shifted, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, [0, 2, 1, 0, 1]);
    assert_eq!(input.focused.as_ref().unwrap().row_key, key);
    assert!(input.pointer_release_target().is_none());

    let row = |scene: &Node| scene.at_path(&[0, 2, 1, 0]).unwrap().clone();
    let shifted_row = row(&shifted);
    assert_eq!(shifted_row.children[0].text("text"), Some("#2"));
    assert_eq!(shifted_row.children[1].text("text"), Some("用户已编辑"));
    assert!(shifted_row.children[2].boolean("checked", false));
    assert_eq!(shifted_row.children[3].text("text"), Some("Add one · 1"));
    assert_eq!(
        shifted.at_path(&field).unwrap().text("text"),
        Some("New record")
    );

    assert!(input.scroll_y(&layout, 46.0 * 50.0));
    let (offscreen, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&offscreen, &layout);
    assert_eq!(
        offscreen
            .at_path(&list)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        50
    );
    assert_eq!(input.focused.as_ref().unwrap().path, list);
    assert!(input.scroll_y(&layout, -46.0 * 50.0));
    let (returned, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.reconcile(&returned, &layout);
    assert_eq!(row(&returned), shifted_row);
    let frame = renderer.snapshot(&returned, 630, 396, 1.0, &input).unwrap();
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("delegates-demo.png"))
            .unwrap();
    }

    let moved_field = [0, 2, 1, 0, 1];
    let bounds = layout.at_path(&moved_field).unwrap().bounds;
    input.pointer_move(
        &returned,
        &layout,
        Point {
            x: bounds.x + 10.0,
            y: bounds.y + 8.0,
        },
    );
    input.pointer_press();
    assert!(input.replay_text_edit(&mut ui, &returned, false));
    let (undone, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert_eq!(
        undone.at_path(&moved_field).unwrap().text("text"),
        Some("History 0")
    );
    assert!(input.replay_text_edit(&mut ui, &undone, true));

    let removed = model.remove(1).unwrap();
    assert!(model.insert(1, removed));
    assert!(!ui.edit_at(&returned, &[0, 2, 1, 0, 1], "过期事件".into()));
    let (replaced, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert_ne!(replaced.row_key_at(&[0, 2, 1, 0, 1]), key);
    let replacement = row(&replaced);
    assert_eq!(replacement.children[1].text("text"), Some("History 0"));
    assert!(!replacement.children[2].boolean("checked", false));
    assert_eq!(replacement.children[3].text("text"), Some("Add one · 0"));
}

#[test]
fn large_string_model_updates_one_visible_row_without_losing_selection() {
    use std::{cell::Cell, rc::Rc};

    let mut renderer = test_renderer().unwrap();
    let mut ui = AsyncDemo::new();
    let model = VecModel::from(
        (0..100_000)
            .map(|i| format!("History {i}"))
            .collect::<Vec<_>>(),
    );
    ui.bind_model_results(model.clone());
    let count = Rc::new(Cell::new(0));
    let calls = count.clone();
    ui.on_result_label(move |text| {
        calls.set(calls.get() + 1);
        text
    });
    let viewport = Size::new(540.0, 350.0);
    let path = [0, 3];
    let mut input = Interaction::default();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let bounds = layout.at_path(&path).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + 20.0,
            y: bounds.y + 10.0,
        },
    );
    assert!(input.scroll_y(&layout, 30.0 * 45_000.0));
    let (scrolled, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert!(ui.control_at(&scrolled, &path, ControlAction::Select(45_000)));
    let base = ui.render_shared();
    let (before, layout) = renderer.prepare_scene(&ui, base.clone(), viewport, &input);
    assert_eq!(
        before
            .at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        45_000
    );
    assert!(
        before
            .at_path(&[0, 3, 0])
            .unwrap()
            .boolean("selected", false)
    );
    let before_frame = renderer.snapshot(&before, 540, 350, 1.0, &input).unwrap();
    let before_count = count.get();

    assert!(model.set_row(0, "屏外记录".into()));
    assert!(model.set_row(45_000, "后台更新的记录".into()));
    assert!(Rc::ptr_eq(&base, &ui.render_shared()));
    assert_eq!(count.get(), before_count);
    let (after, after_layout) = renderer.prepare_scene(&ui, base, viewport, &input);
    assert_eq!(layout, after_layout);
    assert_eq!(ui.get_selection(), 45_000);
    assert!(
        after
            .at_path(&[0, 3, 0])
            .unwrap()
            .boolean("selected", false)
    );
    assert_eq!(
        after.at_path(&[0, 3, 0, 0, 0]).unwrap().text("text"),
        Some("后台更新的记录")
    );
    assert_eq!(
        before.at_path(&[0, 3, 0, 0, 0]).unwrap().text("text"),
        Some("History 45000")
    );
    assert_eq!(count.get(), before_count + 1);
    let after_frame = renderer.snapshot(&after, 540, 350, 1.0, &input).unwrap();
    assert_ne!(before_frame.rgba, after_frame.rgba);
}

#[test]
fn rtl_tab_headers_paint_on_the_selected_logical_side_in_both_backends() {
    use xrack_runtime::Orientation;

    let mut renderer = test_renderer().unwrap();
    let mut native = navigation_ui::DirectionalTabsDemo::new();
    let filename = "examples/navigation/navigation.xr";
    let source = include_str!("../../../../examples/navigation/navigation.xr");
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default()).unwrap();
    let interpreted = xrack_interpreter::Program::from_module(&preview.module)
        .unwrap()
        .create("DirectionalTabsDemo")
        .unwrap();
    let input = Interaction::default();
    for (page, vertical) in [(0_i64, false), (5, true)] {
        native.set_page(page);
        native.set_vertical(vertical);
        interpreted.set("page", page.into()).unwrap();
        interpreted.set("vertical", vertical.into()).unwrap();
        let actual = renderer
            .snapshot(&interpreted.render(), 624, 264, 1.0, &input)
            .unwrap();
        let expected = renderer
            .snapshot(&native.render(), 624, 264, 1.0, &input)
            .unwrap();
        assert_same_pixels(&actual, &expected);
        let bar = actual.layout.child_at(2).unwrap();
        let scroll = bar.scroll_on(Orientation::Horizontal).unwrap();
        let header = bar.child_at(page as usize).unwrap().bounds;
        assert_eq!(header.intersect(bar.bounds), header);
        let scrolled = if page == 0 { scroll.max_offset } else { 0.0 };
        assert_eq!(scroll.offset, scrolled);
        let widget = actual.layout.child_at(4).unwrap();
        let selected = widget.child_at(0).unwrap().tab_header.unwrap();
        assert!((selected.x + selected.width - widget.bounds.x - widget.bounds.width).abs() < 0.01);
        assert_ne!(
            actual.pixel(selected.x as u32 + 5, selected.y as u32 + 5),
            actual.pixel(
                widget.bounds.x as u32 + 5,
                (widget.bounds.y + widget.bounds.height - 5.0) as u32
            ),
        );
        assert!(renderer.set_system_differentiate_without_color(true));
        let marked = renderer
            .snapshot(&native.render(), 624, 264, 1.0, &input)
            .unwrap();
        assert_eq!(expected.layout, marked.layout);
        assert_same_pixels(
            &marked,
            &renderer
                .snapshot(&interpreted.render(), 624, 264, 1.0, &input)
                .unwrap(),
        );
        for rect in [header, selected] {
            let x = (rect.x + rect.width * 0.5) as u32;
            let y = (rect.y + rect.height - 4.0) as u32;
            assert_ne!(actual.pixel(x, y), marked.pixel(x, y));
        }
        assert!(renderer.set_system_differentiate_without_color(false));
    }
}
