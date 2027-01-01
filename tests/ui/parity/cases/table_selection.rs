use crate::*;

#[test]
fn cancelled_virtual_rows_keep_the_scroll_anchor_in_both_backends() {
    use expressions_ui::VirtualSceneOrderParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, RowLayoutCache, Size, prepare_scene_with_row_cache};
    use xrack_runtime::{Orientation, RecordList};

    fn check<C: Component>(mut ui: C, install_callback: impl FnOnce(&mut C)) {
        let mut input = Interaction::default();
        let mut cache = RowLayoutCache::default();
        let prepare = |ui: &C, input: &Interaction, cache: &mut RowLayoutCache| {
            prepare_scene_with_row_cache(
                ui,
                ui.render_shared(),
                Size::new(160.0, 60.0),
                &mut FixedText,
                input,
                cache,
            )
        };
        let (_, layout) = prepare(&ui, &input, &mut cache);
        assert!(input.accessibility_scroll_to(&layout, &[0], Orientation::Vertical, 64.0));
        let (scene, layout) = prepare(&ui, &input, &mut cache);
        input.reconcile(&scene, &layout);
        let anchor = scene.children[0].children[0].row_key.unwrap();
        assert_eq!(scene.children[0].list_view().metrics.unwrap().first_row, 3);

        install_callback(&mut ui);
        let (cancelled, layout) = prepare(&ui, &input, &mut cache);
        assert!(cancelled.children[0].children.is_empty());
        assert!(ui.scene_dirty());
        input.reconcile(&cancelled, &layout);

        let (recovered, layout) = prepare(&ui, &input, &mut cache);
        let list = &recovered.children[0];
        assert_eq!(list.list_view().metrics.unwrap().first_row, 4);
        assert_eq!(list.children[0].row_key, Some(anchor));
        assert_eq!(layout.children[0].scroll.unwrap().offset, 84.0);
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("VirtualSceneOrderParity")
        .unwrap();
    let old = interpreted.record_model("rows").unwrap();
    let row = old.model().row(0).unwrap();
    let rows = RecordList::new("VirtualSceneRow", vec![row.clone(); 12]);
    interpreted
        .set("rows", Value::RecordList(rows.clone()))
        .unwrap();
    check(interpreted.clone(), |ui| {
        let pending = Cell::new(Some(row));
        ui.on(
            "row-text",
            Rc::new(move |args| {
                if let Some(row) = pending.take() {
                    assert!(rows.model().insert(0, row));
                }
                Ok(args.first().cloned())
            }),
        )
        .unwrap();
    });
    assert_eq!(interpreted.take_error(), None);

    let mut generated = VirtualSceneOrderParity::new();
    let row = generated.model_rows().row(0).unwrap();
    generated.set_rows(vec![row.clone(); 12]);
    let model = generated.model_rows();
    check(generated, |ui| {
        let pending = Cell::new(Some(row));
        ui.on_row_text(move |text| {
            if let Some(row) = pending.take() {
                assert!(model.insert(0, row));
            }
            text
        });
    });
}

#[test]
fn list_typeahead_searches_filtered_rows_and_selects_the_same_keys_in_both_backends() {
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Size};

    fn exercise<C: Component>(
        mut ui: C,
        indices: impl Fn(&C) -> [i64; 3],
        disable: impl FnOnce(&mut C),
    ) {
        let size = Size::new(660.0, 252.0);
        let mut input = Interaction::default();
        let now = Instant::now();
        let focus = |ui: &C, input: &mut Interaction, path: &[usize]| {
            let (scene, layout) = prepare_list(ui, input, size);
            let target = input.accessibility_target(&scene, &layout, path).unwrap();
            input.focus_target(&scene, &layout, target);
        };
        let text = |ui: &mut C,
                    input: &mut Interaction,
                    fragment: &str,
                    ms,
                    expected_path: &[usize]| {
            let (scene, layout) = prepare_list(ui, input, size);
            let result =
                input.list_typeahead(&scene, &layout, fragment, now + Duration::from_millis(ms));
            if let Some(action) = result {
                assert_eq!(action.path, expected_path);
                ui.control_at(&scene, &action.path, action.action);
                true
            } else {
                false
            }
        };

        focus(&ui, &mut input, &[2]);
        for (fragment, ms, expected) in [
            ("A", 0, 0),
            ("t", 100, 0),
            ("o", 200, 1),
            ("a", 1200, 6),
            ("a", 1250, 0),
            ("Documents", 2200, 3),
        ] {
            assert!(
                text(&mut ui, &mut input, fragment, ms, &[2]),
                "fragment {fragment}"
            );
            assert_eq!(indices(&ui)[0], expected);
        }
        assert!(input.scroll_offsets()[&[2][..]] > 0.0);

        focus(&ui, &mut input, &[3]);
        assert!(text(&mut ui, &mut input, "archive", 2250, &[3]));
        assert_eq!(indices(&ui)[1], 10);
        assert!(text(&mut ui, &mut input, "archive", 2300, &[3]));
        assert_eq!(indices(&ui)[1], 80);
        assert!(!text(&mut ui, &mut input, "Deploy", 2400, &[3]));
        assert!(text(&mut ui, &mut input, "Publish", 2500, &[3]));
        assert_eq!(indices(&ui)[1], 60);

        focus(&ui, &mut input, &[4]);
        assert!(text(&mut ui, &mut input, "Preview", 2550, &[4]));
        assert_eq!(indices(&ui), [3, 60, 4]);
        disable(&mut ui);
        focus(&ui, &mut input, &[2]);
        assert!(!text(&mut ui, &mut input, "a", 2600, &[2]));
        assert_eq!(indices(&ui), [3, 60, 4]);
    }

    exercise(
        list_ui::TypeaheadDemo::new(),
        |ui| {
            [
                ui.get_selected_row(),
                ui.get_selected_key(),
                ui.get_selected_string(),
            ]
        },
        |ui| ui.set_search_enabled(false),
    );
    exercise(
        interpret_list_fixture("TypeaheadDemo"),
        |ui| {
            ["selected-row", "selected-key", "selected-string"].map(|name| {
                let Value::Int(value) = ui.get(name).unwrap() else {
                    panic!("expected integer {name}");
                };
                value
            })
        },
        |ui| ui.set("search-enabled", Value::Bool(false)).unwrap(),
    );
}

