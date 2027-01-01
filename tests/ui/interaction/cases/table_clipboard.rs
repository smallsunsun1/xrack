use crate::*;

#[test]
fn nested_table_routes_tab_edit_copy_paste_and_history_to_its_own_instance() {
    use list_ui::NestedDataDemo;
    use xrack_runtime::{ControlAction, RowSelection, TableSelectionAction};

    let mut ui = NestedDataDemo::new();
    let groups = ui.model_groups();
    let records = ui.model_records();
    let mut input = Interaction::default();
    let first = [1, 0, 0, 1];
    let second = [1, 1, 0, 1];
    let viewport = Size::new(720.0, 364.0);
    let prepare = |ui: &NestedDataDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &first,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace
        })
    ));
    let (scene, layout) = prepare(&ui, &input);
    let table = input.accessibility_target(&scene, &layout, &first).unwrap();
    input.focus_target(&scene, &layout, table);
    let (copy_path, columns) = input.table_copy_target(&scene, &layout).unwrap();
    assert_eq!(copy_path, first);
    assert_eq!(
        ui.copy_table_at(&scene, &copy_path, &columns).as_deref(),
        Some("Resources")
    );

    assert!(input.begin_table_edit(&scene, &layout));
    let origin = input.tab_edit_origin(&scene).unwrap();
    let next = input
        .next_table_edit_target(&ui, &scene, &layout, &origin, false)
        .unwrap();
    assert!(input.cancel_table_edit());
    assert!(input.begin_table_edit_target(&scene, &layout, &next));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("27"),
        EditSource::Keyboard,
        Instant::now()
    ));
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(records.row(0).unwrap().quantity, 27);

    let (scene, _) = prepare(&ui, &input);
    let paste = ui
        .prepare_table_paste(&scene, &first, 0, vec![0, 1])
        .unwrap();
    assert!(paste("改名\t18"));
    assert_eq!(records.row(0).unwrap().title, "改名");
    assert_eq!(records.row(0).unwrap().quantity, 18);
    assert!(!ui.replay_table_edit_at(&scene, &second, false));
    assert!(ui.replay_table_edit_at(&scene, &first, false));
    assert_eq!(records.row(0).unwrap().quantity, 27);
    assert_eq!(records.row(0).unwrap().title, "Resources");
    assert!(ui.replay_table_edit_at(&scene, &first, true));

    let (scene, _) = prepare(&ui, &input);
    let stale = ui.prepare_table_paste(&scene, &first, 0, vec![0]).unwrap();
    groups.insert(0, "新项目".into());
    assert!(!stale("过期内容"));
    assert!(ui.copy_table_at(&scene, &first, &[0]).is_none());
    let (scene, _) = prepare(&ui, &input);
    assert!(!ui.replay_table_edit_at(&scene, &first, false));
    assert!(ui.replay_table_edit_at(&scene, &second, false));
    assert_eq!(records.row(0).unwrap().title, "Resources");
}

