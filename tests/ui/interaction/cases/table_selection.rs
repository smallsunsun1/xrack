use crate::*;

#[test]
fn hiding_table_records_keeps_source_keys_selection_heights_and_the_viewport_anchor() {
    use table_ui::{RowVisibilityDemo, RowVisibilityFlags, RowVisibilityRecord};
    use xrack_runtime::{
        ControlAction, Length, ListMetrics, Orientation, RowSelection, TableSelectionAction,
    };

    let mut ui = RowVisibilityDemo::new();
    ui.set_records(
        (0..50)
            .map(|index| RowVisibilityRecord {
                name: format!("{} {index}", if index % 2 == 0 { "Keep" } else { "Other" }),
                rank: 50 - index,
                flags: RowVisibilityFlags { shown: index != 1 },
            })
            .collect(),
    );
    let model = ui.model_records();
    let custom = [1];
    let standard = [2];
    let viewport = Size::new(720.0, 320.0);
    let mut input = Interaction::default();
    let prepare = |ui: &RowVisibilityDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    ui.invoke_resize_row(19, Length(52.0));
    let (scene, layout) = prepare(&ui, &input);
    let view = scene.at_path(&custom).unwrap();
    assert_eq!(view.list_view().metrics.unwrap().row_count, 49);
    assert_eq!(view.children[1].row_key, model.row_key(2));
    assert_eq!(ListMetrics::row_height_at(view, 19), 52.0);
    assert!(!view.boolean("movable-rows", false));
    assert!(input.accessibility_scroll_to(&layout, &custom, Orientation::Vertical, 126.0));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let anchor = scene.at_path(&custom).unwrap().children[0].row_key;
    let mut first = model.row(0).unwrap();
    first.flags.shown = false;
    model.set_row(0, first);
    assert!(!ui.control_at(&scene, &custom, ControlAction::Select(0)));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let view = scene.at_path(&custom).unwrap();
    assert_eq!(view.children[0].row_key, anchor);
    assert_eq!(
        layout.at_path(&custom).unwrap().scroll.unwrap().offset,
        102.0
    );
    assert_eq!(ListMetrics::row_height_at(view, 18), 52.0);

    let mut resized = model.row(20).unwrap();
    resized.flags.shown = false;
    model.set_row(20, resized.clone());
    let (hidden, _) = prepare(&ui, &input);
    assert_eq!(
        hidden
            .at_path(&custom)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .row_count,
        47
    );
    resized.flags.shown = true;
    model.set_row(20, resized);
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(
        ListMetrics::row_height_at(scene.at_path(&custom).unwrap(), 18),
        52.0
    );

    assert!(ui.control_at(&scene, &standard, ControlAction::SortColumn(1)));
    ui.set_query(" Other ".into());
    let (scene, _) = prepare(&ui, &input);
    let view = scene.at_path(&standard).unwrap();
    let selected = model.row_key(49).unwrap();
    assert_eq!(view.list_view().metrics.unwrap().row_count, 24);
    assert_eq!(view.children[0].row_key, Some(selected));
    assert!(ui.control_at(
        &scene,
        &standard,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace
        })
    ));
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(
        ui.copy_table_at(&scene, &standard, &[0]).as_deref(),
        Some("Other 49")
    );
    let mut record = model.row(49).unwrap();
    record.flags.shown = false;
    model.set_row(49, record.clone());
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(
        scene
            .at_path(&standard)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .row_count,
        23
    );
    assert!(
        ui.table_selection("standard")
            .unwrap()
            .contains_cell(selected, 0)
    );
    assert!(ui.copy_table_at(&scene, &standard, &[0]).is_none());
    record.flags.shown = true;
    model.set_row(49, record);
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(
        scene.at_path(&standard).unwrap().children[0].row_key,
        Some(selected)
    );
    assert_eq!(
        ui.copy_table_at(&scene, &standard, &[0]).as_deref(),
        Some("Other 49")
    );
    assert_eq!(model.len(), 50);
}