#[test]
fn list_selection_rejects_rows_removed_while_reading_current_index() {
    use expressions_ui::ListSelectionParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction::Select;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ListSelectionParity")
        .unwrap();
    let mut expected = ListSelectionParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();

    let actual_model = actual.string_model("labels").unwrap();
    let expected_model = expected.model_labels();
    actual
        .on("read-selection", {
            let model = Cell::new(Some(actual_model.clone()));
            Rc::new(move |_| {
                if let Some(model) = model.take() {
                    assert_eq!(model.remove(2), Some("C".into()));
                }
                Ok(Some((-1_i64).into()))
            })
        })
        .unwrap();
    expected.on_read_selection({
        let model = Cell::new(Some(expected_model.clone()));
        move || {
            if let Some(model) = model.take() {
                assert_eq!(model.remove(2), Some("C".into()));
            }
            -1
        }
    });
    assert!(!actual.control_at(&actual_scene, &[0], Select(2)));
    assert!(!expected.control_at(&expected_scene, &[0], Select(2)));
    assert_eq!(actual_model.len(), 2);
    assert_eq!(expected_model.len(), 2);
    assert_eq!(actual.get("selected"), Ok((-1_i64).into()));
    assert_eq!(expected.get_selected(), -1);
    assert_eq!(actual.get("changes"), Ok(0_i64.into()));
    assert_eq!(expected.get_changes(), 0);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn list_rows_only_materializes_views_in_the_current_scene() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("MountedListParity")
        .unwrap();
    let mut generated = expressions_ui::MountedListParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("row-label", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(row)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*row);
                Ok(Some(Value::String(row.to_string())))
            })
        })
        .unwrap();
    generated.on_row_label({
        let calls = expected_calls.clone();
        move |row| {
            calls.borrow_mut().push(row);
            row.to_string()
        }
    });
    let path = &[0, 1, 0];
    let row_counts = |generated: &dyn Component| {
        [
            interpreted.list_rows(path, 1..3).len(),
            generated.list_rows(path, 1..3).len(),
        ]
    };

    assert_eq!(row_counts(&generated), [0, 0]);
    assert!(actual_calls.take().is_empty());
    assert!(expected_calls.take().is_empty());

    interpreted.set("page", 1_i64.into()).unwrap();
    generated.set_page(1);
    let actual = interpreted.list_rows(path, 1..3);
    let expected = generated.list_rows(path, 1..3);
    assert_eq!(actual.len(), 2);
    assert_eq!(expected.len(), 2);
    for (actual, expected) in actual.iter().zip(&expected) {
        assert_same_scene(actual, expected);
    }
    assert_eq!(actual_calls.take(), [1, 2]);
    assert_eq!(expected_calls.take(), [1, 2]);

    interpreted.set("show-list", false.into()).unwrap();
    generated.set_show_list(false);
    assert_eq!(row_counts(&generated), [0, 0]);
    assert!(actual_calls.take().is_empty());
    assert!(expected_calls.take().is_empty());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_single_selection_checks_live_cursor_and_emits_one_row_event() {
    use xrack_runtime::ControlAction::Select;

    let (mut actual, mut expected) = table_row_selection_fixture();
    let path = [0];
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    assert!(
        actual_scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .selection
            .is_none()
    );
    assert!(
        expected_scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .selection
            .is_none()
    );
    assert!(actual.control_at(&actual_scene, &path, Select(1)));
    assert!(expected.control_at(&expected_scene, &path, Select(1)));
    assert!(!actual.control_at(&actual_scene, &path, Select(1)));
    assert!(!expected.control_at(&expected_scene, &path, Select(1)));

    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    actual.set("current", 0_i64.into()).unwrap();
    expected.set_current(0);
    assert!(actual.control_at(&actual_scene, &path, Select(1)));
    assert!(expected.control_at(&expected_scene, &path, Select(1)));
    assert_eq!(actual.get("current"), Ok(1_i64.into()));
    assert_eq!(expected.get_current(), 1);
    assert_eq!(actual.get("row-events"), Ok(2_i64.into()));
    assert_eq!(expected.get_row_events(), 2);
    assert_eq!(actual.get("cell-events"), Ok(0_i64.into()));
    assert_eq!(expected.get_cell_events(), 0);
    assert_eq!(actual.get("selection-events"), Ok(0_i64.into()));
    assert_eq!(expected.get_selection_events(), 0);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_selection_rejects_stale_mode_and_disabled_views() {
    use xrack_runtime::ControlAction::{Select, TableSelection};
    use xrack_runtime::{RowSelection, TableSelectionAction};

    let (mut actual, mut expected) = table_row_selection_fixture();
    let path = [0];
    let actual_plain = actual.render_shared();
    let expected_plain = expected.render_shared();
    actual.set("multiple", true.into()).unwrap();
    expected.set_multiple(true);
    assert!(!actual.control_at(&actual_plain, &path, Select(1)));
    assert!(!expected.control_at(&expected_plain, &path, Select(1)));

    let actual_multiple = actual.render_shared();
    let expected_multiple = expected.render_shared();
    let toggle = TableSelection(TableSelectionAction::Row {
        index: 1,
        operation: RowSelection::Toggle,
    });
    actual.set("allowed", false.into()).unwrap();
    expected.set_allowed(false);
    assert!(!actual.control_at(&actual_multiple, &path, toggle));
    assert!(!expected.control_at(&expected_multiple, &path, toggle));
    actual.set("allowed", true.into()).unwrap();
    expected.set_allowed(true);
    actual.set("multiple", false.into()).unwrap();
    expected.set_multiple(false);
    assert!(!actual.control_at(&actual_multiple, &path, toggle));
    assert!(!expected.control_at(&expected_multiple, &path, toggle));

    actual.set("multiple", true.into()).unwrap();
    expected.set_multiple(true);
    assert!(actual.control_at(&actual_multiple, &path, toggle));
    assert!(expected.control_at(&expected_multiple, &path, toggle));
    assert_eq!(actual.get("current"), Ok(1_i64.into()));
    assert_eq!(expected.get_current(), 1);
    assert_eq!(actual.get("row-events"), Ok(1_i64.into()));
    assert_eq!(expected.get_row_events(), 1);
    assert_eq!(actual.get("cell-events"), Ok(1_i64.into()));
    assert_eq!(expected.get_cell_events(), 1);
    assert_eq!(actual.get("selection-events"), Ok(1_i64.into()));
    assert_eq!(expected.get_selection_events(), 1);
    assert_same_scene(&actual.render_shared(), &expected.render_shared());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_selection_rejects_rows_removed_during_cursor_read() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction::Select;

    for multiple in [false, true] {
        let (mut actual, mut expected) = table_row_selection_fixture();
        actual.set("multiple", multiple.into()).unwrap();
        expected.set_multiple(multiple);
        let actual_scene = actual.render_shared();
        let expected_scene = expected.render_shared();
        let actual_model = actual.string_model("labels").unwrap();
        let expected_model = expected.model_labels();
        actual
            .on("read-row", {
                let model = Cell::new(Some(actual_model.clone()));
                Rc::new(move |_| {
                    if let Some(model) = model.take() {
                        assert_eq!(model.remove(2), Some("C".into()));
                    }
                    Ok(Some((-1_i64).into()))
                })
            })
            .unwrap();
        expected.on_read_row({
            let model = Cell::new(Some(expected_model.clone()));
            move || {
                if let Some(model) = model.take() {
                    assert_eq!(model.remove(2), Some("C".into()));
                }
                -1
            }
        });
        assert!(!actual.control_at(&actual_scene, &[0], Select(2)));
        assert!(!expected.control_at(&expected_scene, &[0], Select(2)));
        assert_eq!(actual_model.len(), 2);
        assert_eq!(expected_model.len(), 2);
        assert_eq!(actual.get("current"), Ok((-1_i64).into()));
        assert_eq!(expected.get_current(), -1);
        assert_eq!(actual.get("row-events"), Ok(0_i64.into()));
        assert_eq!(expected.get_row_events(), 0);
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn table_selection_rejects_the_previous_column_order() {
    use xrack_runtime::ControlAction::{MoveColumn, Select, TableSelection};
    use xrack_runtime::{RowSelection, TableSelectionAction};

    let mut actual = interpret_table_fixture("TableDemo");
    let mut generated = table_ui::TableDemo::new();
    let records = vec!["first".into(), "second".into()];
    actual
        .set("records", Value::StringList(records.clone()))
        .unwrap();
    generated.set_records(records);
    let path = [0, 2];
    let before = actual.render_shared();
    let expected_before = generated.render_shared();
    let reorder = MoveColumn { from: 0, to: 1 };
    assert!(actual.control_at(&before, &path, reorder));
    assert!(generated.control_at(&expected_before, &path, reorder));

    for action in [
        Select(1),
        TableSelection(TableSelectionAction::Row {
            index: 1,
            operation: RowSelection::Replace,
        }),
    ] {
        assert!(!generated.control_at(&expected_before, &path, action));
        assert!(!actual.control_at(&before, &path, action));
    }
    assert_eq!(actual.get("selections"), Ok(Value::Int(0)));
    assert_eq!(generated.get_selections(), 0);

    let after = actual.render_shared();
    let expected_after = generated.render_shared();
    assert!(actual.control_at(&after, &path, Select(1)));
    assert!(generated.control_at(&expected_after, &path, Select(1)));
    assert_eq!(actual.get("current"), Ok(Value::Int(1)));
    assert_eq!(generated.get_current(), 1);
    assert_eq!(actual.get("selections"), Ok(Value::Int(1)));
    assert_eq!(generated.get_selections(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_row_heights_and_scroll_anchor_match_compiled_mode() {
    use table_ui::{LogRow, ProjectedRowsDemo};
    use xrack_layout::Size;
    use xrack_runtime::{Length, ListMetrics, RecordList, RecordValue};

    let interpreted = interpret_table_fixture("ProjectedRowsDemo");
    let mut generated = ProjectedRowsDemo::new();
    let rows: Vec<_> = (0..128)
        .map(|index| LogRow {
            message: index.to_string(),
            severity: "info".into(),
            height: Length(if index == 30 { 64.0 } else { 0.0 }),
        })
        .collect();
    let records = RecordList::new(
        "LogRow",
        rows.iter()
            .map(|row| {
                RecordValue::new(
                    "LogRow",
                    [
                        ("message".into(), row.message.clone().into()),
                        ("severity".into(), row.severity.clone().into()),
                        ("height".into(), row.height.into()),
                    ]
                    .into(),
                )
            })
            .collect(),
    );
    interpreted
        .set("entries", Value::RecordList(records.clone()))
        .unwrap();
    generated.set_entries(rows);
    let model = generated.model_entries();
    let size = Size::new(660.0, 310.0);
    let mut interpreted = ui_driver::UiDriver::new(interpreted, FixedText, size);
    let mut generated = ui_driver::UiDriver::new(generated, FixedText, size);
    interpreted.update(|ui| {
        ui.invoke("center-row", &[Value::Int(30)]).unwrap();
    });
    generated.update(|ui| ui.invoke_center_row(30));
    let anchor = interpreted.scene().children[1].children[0].row_key;
    assert_eq!(
        interpreted.component().get("offset"),
        Ok(generated.component().get_offset().into())
    );
    assert_eq!(
        interpreted.scene().children[1].list_view().metrics,
        generated.scene().children[1].list_view().metrics
    );
    assert!(interpreted.scene().children[1].children.len() < 10);
    interpreted.update(|ui| {
        ui.invoke("set-height", &[Value::Int(30), Length(80.0).into()])
            .unwrap();
    });
    generated.update(|ui| ui.invoke_set_height(30, Length(80.0)));
    interpreted.update(|_| {
        for (row, height) in [(0, 96.0), (30, 120.0)] {
            let record = records
                .model()
                .row(row)
                .unwrap()
                .with_field(&["height".into()], Length(height).into())
                .unwrap();
            assert!(records.model().set_row(row, record));
        }
    });
    generated.update(|_| {
        for (row, height) in [(0, 96.0), (30, 120.0)] {
            let mut record = model.row(row).unwrap();
            record.height = Length(height);
            assert!(model.set_row(row, record));
        }
    });
    let row = |scene: &Node, view, index| {
        ListMetrics::row_height_at(scene.child_at(view).unwrap(), index)
    };
    assert_eq!(row(interpreted.scene(), 1, 30), 80.0);
    assert_eq!(row(interpreted.scene(), 2, 30), 120.0);
    assert_eq!(
        row(interpreted.scene(), 1, 30),
        row(generated.scene(), 1, 30)
    );
    assert_eq!(interpreted.scene().children[1].children[0].row_key, anchor);
    assert_eq!(
        interpreted.component().get("offset"),
        Ok(generated.component().get_offset().into())
    );
    interpreted.update(|ui| {
        ui.invoke("set-height", &[Value::Int(30), Length(-1.0).into()])
            .unwrap();
    });
    generated.update(|ui| ui.invoke_set_height(30, Length(-1.0)));
    assert_eq!(row(interpreted.scene(), 1, 30), 120.0);
    assert_eq!(
        row(interpreted.scene(), 1, 30),
        row(generated.scene(), 1, 30)
    );
}

#[test]
fn wide_tables_materialize_only_current_logical_columns() {
    use table_ui::WideTableDemo;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, RowSelection, TableSelectionAction};

    fn columns(scene: &xrack_runtime::Node) -> &[xrack_runtime::Node] {
        &scene.children[1]
            .table_view()
            .header
            .as_ref()
            .unwrap()
            .columns
    }

    let mut interpreted = interpret_table_fixture("WideTableDemo");
    let mut generated = WideTableDemo::new();
    let size = Size::new(620.0, 320.0);
    let input = Interaction::default();
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    for action in [
        ControlAction::ResizeColumn {
            column: 0,
            width: 136,
        },
        ControlAction::MoveColumn { from: 11, to: 1 },
    ] {
        assert!(interpreted.control_at(&actual, &[1], action));
        assert!(generated.control_at(&expected, &[1], action));
    }
    let before = [actual, expected];
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    for (before, current) in before.iter().zip([&actual, &expected]) {
        assert!(columns(before)[1].shares_storage_with(&columns(current)[1]));
        assert!(columns(before)[11].shares_storage_with(&columns(current)[11]));
    }
    let select = ControlAction::TableSelection(TableSelectionAction::Cell {
        row: 0,
        column: 11,
        operation: RowSelection::Replace,
    });
    assert!(interpreted.control_at(&actual, &[1], select));
    assert!(generated.control_at(&expected, &[1], select));
    interpreted.set("show-number", false.into()).unwrap();
    interpreted.set("show-february", false.into()).unwrap();
    generated.set_show_number(false);
    generated.set_show_february(false);
    let before_hide = [actual, expected];
    let (actual, actual_layout) = prepare_list(&interpreted, &input, size);
    let (expected, expected_layout) = prepare_list(&generated, &input, size);
    for (before, current) in before_hide.iter().zip([&actual, &expected]) {
        assert!(columns(before)[0].is_visible());
        assert!(!columns(current)[0].is_visible());
        assert!(columns(before)[1].shares_storage_with(&columns(current)[1]));
    }
    let indices = |layout: &xrack_layout::LayoutNode| {
        layout
            .at_path(&[1])
            .unwrap()
            .table
            .as_ref()
            .unwrap()
            .visual_columns()
            .collect::<Vec<_>>()
    };
    assert_eq!(indices(&actual_layout), indices(&expected_layout));
    for scene in [&actual, &expected] {
        let table = scene.at_path(&[1]).unwrap();
        let xrack_runtime::ItemViewState::Table(state) = table.item_view_state() else {
            panic!("wide table missing its typed view")
        };
        assert!(state.header.is_some());
        assert!(state.list.metrics.is_some());
        assert!(std::ptr::eq(&state.list, table.list_view()));
        let original = scene.at_path(&[1, 0, 0]).unwrap();
        assert!(matches!(
            original.item_view_state(),
            xrack_runtime::ItemViewState::Row(_)
        ));
        let mut row = original.clone();
        let mut index = xrack_runtime::SceneIndex::default();
        index.synchronize(&row, 1);
        let key = index.node_at(&[11]);
        assert!(key.is_some());
        assert!(row.push_child(xrack_runtime::Node::hidden()).is_none());
        assert!(row.shares_storage_with(original));
        assert!(row.edit(|e| e.child(0, |_| unreachable!())).is_none());
        row.edit(|e| e.child(11, |cell| cell.set_key_handlers(1)))
            .unwrap();
        let changes = index.synchronize(&row, 1);
        assert_eq!((changes.input, changes.measure), (1, 0));
        assert_eq!(index.node_at(&[11]), key);
        assert_eq!(original.child_at(11).unwrap().key_handlers(), 0);
    }
    assert_eq!(
        actual.at_path(&[1, 0, 0, 11]).unwrap().text("text"),
        Some("1 / 12")
    );
    assert!(actual.at_path(&[1, 0, 0, 0]).is_none());
    assert!(actual.at_path(&[1, 0, 0, 2]).is_none());
    assert_eq!(
        actual.at_path(&[1, 0, 0]).unwrap().children.len(),
        expected.at_path(&[1, 0, 0]).unwrap().children.len()
    );
    assert_eq!(
        interpreted.copy_table_at(&actual, &[1], &indices(&actual_layout)),
        generated.copy_table_at(&expected, &[1], &indices(&expected_layout))
    );
}

#[test]
fn table_row_group_boxes_keep_independent_state_and_route_their_children() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RowGroupInputParity")
        .unwrap();
    let mut compiled = expressions_ui::RowGroupInputParity::new();
    let input = xrack_layout::Interaction::default();
    let size = xrack_layout::Size::new(320.0, 200.0);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    let group_a = [0, 0, 0, 0];
    let group_b = [0, 1, 0, 0];
    let button_a = [0, 0, 0, 0, 0, 0];
    let button_b = [0, 1, 0, 0, 0, 0];
    let nested_a = [0, 0, 0, 0, 1, 0];
    let nested_b = [0, 1, 0, 0, 1, 0];
    assert!(interpreted.dispatch_at(&actual, &group_b, "clicked"));
    assert!(compiled.dispatch_at(&expected, &group_b, "clicked"));
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &*actual),
        (&mut compiled as &mut dyn Component, &*expected),
    ] {
        assert!(scene.at_path(&group_a).unwrap().boolean("checked", false));
        assert!(!scene.at_path(&group_b).unwrap().boolean("checked", true));
        assert!(ui.dispatch_at(scene, &button_a, "clicked"));
        assert!(!ui.dispatch_at(scene, &button_b, "clicked"));
        assert!(ui.dispatch_at(scene, &nested_a, "clicked"));
        assert!(ui.dispatch_at(scene, &group_a, "clicked"));
        assert!(!ui.dispatch_at(scene, &button_a, "clicked"));
        assert!(!ui.dispatch_at(scene, &nested_a, "clicked"));
        assert!(ui.dispatch_at(scene, &group_b, "clicked"));
    }
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    assert_same_scene(&actual, &expected);
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &*actual),
        (&mut compiled as &mut dyn Component, &*expected),
    ] {
        assert!(!ui.dispatch_at(scene, &button_a, "clicked"));
        assert!(ui.dispatch_at(scene, &button_b, "clicked"));
    }

    let dynamic_rows = interpreted.record_model("rows").unwrap();
    assert!(dynamic_rows.model().sort_by(|left, right| {
        let name = |row: &xrack_runtime::RecordValue| match row.field("name") {
            Some(Value::String(name)) => name.clone(),
            _ => unreachable!(),
        };
        name(right).cmp(&name(left))
    }));
    assert!(
        compiled
            .model_rows()
            .sort_by(|left, right| right.name.cmp(&left.name))
    );
    assert!(!interpreted.dispatch_at(&actual, &group_a, "clicked"));
    assert!(!compiled.dispatch_at(&expected, &group_a, "clicked"));
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    assert_same_scene(&actual, &expected);
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &*actual),
        (&mut compiled as &mut dyn Component, &*expected),
    ] {
        assert!(ui.dispatch_at(scene, &button_a, "clicked"));
        assert!(!ui.dispatch_at(scene, &button_b, "clicked"));
    }
    assert_eq!(interpreted.get("hits"), Ok("ABB".to_owned().into()));
    assert_eq!(compiled.get_hits(), "ABB");
    assert!(actual.at_path(&nested_a).unwrap().boolean("checked", false));
    assert!(!actual.at_path(&nested_b).unwrap().boolean("checked", true));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn custom_table_selection_handles_adjust_the_same_range_in_both_engines() {
    use std::time::Instant;
    use table_ui::SelectionHandlesDemo;
    use xrack_layout::{Interaction, Point, Rect, Size};
    use xrack_runtime::{ControlAction, TableSelectionAction};

    fn exercise(ui: &mut impl Component, grid: usize) {
        let path = [grid];
        let size = Size::new(632.0, 310.0);
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, size);
        let target = input.accessibility_target(&scene, &layout, &path).unwrap();
        input.focus_target(&scene, &layout, target);
        assert!(ui.control_at(
            &scene,
            &path,
            ControlAction::TableSelection(TableSelectionAction::DragRange {
                anchor: (0, 0),
                end: (1, 1),
                additive: false,
            }),
        ));

        let (scene, layout) = prepare_list(ui, &input, size);
        let node = scene.at_path(&path).unwrap();
        let table = layout.at_path(&path).unwrap();
        assert_eq!(
            node.table_selection_part(0).unwrap().kind,
            ItemKind::SelectionStartHandle
        );
        assert_eq!(
            node.table_selection_part(1).unwrap().kind,
            ItemKind::SelectionEndHandle
        );
        assert!(
            node.children
                .iter()
                .all(|row| row.kind == ItemKind::ListRow)
        );
        let handles = |input: &Interaction| {
            input
                .table_selection_handle_parts(&path, node, table)
                .collect::<Vec<_>>()
        };
        let before = handles(&input);
        assert_eq!(
            before
                .iter()
                .map(|(side, rect)| (*side, rect.width, rect.height))
                .collect::<Vec<_>>(),
            [(0, 12.0, 16.0), (1, 17.0, 14.0)]
        );
        let center = |rect: Rect| Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        };
        input.pointer_move(&scene, &layout, center(before[1].1));
        assert!(input.press_table_selection_handle(&scene, &layout));
        let destination = Point {
            x: center(before[1].1).x,
            y: table.children[2].bounds.y + table.children[2].bounds.height * 0.5,
        };
        input.pointer_move(&scene, &layout, destination);
        assert!(input.move_table_drag_selection(&layout, Instant::now()));
        let draft = handles(&input);
        assert_eq!(draft[0], before[0]);
        assert!(draft[1].1.y > before[1].1.y);
        assert_eq!(
            node.list_view().selection.as_ref().unwrap().drag_range(),
            Some([(0, 0), (1, 1)])
        );
        let action = input.finish_table_drag_selection(&scene, &layout).unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
        let (after, frame) = prepare_list(ui, &input, size);
        let node = after.at_path(&path).unwrap();
        assert_eq!(
            node.list_view().selection.as_ref().unwrap().drag_range(),
            Some([(0, 0), (2, 1)])
        );
        assert_eq!(
            input
                .table_selection_handle_parts(&path, node, frame.at_path(&path).unwrap())
                .collect::<Vec<_>>(),
            draft
        );
    }

    let mut interpreted = interpret_table_fixture("SelectionHandlesDemo");
    let mut generated = SelectionHandlesDemo::new();
    for grid in [1, 2] {
        exercise(&mut interpreted, grid);
        exercise(&mut generated, grid);
    }
    interpreted.set("show-end", false.into()).unwrap();
    generated.set_show_end(false);
    fn check_hidden(ui: &impl Component) {
        let path = [1];
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(632.0, 310.0));
        let target = input.accessibility_target(&scene, &layout, &path).unwrap();
        input.focus_target(&scene, &layout, target);
        assert_eq!(
            input
                .table_selection_handle_parts(
                    &path,
                    scene.at_path(&path).unwrap(),
                    layout.at_path(&path).unwrap()
                )
                .map(|(index, _)| index)
                .collect::<Vec<_>>(),
            [0]
        );
    }
    check_hidden(&interpreted);
    check_hidden(&generated);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_row_drag_rejects_a_mismatched_origin_before_reading_live_rows() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    let scenes = [interpreted.render_shared(), generated.render_shared()];
    let keys = scenes.each_ref().map(|scene| {
        scene.children[0].list_row_renderer().unwrap().render(0..1)[0]
            .row_key
            .unwrap()
    });
    let rows = interpreted.get("rows").unwrap();
    let actual_reads = Rc::new(Cell::new(0));
    let expected_reads = Rc::new(Cell::new(0));
    interpreted
        .on("source", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(rows.clone()))
            })
        })
        .unwrap();
    generated.on_source({
        let rows = generated.get_rows();
        let reads = expected_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            rows.clone()
        }
    });

    for (ui, scene, row) in [
        (&mut interpreted as &mut dyn Component, &scenes[0], keys[0]),
        (&mut generated, &scenes[1], keys[1]),
    ] {
        let table = &scene.children[0];
        assert!(table.boolean("movable-rows", false));
        let (model, revision) = table.model_stamp().unwrap();
        assert!(!ui.control_at(
            scene,
            &[0],
            ControlAction::MoveRow {
                from: 0,
                to: 1,
                row,
                stamp: (model, revision.wrapping_add(1)),
            },
        ));
    }
    assert_eq!([actual_reads.get(), expected_reads.get()], [0, 0]);
    for (ui, scene, row) in [
        (&mut interpreted as &mut dyn Component, &scenes[0], keys[0]),
        (&mut generated, &scenes[1], keys[1]),
    ] {
        let table = &scene.children[0];
        assert!(!ui.control_at(
            scene,
            &[0],
            ControlAction::MoveRow {
                from: 0,
                to: 1,
                row,
                stamp: table.model_stamp().unwrap(),
            },
        ));
    }
    assert_eq!([actual_reads.get(), expected_reads.get()], [1, 1]);
    assert_eq!(interpreted.get("moves"), Ok(0_i64.into()));
    assert_eq!(generated.get_moves(), 0);
}