#[test]
fn nested_table_editors_and_paste_history_update_only_changed_fields() {
    let mut ui = NestedRecordsDemo::new();
    ui.on_decode_quantity(|text| {
        let value = text
            .strip_suffix(" units")
            .and_then(|text| text.parse().ok());
        QuantityPaste {
            accepted: value.is_some(),
            value: value.unwrap_or_default(),
        }
    });
    let table = [0, 2];
    let model = ui.model_records();
    let first = model.row_key(0).unwrap();
    let scene = prepare_scene(
        &ui,
        ui.render_shared(),
        Size::new(840.0, 580.0),
        &mut FixedText,
        &Default::default(),
    )
    .0;
    let mut latest = model.row(0).unwrap();
    latest.stock.note = "updated separately".into();
    assert!(model.set_row(0, latest));
    assert!(ui.control_at(
        &scene,
        &[0, 2, 0, 0, 0, 0],
        ControlAction::Spin(SpinAction::Increase)
    ));
    assert!(ui.dispatch_at(&scene, &[0, 2, 0, 0, 1], "clicked"));
    let row = model.row(0).unwrap();
    assert_eq!(
        (
            row.stock.units,
            row.stock.available,
            row.stock.note.as_str()
        ),
        (13, false, "updated separately")
    );

    let paste = ui
        .prepare_table_paste(&ui.render_shared(), &table, 0, vec![0, 1, 2, 3])
        .unwrap();
    assert!(paste("29 units\ttrue\tstock note\treserve note"));
    assert!(model.sort_by(|left, right| right.location.key.cmp(&left.location.key)));
    let index = model.row_index(first).unwrap();
    let mut row = model.row(index).unwrap();
    assert_eq!((row.stock.units, row.stock.available), (29, true));
    assert_eq!(row.stock.note, "stock note");
    assert_eq!(row.reserve.note, "reserve note");
    row.reserve.units = 44;
    assert!(model.set_row(index, row));

    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    let row = model.row(index).unwrap();
    assert_eq!(
        (
            row.stock.units,
            row.stock.available,
            row.stock.note.as_str()
        ),
        (13, false, "updated separately")
    );
    assert_eq!(
        (row.reserve.units, row.reserve.note.as_str()),
        (44, "Spare")
    );
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    assert!(model.row(index).unwrap().stock.available);
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    assert_eq!(model.row(index).unwrap().stock.units, 12);
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, true));
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, true));
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, true));
    let row = model.row(index).unwrap();
    assert_eq!(
        (
            row.stock.units,
            row.stock.available,
            row.stock.note.as_str()
        ),
        (29, true, "stock note")
    );
    assert_eq!(
        (row.reserve.units, row.reserve.note.as_str()),
        (44, "reserve note")
    );
}