#[test]
fn hiding_table_columns_keeps_order_widths_and_selection_by_declaration_index() {
    use table_ui::WideTableDemo;
    use xrack_runtime::{ControlAction, RowSelection, TableSelectionAction};

    let mut ui = WideTableDemo::new();
    let mut input = Interaction::default();
    let path = [1];
    let viewport = Size::new(620.0, 320.0);
    let prepare = |ui: &WideTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::ResizeColumn {
            column: 0,
            width: 136
        }
    ));
    assert!(ui.control_at(&scene, &path, ControlAction::MoveColumn { from: 11, to: 1 }));
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace
        })
    ));
    ui.set_show_number(false);
    ui.set_show_february(false);
    let (scene, layout) = prepare(&ui, &input);
    let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert_eq!(table.visible_column_count(), 10);
    assert_eq!(
        table.visual_columns().take(3).collect::<Vec<_>>(),
        [0, 11, 1]
    );
    assert_eq!(
        table.visible_columns().take(3).collect::<Vec<_>>(),
        [11, 1, 3]
    );
    assert_eq!(table.visible_column_index(11), Some(0));
    assert!(table.is_frozen(11));
    assert_eq!(table.columns[0].width, 0.0);
    assert!(scene.at_path(&[1, 0, 0, 0]).is_none());
    assert_eq!(
        ui.table_selection("sheet").unwrap().current_column(),
        Some(0)
    );
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, target);
    let (_, copied_columns) = input.table_copy_target(&scene, &layout).unwrap();
    assert!(!copied_columns.contains(&0) && !copied_columns.contains(&2));
    assert!(ui.copy_table_at(&scene, &path, &copied_columns).is_none());
    let next = input
        .list_key_with_selection(&scene, &layout, NavigationKey::Right, RowSelection::Move)
        .unwrap();
    assert!(matches!(
        next.action,
        ControlAction::TableSelection(TableSelectionAction::Cell { column: 11, .. })
    ));
    assert!(ui.control_at(&scene, &next.path, next.action));

    ui.set_show_number(true);
    let (scene, layout) = prepare(&ui, &input);
    let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert!(table.is_frozen(0));
    assert_eq!(table.columns[0].width, 136.0);
    assert_eq!(table.visible_column_index(11), Some(1));
    assert!(scene.at_path(&[1, 0, 0, 0]).is_some());
    assert_eq!(
        ui.table_selection("sheet").unwrap().current_column(),
        Some(11)
    );
}

#[test]
fn a_table_cell_delegate_keeps_its_state_after_its_column_leaves_the_viewport() {
    use xrack_runtime::Orientation;

    let mut ui = DelegateTableDemo::new();
    let mut input = Interaction::default();
    let table = [0, 1];
    let star = [0, 1, 0, 0, 0, 1];
    let viewport = Size::new(244.0, 338.0);
    let prepare = |ui: &DelegateTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&star).unwrap().text("text"), Some("★ 0"));
    assert!(ui.dispatch_at(&scene, &star, "clicked"));
    let maximum = layout
        .at_path(&table)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .horizontal
        .max_offset;
    assert!(input.accessibility_scroll_to(&layout, &table, Orientation::Horizontal, maximum));
    let (scene, layout) = prepare(&ui, &input);
    assert!(scene.at_path(&star).is_none());
    assert!(!ui.dispatch_at(&scene, &star, "clicked"));
    assert!(input.accessibility_scroll_to(&layout, &table, Orientation::Horizontal, 0.0));
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&star).unwrap().text("text"), Some("★ 1"));
}