#[test]
fn table_sort_rejects_a_model_invalidated_during_cursor_read() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    actual
        .on("selected", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    let rows = owner.get("rows").unwrap();
                    owner
                        .on("source", Rc::new(move |_| Ok(Some(rows.clone()))))
                        .unwrap();
                }
                Ok(Some(0_i64.into()))
            })
        })
        .unwrap();
    generated.on_selected({
        let owner = generated.as_weak();
        let replace = Cell::new(true);
        move || {
            if replace.replace(false) {
                let mut owner = owner.upgrade().unwrap();
                let rows = owner.get_rows();
                owner.on_source(move || rows.clone());
            }
            0
        }
    });
    actual.invoke("sort-reverse", &[]).unwrap();
    generated.invoke_sort_reverse();
    assert_eq!(actual.get("sort-column"), Ok((-1_i64).into()));
    assert_eq!(generated.get_sort_column(), -1);
    assert_eq!(actual.get("events"), Ok(String::new().into()));
    assert_eq!(generated.get_events(), "");

    actual.invoke("sort-reverse", &[]).unwrap();
    generated.invoke_sort_reverse();
    assert_eq!(actual.get("sort-column"), Ok(0_i64.into()));
    assert_eq!(generated.get_sort_column(), 0);
    assert_eq!(
        actual.get("events"),
        Ok("cursor:1;descending:0;".to_owned().into())
    );
    assert_eq!(generated.get_events(), "cursor:1;descending:0;");

    actual.invoke("clear-sort", &[]).unwrap();
    generated.invoke_clear_sort();
    assert_eq!(actual.get("sort-column"), Ok((-1_i64).into()));
    assert_eq!(generated.get_sort_column(), -1);
    assert_eq!(
        actual.get("events"),
        Ok("cursor:1;descending:0;cursor:0;".to_owned().into())
    );
    assert_eq!(generated.get_events(), "cursor:1;descending:0;cursor:0;");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn programmatic_table_selection_rejects_an_invalidated_model() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    actual
        .on("selected", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    let rows = owner.get("rows").unwrap();
                    owner
                        .on("source", Rc::new(move |_| Ok(Some(rows.clone()))))
                        .unwrap();
                }
                Ok(Some(0_i64.into()))
            })
        })
        .unwrap();
    generated.on_selected({
        let owner = generated.as_weak();
        let replace = Cell::new(true);
        move || {
            if replace.replace(false) {
                let mut owner = owner.upgrade().unwrap();
                let rows = owner.get_rows();
                owner.on_source(move || rows.clone());
            }
            0
        }
    });
    actual
        .invoke("select-cell", &[1_i64.into(), 0_i64.into()])
        .unwrap();
    generated.invoke_select_cell(1, 0);
    assert_eq!(actual.get("events"), Ok(String::new().into()));
    assert_eq!(generated.get_events(), "");

    actual
        .invoke("select-cell", &[1_i64.into(), 0_i64.into()])
        .unwrap();
    generated.invoke_select_cell(1, 0);
    assert_eq!(
        actual.get("events"),
        Ok("cursor:1;cell:1/0;".to_owned().into())
    );
    assert_eq!(generated.get_events(), "cursor:1;cell:1/0;");
    assert_same_scene(&actual.render(), &generated.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn host_table_snapshot_reads_cursor_before_selection_mode() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::SelectionTarget;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));

    interpreted
        .on("selected", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.borrow_mut().push("cursor");
                Ok(Some(0_i64.into()))
            })
        })
        .unwrap();
    interpreted
        .on("selection-mode", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.borrow_mut().push("mode");
                Ok(Some(SelectionTarget::Cells.into()))
            })
        })
        .unwrap();
    generated.on_selected({
        let calls = expected_calls.clone();
        move || {
            calls.borrow_mut().push("cursor");
            0
        }
    });
    generated.on_selection_mode({
        let calls = expected_calls.clone();
        move || {
            calls.borrow_mut().push("mode");
            SelectionTarget::Cells
        }
    });

    let actual = interpreted.table_selection("table").unwrap();
    let expected = generated.table_selection("table").unwrap();
    assert_eq!(*expected_calls.borrow(), ["cursor", "mode"]);
    assert_eq!(*actual_calls.borrow(), ["cursor", "mode"]);
    assert_eq!(actual.target(), expected.target());
    assert_eq!(actual.current_column(), expected.current_column());
    assert_eq!(actual.len(), expected.len());
}

