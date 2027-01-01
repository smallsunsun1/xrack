use crate::*;

#[test]
fn source_table_scroll_follows_the_captured_record_through_insertion_and_sorting() {
    use table_ui::{RowVisibilityDemo, RowVisibilityFlags, RowVisibilityRecord};
    use xrack_runtime::{ControlAction, ScrollRequests};

    let mut ui = RowVisibilityDemo::new();
    ui.set_records(
        (0..80)
            .map(|index| RowVisibilityRecord {
                name: format!("Record {index}"),
                rank: 80 - index,
                flags: RowVisibilityFlags {
                    shown: index % 7 != 1,
                },
            })
            .collect(),
    );
    let model = ui.model_records();
    let source = 51;
    let key = model.row_key(source).unwrap();
    let mut input = Interaction::default();
    let requests = ScrollRequests::default();
    let viewport = Size::new(720.0, 320.0);
    let prepare = |ui: &RowVisibilityDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    {
        let _active = requests.enter();
        ui.invoke_locate_source_row(source as i64);
        ui.invoke_locate_source_cell(source as i64, 1);
    }
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(&scene, &[2], ControlAction::SortColumn(1)));
    model.insert(
        0,
        RowVisibilityRecord {
            name: "Inserted".into(),
            rank: 100,
            flags: RowVisibilityFlags { shown: true },
        },
    );
    let shifted = model.row_index(key).unwrap();
    assert_eq!(shifted, source + 1);
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.apply_scroll_requests(&scene, &layout, requests.drain()));
    let (scene, layout) = prepare(&ui, &input);
    for path in [[1, 0], [2, 0]] {
        assert_eq!(scene.at_path(&path).unwrap().row_key, Some(key));
    }
    assert!(
        layout
            .at_path(&[2])
            .unwrap()
            .table
            .as_ref()
            .unwrap()
            .horizontal
            .offset
            > 0.0
    );

    {
        let _active = requests.enter();
        ui.invoke_locate_source_cell(shifted as i64, 1);
    }
    let mut target = model.row(shifted).unwrap();
    target.flags.shown = false;
    model.set_row(shifted, target);
    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    assert!(!input.apply_scroll_requests(&scene, &layout, requests.drain()));
    let table = layout.at_path(&[2]).unwrap();
    assert_eq!(table.scroll.unwrap().offset, 0.0);
    assert_eq!(table.table.as_ref().unwrap().horizontal.offset, 0.0);

    {
        let _active = requests.enter();
        ui.invoke_locate_source_cell(shifted as i64, 1);
    }
    model.remove(shifted);
    let (scene, layout) = prepare(&ui, &input);
    assert!(!input.apply_scroll_requests(&scene, &layout, requests.drain()));
}

#[test]
fn source_cell_selection_follows_table_sorting_and_filters() {
    use table_ui::RowVisibilityDemo;
    use xrack_runtime::ControlAction;

    let mut ui = RowVisibilityDemo::new();
    let model = ui.model_records();
    let first = model.row_key(0).unwrap();
    let second = model.row_key(1).unwrap();
    ui.set_inspected_source(0);
    assert_eq!(ui.get_custom_visible(), 0);
    assert_eq!(ui.get_standard_visible(), 0);
    assert_eq!(ui.get_standard_source(), 0);
    let (scene, _) = prepare_scene_with_input(
        &ui,
        ui.render_shared(),
        Size::new(720.0, 320.0),
        &mut FixedText,
        &Interaction::default(),
    );
    assert!(ui.control_at(&scene, &[2], ControlAction::SortColumn(1)));
    assert_eq!(ui.get_custom_visible(), 0);
    assert_eq!(ui.get_standard_visible(), 1);
    assert_eq!(ui.get_standard_source(), 1);
    ui.invoke_select_source(0, 1);
    assert!(
        ui.table_selection("standard")
            .unwrap()
            .contains_cell(first, 1)
    );

    ui.set_query("Workstation".into());
    assert_eq!(ui.get_standard_visible(), -1);
    assert_eq!(ui.get_standard_source(), 1);
    ui.invoke_select_source(1, 0);
    ui.invoke_select_source(0, 1);
    ui.invoke_select_source(-1, 1);
    assert!(
        ui.table_selection("standard")
            .unwrap()
            .contains_cell(second, 0)
    );
    ui.set_query("".into());
    let mut record = model.row(0).unwrap();
    record.flags.shown = false;
    model.set_row(0, record);
    assert_eq!(ui.get_custom_visible(), -1);
    assert_eq!(ui.get_standard_visible(), -1);
    ui.set_inspected_view(12);
    assert_eq!(ui.get_standard_source(), -1);
}