#[test]
fn table_cell_positioning_reveals_virtual_rows_without_changing_selection() {
    use xrack_runtime::{Length, RowSelection, ScrollAlignment, TableSelectionAction};
    let mut ui = StandardTableDemo::new();
    ui.set_position_tools(true);
    ui.set_target_row(900);
    ui.set_window_width(Length(500.0));
    ui.set_pinned(1);
    ui.set_row_header_size(Length(56.0));
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(
        (0..1000)
            .map(|index| InventoryRow {
                name: format!("Device {index}"),
                units: index,
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.invoke_set_height(0, Length(96.0));
    ui.invoke_set_height(899, Length(80.0));
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::Cell {
            row: 5,
            column: 1,
            operation: RowSelection::Replace,
        }
    ));
    let viewport = Size::new(500.0, 380.0);
    let mut driver = UiDriver::new(ui, FixedText, viewport);
    let selected = driver
        .node("inventory-table")
        .list_view()
        .selection
        .as_ref()
        .unwrap()
        .cell_keys(1)
        .cloned();
    let changes = driver.component().get_cell_changes();
    driver.click("reveal-last");
    assert!(driver.component().get_table_x().0 < 0.0);
    assert!(driver.component().get_table_y().0 < -28_000.0);
    let table = driver.node("inventory-table");
    let list = table.list_view().metrics.unwrap();
    assert!(list.first_row > 880 && list.first_row <= 900);
    assert!(table.children.len() < 12);
    let layout =
        xrack_layout::layout_with_input(driver.scene(), viewport, &mut FixedText, driver.input());
    let geometry = layout.at_path(&[0, 1]).unwrap().table.as_ref().unwrap();
    let pane = geometry.scrollable_body();
    assert!(geometry.columns[3].x >= pane.x);
    assert!(geometry.columns[3].x + geometry.columns[3].width <= pane.x + pane.width + 0.01);
    let row = layout
        .at_path(&[0, 1, 900 - list.first_row])
        .unwrap()
        .bounds;
    assert!(row.y >= geometry.body.y);
    assert!(row.y + row.height <= geometry.body.y + geometry.body.height + 0.01);
    assert_eq!(driver.component().get_current(), 5);
    assert_eq!(driver.component().get_cell_changes(), changes);
    assert_eq!(
        table
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .cell_keys(1)
            .cloned(),
        selected
    );

    let before = (
        driver.component().get_table_x(),
        driver.component().get_table_y(),
    );
    for (row, column) in [(-1, 0), (0, -1), (1000, 0), (0, 4)] {
        driver.update(|ui| {
            ui.invoke_position_cell(
                row,
                column,
                ScrollAlignment::Beginning,
                ScrollAlignment::Beginning,
            )
        });
        assert_eq!(
            (
                driver.component().get_table_x(),
                driver.component().get_table_y()
            ),
            before
        );
    }
    // The same logical column moves to the leading edge of the scrolling pane.
    driver.update(|ui| {
        ui.invoke_move_visible_column(3, 1);
        ui.invoke_position_column(3, ScrollAlignment::Beginning);
    });
    assert_eq!(driver.component().get_table_x(), Length(0.0));
    assert_eq!(driver.component().get_table_y(), before.1);
    driver.update(|ui| ui.invoke_position_column(2, ScrollAlignment::End));
    let x = driver.component().get_table_x();
    assert!(x.0 < 0.0);
    driver.update(|ui| {
        ui.invoke_move_visible_column(3, 0);
        ui.invoke_position_cell(10, 3, ScrollAlignment::Beginning, ScrollAlignment::Center);
    });
    assert_eq!(driver.component().get_table_x(), x);
    assert!(driver.component().get_table_y().0 > before.1.0);
    driver.update(|ui| ui.invoke_position_row(0, ScrollAlignment::Beginning));
    assert_eq!(driver.component().get_table_y(), Length(0.0));
    assert_eq!(driver.component().get_table_x(), x);
    assert_eq!(driver.component().get_current(), 5);
    assert_eq!(driver.component().get_selected_items(), 1);
}

#[test]
fn table_drag_selection_crosses_frozen_panes_and_virtual_rows() {
    table_selection_across_panes(false);
}

#[test]
fn table_touch_selection_crosses_frozen_panes_and_virtual_rows() {
    table_selection_across_panes(true);
}

#[test]
fn table_touch_hold_distinguishes_tap_scroll_and_cancelled_selection() {
    let mut ui = TableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_records((0..100).rev().map(|row| format!("{row:03}")).collect());
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let prepare = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    let start = Point {
        x: table.columns[0].x + 20.0,
        y: item.children[2].bounds.y + 16.0,
    };
    let now = Instant::now();
    let short = now + Duration::from_millis(80);
    let hold = now + Duration::from_millis(500);
    let begin = |input: &mut Interaction| {
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
    };
    begin(&mut input);
    let outcome = input.end_scroll_gesture(&scene, &layout, start, short);
    assert!(outcome.tap);
    assert!(outcome.control.is_none());

    begin(&mut input);
    let up = Point {
        y: start.y - 55.0,
        ..start
    };
    assert!(input.move_scroll_gesture(&scene, &layout, up, short));
    assert!(input.table_touch_hold_deadline().is_none());
    assert!(!input.advance_table_touch_hold(&scene, &layout, hold));
    let outcome = input.end_scroll_gesture(&scene, &layout, up, hold);
    assert!(!outcome.tap && outcome.control.is_none());
    let (scrolled, _) = prepare(&ui, &input);
    assert!(
        scrolled
            .at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row
            > 0
    );

    input = Interaction::default();
    begin(&mut input);
    assert!(input.advance_table_touch_hold(&scene, &layout, hold));
    assert!(input.cancel_table_drag_selection());
    let outcome = input.end_scroll_gesture(&scene, &layout, start, hold);
    assert!(!outcome.tap && outcome.control.is_none());

    begin(&mut input);
    assert!(input.advance_table_touch_hold(&scene, &layout, hold));
    ui.model_records().sort_by(|left, right| left.cmp(right));
    let (scene, layout) = prepare(&ui, &input);
    let node = scene.at_path(&path).unwrap();
    assert!(
        input
            .table_drag_preview(&path, node, layout.at_path(&path).unwrap())
            .is_empty()
    );
    let outcome = input.end_scroll_gesture(&scene, &layout, start, hold);
    assert!(!outcome.tap && outcome.control.is_none());
    assert_eq!(ui.get_selected_count(), 0);
}

#[test]
fn table_selection_handles_resize_the_range_with_touch_and_mouse() {
    let mut ui = TableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_records(["d", "c", "b", "a"].map(str::to_owned).to_vec());
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let prepare = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let cell = |layout: &xrack_layout::LayoutNode, row: usize, column: usize| {
        let item = layout.at_path(&path).unwrap();
        let column = item.table.as_ref().unwrap().columns[column];
        Point {
            x: column.x + column.width * 0.5,
            y: item.children[row].bounds.y + 16.0,
        }
    };
    let handles =
        |input: &Interaction, scene: &xrack_runtime::Node, layout: &xrack_layout::LayoutNode| {
            input
                .table_selection_handles(
                    &path,
                    scene.at_path(&path).unwrap(),
                    layout.at_path(&path).unwrap(),
                )
                .map(|rect| Point {
                    x: rect.x + rect.width * 0.5,
                    y: rect.y + rect.height * 0.5,
                })
                .collect::<Vec<_>>()
        };
    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    let start = cell(&layout, 2, 0);
    let end = cell(&layout, 0, 1);
    let now = Instant::now();
    let hold = now + Duration::from_millis(500);
    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
    assert!(input.advance_table_touch_hold(&scene, &layout, hold));
    assert!(input.move_scroll_gesture(&scene, &layout, end, hold));
    assert!(handles(&input, &scene, &layout).is_empty());
    let action = input
        .end_scroll_gesture(&scene, &layout, end, hold)
        .control
        .unwrap();
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_selected_count(), 6);

    let (scene, layout) = prepare(&ui, &input);
    let [top_left, _] = handles(&input, &scene, &layout).try_into().unwrap();
    assert!(input.begin_scroll_gesture(&scene, &layout, top_left, hold, ScrollGestureKind::Touch));
    assert!(input.touch_table_selection_claimed());
    let outcome = input.end_scroll_gesture(&scene, &layout, top_left, hold);
    assert!(!outcome.tap && outcome.control.is_none());
    assert!(input.begin_scroll_gesture(&scene, &layout, top_left, hold, ScrollGestureKind::Touch));
    assert!(input.touch_table_selection_claimed());
    let end = cell(&layout, 1, 1);
    assert!(input.move_scroll_gesture(&scene, &layout, end, hold));
    assert_eq!(ui.get_selected_count(), 6);
    let action = input
        .end_scroll_gesture(&scene, &layout, end, hold)
        .control
        .unwrap();
    assert_eq!(
        action.action,
        ControlAction::TableSelection(TableSelectionAction::DragRange {
            anchor: (2, 1),
            end: (1, 1),
            additive: false,
        })
    );
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_selected_count(), 2);

    let (scene, layout) = prepare(&ui, &input);
    let [_, bottom_right] = handles(&input, &scene, &layout).try_into().unwrap();
    input.pointer_move(&scene, &layout, bottom_right);
    assert!(input.press_table_selection_handle(&scene, &layout));
    input.pointer_move(&scene, &layout, cell(&layout, 3, 1));
    assert!(input.move_table_drag_selection(&layout, hold));
    let action = input.finish_table_drag_selection(&scene, &layout).unwrap();
    assert_eq!(
        action.action,
        ControlAction::TableSelection(TableSelectionAction::DragRange {
            anchor: (1, 1),
            end: (3, 1),
            additive: false,
        })
    );
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_selected_count(), 3);

    let (scene, layout) = prepare(&ui, &input);
    let [top_left, _] = handles(&input, &scene, &layout).try_into().unwrap();
    input.pointer_move(&scene, &layout, top_left);
    assert!(input.press_table_selection_handle(&scene, &layout));
    ui.model_records().sort_by(|left, right| left.cmp(right));
    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, cell(&layout, 0, 0));
    assert!(input.finish_table_drag_selection(&scene, &layout).is_none());
    assert!(handles(&input, &scene, &layout).is_empty());
    assert_eq!(ui.get_selected_count(), 3);
}