#[test]
fn table_copy_reads_offscreen_rows_and_uses_visual_column_order() {
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        (0..1_000)
            .map(|index| InventoryRow {
                name: format!("Device {index}"),
                units: index,
                available: index % 2 == 0,
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.invoke_move_visible_column(3, 0);
    let path = [0, 1];
    let viewport = Size::new(620.0, 380.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, _) = prepare(&ui, &input);
    let first = scene.at_path(&path).unwrap().children[0].row_key;
    for (index, operation) in [(0, RowSelection::Replace), (999, RowSelection::Toggle)] {
        let (scene, _) = prepare(&ui, &input);
        assert!(ui.control_at(
            &scene,
            &path,
            ControlAction::TableSelection(TableSelectionAction::Row { index, operation },)
        ));
    }
    let (scene, layout) = prepare(&ui, &input);
    assert!(
        !scene
            .at_path(&path)
            .unwrap()
            .children
            .iter()
            .any(|row| row.row_key == first)
    );
    input.focus_next(&scene, &layout, false);
    let (target, columns) = input.table_copy_target(&scene, &layout).unwrap();
    assert_eq!(target, path);
    assert_eq!(columns, [3, 0, 1, 2]);
    assert_eq!(
        ui.copy_table_at(&scene, &target, &columns).as_deref(),
        Some("00:00:00\tDevice 0\t0\ttrue\n00:00:00\tDevice 999\t999\tfalse")
    );
}

#[test]
fn table_paste_history_replays_sparse_rows_after_sort_and_preserves_other_fields() {
    let mut ui = DelegateTableDemo::new();
    ui.set_records(vec![
        StockRow {
            name: "A".into(),
            units: 10,
            ..StockRow::default()
        },
        StockRow {
            name: "B".into(),
            units: 20,
            available: true,
            ..StockRow::default()
        },
        StockRow {
            name: "Z".into(),
            ..StockRow::default()
        },
    ]);
    ui.on_decode_quantity(|text, _, _| {
        let value = text.parse::<i64>().ok();
        QuantityPaste {
            accepted: value.is_some(),
            value: value.unwrap_or_default(),
        }
    });
    let table = [0, 1];
    let model = ui.model_records();
    let first = model.row_key(0).unwrap();
    let second = model.row_key(1).unwrap();
    let scene = ui.render_shared();
    let paste = ui
        .prepare_table_paste(&scene, &table, 0, vec![0, 1, 2])
        .unwrap();
    assert!(paste("Y\t11\ttrue\nC\t21\tfalse"));
    assert!(model.sort_by(|a, b| a.name.cmp(&b.name)));
    assert!(model.insert(
        1,
        StockRow {
            name: "Inserted".into(),
            ..StockRow::default()
        }
    ));
    let first_index = model.row_index(first).unwrap();
    let second_index = model.row_index(second).unwrap();
    assert_eq!((first_index, second_index), (2, 0));
    let mut record = model.row(first_index).unwrap();
    record.owner = "Later edit".into();
    assert!(model.set_row(first_index, record));
    ui.invoke_move_visible_column(0, 2);
    ui.set_lock_names(true);

    let scene = ui.render_shared();
    assert!(ui.replay_table_edit_at(&scene, &table, false));
    let first_row = model.row(first_index).unwrap();
    let second_row = model.row(second_index).unwrap();
    assert_eq!(
        (
            first_row.name.as_str(),
            first_row.units,
            first_row.available
        ),
        ("A", 10, false)
    );
    assert_eq!(
        (
            second_row.name.as_str(),
            second_row.units,
            second_row.available
        ),
        ("B", 20, true)
    );
    assert_eq!(first_row.owner, "Later edit");
    assert_eq!(model.row(1).unwrap().name, "Inserted");
    assert_eq!(model.row_key(first_index), Some(first));
    assert_eq!(model.row_key(second_index), Some(second));
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, true));
    let first_row = model.row(first_index).unwrap();
    let second_row = model.row(second_index).unwrap();
    assert_eq!(
        (
            first_row.name.as_str(),
            first_row.units,
            first_row.available
        ),
        ("Y", 11, true)
    );
    assert_eq!(
        (
            second_row.name.as_str(),
            second_row.units,
            second_row.available
        ),
        ("C", 21, false)
    );
    assert_eq!(first_row.owner, "Later edit");
}