#[test]
fn wide_table_projects_only_visible_cells_and_copies_offscreen_columns() {
    use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
    use table_ui::WideTableDemo;
    use xrack_layout::FrameCache;
    use xrack_runtime::{ControlAction, Orientation, RowSelection, TableSelectionAction};

    let mut ui = WideTableDemo::new();
    let calls = Rc::new(RefCell::new(BTreeMap::new()));
    let count = calls.clone();
    ui.on_cell_text(move |row, column| {
        *count.borrow_mut().entry((row, column)).or_insert(0) += 1;
        format!("{row}:{column}")
    });
    let table = [1];
    let viewport = Size::new(620.0, 320.0);
    let mut input = Interaction::default();
    let mut cache = FrameCache::default();
    let mut prepare = |ui: &WideTableDemo, input: &Interaction| {
        cache.prepare(ui.render_shared(), viewport, input, |base| {
            prepare_scene_with_input(ui, base, viewport, &mut FixedText, input)
        })
    };
    let frame = prepare(&ui, &input);
    let layout = frame.layout();
    let sheet = frame.item_at(&table).unwrap().node;
    let first = &sheet.children[0].children[0];
    let visible = first
        .children
        .iter()
        .filter(|cell| cell.is_visible())
        .count();
    assert_eq!(sheet.list_view().metrics.unwrap().row_count, 50_000);
    assert_eq!(first.children.len(), 5);
    assert_eq!(layout.at_path(&[1, 0, 0]).unwrap().children.len(), 5);
    assert_eq!(
        first
            .table_columns()
            .window
            .logical_len(first.children.len()),
        12
    );
    assert_eq!(visible, 5);
    assert_eq!(calls.borrow().len(), sheet.children.len() * visible);
    assert!(first.child_at(11).is_none());
    assert!(calls.borrow().keys().all(|&(_, column)| column < 5));

    let maximum = layout
        .at_path(&table)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .horizontal
        .max_offset;
    assert!(input.accessibility_scroll_to(layout, &table, Orientation::Horizontal, maximum));
    let frame = prepare(&ui, &input);
    let first = frame.item_at(&[1, 0, 0]).unwrap();
    assert_eq!(first.child_at(0).unwrap().node.text("text"), Some("0:0"));
    assert!(frame.item_at(&[1, 0, 0, 1]).is_none());
    let last = frame.item_at(&[1, 0, 0, 11]).unwrap();
    assert_eq!(last.node.text("text"), Some("0:11"));
    assert!(last.layout.visible);
    assert_eq!(calls.borrow()[&(0, 0)], 1);

    assert!(input.accessibility_scroll_to(frame.layout(), &table, Orientation::Horizontal, 0.0));
    let frame = prepare(&ui, &input);
    assert_eq!(
        frame.item_at(&[1, 0, 0, 1]).unwrap().node.text("text"),
        Some("0:1")
    );
    assert_eq!(calls.borrow()[&(0, 1)], 1);
    assert!(ui.control_at(
        frame.scene(),
        &table,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 400,
            column: 11,
            operation: RowSelection::Replace
        })
    ));
    let frame = prepare(&ui, &input);
    assert_eq!(
        ui.copy_table_at(frame.scene(), &table, &[11]).as_deref(),
        Some("400:11")
    );
    assert_eq!(
        ui.list_rows(&table, 0..1)[0].children[11].text("text"),
        Some("0:11")
    );
    let frame = prepare(&ui, &input);
    assert!(frame.item_at(&[1, 0, 0, 11]).is_none());
    assert!(ui.control_at(
        frame.scene(),
        &table,
        ControlAction::MoveColumn { from: 11, to: 1 }
    ));
    let frame = prepare(&ui, &input);
    let (scene, layout) = frame.parts();
    let columns = layout.at_path(&table).unwrap().table.as_ref().unwrap();
    assert_eq!(
        columns.visual_columns().take(2).collect::<Vec<_>>(),
        [0, 11]
    );
    assert_eq!(
        scene.at_path(&[1, 0, 0, 11]).unwrap().text("text"),
        Some("0:11")
    );
    assert!(scene.at_path(&[1, 0, 0, 4]).is_none());
    let far = [1, 0, 0, 11];
    let cell = layout.at_path(&far).unwrap().bounds;
    input.pointer_move(
        scene,
        layout,
        Point {
            x: cell.x + 10.0,
            y: cell.y + 8.0,
        },
    );
    assert_eq!(input.hovered.as_ref().unwrap().path, far);
}