#[test]
fn record_row_heights_keep_virtual_anchors_and_manual_table_overrides() {
    use table_ui::{LogRow, ProjectedRowsDemo};
    use xrack_runtime::Length;

    let mut ui = ProjectedRowsDemo::new();
    ui.set_entries(
        (0..50_000)
            .map(|index| LogRow {
                message: index.to_string(),
                severity: "info".into(),
                height: Length(if index == 30_000 { 64.0 } else { 0.0 }),
            })
            .collect(),
    );
    let model = ui.model_entries();
    let mut driver = UiDriver::new(ui, FixedText, Size::new(660.0, 310.0));
    driver.update(|ui| ui.invoke_center_row(30_000));
    let offset = driver.component().get_offset();
    let anchor = driver.node("table").children[0].row_key;
    assert!(driver.node("table").children.len() < 10);

    let previous = driver.component().render_shared();
    let mut unrelated = model.row(49_999).unwrap();
    unrelated.message = "Updated text".into();
    assert!(model.set_row(49_999, unrelated));
    assert!(std::rc::Rc::ptr_eq(
        &previous,
        &driver.component().render_shared()
    ));
    driver.update(|_| {
        let mut first = model.row(0).unwrap();
        first.height = Length(96.0);
        assert!(model.set_row(0, first));
    });
    assert_eq!(driver.component().get_offset(), Length(offset.0 - 64.0));
    assert_eq!(driver.node("table").children[0].row_key, anchor);
    assert_eq!(
        driver
            .node("list")
            .list_view()
            .row_heights
            .as_ref()
            .unwrap()
            .height(0),
        96.0
    );

    driver.update(|ui| ui.invoke_set_height(30_000, Length(80.0)));
    driver.update(|_| {
        let mut row = model.row(30_000).unwrap();
        row.height = Length(120.0);
        assert!(model.set_row(30_000, row));
    });
    assert_eq!(
        driver
            .node("table")
            .list_view()
            .row_heights
            .as_ref()
            .unwrap()
            .height(30_000),
        80.0
    );
    assert_eq!(
        driver
            .node("list")
            .list_view()
            .row_heights
            .as_ref()
            .unwrap()
            .height(30_000),
        120.0
    );
    driver.update(|ui| ui.invoke_set_height(30_000, Length(-1.0)));
    assert_eq!(
        driver
            .node("table")
            .list_view()
            .row_heights
            .as_ref()
            .unwrap()
            .height(30_000),
        120.0
    );
}