#[test]
fn table_paste_history_rejects_a_conflicting_batch_without_partially_restoring_it() {
    let mut ui = DelegateTableDemo::new();
    let table = [0, 1];
    let model = ui.model_records();
    let paste = |ui: &DelegateTableDemo, text| {
        ui.prepare_table_paste(&ui.render_shared(), &table, 0, vec![0])
            .unwrap()(text)
    };
    assert!(paste(&ui, "First\nSecond"));
    let mut row = model.row(1).unwrap();
    row.name = "Conflict".into();
    assert!(model.set_row(1, row));
    assert!(!ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    assert_eq!(model.row(0).unwrap().name, "First");
    assert_eq!(model.row(1).unwrap().name, "Conflict");

    assert!(paste(&ui, "Again\nRemoved"));
    assert!(model.remove(1).is_some());
    assert!(!ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    assert_eq!(model.row(0).unwrap().name, "Again");

    assert!(paste(&ui, "Before replacement"));
    ui.set_records(model.snapshot());
    assert!(!ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    assert_eq!(
        ui.model_records().row(0).unwrap().name,
        "Before replacement"
    );
}

#[test]
fn custom_clipboard_paste_validates_mixed_cells_and_offscreen_rows_before_writing() {
    let mut ui = DelegateTableDemo::new();
    ui.set_records(
        (0..64)
            .map(|index| StockRow {
                name: format!("Old {index}"),
                units: index * 2,
                ..StockRow::default()
            })
            .collect(),
    );
    ui.on_decode_quantity(|text, units, index| {
        assert_eq!(units, index * 2);
        let decoded = text
            .strip_suffix(" units")
            .and_then(|number| number.trim().parse::<i64>().ok());
        QuantityPaste {
            accepted: decoded.is_some(),
            value: decoded.unwrap_or_default(),
        }
    });
    let model = ui.model_records();
    let table = [0, 1];
    ui.invoke_move_visible_column(2, 0);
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
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &table,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 2,
            operation: RowSelection::Replace,
        })
    ));
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    let target = input.table_paste_target(&scene, &layout).unwrap();
    assert_eq!(target.path, table);
    assert_eq!(target.columns, [2, 0, 1]);
    assert!(scene.at_path(&table).unwrap().children.len() < 20);
    let original = model.snapshot();
    let stamp = model.edit_stamp();
    let keys: Vec<_> = (0..64).map(|index| model.row_key(index)).collect();
    let prepare_paste = || {
        ui.prepare_table_paste(&scene, &table, target.row, target.columns.clone())
            .unwrap()
    };
    let payload = |invalid: bool| {
        (0..40)
            .map(|index| {
                let quantity = if invalid && index == 30 {
                    "invalid".into()
                } else {
                    format!("{} units", 100 + index)
                };
                format!("TRUE\t\"New\t{index}\"\t{quantity}")
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    };
    assert!(!prepare_paste()(&payload(true)));
    assert_eq!(model.snapshot(), original);
    assert_eq!(model.edit_stamp(), stamp);
    assert!(prepare_paste()(&payload(false)));
    for (index, key) in keys.into_iter().enumerate() {
        let record = model.row(index).unwrap();
        assert_eq!(model.row_key(index), key);
        if index < 40 {
            assert_eq!(record.name, format!("New\t{index}"));
            assert_eq!(record.units, 100 + index as i64);
            assert!(record.available);
        } else {
            assert_eq!(record, original[index]);
        }
    }
    assert_eq!(ui.get_committed_row(), -1);
}

#[test]
fn table_paste_updates_typed_fields_in_visual_order_including_offscreen_rows() {
    let mut ui = RecordTableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_records(vec![
        StockRow {
            name: "Keep".into(),
            ..StockRow::default()
        };
        24
    ]);
    ui.invoke_move_visible_column(0, 4);
    let path = [0, 1];
    let viewport = Size::new(760.0, 330.0);
    let prepare = |ui: &RecordTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 1,
            operation: RowSelection::Replace,
        }),
    ));
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    let target = input.table_paste_target(&scene, &layout).unwrap();
    assert_eq!(target.path, path);
    assert_eq!(target.row, 0);
    assert_eq!(target.columns, [1, 2, 3, 4, 0]);
    assert!(scene.at_path(&path).unwrap().children.len() < 20);
    let model = ui.model_records();
    let keys: Vec<_> = (0..24).map(|index| model.row_key(index)).collect();
    let paste = ui
        .prepare_table_paste(&scene, &target.path, target.row, target.columns)
        .unwrap();
    let payload = (0..20)
        .map(|row| format!("\"Owner\t{row}\"\t{row}\tTRUE\t0.75"))
        .collect::<Vec<_>>()
        .join("\r\n");
    assert!(paste(&payload));
    for (index, key) in keys.into_iter().enumerate() {
        assert_eq!(model.row_key(index), key);
        let row = model.row(index).unwrap();
        assert_eq!(row.name, "Keep");
        if index < 20 {
            assert_eq!(row.owner, format!("Owner\t{index}"));
            assert_eq!(row.units, index as i64);
            assert!(row.available);
            assert_eq!(row.load, 0.75);
        } else {
            assert_eq!(row.owner, "");
        }
    }
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.table_paste_target(&scene, &layout).is_none());
}