#[test]
fn custom_table_cells_share_model_identity_and_keep_local_state_through_scroll_and_sort() {
    let mut ui = DelegateTableDemo::new();
    ui.set_records(
        (0..200)
            .map(|index| StockRow {
                name: format!("{index:03}"),
                units: index,
                available: true,
                ..StockRow::default()
            })
            .collect(),
    );
    let model = ui.model_records();
    let key = model.row_key(0).unwrap();
    let table = [0, 1];
    let text = [0, 1, 0, 0, 0, 0];
    let star = [0, 1, 0, 0, 0, 1];
    let spin = [0, 1, 0, 0, 1, 0, 0];
    let checkbox = [0, 1, 0, 0, 2];
    let mut input = Interaction::default();
    let prepare = |ui: &DelegateTableDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(620.0, 338.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    let bounds = layout.at_path(&star).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + bounds.width / 2.0,
            y: bounds.y + bounds.height / 2.0,
        },
    );
    input.pointer_press_in_scene(&scene, &layout);
    let hit = input.pointer_release_target().unwrap();
    assert_eq!(hit.path, star);
    let selection = input
        .table_delegate_selection(&scene, &layout, &hit, RowSelection::Replace)
        .unwrap();
    assert_eq!(
        selection.action,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace,
        })
    );
    assert!(ui.control_at(&scene, &selection.path, selection.action));
    assert_eq!(ui.get_selected_row(), 0);
    assert!(ui.dispatch_at(&scene, &star, "clicked"));
    assert!(ui.edit_at(&scene, &text, "000!".into()));
    // A reused scene still resolves the same live row and supplies its latest value.
    assert!(ui.dispatch_at(&scene, &text, "accepted"));
    assert_eq!(ui.get_committed_name(), "000!");
    assert!(ui.control_at(&scene, &spin, ControlAction::Spin(SpinAction::Increase)));
    assert_eq!(ui.get_committed_units(), 1);
    assert!(ui.dispatch_at(&scene, &checkbox, "clicked"));
    assert!(!model.row(0).unwrap().available);

    let (selected, layout) = prepare(&ui, &input);
    assert_eq!(
        ui.copy_table_at(&selected, &table, &[0, 1, 2]).as_deref(),
        Some("000!")
    );
    assert_eq!(selected.at_path(&star).unwrap().text("text"), Some("★ 1"));
    assert!(input.accessibility_scroll_to(&layout, &table, Orientation::Vertical, 4_000.0));
    let (away, layout) = prepare(&ui, &input);
    assert!(
        away.at_path(&table)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row
            > 0
    );
    assert!(away.at_path(&table).unwrap().children.len() < 15);

    assert!(model.sort_by(|a, b| b.name.cmp(&a.name)));
    assert!(!ui.dispatch_at(&selected, &star, "clicked"));
    assert!(input.accessibility_scroll_to(&layout, &table, Orientation::Vertical, 100_000.0));
    let (moved, _) = prepare(&ui, &input);
    assert_eq!(model.row_key(199), Some(key));
    let slot = 199
        - moved
            .at_path(&table)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row;
    assert_eq!(
        moved.at_path(&[0, 1, slot, 0, 0, 1]).unwrap().text("text"),
        Some("★ 1")
    );
    assert!(ui.dispatch_at(&moved, &[0, 1, slot, 0, 0, 0], "accepted"));
    assert_eq!(ui.get_committed_row(), 199);
    assert_eq!(ui.get_committed_name(), "000!");
}