#[test]
fn rendered_table_selection_uses_the_scene_model_and_mode() {
    use std::rc::Rc;
    use xrack_runtime::SelectionTarget;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    interpreted
        .on("column-title", {
            let weak = interpreted.as_weak();
            Rc::new(move |_| {
                let ui = weak.upgrade().unwrap();
                ui.set("query", "two".to_owned().into()).unwrap();
                ui.on(
                    "selection-mode",
                    Rc::new(|_| Ok(Some(SelectionTarget::Rows.into()))),
                )
                .unwrap();
                Ok(Some("Name".to_owned().into()))
            })
        })
        .unwrap();
    generated.on_column_title({
        let weak = generated.as_weak();
        move || {
            let mut ui = weak.upgrade().unwrap();
            ui.set_query("two".into());
            ui.on_selection_mode(|| SelectionTarget::Rows);
            "Name".into()
        }
    });

    for ui in [&interpreted as &dyn Component, &generated] {
        let scene = ui.render_shared();
        let table = scene.find("table").unwrap();
        assert_eq!(table.list_view().metrics.unwrap().row_count, 2);
        let selection = table.list_view().selection.as_ref().unwrap();
        assert_eq!(Some(selection.structure_stamp()), table.model_stamp());
        assert_eq!(selection.target(), table.selection_target());
        assert_eq!(selection.target(), SelectionTarget::Cells);

        let updated = ui.render_shared();
        let table = updated.find("table").unwrap();
        assert_eq!(table.list_view().metrics.unwrap().row_count, 1);
        assert_eq!(
            table.list_view().selection.as_ref().unwrap().target(),
            SelectionTarget::Rows
        );
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_selection_with_empty_cell_handler_does_not_resample_bindings() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{RowSelection, SelectionTarget, TableSelectionAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableRowNotificationParity")
        .unwrap();
    let mut generated = expressions_ui::TableRowNotificationParity::new();
    let actual_reads = Rc::new(Cell::new(0));
    let expected_reads = Rc::new(Cell::new(0));
    interpreted
        .on("selection-mode", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(SelectionTarget::Cells.into()))
            })
        })
        .unwrap();
    generated.on_selection_mode({
        let reads = expected_reads.clone();
        move |_| {
            reads.set(reads.get() + 1);
            SelectionTarget::Cells
        }
    });

    let action = TableSelectionAction::Cell {
        row: 1,
        column: 0,
        operation: RowSelection::Replace,
    };
    assert!(interpreted.select_table("table", action).unwrap());
    assert!(generated.select_table("table", action));
    assert_eq!([actual_reads.get(), expected_reads.get()], [1, 1]);
    assert_eq!(interpreted.get("revision"), Ok(1_i64.into()));
    assert_eq!(generated.get_events(), "row:1;count:1;");
    assert_eq!(interpreted.get("events"), Ok(generated.get_events().into()));
}

#[test]
fn table_range_command_evaluates_operands_before_rejecting_an_invalid_index() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let expected_reads = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("selection-position", {
            let reads = actual_reads.clone();
            Rc::new(move |args| {
                let [Value::Int(position)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*position);
                Ok(Some((*position).into()))
            })
        })
        .unwrap();
    generated.on_selection_position({
        let reads = expected_reads.clone();
        move |position| {
            reads.borrow_mut().push(position);
            position
        }
    });

    for (first, count) in [(-1_i64, 0), (0, 2)] {
        interpreted
            .invoke("select-range", &[first.into(), 1_i64.into()])
            .unwrap();
        generated.invoke_select_range(first, 1);
        assert_eq!(actual_reads.take(), [first, 1]);
        assert_eq!(expected_reads.take(), [first, 1]);
        assert_eq!(interpreted.table_selection("table").unwrap().len(), count);
        assert_eq!(generated.table_selection("table").unwrap().len(), count);
    }
    assert_eq!(interpreted.get("events"), Ok(generated.get_events().into()));
}