#[test]
fn table_paste_rejects_the_entire_block_and_expires_on_model_changes() {
    let mut ui = RecordTableDemo::new();
    let model = ui.model_records();
    let path = [0, 1];
    let paste = |ui: &RecordTableDemo, row, columns| {
        ui.prepare_table_paste(&ui.render_shared(), &path, row, columns)
            .unwrap()
    };
    let original = model.snapshot();
    let stamp = model.edit_stamp();
    for text in [
        "valid\t15\ninvalid\tNaN",
        "valid\t15\ninvalid\t1000",
        "valid\t15\nragged",
    ] {
        assert!(!paste(&ui, 0, vec![0, 2])(text));
    }
    assert!(!paste(&ui, 2, vec![0])("fits\noutside"));
    assert_eq!(model.snapshot(), original);
    assert_eq!(model.edit_stamp(), stamp);

    let pending = paste(&ui, 0, vec![0, 1]);
    ui.set_lock_owner(true);
    assert!(!pending("Changed name\tRead-only owner"));
    assert_eq!(model.snapshot(), original);

    let pending = paste(&ui, 0, vec![0]);
    let mut row = model.row(1).unwrap();
    row.units += 1;
    assert!(model.set_row(1, row));
    assert!(!pending("Stale paste"));
    assert_eq!(model.row(0).unwrap(), original[0]);

    let pending = paste(&ui, 0, vec![0]);
    ui.set_records(original.clone());
    assert!(!pending("Old model"));
    assert_eq!(ui.model_records().snapshot(), original);
}

#[test]
fn standard_table_pastes_in_visual_order_and_replays_by_record_key() {
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_paste_cells(true);
    ui.set_auto_sort_fields(true);
    ui.set_target(SelectionTarget::Cells);
    ui.set_pinned(1);
    ui.set_inventory(
        (0..24)
            .map(|index| InventoryRow {
                name: format!("Device {index:02}"),
                units: 24 - index,
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.invoke_sort_rows(1, false);
    ui.invoke_move_visible_column(0, 3);
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::Cell {
            row: 1,
            column: 1,
            operation: RowSelection::Replace,
        }
    ));
    let model = ui.model_inventory();
    let keys: Vec<_> = (3..=22)
        .rev()
        .map(|index| model.row_key(index).unwrap())
        .collect();
    let mut input = Interaction::default();
    let (scene, layout) = prepare_scene_with_input(
        &ui,
        ui.render_shared(),
        Size::new(620.0, 380.0),
        &mut FixedText,
        &input,
    );
    input.focus_next(&scene, &layout, false);
    let target = input.table_paste_target(&scene, &layout).unwrap();
    assert_eq!(target.row, 1);
    assert_eq!(target.columns, [1, 2, 3, 0]);
    let table = scene.at_path(&target.path).unwrap();
    assert!(table.children.len() < keys.len());
    let paste = ui
        .prepare_table_paste(&scene, &target.path, target.row, target.columns)
        .unwrap();
    let payload = (0..keys.len())
        .map(|row| {
            let available = if row % 2 == 0 { "TRUE" } else { "false" };
            format!("{}\t{available}\t09:10:{row:02}", 200 + row)
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    assert!(paste(&payload));
    let verify_paste = || {
        for (offset, key) in keys.iter().copied().enumerate() {
            let row = model.row(model.row_index(key).unwrap()).unwrap();
            assert_eq!(row.units, 200 + offset as i64);
            assert_eq!(row.available, offset % 2 == 0);
            assert_eq!(row.refreshed, Time::new(9, 10, offset as i64).unwrap());
        }
    };
    verify_paste();
    assert_eq!(model.row(23).unwrap().units, 1);
    assert_eq!(model.row(2).unwrap().units, 22);
    let index = model.row_index(keys[0]).unwrap();
    let mut updated = model.row(index).unwrap();
    updated.name = "External name".into();
    assert!(model.set_row(index, updated));
    assert!(model.sort_by(|a, b| b.name.cmp(&a.name)));
    ui.invoke_move_visible_column(1, 2);
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &target.path, false));
    for (offset, key) in keys.iter().copied().enumerate() {
        let row = model.row(model.row_index(key).unwrap()).unwrap();
        assert_eq!(row.units, 2 + offset as i64);
        assert!(!row.available);
        assert_eq!(row.refreshed, Time::default());
    }
    assert_eq!(
        model.row(model.row_index(keys[0]).unwrap()).unwrap().name,
        "External name"
    );
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &target.path, true));
    verify_paste();
    assert_eq!(
        model.row(model.row_index(keys[0]).unwrap()).unwrap().name,
        "External name"
    );
    let index = model.row_index(*keys.last().unwrap()).unwrap();
    let mut changed = model.row(index).unwrap();
    changed.refreshed = Time::new(12, 0, 0).unwrap();
    assert!(model.set_row(index, changed));
    let conflicted = model.snapshot();
    assert!(!ui.replay_table_edit_at(&ui.render_shared(), &target.path, false));
    assert_eq!(model.snapshot(), conflicted);
}