#[test]
fn table_drag_selection_cancels_cleanly_and_rejects_a_reordered_model() {
    let mut ui = TableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_records(["c", "b", "a"].map(str::to_owned).to_vec());
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let prepare = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let initial = ui.render_shared();
    assert!(ui.control_at(
        &initial,
        &path,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 1,
            operation: RowSelection::Replace
        })
    ));
    let (scene, layout) = prepare(&ui, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    let start = Point {
        x: table.columns[0].x + 20.0,
        y: item.children[1].bounds.y + 16.0,
    };
    let end = Point {
        x: start.x,
        y: item.children[2].bounds.y + 16.0,
    };
    let begin = |input: &mut Interaction| {
        input.pointer_move(&scene, &layout, start);
        input.pointer_press_in_scene(&scene, &layout);
        assert!(input.arm_table_drag_selection(&scene, &layout, true));
        input.pointer_move(&scene, &layout, end);
        assert!(input.move_table_drag_selection(&layout, Instant::now()));
        assert!(input.is_focused(&path));
    };
    begin(&mut input);
    assert!(input.cancel_table_drag_selection());
    assert!(input.pointer_release_target().is_none());
    assert_eq!(ui.get_selected_count(), 1);

    begin(&mut input);
    let released = input.finish_table_drag_selection(&scene, &layout).unwrap();
    assert!(ui.control_at(&scene, &released.path, released.action));
    assert_eq!(ui.get_selected_count(), 3);

    begin(&mut input);
    ui.model_records().sort_by(|a, b| a.cmp(b));
    let (scene, layout) = prepare(&ui, &input);
    let node = scene.at_path(&path).unwrap();
    assert!(
        input
            .table_drag_preview(&path, node, layout.at_path(&path).unwrap())
            .is_empty()
    );
    assert!(input.finish_table_drag_selection(&scene, &layout).is_none());
    assert_eq!(ui.get_selected_count(), 3);
}

#[test]
fn standard_table_filter_preserves_hidden_selection_height_and_manual_order() {
    let mut ui = StandardTableDemo::new();
    ui.set_filter_tools(true);
    ui.set_move_rows(true);
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(
        ["Device A", "Server B", "Server C", "Device D"]
            .into_iter()
            .map(|name| InventoryRow {
                name: name.into(),
                ..InventoryRow::default()
            })
            .collect(),
    );
    let model = ui.model_inventory();
    let keys: Vec<_> = (0..4).map(|row| model.row_key(row).unwrap()).collect();
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace,
        }
    ));
    ui.invoke_set_height(0, xrack_runtime::Length(72.0));
    ui.invoke_move_visible_row(0, 2);
    let mut driver = UiDriver::new(ui, FixedText, Size::new(620.0, 380.0));
    let displayed = |driver: &UiDriver<StandardTableDemo, FixedText>| {
        driver
            .node("inventory-table")
            .children
            .iter()
            .map(|row| row.row_key.unwrap())
            .collect::<Vec<_>>()
    };
    let table = [0, 1];
    assert_eq!(displayed(&driver), [keys[1], keys[2], keys[0], keys[3]]);
    driver.click("filter-inventory");
    driver.fill_focused("  seRVer  ");
    assert_eq!(displayed(&driver), [keys[1], keys[2]]);
    assert_eq!(model.len(), 4);
    assert_eq!(driver.component().get_selected_items(), 1);
    assert!(
        driver
            .component()
            .table_selection("inventory-table")
            .unwrap()
            .contains_cell(keys[0], 0)
    );
    assert!(
        driver
            .component()
            .copy_table_at(driver.scene(), &table, &[0])
            .is_none()
    );
    assert!(!driver.node("inventory-table").boolean("movable-rows", true));
    driver.update(|ui| ui.invoke_move_visible_row(0, 1));
    assert_eq!(displayed(&driver), [keys[1], keys[2]]);

    driver.update(|ui| ui.set_filter_query(String::new()));
    assert_eq!(displayed(&driver), [keys[1], keys[2], keys[0], keys[3]]);
    assert_eq!(
        driver
            .node("inventory-table")
            .list_view()
            .row_heights
            .as_ref()
            .unwrap()
            .height(2),
        72.0
    );
    assert_eq!(
        driver
            .component()
            .copy_table_at(driver.scene(), &table, &[0])
            .as_deref(),
        Some("Device A")
    );
    driver.update(|ui| ui.set_filter_query("server".into()));
    driver.update(|_| assert!(model.remove(0).is_some()));
    assert_eq!(driver.component().get_selected_items(), 0);
    driver.update(|ui| ui.set_filter_query(String::new()));
    assert_eq!(displayed(&driver), [keys[1], keys[2], keys[3]]);
    assert!(
        driver
            .node("inventory-table")
            .list_view()
            .row_heights
            .is_none()
    );
}