#[test]
fn programmatic_heights_position_unmaterialized_rows_and_drive_page_navigation() {
    use xrack_runtime::{Length, ScrollRequests};

    let mut ui = StandardTableDemo::new();
    ui.set_inventory(vec![InventoryRow::default(); 1_000]);
    ui.invoke_set_height(0, Length(160.0));
    ui.invoke_set_height(899, Length(80.0));
    let path = [0, 1];
    let viewport = Size::new(620.0, 380.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    ui.set_current(0);
    let (scene, layout) = prepare(&ui, &input);
    assert!(scene.at_path(&path).unwrap().children.len() < 10);
    input.focus_next(&scene, &layout, false);
    let body_height = layout
        .at_path(&path)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .body
        .height;
    let expected = 1 + ((body_height - 160.0).max(0.0) / 32.0).floor() as usize;
    let page = input
        .list_key(&scene, &layout, NavigationKey::PageDown)
        .unwrap();
    assert_eq!(page.action, ControlAction::Select(expected));
    let requests = ScrollRequests::default();
    {
        let _scope = requests.enter();
        ui.invoke_center_row(900);
    }
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.apply_scroll_requests(&scene, &layout, requests.drain()));
    let (scene, layout) = prepare(&ui, &input);
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let list = scene.at_path(&path).unwrap().list_view().metrics.unwrap();
    let row = layout
        .at_path(&[0, 1, 900 - list.first_row])
        .unwrap()
        .bounds;
    assert!(
        (row.y + row.height / 2.0 - (geometry.body.y + geometry.body.height / 2.0)).abs() < 0.01
    );
    let offset = geometry.body.height;
    assert!(
        (layout.at_path(&path).unwrap().scroll.unwrap().offset
            - (900.0 * 32.0 + 176.0 + (32.0 - offset) / 2.0))
            .abs()
            < 0.01
    );
    ui.invoke_set_height(899, Length(-1.0));
    let scene = ui.render_shared();
    let heights = scene
        .at_path(&path)
        .unwrap()
        .list_view()
        .row_heights
        .as_ref()
        .unwrap();
    assert_eq!(heights.height(899), 32.0);
}