#[test]
fn standard_table_rejects_invalid_and_stale_pastes_without_partial_writes() {
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_paste_cells(true);
    ui.set_inventory(vec![InventoryRow::default(); 3]);
    let path = [0, 1];
    let model = ui.model_inventory();
    let before = model.snapshot();
    let stamp = model.edit_stamp();
    let paste = |ui: &StandardTableDemo| {
        ui.prepare_table_paste(&ui.render_shared(), &path, 0, vec![1, 3])
            .unwrap()
    };
    assert!(!paste(&ui)("16\t09:00:00\n17\t25:00:00"));
    assert!(!paste(&ui)("16\t09:00:00\nNaN\t09:00:00"));
    let pending = paste(&ui);
    ui.set_lock_refresh_time(true);
    assert!(!pending("16\t09:00:00"));
    ui.set_lock_refresh_time(false);
    let pending = paste(&ui);
    ui.set_paste_cells(false);
    assert!(!pending("16\t09:00:00"));
    ui.set_paste_cells(true);
    let pending = paste(&ui);
    ui.invoke_move_visible_column(0, 2);
    assert!(!pending("16\t09:00:00"));
    assert_eq!(model.snapshot(), before);
    assert_eq!(model.edit_stamp(), stamp);
    assert!(!ui.replay_table_edit_at(&ui.render_shared(), &path, false));
    let pending = paste(&ui);
    let mut changed = model.row(2).unwrap();
    changed.name = "External update".into();
    assert!(model.set_row(2, changed));
    assert!(!pending("16\t09:00:00"));
    assert_eq!(model.row(0), Some(before[0].clone()));
}

#[test]
fn standard_table_undo_and_redo_interleave_committed_cells_and_batches() {
    use xrack_runtime::{FocusRequests, ScrollRequests};
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(vec![
        InventoryRow {
            name: "A".into(),
            units: 10,
            ..InventoryRow::default()
        },
        InventoryRow {
            name: "B".into(),
            units: 20,
            ..InventoryRow::default()
        },
    ]);
    let model = ui.model_inventory();
    let first = model.row_key(0).unwrap();
    let second = model.row_key(1).unwrap();
    let table = [0, 1];
    let mut input = Interaction::default();
    let focus = FocusRequests::default();
    let scroll = ScrollRequests::default();
    let _focus = focus.enter();
    let _scroll = scroll.enter();
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(620.0, 380.0),
            &mut FixedText,
            input,
        )
    };

    ui.invoke_edit_inventory_cell(0, 1);
    let (mut scene, mut layout) = prepare(&ui, &input);
    if input.apply_scroll_requests(&scene, &layout, scroll.drain()) {
        (scene, layout) = prepare(&ui, &input);
    }
    input.apply_focus_requests(&scene, &layout, focus.drain());
    assert!(input.table_cell_editing(&[0, 1, 0, 0, 1]));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("11"),
        EditSource::Atomic,
        Instant::now()
    ));
    assert!(input.table_edit_history_target(&scene, &layout).is_none());
    assert!(input.commit_table_edit(&mut ui, &scene));
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(
        input.table_edit_history_target(&scene, &layout),
        Some(table.as_slice())
    );
    assert!(ui.replay_table_edit_at(&scene, &table, false));
    assert_eq!(model.row(0).unwrap().units, 10);
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, true));
    assert_eq!(model.row(0).unwrap().units, 11);

    ui.set_paste_cells(true);
    let paste = ui
        .prepare_table_paste(&ui.render_shared(), &table, 0, vec![1, 2])
        .unwrap();
    assert!(paste("12\ttrue\n22\tfalse"));
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.commit_table_cell(&scene, &[0, 1, 1, 0, 1], "22", "23".into()));
    let mut row = model.row(0).unwrap();
    row.name = "Updated outside the table".into();
    assert!(model.set_row(0, row));
    assert!(model.sort_by(|a, b| b.units.cmp(&a.units)));
    ui.set_paste_cells(false);

    let values = || {
        let a = model.row(model.row_index(first).unwrap()).unwrap();
        let b = model.row(model.row_index(second).unwrap()).unwrap();
        assert_eq!(a.name, "Updated outside the table");
        (a.units, a.available, b.units)
    };
    assert_eq!(values(), (12, true, 23));
    for expected in [(12, true, 22), (11, false, 20), (10, false, 20)] {
        assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, false));
        assert_eq!(values(), expected);
    }
    for expected in [(11, false, 20), (12, true, 22), (12, true, 23)] {
        assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, true));
        assert_eq!(values(), expected);
    }
}