#[test]
fn dragging_columns_preserves_cell_selection_widths_and_sort_identity() {
    let mut ui = StandardTableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(
        (0..24)
            .map(|units| InventoryRow {
                name: format!("Device {units}"),
                units,
                ..InventoryRow::default()
            })
            .collect(),
    );
    let sorted = std::rc::Rc::new(std::cell::Cell::new(None));
    let capture = sorted.clone();
    ui.on_sort_requested(move |column, descending| capture.set(Some((column, descending))));
    let path = [0, 1];
    let viewport = Size::new(620.0, 380.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::ResizeColumn {
            column: 0,
            width: 210
        }
    ));
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace
        },)
    ));
    let (scene, layout) = prepare(&ui, &input);
    let view = layout.at_path(&path).unwrap();
    let geometry = view.table.as_ref().unwrap();
    let header_point = |column: usize, fraction: f32| Point {
        x: geometry.columns[column].x + geometry.columns[column].width * fraction,
        y: geometry.header.y + 12.0,
    };
    input.pointer_move(&scene, &layout, header_point(0, 0.5));
    input.pointer_press_in_scene(&scene, &layout);
    assert!(!input.table_column_move_drag(&layout, Instant::now()));
    input.pointer_move(&scene, &layout, header_point(2, 0.75));
    assert!(input.table_column_move_drag(&layout, Instant::now()));
    assert_eq!(
        input.table_column_move_marker(&path, scene.at_path(&path).unwrap(), view),
        Some(geometry.columns[3].x)
    );
    let moved = input.finish_table_column_move(&scene, &layout).unwrap();
    assert_eq!(moved.action, ControlAction::MoveColumn { from: 0, to: 2 });
    assert!(ui.control_at(&scene, &moved.path, moved.action));
    assert!(!ui.control_at(&scene, &moved.path, moved.action));
    assert_eq!(ui.get_moved_column(), 0);
    assert_eq!(ui.get_moved_position(), 2);
    assert_eq!(sorted.get(), None);

    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let table = scene.at_path(&path).unwrap();
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert_eq!(geometry.visual_columns().collect::<Vec<_>>(), [1, 2, 0, 3]);
    assert_eq!(geometry.columns[0].width, 210.0);
    let row = &table.children[0];
    let row_key = row.row_key.unwrap();
    assert_eq!(
        xrack_layout::child_reading_order(&row.children[0]).collect::<Vec<_>>(),
        [1, 2, 0, 3]
    );
    assert!(row.children[0].children[0].boolean("table-selected", false));
    let extend = input
        .list_key_with_selection(&scene, &layout, NavigationKey::Left, RowSelection::Extend)
        .unwrap();
    assert_eq!(
        extend.action,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 2,
            operation: RowSelection::Extend
        })
    );
    assert!(ui.control_at(&scene, &extend.path, extend.action));
    let (scene, layout) = prepare(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    let selection = table.list_view().selection.as_ref().unwrap();
    assert!(selection.contains_cell(row_key, 0));
    assert!(selection.contains_cell(row_key, 2));
    assert!(!selection.contains_cell(row_key, 1));
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: geometry.columns[0].x + 30.0,
            y: geometry.header.y + 12.0,
        },
    );
    input.pointer_press_in_scene(&scene, &layout);
    let sort = input
        .table_header_release(&scene, RowSelection::Replace, false)
        .unwrap();
    assert_eq!(sort.action, ControlAction::SortColumn(0));
    assert!(ui.control_at(&scene, &sort.path, sort.action));
    assert_eq!(sorted.get(), Some((0, false)));

    ui.invoke_move_visible_column(2, 0);
    let (scene, layout) = prepare(&ui, &input);
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert_eq!(geometry.visual_columns().collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert_eq!(
        scene
            .at_path(&path)
            .unwrap()
            .table_view()
            .header
            .as_ref()
            .unwrap()
            .sort
            .unwrap()
            .column,
        0
    );
    assert_eq!(ui.get_moved_position(), 0);
    ui.invoke_move_visible_column(-1, 0);
    assert_eq!(ui.get_moved_position(), 0);
}