#[test]
fn row_headers_share_virtual_rows_freeze_and_select_across_offscreen_columns() {
    let mut ui = StandardTableDemo::new();
    ui.set_row_header_size(xrack_runtime::Length(88.0));
    ui.set_resize_rows(true);
    ui.set_move_rows(true);
    ui.set_pinned(1);
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(
        (0..1000)
            .map(|units| InventoryRow {
                units,
                name: format!("Device {units}"),
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.invoke_move_visible_column(3, 0);
    ui.invoke_set_height(0, xrack_runtime::Length(58.0));
    let path = [0, 1];
    let viewport = Size::new(490.0, 330.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    let item = layout.at_path(&path).unwrap();
    let geometry = item.table.as_ref().unwrap();
    let gutter = geometry.row_header;
    let frozen = geometry.columns[3];
    let scrolling = geometry.columns[1];
    assert!(geometry.is_frozen(3));
    assert_eq!(geometry.body.x, gutter.x + gutter.width);
    assert_eq!(geometry.header.x, geometry.body.x);
    assert_eq!(item.children[0].bounds.height, 58.0);
    assert_eq!(table.children[0].text("row-header-text"), Some("Device 0"));
    assert!(input.accessibility_scroll_to(&layout, &path, Orientation::Horizontal, 120.0));
    let (mut scene, mut layout) = prepare(&ui, &input);
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert_eq!(geometry.row_header, gutter);
    assert_eq!(geometry.columns[3], frozen);
    assert!(geometry.columns[1].x < scrolling.x);

    for (slot, operation, count) in [
        (0, RowSelection::Replace, 4),
        (1, RowSelection::Extend, 8),
        (0, RowSelection::Toggle, 4),
    ] {
        let row = layout.at_path(&path).unwrap().children[slot].bounds;
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: gutter.x + 16.0,
                y: row.y + 16.0,
            },
        );
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        let action = input
            .select_group_option_with_selection(&scene, &layout, &target, operation)
            .unwrap();
        assert_eq!(action.path, path);
        assert!(ui.control_at(&scene, &action.path, action.action));
        (scene, layout) = prepare(&ui, &input);
        let table = scene.at_path(&path).unwrap();
        assert_eq!(table.list_view().selection.as_ref().unwrap().len(), count);
    }
    let item = layout.at_path(&path).unwrap();
    let row = item.children[0].bounds;
    let grip = Point {
        x: gutter.x + 16.0,
        y: row.y + row.height - 1.0,
    };
    input.pointer_move(&scene, &layout, grip);
    assert!(input.table_row_resize_cursor());
    input.pointer_press_in_scene(&scene, &layout);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            y: grip.y + 12.0,
            ..grip
        },
    );
    let resize = input.table_row_resize_drag(&scene, &layout).unwrap();
    assert!(ui.control_at(&scene, &resize.path, resize.action));
    assert!(input.finish_table_resize());
    (scene, layout) = prepare(&ui, &input);
    assert_eq!(
        layout.at_path(&path).unwrap().children[0].bounds.height,
        70.0
    );

    let now = Instant::now();
    let start = Point {
        x: gutter.x + 16.0,
        y: gutter.y + 86.0,
    };
    let end = Point {
        y: start.y - 90.0,
        ..start
    };
    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
    assert!(input.table_touch_hold_deadline().is_some());
    assert!(input.move_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(80)));
    assert!(input.table_touch_hold_deadline().is_none());
    assert!(!input.table_row_move_claimed());
    let (scene, layout) = prepare(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    let first = table.list_view().metrics.unwrap().first_row;
    assert!(first > 0);
    assert!(table.children.len() < 12);
    assert_eq!(
        table.children[0].text("row-header-text"),
        Some(format!("Device {first}").as_str())
    );
    assert_eq!(
        layout
            .at_path(&path)
            .unwrap()
            .table
            .as_ref()
            .unwrap()
            .row_header,
        gutter
    );
}

#[test]
fn table_multi_selection_follows_records_and_rejects_stale_viewports() {
    let mut ui = TableDemo::new();
    ui.set_records(["a", "b", "c", "d", "e", "f"].map(str::to_owned).to_vec());
    let model = ui.model_records();
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let indices = |ui: &TableDemo| {
        ui.render_shared()
            .at_path(&path)
            .unwrap()
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .indices(&model)
    };
    let mut input = Interaction::default();
    let click = |ui: &mut TableDemo, input: &mut Interaction, row: usize, operation| {
        let (scene, layout) = render(ui, input);
        input.reconcile(&scene, &layout);
        let item = layout.at_path(&path).unwrap();
        let bounds = item.children[row].bounds;
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: bounds.x + 30.0,
                y: bounds.y + 10.0,
            },
        );
        input.pointer_press();
        let target = input.pointer_release_target().unwrap();
        let action = input
            .select_group_option_with_selection(&scene, &layout, &target, operation)
            .unwrap();
        assert_eq!(
            action.action,
            ControlAction::TableSelection(TableSelectionAction::Row {
                index: row,
                operation
            })
        );
        assert!(ui.control_at(&scene, &action.path, action.action));
    };
    click(&mut ui, &mut input, 1, RowSelection::Replace);
    click(&mut ui, &mut input, 3, RowSelection::Toggle);
    assert_eq!(indices(&ui), [1, 3]);
    click(&mut ui, &mut input, 5, RowSelection::Extend);
    assert_eq!(indices(&ui), [3, 4, 5]);
    click(&mut ui, &mut input, 1, RowSelection::AddRange);
    assert_eq!(indices(&ui), [1, 2, 3, 4, 5]);
    click(&mut ui, &mut input, 2, RowSelection::Toggle);
    assert_eq!(indices(&ui), [1, 3, 4, 5]);
    assert_eq!(ui.get_selected_count(), 4);

    let stale = ui.render_shared();
    assert!(model.sort_by(|a, b| b.cmp(a)));
    assert_eq!(indices(&ui), [0, 1, 2, 4]);
    let replace = ControlAction::TableSelection(TableSelectionAction::Row {
        index: 0,
        operation: RowSelection::Replace,
    });
    assert!(!ui.control_at(&stale, &path, replace));
    assert_eq!(indices(&ui), [0, 1, 2, 4]);

    // The range anchor still identifies "c", now at index 3.
    click(&mut ui, &mut input, 2, RowSelection::Extend);
    assert_eq!(indices(&ui), [2, 3]);
    assert!(model.insert(0, "new".into()));
    assert_eq!(indices(&ui), [3, 4]);
    assert_eq!(model.remove(3).as_deref(), Some("d"));
    assert_eq!(indices(&ui), [3]);
    let (scene, _) = render(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    assert!(table.children[3].boolean("selected", false));
    assert!(!table.children[2].boolean("selected", false));
    ui.set_records(vec!["c".into()]);
    assert!(
        ui.render_shared()
            .at_path(&path)
            .unwrap()
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .keys()
            .is_empty()
    );
}