#[test]
fn sorted_filtered_table_commits_and_pastes_using_source_record_keys() {
    let mut ui = StandardTableDemo::new();
    ui.set_auto_sort_fields(true);
    ui.set_edit_columns(true);
    ui.set_paste_cells(true);
    ui.set_inventory(
        [("Server A", 30), ("Other", 20), ("Server B", 10)]
            .into_iter()
            .map(|(name, units)| InventoryRow {
                name: name.into(),
                units,
                ..InventoryRow::default()
            })
            .collect(),
    );
    let model = ui.model_inventory();
    ui.invoke_sort_rows(1, false);
    ui.set_filter_query("server".into());
    let table = [0, 1];
    let paste = |ui: &StandardTableDemo, row| {
        ui.prepare_table_paste(&ui.render_shared(), &table, row, vec![1])
            .unwrap()
    };
    assert!(!paste(&ui, 1)("11\n31"));
    assert_eq!(
        model
            .snapshot()
            .iter()
            .map(|row| row.units)
            .collect::<Vec<_>>(),
        [30, 20, 10]
    );
    assert!(paste(&ui, 0)("11\n31"));
    assert_eq!(
        model
            .snapshot()
            .iter()
            .map(|row| row.units)
            .collect::<Vec<_>>(),
        [31, 20, 11]
    );
    let (scene, _) = prepare_scene_with_input(
        &ui,
        ui.render_shared(),
        Size::new(620.0, 380.0),
        &mut FixedText,
        &Interaction::default(),
    );
    let cell = [0, 1, 0, 0, 1];
    assert_eq!(scene.row_key_at(&cell), model.row_key(2));
    assert!(ui.commit_table_cell(&scene, &cell, "11", "99".into()));
    assert_eq!(model.row(2).unwrap().units, 99);
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    assert_eq!(model.row(2).unwrap().units, 11);
    let pending = paste(&ui, 0);
    ui.set_filter_query("Other".into());
    assert!(!pending("100"));
    assert_eq!(model.row(1).unwrap().units, 20);
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, false));
    assert_eq!(
        model
            .snapshot()
            .iter()
            .map(|row| row.units)
            .collect::<Vec<_>>(),
        [30, 20, 10]
    );
}