#[test]
fn programmatic_table_sort_uses_declaration_columns_and_publishes_state_before_callbacks() {
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        [9, 2, 6]
            .map(|units| InventoryRow {
                name: format!("Device {units}"),
                units,
                available: true,
                refreshed: Time::default(),
            })
            .to_vec(),
    );
    let model = ui.model_inventory();
    let rows = model.clone();
    let original_first = model.row_key(0);
    let owner = ui.as_weak();
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let events = calls.clone();
    ui.on_sort_requested(move |column, descending| {
        let ui = owner.upgrade().unwrap();
        assert_eq!(ui.get_sort_column(), column);
        assert_eq!(ui.get_sort_descending(), descending);
        assert_eq!(column, 1);
        rows.sort_by(|a, b| {
            if descending {
                b.units.cmp(&a.units)
            } else {
                a.units.cmp(&b.units)
            }
        });
        events.set(events.get() + 1);
    });

    ui.invoke_move_visible_column(1, 0);
    assert_eq!(ui.get_sort_column(), -1);
    ui.invoke_sort_rows(1, false);
    assert_eq!(ui.get_sort_column(), 1);
    assert!(!ui.get_sort_descending());
    assert_eq!(model.row(0).unwrap().units, 2);
    assert_eq!(model.row_key(2), original_first);
    let sort = Some(TableSort {
        column: 1,
        descending: false,
    });
    assert_eq!(ui.table_sort("inventory-table"), sort);
    assert!(!ui.set_table_sort("inventory-table", sort));
    assert!(!ui.set_table_sort(
        "inventory-table",
        Some(TableSort {
            column: 20,
            descending: false
        })
    ));
    assert_eq!(calls.get(), 1);
    let scene = ui.render_shared();
    let table = scene.at_path(&[0, 1]).unwrap();
    assert_eq!(table.table_columns().order.visual_index(4, 1), Some(0));
    assert_eq!(table.table_view().header.as_ref().unwrap().sort, sort);

    ui.set_quantity_sortable(false);
    ui.invoke_sort_rows(1, true);
    assert_eq!(calls.get(), 1);
    ui.invoke_clear_sort_indicator();
    assert_eq!(ui.get_sort_column(), -1);
    assert_eq!(model.row(0).unwrap().units, 2);
    assert!(!ui.control_at(&scene, &[0, 1], ControlAction::SortColumn(1)));
    ui.set_quantity_sortable(true);
    assert!(ui.set_table_sort(
        "inventory-table",
        Some(TableSort {
            column: 1,
            descending: true
        })
    ));
    assert_eq!(model.row(0).unwrap().units, 9);
    assert_eq!(calls.get(), 2);
}