#[test]
fn table_keyboard_selection_keeps_offscreen_rows_and_separates_current_row() {
    let mut ui = TableDemo::new();
    ui.set_records((0..10_000).map(|row| format!("Row {row}")).collect());
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = render(&ui, &input);
    input.focus_next(&scene, &layout, false);
    let first = input
        .list_key_with_selection(&scene, &layout, NavigationKey::Home, RowSelection::Replace)
        .unwrap();
    assert!(ui.control_at(&scene, &first.path, first.action));
    let (scene, layout) = render(&ui, &input);
    let range = input
        .list_key_with_selection(&scene, &layout, NavigationKey::End, RowSelection::Extend)
        .unwrap();
    assert!(ui.control_at(&scene, &range.path, range.action));
    let (scene, _) = render(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    assert_eq!(ui.get_current(), 9_999);
    assert_eq!(
        table.list_view().selection.as_ref().unwrap().keys().len(),
        10_000
    );
    assert!(table.children.len() < 12);
    assert!(table.children.last().unwrap().boolean("current", false));

    let toggle = input
        .table_selection_key(&scene, TableSelectionKey::Toggle)
        .unwrap();
    assert!(ui.control_at(&scene, &toggle.path, toggle.action));
    assert_eq!(ui.get_current(), 9_999);
    assert_eq!(ui.get_selected_count(), 9_999);
    let (scene, layout) = render(&ui, &input);
    assert!(
        !scene
            .at_path(&path)
            .unwrap()
            .children
            .last()
            .unwrap()
            .boolean("selected", false)
    );
    let movement = input
        .list_key_with_selection(&scene, &layout, NavigationKey::Home, RowSelection::Move)
        .unwrap();
    assert!(ui.control_at(&scene, &movement.path, movement.action));
    assert_eq!(ui.get_current(), 0);
    assert_eq!(ui.get_selected_count(), 9_999);
    let (scene, _) = render(&ui, &input);
    let select_all = input
        .table_selection_key(&scene, TableSelectionKey::All)
        .unwrap();
    assert!(ui.control_at(&scene, &select_all.path, select_all.action));
    assert_eq!(ui.get_selected_count(), 10_000);
    let model = ui.model_records();
    model.push("added later".into());
    let (scene, _) = render(&ui, &input);
    assert!(
        !scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .keys()
            .contains(&model.row_key(10_000).unwrap())
    );
    let clear = input
        .table_selection_key(&scene, TableSelectionKey::Clear)
        .unwrap();
    assert!(ui.control_at(&scene, &clear.path, clear.action));
    assert_eq!(ui.get_selected_count(), 0);
    assert_eq!(ui.get_current(), 0);
}

#[test]
fn table_commands_keep_the_current_cell_independent_from_the_selection() {
    let mut component = StandardTableDemo::new();
    component.set_inventory(
        (0..3)
            .map(|units| InventoryRow {
                name: format!("Device {units}"),
                units,
                available: true,
                refreshed: Time::default(),
            })
            .collect(),
    );
    component.set_target(SelectionTarget::Cells);
    component.set_selection_tools(true);
    let mut ui = UiDriver::new(component, FixedText, Size::new(620.0, 380.0));
    assert_eq!(ui.component().get_selected_items(), 0);
    assert!(!ui.component().get_has_selection());
    ui.click("select-block");
    assert_eq!(ui.component().get_selected_items(), 4);
    assert!(ui.component().get_has_selection());
    assert_eq!(
        (
            ui.component().get_current(),
            ui.component().get_current_column()
        ),
        (1, 1)
    );
    assert_eq!(ui.component().get_cell_changes(), 1);
    let selection = ui.component().table_selection("inventory-table").unwrap();
    let key = ui.component().model_inventory().row_key(0).unwrap();
    assert!(selection.contains_cell(key, 0));
    ui.click("move-cursor");
    assert_eq!(
        (
            ui.component().get_current(),
            ui.component().get_current_column()
        ),
        (2, 2)
    );
    assert_eq!(ui.component().get_selected_items(), 4);
    assert_eq!(ui.component().get_cell_changes(), 2);
    ui.update(|view| view.invoke_move_visible_column(0, 3));
    assert!(
        ui.component()
            .table_selection("inventory-table")
            .unwrap()
            .contains_cell(key, 0)
    );
    ui.click("clear-selection");
    assert_eq!(ui.component().get_selected_items(), 0);
    assert!(!ui.component().get_has_selection());
    assert_eq!(
        (
            ui.component().get_current(),
            ui.component().get_current_column()
        ),
        (2, 2)
    );
    assert_eq!(ui.component().get_cell_changes(), 2);

    ui.update(|view| {
        assert!(view.select_table(
            "inventory-table",
            TableSelectionAction::Cell {
                row: 0,
                column: 3,
                operation: RowSelection::Replace,
            }
        ));
        assert!(view.model_inventory().sort_by(|a, b| b.units.cmp(&a.units)));
    });
    assert!(
        ui.component()
            .table_selection("inventory-table")
            .unwrap()
            .contains_cell(key, 3)
    );
    ui.update(|view| {
        assert_eq!(view.model_inventory().remove(2).unwrap().units, 0);
    });
    assert_eq!(ui.component().get_selected_items(), 0);
}

#[test]
fn clearing_a_single_row_selection_keeps_the_row_cursor() {
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        (0..3)
            .map(|units| InventoryRow {
                name: units.to_string(),
                units,
                available: true,
                refreshed: Time::default(),
            })
            .collect(),
    );
    ui.set_target(SelectionTarget::Rows);
    ui.set_multiple(false);
    ui.set_current(1);
    assert_eq!(ui.table_selection("inventory-table").unwrap().len(), 1);
    assert!(
        ui.render_shared()
            .find("inventory-table")
            .unwrap()
            .list_view()
            .selection
            .is_none()
    );
    assert!(ui.select_table("inventory-table", TableSelectionAction::Clear));
    assert_eq!(ui.get_current(), 1);
    assert!(ui.table_selection("inventory-table").unwrap().is_empty());
    let scene = ui.render_shared();
    assert!(
        scene
            .find("inventory-table")
            .unwrap()
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn table_row_windows_remain_bounded_while_freezing_resizing_and_jumping() {
    let mut ui = StandardTableDemo::new();
    ui.set_resize_rows(true);
    ui.set_inventory(
        (0..4096)
            .map(|index| InventoryRow {
                name: format!("row {index}"),
                ..InventoryRow::default()
            })
            .collect(),
    );
    let model = ui.model_inventory();
    let mut d = UiDriver::new(ui, FixedText, Size::new(620., 380.));
    let mut seed = 0x9717_a017u32;
    for step in 0..256 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let index = (seed as usize) % 4096;
        let frozen = ((seed >> 15) % 5) as usize;
        d.update(|ui| {
            ui.set_pinned_rows(frozen as i64);
            ui.set_pinned(i64::from(seed % 2));
            ui.invoke_set_height(0, xrack_runtime::Length(18. + f64::from(seed % 31)));
            ui.invoke_center_row(index as i64);
        });
        let table = d.node("inventory-table");
        assert_eq!(table.list_view().frozen_row_count, frozen, "step {step}");
        assert!(table.children.len() <= 18, "step {step}");
        let mut previous = None;
        for (slot, row) in table.children.iter().enumerate() {
            let logical = table.row_for_slot(slot).unwrap();
            assert_eq!(table.slot_for_row(logical), Some(slot));
            assert!(
                previous.is_none_or(|i| logical > i),
                "overlap at step {step}"
            );
            assert_eq!(
                row.row_key,
                model.row_key(logical),
                "wrong key at step {step}"
            );
            if slot < frozen {
                assert_eq!(logical, slot);
            }
            previous = Some(logical);
        }
        assert!(
            table.slot_for_row(index).is_some(),
            "missing requested index {index} at step {step}"
        );
    }
}