#[test]
fn ordered_table_clipboard_writes_to_source_keys_and_rejects_old_requests() {
    let mut ui = RecordTableDemo::new();
    let path = [0, 1];
    let model = ui.model_records();
    let original = model.snapshot();
    let keys = (0..3).map(|row| model.row_key(row)).collect::<Vec<_>>();
    assert!(ui.control_at(&ui.render_shared(), &path, ControlAction::Select(1)));
    let old_scene = ui.render_shared();
    let pending = ui
        .prepare_table_paste(&old_scene, &path, 0, vec![0])
        .unwrap();
    ui.invoke_move_visible_row(0, 2);
    assert!(!pending("stale"));
    assert!(
        ui.prepare_table_paste(&old_scene, &path, 0, vec![0])
            .is_none()
    );
    assert!(ui.copy_table_at(&old_scene, &path, &[0]).is_none());
    assert_eq!(model.snapshot(), original);
    assert_eq!(
        ui.list_rows(&path, 0..3)
            .iter()
            .map(|row| row.row_key)
            .collect::<Vec<_>>(),
        [keys[1], keys[2], keys[0]]
    );
    let scene = ui.render_shared();
    assert_eq!(
        ui.copy_table_at(&scene, &path, &[0]).as_deref(),
        Some(original[1].name.as_str())
    );
    let paste = ui
        .prepare_table_paste(&ui.render_shared(), &path, 1, vec![0])
        .unwrap();
    assert!(paste("Last source\nFirst source"));
    assert_eq!(model.row(0).unwrap().name, "First source");
    assert_eq!(model.row(1).unwrap(), original[1]);
    assert_eq!(model.row(2).unwrap().name, "Last source");
    assert!(ui.replay_table_edit_at(&ui.render_shared(), &path, false));
    assert_eq!(model.snapshot(), original);

    let mut input = Interaction::default();
    let (scene, layout) = prepare_scene_with_input(
        &ui,
        ui.render_shared(),
        Size::new(760.0, 330.0),
        &mut FixedText,
        &input,
    );
    let cell = layout.at_path(&[0, 1, 0, 0, 0]).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: cell.x + 24.0,
            y: cell.y + 16.0,
        },
    );
    input.pointer_press_in_scene(&scene, &layout);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("Edited at visual row zero"),
        EditSource::Atomic,
        Instant::now()
    ));
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.row(0).unwrap(), original[0]);
    assert_eq!(model.row(1).unwrap().name, "Edited at visual row zero");
    assert_eq!(model.row_key(1), keys[1]);
}

#[test]
fn standard_table_fills_in_sorted_filtered_order_and_undo_keeps_hidden_rows() {
    let mut ui = StandardTableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_auto_sort_fields(true);
    ui.set_edit_columns(true);
    ui.set_paste_cells(true);
    ui.set_inventory(
        [("Server A", 30), ("Other", 20), ("Server B", 10)]
            .into_iter()
            .map(|(name, units)| InventoryRow {
                name: name.into(),
                units,
                ..Default::default()
            })
            .collect(),
    );
    let model = ui.model_inventory();
    ui.invoke_sort_rows(1, false);
    ui.set_filter_query("server".into());
    let mut driver = UiDriver::new(ui, FixedText, Size::new(620., 380.));
    driver.tab();
    let path = driver.path("inventory-table");
    for (row, operation) in [(0, RowSelection::Replace), (1, RowSelection::Extend)] {
        let snapshot = driver.prepared_frame().scene().clone();
        driver.update(|ui| {
            assert!(ui.control_at(
                &snapshot,
                &path,
                ControlAction::TableSelection(TableSelectionAction::Cell {
                    row,
                    column: 1,
                    operation
                })
            ))
        });
    }
    let units = || {
        model
            .snapshot()
            .iter()
            .map(|row| row.units)
            .collect::<Vec<_>>()
    };
    assert!(driver.selection_key(
        "d",
        xrack_runtime::KeyModifiers {
            control: true,
            primary: true,
            ..Default::default()
        }
    ));
    assert_eq!(units(), [10, 20, 10]);
    assert!(driver.replay_table_edit(false));
    assert_eq!(units(), [30, 20, 10]);
}