#[test]
fn standard_table_projects_records_and_guards_selection_after_sorting() {
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        (0..50_000)
            .map(|index| InventoryRow {
                name: format!("Device {index:05}"),
                units: 50_000 - index,
                available: index % 2 == 0,
                refreshed: Time {
                    hour: 9,
                    minute: 30,
                    second: 0,
                },
            })
            .collect(),
    );
    let path = [0, 1];
    let viewport = Size::new(620.0, 380.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    assert_eq!(table.list_view().metrics.unwrap().row_count, 50_000);
    assert!(table.children.len() <= 10);
    assert!(
        ui.render_shared()
            .at_path(&path)
            .unwrap()
            .children
            .is_empty()
    );
    let values: Vec<_> = table.children[0].children[0]
        .children
        .iter()
        .map(|cell| cell.text("text").unwrap())
        .collect();
    assert_eq!(values, ["Device 00000", "50000", "true", "09:30:00"]);
    let first = table.children[0].row_key;
    input.focus_next(&scene, &layout, false);
    assert!(input.is_focused(&path));
    let selected = input
        .list_key(&scene, &layout, NavigationKey::Home)
        .unwrap();
    assert!(ui.control_at(&scene, &selected.path, selected.action));
    assert_eq!(ui.get_selections(), 1);
    input.focus_next(&scene, &layout, false);
    assert_eq!(
        input.focused.as_ref().and_then(|target| target.id),
        Some("jump")
    );

    let model = ui.model_inventory();
    let rows = model.clone();
    ui.on_sort_requested(move |column, descending| {
        assert_eq!(column, 1);
        assert!(!descending);
        rows.sort_by(|a, b| a.units.cmp(&b.units));
    });
    let (scene, layout) = prepare(&ui, &input);
    let column = layout
        .at_path(&path)
        .unwrap()
        .table
        .as_ref()
        .unwrap()
        .columns[1];
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: column.x + column.width * 0.5,
            y: column.y + 10.0,
        },
    );
    input.pointer_press();
    let sort = input
        .table_header_release(&scene, RowSelection::Replace, false)
        .unwrap();
    assert!(ui.control_at(&scene, &sort.path, sort.action));
    assert_eq!(model.row_key(49_999), first);
    assert!(!ui.control_at(&scene, &path, ControlAction::Select(1)));

    ui.set_current(49_999);
    let (scene, _) = prepare(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    assert!(table.list_view().metrics.unwrap().first_row >= 49_990);
    let last = table.children.last().unwrap();
    assert_eq!(last.row_key, first);
    assert!(last.boolean("selected", false));
    assert!(last.boolean("current", false));
    assert_eq!(ui.get_selections(), 1);
}

#[test]
fn table_sort_and_selection_use_visible_rows_with_sticky_aligned_columns() {
    let mut ui = TableDemo::new();
    ui.set_records(
        (0..10_000)
            .rev()
            .map(|row| format!("Record {row:05}"))
            .collect(),
    );
    let model = ui.model_records();
    let first_key = model.row_key(0);
    let records = model.clone();
    ui.on_sort_requested(move |column, descending| {
        assert_eq!(column, 0);
        records.sort_by(|a, b| if descending { b.cmp(a) } else { a.cmp(b) });
    });

    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene(
            ui,
            ui.render_shared(),
            viewport,
            &mut FixedText,
            input.scroll_offsets(),
        )
    };
    let path = [0, 2];
    let mut input = Interaction::default();
    let (scene, layout) = render(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    let item = layout.at_path(&path).unwrap();
    let geometry = TableGeometry::new(table, item.bounds).unwrap();
    assert_eq!(table.list_view().metrics.unwrap().row_count, 10_000);
    assert!((3..12).contains(&table.children.len()));
    assert!(
        ui.render_shared()
            .at_path(&path)
            .unwrap()
            .children
            .is_empty()
    );
    assert_eq!(item.children[0].bounds.y, geometry.body.y);
    for (cell, header) in item.children[0].children[0]
        .children
        .iter()
        .zip(&geometry.columns)
    {
        assert_eq!(cell.bounds.x, header.x);
        assert_eq!(cell.bounds.width, header.width);
    }
    let point = |column: usize| Point {
        x: geometry.columns[column].x + 10.0,
        y: geometry.columns[column].y + 12.0,
    };
    input.pointer_move(&scene, &layout, point(0));
    input.pointer_press();
    input.pointer_move(&scene, &layout, point(1));
    assert!(input.table_sort_release().is_none());
    input.pointer_press();
    assert!(input.table_sort_release().is_none());
    input.pointer_release_target();

    input.pointer_move(&scene, &layout, point(0));
    input.pointer_press();
    let sort = input.table_sort_release().unwrap();
    assert_eq!(sort.action, ControlAction::SortColumn(0));
    assert!(ui.control_at(&scene, &sort.path, sort.action));
    assert_eq!(model.row_key(9_999), first_key);
    let (scene, _) = render(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    assert_eq!(
        table.table_view().header.as_ref().unwrap().sort,
        Some(TableSort {
            column: 0,
            descending: false
        })
    );
    assert_eq!(
        table.children[0].children[0].children[0].text("text"),
        Some("Record 00000")
    );

    input.pointer_press();
    let sort = input.table_sort_release().unwrap();
    assert!(ui.control_at(&scene, &sort.path, sort.action));
    assert_eq!(model.row_key(0), first_key);
    let (scene, layout) = render(&ui, &input);
    assert!(
        scene
            .at_path(&path)
            .unwrap()
            .table_view()
            .header
            .as_ref()
            .unwrap()
            .sort
            .unwrap()
            .descending
    );

    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: geometry.body.x + 10.0,
            y: geometry.body.y + 40.0,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    let selection = input.select_group_option(&scene, &layout, &target).unwrap();
    assert_eq!(selection.action, ControlAction::Select(1));
    assert!(ui.control_at(&scene, &selection.path, selection.action));
    let (scene, layout) = render(&ui, &input);
    let action = input.list_key(&scene, &layout, NavigationKey::End).unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_current(), 9_999);
    assert_eq!(ui.get_selections(), 2);
    let (scene, layout) = render(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    assert!(table.list_view().metrics.unwrap().first_row > 9_980);
    assert!(table.children.last().unwrap().boolean("selected", false));
    assert_eq!(
        layout.at_path(&path).unwrap().children[0].clip.y,
        geometry.body.y
    );
}

#[test]
fn table_column_headers_select_and_sort_independently() {
    let mut ui = TableDemo::new();
    ui.set_target(SelectionTarget::Columns);
    ui.set_records(["b", "a"].map(str::to_owned).to_vec());
    let model = ui.model_records();
    let records = model.clone();
    ui.on_sort_requested(move |column, descending| {
        assert_eq!(column, 0);
        assert!(!descending);
        records.sort_by(String::cmp);
    });
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    for (column, operation, sort) in [
        (1, RowSelection::Replace, false),
        (0, RowSelection::Extend, false),
        (0, RowSelection::Replace, true),
    ] {
        let (scene, layout) = render(&ui, &input);
        let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: table.columns[column].x + 12.0,
                y: table.header.y + 10.0,
            },
        );
        input.pointer_press();
        let action = input.table_header_release(&scene, operation, sort).unwrap();
        let expected = if sort {
            ControlAction::SortColumn(column)
        } else {
            ControlAction::TableSelection(TableSelectionAction::Column { column, operation })
        };
        assert_eq!(action.action, expected);
        assert!(ui.control_at(&scene, &action.path, action.action));
    }
    assert_eq!(model.snapshot(), ["a", "b"]);
    assert_eq!(ui.get_selected_count(), 2);
    assert_eq!(ui.get_current(), -1);
    ui.set_records(vec!["new".into()]);
    let (scene, _) = render(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    let selection = table.list_view().selection.as_ref().unwrap();
    assert_eq!(
        selection.columns().iter().copied().collect::<Vec<_>>(),
        [0, 1]
    );
    assert!(
        table.children[0].children[0]
            .children
            .iter()
            .all(|cell| cell.boolean("table-selected", false))
    );
    ui.set_target(SelectionTarget::Cells);
    let (scene, _) = render(&ui, &input);
    assert!(
        scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .is_empty()
    );
}
