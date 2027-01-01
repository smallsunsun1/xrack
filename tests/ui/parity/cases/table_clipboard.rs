use crate::*;

#[test]
fn pending_table_paste_does_not_keep_its_component_alive() {
    use expressions_ui::ProjectedPasteParity;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let interpreted = program.create("ProjectedPasteParity").unwrap();
    let generated = ProjectedPasteParity::new();
    let actual_rows = interpreted.record_model("rows").unwrap();
    let expected_rows = generated.model_rows();
    let actual_stamp = actual_rows.model().edit_stamp();
    let expected_stamp = expected_rows.edit_stamp();
    let actual_weak = interpreted.as_weak();
    let expected_weak = generated.as_weak();
    let capture = |ui: &dyn Component| {
        ui.prepare_table_paste(&ui.render_shared(), &[0], 0, vec![0])
            .expect("paste destination")
    };
    let actual_paste = capture(&interpreted);
    let expected_paste = capture(&generated);
    drop(interpreted);
    drop(generated);

    // The row models may outlive the components that initiated the clipboard reads.
    assert!(actual_weak.upgrade().is_none());
    assert!(expected_weak.upgrade().is_none());
    assert!(!actual_paste("late clipboard reply"));
    assert!(!expected_paste("late clipboard reply"));
    assert_eq!(actual_rows.model().edit_stamp(), actual_stamp);
    assert_eq!(expected_rows.edit_stamp(), expected_stamp);
}

#[test]
fn standard_table_paste_and_edit_history_match_compiled_transactions() {
    use table_ui::{InventoryRow, StandardTableDemo};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{RecordList, RecordValue, Time};

    let mut interpreted = interpret_table_fixture("StandardTableDemo");
    let mut generated = StandardTableDemo::new();
    interpreted.set("edit-columns", true.into()).unwrap();
    interpreted.set("paste-cells", true.into()).unwrap();
    generated.set_edit_columns(true);
    generated.set_paste_cells(true);
    let rows = vec![InventoryRow::default(); 3];
    let records = RecordList::new(
        "InventoryRow",
        rows.iter()
            .map(|row| {
                RecordValue::new(
                    "InventoryRow",
                    [
                        ("name".into(), row.name.clone().into()),
                        ("units".into(), row.units.into()),
                        ("available".into(), row.available.into()),
                        ("refreshed".into(), Value::Time(row.refreshed)),
                    ]
                    .into(),
                )
            })
            .collect(),
    );
    interpreted
        .set("inventory", Value::RecordList(records.clone()))
        .unwrap();
    generated.set_inventory(rows);
    let actual = records.model();
    let expected = generated.model_inventory();
    let path = [0, 1];
    let paste = |ui: &dyn Component, columns| {
        ui.prepare_table_paste(&ui.render_shared(), &path, 0, columns)
            .unwrap()
    };
    let compare = || {
        for (actual, expected) in actual.snapshot().iter().zip(expected.snapshot()) {
            assert_eq!(actual.field("name"), Some(&Value::String(expected.name)));
            assert_eq!(actual.field("units"), Some(&Value::Int(expected.units)));
            assert_eq!(
                actual.field("available"),
                Some(&Value::Bool(expected.available))
            );
            assert_eq!(
                actual.field("refreshed"),
                Some(&Value::Time(expected.refreshed))
            );
        }
    };

    let actual_stamp = actual.edit_stamp();
    for ui in [&interpreted as &dyn Component, &generated] {
        assert!(!paste(ui, vec![1, 3])("16\t09:00:00\n17\t25:00:00"));
    }
    assert_eq!(actual.edit_stamp(), actual_stamp);
    compare();
    let stale = paste(&interpreted, vec![1, 3]);
    let expected_stale = paste(&generated, vec![1, 3]);
    interpreted.set("lock-refresh-time", true.into()).unwrap();
    generated.set_lock_refresh_time(true);
    assert!(!stale("16\t09:00:00"));
    assert!(!expected_stale("16\t09:00:00"));
    interpreted.set("lock-refresh-time", false.into()).unwrap();
    generated.set_lock_refresh_time(false);

    let stale = paste(&interpreted, vec![1, 3]);
    let expected_stale = paste(&generated, vec![1, 3]);
    interpreted
        .invoke("move-visible-column", &[Value::Int(0), Value::Int(2)])
        .unwrap();
    generated.invoke_move_visible_column(0, 2);
    assert!(!stale("16\t09:00:00"));
    assert!(!expected_stale("16\t09:00:00"));
    let stale = paste(&interpreted, vec![1, 3]);
    let expected_stale = paste(&generated, vec![1, 3]);
    let external_name = "External row";
    let row = actual
        .row(2)
        .unwrap()
        .with_field(&["name".into()], Value::String(external_name.into()))
        .unwrap();
    assert!(actual.set_row(2, row));
    let mut row = expected.row(2).unwrap();
    row.name = external_name.into();
    assert!(expected.set_row(2, row));
    assert!(!stale("16\t09:00:00"));
    assert!(!expected_stale("16\t09:00:00"));

    let old_scene = interpreted.render_shared();
    let expected_old_scene = generated.render_shared();
    let stale = paste(&interpreted, vec![1, 3]);
    let expected_stale = paste(&generated, vec![1, 3]);
    let stamps = (actual.edit_stamp(), expected.edit_stamp());
    interpreted
        .invoke("move-visible-row", &[Value::Int(0), Value::Int(1)])
        .unwrap();
    generated.invoke_move_visible_row(0, 1);
    assert_eq!((actual.edit_stamp(), expected.edit_stamp()), stamps);
    for (ui, scene) in [
        (&interpreted as &dyn Component, &*old_scene),
        (&generated, &*expected_old_scene),
    ] {
        assert!(
            ui.prepare_table_paste(scene, &path, 0, vec![1, 3])
                .is_none()
        );
    }
    assert!(!stale("16\t09:00:00"));
    assert!(!expected_stale("16\t09:00:00"));
    interpreted
        .invoke("move-visible-row", &[Value::Int(1), Value::Int(0)])
        .unwrap();
    generated.invoke_move_visible_row(1, 0);

    assert!(paste(&interpreted, vec![1, 3])(
        "16\t09:00:00\n22\t12:00:00"
    ));
    assert!(paste(&generated, vec![1, 3])("16\t09:00:00\n22\t12:00:00"));
    compare();
    assert_eq!(
        actual.row(1).unwrap().field("refreshed"),
        Some(&Value::Time(Time::new(12, 0, 0).unwrap()))
    );
    let input = Interaction::default();
    let size = Size::new(620.0, 380.0);
    let (scene, _) = prepare_list(&interpreted, &input, size);
    let (generated_scene, _) = prepare_list(&generated, &input, size);
    let cell = [0, 1, 0, 0, 1];
    assert!(interpreted.commit_table_cell(&scene, &cell, "16", "44".into()));
    assert!(generated.commit_table_cell(&generated_scene, &cell, "16", "44".into()));
    compare();

    let external_name = "External edit";
    let row = actual
        .row(0)
        .unwrap()
        .with_field(&["name".into()], Value::String(external_name.into()))
        .unwrap();
    assert!(actual.set_row(0, row));
    let mut row = expected.row(0).unwrap();
    row.name = external_name.into();
    assert!(expected.set_row(0, row));
    for units in [16, 0] {
        assert!(interpreted.dispatch("undo-edit", "clicked"));
        assert!(generated.dispatch("undo-edit", "clicked"));
        compare();
        assert_eq!(
            actual.row(0).unwrap().field("units"),
            Some(&Value::Int(units))
        );
        assert_eq!(
            actual.row(0).unwrap().field("name"),
            Some(&Value::String(external_name.into()))
        );
    }
    for units in [16, 44] {
        assert!(interpreted.replay_table_edit_at(&interpreted.render_shared(), &path, true));
        assert!(generated.replay_table_edit_at(&generated.render_shared(), &path, true));
        compare();
        assert_eq!(
            actual.row(0).unwrap().field("units"),
            Some(&Value::Int(units))
        );
    }
}

#[test]
fn custom_table_typed_paste_matches_compiled_validation_and_replay() {
    use records_ui::RecordTableDemo;

    let source = include_str!("../../../../examples/table/records.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "records.xr", Default::default()).unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RecordTableDemo")
        .unwrap();
    let generated = RecordTableDemo::new();
    let Value::RecordList(actual) = interpreted.get("records").unwrap() else {
        panic!("expected record list");
    };
    let expected = generated.model_records();
    let path = [0, 1];
    let utilization = |ui: &dyn Component| {
        ui.list_rows(&path, 0..1)[0]
            .child_at(4)
            .unwrap()
            .text("accessible-description")
            .unwrap()
            .to_owned()
    };
    assert_eq!(utilization(&interpreted), "Utilization 25%");
    assert_eq!(utilization(&generated), "Utilization 25%");
    let paste = |ui: &dyn Component| {
        ui.prepare_table_paste(&ui.render_shared(), &path, 0, vec![0, 1, 2, 3, 4])
            .unwrap()
    };
    let valid = "Router\tOperations\t42\t0\t0.75\nSwitch\tTeam\t14\t1\t0.5";
    let invalid = "Router\tOperations\t42\t0\t0.75\nSwitch\tTeam\t9999\t1\t0.5";
    for ui in [&interpreted as &dyn Component, &generated] {
        assert!(!paste(ui)(invalid));
        assert!(paste(ui)(valid));
    }
    let compare = || {
        for (actual, expected) in actual.model().snapshot().iter().zip(expected.snapshot()) {
            assert_eq!(actual.field("name"), Some(&Value::String(expected.name)));
            assert_eq!(actual.field("owner"), Some(&Value::String(expected.owner)));
            assert_eq!(actual.field("units"), Some(&Value::Int(expected.units)));
            assert_eq!(
                actual.field("available"),
                Some(&Value::Bool(expected.available))
            );
            assert_eq!(actual.field("load"), Some(&Value::Float(expected.load)));
        }
    };
    compare();
    assert_eq!(utilization(&interpreted), "Utilization 75%");
    assert_eq!(utilization(&generated), "Utilization 75%");
    assert_eq!(
        actual.model().row(1).unwrap().field("units"),
        Some(&Value::Int(14))
    );
    for redo in [false, true] {
        assert!(interpreted.replay_table_edit_at(&interpreted.render_shared(), &path, redo));
        assert!(generated.replay_table_edit_at(&generated.render_shared(), &path, redo));
        compare();
    }
}

#[test]
fn numeric_table_paste_validates_text_before_evaluating_bounds() {
    use std::{cell::Cell, rc::Rc};

    let actual = interpret_paste_bounds_fixture();
    let mut generated = expressions_ui::PasteBoundsParity::new();
    let actual_int = Rc::new(Cell::new(0));
    let actual_float = Rc::new(Cell::new(0));
    let generated_int = Rc::new(Cell::new(0));
    let generated_float = Rc::new(Cell::new(0));
    actual
        .on("integer-minimum", {
            let calls = actual_int.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(0.into()))
            })
        })
        .unwrap();
    actual
        .on("decimal-minimum", {
            let calls = actual_float.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(0.0.into()))
            })
        })
        .unwrap();
    generated.on_integer_minimum({
        let calls = generated_int.clone();
        move |_| {
            calls.set(calls.get() + 1);
            0
        }
    });
    generated.on_decimal_minimum({
        let calls = generated_float.clone();
        move |_| {
            calls.set(calls.get() + 1);
            0.0
        }
    });
    let apply = |ui: &dyn Component, columns: Vec<usize>, text: &str| {
        ui.prepare_table_paste(&ui.render_shared(), &[0], 0, columns)
            .unwrap()(text)
    };
    for ui in [&actual as &dyn Component, &generated] {
        assert!(!apply(ui, vec![0], "not a number"));
        assert!(!apply(ui, vec![1], "NaN"));
        assert!(!apply(ui, vec![1], "inf"));
    }
    assert_eq!((generated_int.get(), actual_int.get()), (0, 0));
    assert_eq!((generated_float.get(), actual_float.get()), (0, 0));

    for ui in [&actual as &dyn Component, &generated] {
        assert!(!apply(ui, vec![1], "1.25"));
        assert!(apply(ui, vec![0, 1], "4\t0.75"));
    }
    assert_eq!((generated_int.get(), actual_int.get()), (1, 1));
    assert_eq!((generated_float.get(), actual_float.get()), (2, 2));
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected table rows");
    };
    let compare = || {
        let row = rows.model().row(0).unwrap();
        let expected = generated.model_rows().row(0).unwrap();
        assert_eq!(row.field("count"), Some(&Value::Int(expected.count)));
        assert_eq!(row.field("load"), Some(&Value::Float(expected.load)));
    };
    compare();
    assert!(actual.replay_table_edit_at(&actual.render_shared(), &[0], false));
    assert!(generated.replay_table_edit_at(&generated.render_shared(), &[0], false));
    compare();
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_paste_and_history_keep_the_live_ancestor_scope() {
    use expressions_ui::RoutedCellCommitParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let actual = program.create("RoutedCellCommitParity").unwrap();
    let mut expected = RoutedCellCommitParity::new();
    let size = Size::new(640.0, 420.0);
    let table = [0, 1];
    let capture = |ui: &dyn Component| {
        ui.prepare_table_paste(&ui.render_shared(), &table, 0, vec![0])
            .unwrap()
    };
    let paste = capture(&actual);
    let generated_paste = capture(&expected);
    actual.set("opened", false.into()).unwrap();
    expected.set_opened(false);
    assert!(!paste("closed"));
    assert!(!generated_paste("closed"));
    actual.set("opened", true.into()).unwrap();
    expected.set_opened(true);

    let paste = capture(&actual);
    let generated_paste = capture(&expected);
    let close = |owner: Instance| {
        let owner = Cell::new(Some(owner));
        Rc::new(move |_: &[Value]| {
            if let Some(owner) = owner.take() {
                owner
                    .set("opened", false.into())
                    .map_err(|error| error.to_string())?;
            }
            Ok(Some(true.into()))
        })
    };
    actual.on("allow-column", close(actual.clone())).unwrap();
    expected.on_allow_column({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_opened(false);
            true
        }
    });
    assert!(!paste("invalidated"));
    assert!(!generated_paste("invalidated"));
    assert_eq!(actual.get("opened"), Ok(false.into()));
    assert!(!expected.get_opened());
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected records");
    };
    assert_eq!(
        rows.model().row(0).unwrap().field("linked"),
        Some(&Value::String("two".into()))
    );
    assert_eq!(expected.get_rows()[0].linked, "two");
    actual
        .on("allow-column", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    expected.on_allow_column(|| true);
    actual.set("opened", true.into()).unwrap();
    expected.set_opened(true);
    assert!(capture(&actual)("new"));
    assert!(capture(&expected)("new"));

    let input = Interaction::default();
    let (scene, _) = prepare_list(&actual, &input, size);
    let (generated_scene, _) = prepare_list(&expected, &input, size);
    actual.set("opened", false.into()).unwrap();
    expected.set_opened(false);
    assert!(!actual.replay_table_edit_at(&scene, &table, false));
    assert!(!expected.replay_table_edit_at(&generated_scene, &table, false));
    actual.set("opened", true.into()).unwrap();
    expected.set_opened(true);
    actual.on("record-history", close(actual.clone())).unwrap();
    expected.on_record_history({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_opened(false);
            true
        }
    });
    assert!(!actual.replay_table_edit_at(&scene, &table, false));
    assert!(!expected.replay_table_edit_at(&generated_scene, &table, false));
    assert_eq!(actual.get("opened"), Ok(false.into()));
    assert!(!expected.get_opened());
    assert_eq!(
        rows.model().row(0).unwrap().field("linked"),
        Some(&Value::String("new".into()))
    );
    assert_eq!(expected.get_rows()[0].linked, "new");
    actual
        .on("record-history", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    expected.on_record_history(|| true);
    actual.set("opened", true.into()).unwrap();
    expected.set_opened(true);
    assert!(actual.replay_table_edit_at(&scene, &table, false));
    assert!(expected.replay_table_edit_at(&generated_scene, &table, false));
    assert_eq!(
        rows.model().row(0).unwrap().field("linked"),
        Some(&Value::String("two".into()))
    );
    assert_eq!(expected.get_rows()[0].linked, "two");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_copy_and_tab_stop_when_the_parent_overlay_closes() {
    use expressions_ui::RoutedCellCommitParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::TableEditPosition;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for navigation in [false, true] {
        let actual = program.create("RoutedCellCommitParity").unwrap();
        let mut expected = RoutedCellCommitParity::new();
        let actual_scene = actual.render_shared();
        let expected_scene = expected.render_shared();
        let Value::RecordList(rows) = actual.get("rows").unwrap() else {
            panic!("expected records");
        };
        let origin = |key| TableEditPosition {
            row: 0,
            column: 0,
            key,
        };
        let actual_origin = origin(rows.model().row_key(0).unwrap());
        let expected_origin = origin(expected.model_rows().row_key(0).unwrap());
        let query = |ui: &dyn Component, scene: &Node, origin| {
            if navigation {
                ui.next_table_edit_cell(scene, &[0, 1], origin, &[0, 1], false)
                    .map(|target| target.column.to_string())
            } else {
                ui.copy_table_at(scene, &[0, 0], &[0])
            }
        };
        actual.set("opened", false.into()).unwrap();
        expected.set_opened(false);
        assert_eq!(query(&actual, &actual_scene, actual_origin), None);
        assert_eq!(query(&expected, &expected_scene, expected_origin), None);
        actual.set("opened", true.into()).unwrap();
        expected.set_opened(true);
        let valid = Some(if navigation { "1" } else { "one" }.into());
        assert_eq!(query(&actual, &actual_scene, actual_origin), valid);
        assert_eq!(query(&expected, &expected_scene, expected_origin), valid);

        let callback = if navigation {
            "allow-column"
        } else {
            "copy-value"
        };
        actual
            .on(callback, {
                let owner = Cell::new(Some(actual.clone()));
                Rc::new(move |args| {
                    if let Some(owner) = owner.take() {
                        owner
                            .set("opened", false.into())
                            .map_err(|error| error.to_string())?;
                    }
                    Ok(Some(args.first().cloned().unwrap_or_else(|| true.into())))
                })
            })
            .unwrap();
        let owner = expected.as_weak();
        if navigation {
            expected.on_allow_column(move || {
                owner.upgrade().unwrap().set_opened(false);
                true
            });
        } else {
            expected.on_copy_value(move |value| {
                owner.upgrade().unwrap().set_opened(false);
                value
            });
        }
        assert_eq!(query(&actual, &actual_scene, actual_origin), None);
        assert_eq!(query(&expected, &expected_scene, expected_origin), None);
        assert_eq!(actual.get("opened"), Ok(false.into()));
        assert!(!expected.get_opened());
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn projected_table_paste_evaluates_only_columns_with_parsed_cells() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_interpreter::Error;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ProjectedPasteParity")
        .unwrap();
    let mut generated = expressions_ui::ProjectedPasteParity::new();
    let scene = actual.render_shared();
    let expected_scene = generated.render_shared();
    let actual_checks = Rc::new(Cell::new(0));
    let expected_checks = Rc::new(Cell::new(0));
    actual
        .on("allow-second", {
            let checks = actual_checks.clone();
            Rc::new(move |_| {
                checks.set(checks.get() + 1);
                Err("second-column guard failed".into())
            })
        })
        .unwrap();
    generated.on_allow_second({
        let checks = expected_checks.clone();
        move || {
            checks.set(checks.get() + 1);
            panic!("second-column guard failed")
        }
    });
    let paste = |ui: &dyn Component, scene: &Node, column, text: &str| {
        ui.prepare_table_paste(scene, &[0], 0, vec![column])
            .unwrap()(text)
    };
    assert_eq!(
        [
            paste(&generated, &expected_scene, 0, "updated"),
            paste(&actual, &scene, 0, "updated"),
        ],
        [true, true]
    );
    assert!(!paste(&actual, &scene, 1, "\"unclosed"));
    assert!(!paste(&generated, &expected_scene, 1, "\"unclosed"));
    assert_eq!((actual_checks.get(), expected_checks.get()), (0, 0));
    assert_eq!(actual.take_error(), None);

    assert!(
        catch_unwind(AssertUnwindSafe(|| paste(
            &generated,
            &expected_scene,
            1,
            "rejected"
        )))
        .is_err()
    );
    assert!(!paste(&actual, &scene, 1, "rejected"));
    assert_eq!((actual_checks.get(), expected_checks.get()), (1, 1));
    assert_eq!(
        actual.take_error(),
        Some(Error::Evaluation("second-column guard failed".into()))
    );
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    assert_eq!(
        rows.model().row(0).unwrap().field("first"),
        Some(&"updated".to_owned().into())
    );
    assert_eq!(
        rows.model().row(0).unwrap().field("second"),
        Some(&"two".to_owned().into())
    );
    assert!(actual.replay_table_edit_at(&scene, &[0], false));
    assert!(generated.replay_table_edit_at(&expected_scene, &[0], false));
    assert!(!actual.replay_table_edit_at(&scene, &[0], false));
    assert!(!generated.replay_table_edit_at(&expected_scene, &[0], false));
    assert_eq!(
        rows.model().row(0).unwrap().field("first"),
        Some(&Value::String(generated.model_rows().row(0).unwrap().first))
    );
}

#[test]
fn table_paste_checks_only_supported_cells_and_stops_at_an_invalidated_row() {
    use expressions_ui::PastePermissionOrderParity;
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("PastePermissionOrderParity")
        .unwrap();
    let mut generated = PastePermissionOrderParity::new();
    let actual_scene = actual.render_shared();
    let generated_scene = generated.render_shared();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    for name in ["row-visible", "cell-enabled"] {
        let calls = actual_calls.clone();
        let owner = actual.as_weak();
        actual
            .on(
                name,
                Rc::new(move |_| {
                    calls.borrow_mut().push(name);
                    if name == "row-visible" {
                        owner
                            .upgrade()
                            .unwrap()
                            .set("paste-active", false.into())
                            .unwrap();
                    }
                    Ok(Some(true.into()))
                }),
            )
            .unwrap();
    }
    generated.on_row_visible({
        let owner = generated.as_weak();
        let calls = generated_calls.clone();
        move || {
            calls.borrow_mut().push("row-visible");
            owner.upgrade().unwrap().set_paste_active(false);
            true
        }
    });
    let record = |name| {
        let calls = generated_calls.clone();
        move || {
            calls.borrow_mut().push(name);
            true
        }
    };
    generated.on_cell_enabled(record("cell-enabled"));

    for (ui, scene, calls) in [
        (
            &generated as &dyn Component,
            &generated_scene,
            &generated_calls,
        ),
        (&actual as &dyn Component, &actual_scene, &actual_calls),
    ] {
        let paste = |column| {
            ui.prepare_table_paste(scene, &[0], 0, vec![column])
                .unwrap()("changed")
        };
        assert!(!paste(1));
        assert!(calls.borrow().is_empty());
        assert!(!paste(0));
        assert_eq!(*calls.borrow(), ["row-visible"]);
    }
    assert_eq!(actual.get("paste-active"), Ok(false.into()));
    assert!(!generated.get_paste_active());
    assert_eq!(
        actual.string_model("rows").unwrap().snapshot(),
        ["original"]
    );
    assert_eq!(generated.get_rows(), ["original"]);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_paste_stops_projection_when_a_callback_changes_the_source_model() {
    use std::{cell::Cell, rc::Rc};

    let actual = interpret_paste_bounds_fixture();
    let mut generated = expressions_ui::PasteBoundsParity::new();
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    let expected_rows = generated.model_rows();
    let actual_max = Rc::new(Cell::new(0));
    let compiled_max = Rc::new(Cell::new(0));
    actual
        .on("integer-maximum", {
            let reads = actual_max.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(100.into()))
            })
        })
        .unwrap();
    generated.on_integer_maximum({
        let reads = compiled_max.clone();
        move || {
            reads.set(reads.get() + 1);
            100
        }
    });
    actual
        .on("integer-minimum", {
            let model = rows.model().clone();
            Rc::new(move |_| {
                let changed = model
                    .row(0)
                    .unwrap()
                    .with_field(&["count".into()], 7.into())
                    .unwrap();
                assert!(model.set_row(0, changed));
                Ok(Some(0.into()))
            })
        })
        .unwrap();
    generated.on_integer_minimum({
        let model = expected_rows.clone();
        move |_| {
            let mut changed = model.row(0).unwrap();
            changed.count = 7;
            assert!(model.set_row(0, changed));
            0
        }
    });
    let actual_checks = Rc::new(Cell::new(0));
    let expected_checks = Rc::new(Cell::new(0));
    actual
        .on("decimal-minimum", {
            let checks = actual_checks.clone();
            Rc::new(move |_| {
                checks.set(checks.get() + 1);
                Ok(Some(0.0.into()))
            })
        })
        .unwrap();
    generated.on_decimal_minimum({
        let checks = expected_checks.clone();
        move |_| {
            checks.set(checks.get() + 1);
            0.0
        }
    });
    for ui in [&actual as &dyn Component, &generated] {
        let scene = ui.render_shared();
        assert!(!ui
            .prepare_table_paste(&scene, &[0], 0, vec![0, 1])
            .unwrap()("8\t0.75"));
        assert!(!ui.replay_table_edit_at(&scene, &[0], false));
    }
    assert_eq!((actual_checks.get(), expected_checks.get()), (0, 0));
    assert_eq!((actual_max.get(), compiled_max.get()), (0, 0));
    let row = rows.model().row(0).unwrap();
    assert_eq!(row.field("count"), Some(&Value::Int(7)));
    assert_eq!(row.field("load"), Some(&Value::Float(0.5)));
    let expected = expected_rows.row(0).unwrap();
    assert_eq!((expected.count, expected.load), (7, 0.5));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_paste_does_not_commit_to_a_model_replaced_by_a_callback() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::RecordList;

    let actual = interpret_paste_bounds_fixture();
    let mut generated = expressions_ui::PasteBoundsParity::new();
    let Value::RecordList(original) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    let expected_original = generated.model_rows();
    let replacement = original
        .model()
        .row(0)
        .unwrap()
        .with_field(&["count".into()], 7.into())
        .unwrap();
    let mut expected_replacement = expected_original.row(0).unwrap();
    expected_replacement.count = 7;
    actual
        .on("integer-minimum", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                owner
                    .take()
                    .unwrap()
                    .set(
                        "rows",
                        Value::RecordList(RecordList::new(
                            "PasteBoundsRow",
                            vec![replacement.clone()],
                        )),
                    )
                    .unwrap();
                Ok(Some(0.into()))
            })
        })
        .unwrap();
    generated.on_integer_minimum({
        let owner = generated.as_weak();
        move |_| {
            owner
                .upgrade()
                .unwrap()
                .set_rows(vec![expected_replacement.clone()]);
            0
        }
    });
    let calls = || Rc::new(Cell::new(0));
    let actual_checks = calls();
    let expected_checks = calls();
    actual
        .on("decimal-minimum", {
            let checks = actual_checks.clone();
            Rc::new(move |_| {
                checks.set(checks.get() + 1);
                Ok(Some(0.0.into()))
            })
        })
        .unwrap();
    generated.on_decimal_minimum({
        let checks = expected_checks.clone();
        move |_| {
            checks.set(checks.get() + 1);
            0.0
        }
    });
    let paste = |ui: &dyn Component| {
        ui.prepare_table_paste(&ui.render_shared(), &[0], 0, vec![0, 1])
            .unwrap()("8\t0.75")
    };
    assert_eq!([paste(&actual), paste(&generated)], [false, false]);
    assert_eq!((actual_checks.get(), expected_checks.get()), (0, 0));
    let row = original.model().row(0).unwrap();
    assert_eq!(row.field("count"), Some(&Value::Int(2)));
    assert_eq!(row.field("load"), Some(&Value::Float(0.5)));
    let expected = expected_original.row(0).unwrap();
    assert_eq!((expected.count, expected.load), (2, 0.5));
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected replacement");
    };
    assert_eq!(
        rows.model().row(0).unwrap().field("count"),
        Some(&Value::Int(7))
    );
    assert_eq!(generated.model_rows().row(0).unwrap().count, 7);
    for ui in [&actual as &dyn Component, &generated] {
        assert!(!ui.replay_table_edit_at(&ui.render_shared(), &[0], false));
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_paste_respects_live_disabled_ancestors() {
    let actual = interpret_stateful_paste_fixture();
    let mut generated = expressions_ui::StatefulPasteParity::new();
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected table rows");
    };
    let expected_rows = generated.model_rows();
    let path = [0];
    let before = actual.render_shared();
    let expected_before = generated.render_shared();
    let paste = actual
        .prepare_table_paste(&before, &path, 0, vec![2])
        .unwrap();
    let expected_paste = generated
        .prepare_table_paste(&expected_before, &path, 0, vec![2])
        .unwrap();

    actual.set("lock-cell", true.into()).unwrap();
    generated.set_lock_cell(true);
    assert_eq!(
        [expected_paste("blocked"), paste("blocked")],
        [false, false]
    );

    actual.set("lock-cell", false.into()).unwrap();
    generated.set_lock_cell(false);
    for ui in [&actual as &dyn Component, &generated] {
        assert!(ui
            .prepare_table_paste(&ui.render_shared(), &path, 0, vec![2])
            .unwrap()("updated"));
    }
    assert_eq!(
        rows.model().row(0).unwrap().field("note"),
        Some(&Value::String(expected_rows.row(0).unwrap().note))
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_paste_rejects_a_permission_change_to_an_already_sampled_row() {
    use std::{cell::Cell, rc::Rc};

    let actual = interpret_stateful_paste_fixture();
    let mut generated = expressions_ui::StatefulPasteParity::new();
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    let before = rows.model().snapshot();
    let expected_before = generated.get_rows();
    actual
        .on("may-edit", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |args| {
                if matches!(args, [Value::String(name)] if name == "second") {
                    owner.take().unwrap().set("lock-cell", true.into()).unwrap();
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_may_edit({
        let owner = generated.as_weak();
        move |name| {
            if name == "second" {
                owner.upgrade().unwrap().set_lock_cell(true);
            }
            true
        }
    });
    let paste = |ui: &dyn Component| {
        ui.prepare_table_paste(&ui.render_shared(), &[0], 0, vec![2, 0])
            .unwrap()("first note\tA\nsecond note\tB")
    };
    assert_eq!([paste(&actual), paste(&generated)], [false, false]);
    assert_eq!(rows.model().snapshot(), before);
    assert_eq!(generated.get_rows(), expected_before);
    assert_eq!(actual.get("lock-cell"), Ok(true.into()));
    assert!(generated.get_lock_cell());
    for ui in [&actual as &dyn Component, &generated] {
        assert!(!ui.replay_table_edit_at(&ui.render_shared(), &[0], false));
    }

    actual.set("lock-cell", false.into()).unwrap();
    generated.set_lock_cell(false);
    actual
        .on("may-edit", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    generated.on_may_edit(|_| true);
    assert_eq!([paste(&actual), paste(&generated)], [true, true]);
    for (actual, expected) in rows.model().snapshot().iter().zip(generated.get_rows()) {
        assert_eq!(actual.field("name"), Some(&Value::String(expected.name)));
        assert_eq!(actual.field("note"), Some(&Value::String(expected.note)));
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn instance_visibility_overrides_apply_to_table_editing_and_clipboard() {
    use expressions_ui::InstanceTableVisibilityParity;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{TableEditPosition, TablePaste};

    const TABLE: &[usize] = &[0];
    const CELL: &[usize] = &[0, 0, 0, 0];

    fn copy(ui: &dyn Component, scene: &Node) -> Option<String> {
        ui.copy_table_at(scene, TABLE, &[0, 1])
    }

    fn next(ui: &dyn Component, scene: &Node) -> Option<(usize, usize)> {
        let (_, key, _) = scene.at_path(TABLE).unwrap().list_event_row(0).unwrap();
        let origin = TableEditPosition {
            row: 0,
            column: 0,
            key,
        };
        ui.next_table_edit_cell(scene, TABLE, origin, &[0, 1], false)
            .map(|position| (position.row, position.column))
    }

    fn exercise(ui: &mut impl Component) -> (Rc<Node>, TablePaste) {
        let interaction = Interaction::default();
        let size = Size {
            width: 320.0,
            height: 240.0,
        };
        let scene = prepare_list(ui, &interaction, size).0;
        assert_eq!(copy(ui, &scene).as_deref(), Some("one\ttwo"));
        assert_eq!(next(ui, &scene), Some((0, 1)));
        assert!(ui.commit_table_cell(&scene, CELL, "one", "edited".into()));
        let scene = ui.render_shared();
        assert_eq!(copy(ui, &scene).as_deref(), Some("edited\ttwo"));
        let paste = ui.prepare_table_paste(&scene, TABLE, 0, vec![1]).unwrap();
        assert!(paste("pasted"));
        let scene = ui.render_shared();
        assert_eq!(copy(ui, &scene).as_deref(), Some("edited\tpasted"));
        assert!(ui.replay_table_edit_at(&scene, TABLE, false));
        let scene = prepare_list(ui, &interaction, size).0;
        assert_eq!(copy(ui, &scene).as_deref(), Some("edited\ttwo"));
        let paste = ui.prepare_table_paste(&scene, TABLE, 0, vec![1]).unwrap();
        (scene, paste)
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut actual = program.create("InstanceTableVisibilityParity").unwrap();
    let mut expected = InstanceTableVisibilityParity::new();
    let old_scenes = [exercise(&mut expected), exercise(&mut actual)];

    expected.set_shown(false);
    actual.set("shown", false.into()).unwrap();
    for (ui, (scene, paste)) in [&mut expected as &mut dyn Component, &mut actual]
        .into_iter()
        .zip(old_scenes)
    {
        assert_eq!(copy(ui, &scene), None);
        assert_eq!(next(ui, &scene), None);
        assert!(!ui.commit_table_cell(&scene, CELL, "edited", "stale".into()));
        assert!(!paste("stale"));
        assert!(!ui.replay_table_edit_at(&scene, TABLE, true));
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn delegated_table_controls_and_clipboard_parsers_share_live_row_links() {
    use records_ui::{DelegateTableDemo, QuantityPaste};
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, RecordValue, SpinAction};

    let source = include_str!("../../../../examples/table/records.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "records.xr", Default::default()).unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("DelegateTableDemo")
        .unwrap();
    let mut expected = DelegateTableDemo::new();
    actual
        .on(
            "decode-quantity",
            Rc::new(|args| {
                let [Value::String(text), Value::Int(_), Value::Int(index)] = args else {
                    unreachable!()
                };
                let parsed = text.trim_end_matches(" units").parse::<i64>().ok();
                Ok(Some(Value::Record(RecordValue::new(
                    "QuantityPaste",
                    [
                        ("accepted".into(), parsed.is_some().into()),
                        ("value".into(), Value::Int(parsed.unwrap_or(0) + index)),
                    ]
                    .into(),
                ))))
            }),
        )
        .unwrap();
    expected.on_decode_quantity(|text, _, index| {
        let parsed = text.trim_end_matches(" units").parse::<i64>().ok();
        QuantityPaste {
            accepted: parsed.is_some(),
            value: parsed.unwrap_or(0) + index,
        }
    });
    let path = [0, 1];
    let paste = |ui: &dyn Component| {
        ui.prepare_table_paste(&ui.render_shared(), &path, 0, vec![0, 1])
            .unwrap()
    };
    let stale = paste(&actual);
    let expected_stale = paste(&expected);
    actual.set("show-quantity", false.into()).unwrap();
    expected.set_show_quantity(false);
    assert!(!stale("Hidden\t5 units"));
    assert!(!expected_stale("Hidden\t5 units"));
    actual.set("show-quantity", true.into()).unwrap();
    expected.set_show_quantity(true);
    assert!(!paste(&actual)("Reject\tinvalid"));
    assert!(!paste(&expected)("Reject\tinvalid"));
    assert!(
        paste(&actual)("Router\t24 units\nSwitch\t30 units"),
        "{:?}",
        actual.take_error()
    );
    assert!(paste(&expected)("Router\t24 units\nSwitch\t30 units"));
    let Value::RecordList(actual_model) = actual.get("records").unwrap() else {
        panic!("expected record model")
    };
    let expected_model = expected.model_records();
    let compare = || {
        for row in 0..2 {
            let actual = actual_model.model().row(row).unwrap();
            let expected = expected_model.row(row).unwrap();
            assert_eq!(actual.field("name"), Some(&Value::String(expected.name)));
            assert_eq!(actual.field("units"), Some(&Value::Int(expected.units)));
        }
    };
    compare();
    assert_eq!(
        actual_model.model().row(1).unwrap().field("units"),
        Some(&Value::Int(31))
    );

    let input = Interaction::default();
    let size = Size::new(620.0, 338.0);
    let (scene, _) = prepare_list(&actual, &input, size);
    let (expected_scene, _) = prepare_list(&expected, &input, size);
    let spin = [0, 1, 0, 0, 1, 0, 0];
    let action = ControlAction::Spin(SpinAction::Commit(47));
    assert!(actual.control_at(&scene, &spin, action));
    assert!(expected.control_at(&expected_scene, &spin, action));
    compare();
    assert_eq!(
        actual.get("committed-units"),
        Ok(Value::Int(expected.get_committed_units()))
    );
    assert_eq!(actual.get("committed-units"), Ok(Value::Int(47)));
    assert_eq!(actual.get("committed-row"), Ok(Value::Int(0)));
}

#[test]
fn table_clipboard_projection_is_lazy_in_both_modes() {
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let source = include_str!("../../../language/expressions.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "expressions.xr", Default::default()).unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ClipboardProbe")
        .unwrap();
    let mut expected = expressions_ui::ClipboardProbe::new();
    let actual_calls = Rc::new(Cell::new(0));
    let expected_calls = Rc::new(Cell::new(0));
    actual
        .on("format-copy", {
            let calls = actual_calls.clone();
            Rc::new(move |arguments| {
                let [Value::String(text)] = arguments else {
                    panic!("expected cell text");
                };
                calls.set(calls.get() + 1);
                Ok(Some(Value::String(format!("copy: {text}"))))
            })
        })
        .unwrap();
    expected.on_format_copy({
        let calls = expected_calls.clone();
        move |text| {
            calls.set(calls.get() + 1);
            format!("copy: {text}")
        }
    });
    let size = Size::new(320.0, 180.0);
    let input = Interaction::default();
    let (left, _) = prepare_list(&actual, &input, size);
    let (right, _) = prepare_list(&expected, &input, size);
    assert_same_scene(&left, &right);
    assert_eq!((actual_calls.get(), expected_calls.get()), (0, 0));
    assert_eq!(
        actual.copy_table_at(&left, &[0], &[0]),
        Some("copy: item".into())
    );
    assert_eq!(
        expected.copy_table_at(&right, &[0], &[0]),
        Some("copy: item".into())
    );
    assert_eq!((actual_calls.get(), expected_calls.get()), (1, 1));
}

#[test]
fn table_clipboard_only_samples_cells_with_a_text_projection() {
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ClipboardProjectionParity")
        .unwrap();
    let mut generated = expressions_ui::ClipboardProjectionParity::new();
    let text = Rc::new(Cell::new("rendered"));
    let interpreted_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    let interpreted_rows = Rc::new(Cell::new(0));
    let generated_rows = Rc::new(Cell::new(0));
    interpreted
        .on("cell-text", {
            let text = text.clone();
            let calls = interpreted_calls.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(text.get().to_owned().into()))
            })
        })
        .unwrap();
    generated.on_cell_text({
        let text = text.clone();
        let calls = generated_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            text.get().to_owned()
        }
    });

    let input = Interaction::default();
    let size = Size::new(320.0, 180.0);
    let (left, _) = prepare_list(&interpreted, &input, size);
    let (right, _) = prepare_list(&generated, &input, size);
    assert_same_scene(&left, &right);
    assert!(interpreted_calls.replace(0) > 0);
    assert!(generated_calls.replace(0) > 0);

    interpreted
        .on(
            "show-decoration",
            Rc::new(|_| panic!("clipboard evaluated decoration")),
        )
        .unwrap();
    generated.on_show_decoration(|| panic!("clipboard evaluated decoration"));
    interpreted
        .on("show-row", {
            let calls = interpreted_rows.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_show_row({
        let calls = generated_rows.clone();
        move || {
            calls.set(calls.get() + 1);
            true
        }
    });
    text.set("copied");
    for (ui, scene, calls, rows) in [
        (
            &generated as &dyn Component,
            &right,
            &generated_calls,
            &generated_rows,
        ),
        (
            &interpreted as &dyn Component,
            &left,
            &interpreted_calls,
            &interpreted_rows,
        ),
    ] {
        assert_eq!(ui.copy_table_at(scene, &[0], &[2]).as_deref(), Some("\"\""));
        assert_eq!((calls.get(), rows.get()), (0, 0));
        assert_eq!(
            ui.copy_table_at(scene, &[0], &[0, 1, 2]).as_deref(),
            Some("copied\tcopied\t")
        );
        assert_eq!((calls.get(), rows.get()), (2, 2));
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_copy_and_navigation_recheck_the_live_view() {
    use expressions_ui::TableReadViewParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, RecordList, TableEditPosition};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TableReadViewParity")
        .unwrap();
    let mut generated = TableReadViewParity::new();
    let path = [0];
    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    let key = rows.model().row_key(0).unwrap();
    let compiled_key = generated.model_rows().row_key(0).unwrap();
    let read = |ui: &dyn Component, scene: &Node, key, columns: &[usize]| {
        let next = ui.next_table_edit_cell(
            scene,
            &path,
            TableEditPosition {
                row: 0,
                column: columns[0],
                key,
            },
            columns,
            false,
        );
        (
            ui.copy_table_at(scene, &path, columns),
            next.map(|position| (position.row, position.column)),
        )
    };
    let views = [
        (&actual as &dyn Component, &*scene, key),
        (&generated as &dyn Component, &*compiled_scene, compiled_key),
    ];
    for (ui, view, key) in views {
        assert_eq!(
            read(ui, view, key, &[0, 1]),
            (Some("one\ttwo".into()), Some((0, 1)))
        );
    }

    actual.set("copy-enabled", false.into()).unwrap();
    actual.set("tab-enabled", false.into()).unwrap();
    generated.set_copy_enabled(false);
    generated.set_tab_enabled(false);
    assert_eq!(read(&actual, &scene, key, &[0, 1]), (None, None));
    assert_eq!(
        read(&generated, &compiled_scene, compiled_key, &[0, 1]),
        (None, None)
    );
    actual.set("copy-enabled", true.into()).unwrap();
    actual.set("tab-enabled", true.into()).unwrap();
    generated.set_copy_enabled(true);
    generated.set_tab_enabled(true);

    actual.set("table-enabled", false.into()).unwrap();
    generated.set_table_enabled(false);
    assert_eq!(read(&actual, &scene, key, &[0, 1]), (None, None));
    assert_eq!(
        read(&generated, &compiled_scene, compiled_key, &[0, 1]),
        (None, None)
    );
    actual.set("table-enabled", true.into()).unwrap();
    generated.set_table_enabled(true);

    for (name, flag) in [
        ("format-copy", "copy-enabled"),
        ("allow-edit", "tab-enabled"),
    ] {
        let owner = Cell::new(Some(actual.clone()));
        actual
            .on(
                name,
                Rc::new(move |args| {
                    if let Some(owner) = owner.take() {
                        owner.set(flag, false.into()).unwrap();
                    }
                    Ok(Some(args.first().cloned().unwrap_or_else(|| true.into())))
                }),
            )
            .unwrap();
    }
    generated.on_format_copy({
        let owner = generated.as_weak();
        move |text| {
            owner.upgrade().unwrap().set_copy_enabled(false);
            text
        }
    });
    generated.on_allow_edit({
        let owner = generated.as_weak();
        move || {
            owner.upgrade().unwrap().set_tab_enabled(false);
            true
        }
    });
    assert_eq!(read(&actual, &scene, key, &[0, 1]), (None, None));
    assert_eq!(
        read(&generated, &compiled_scene, compiled_key, &[0, 1]),
        (None, None)
    );
    assert_eq!(actual.get("copy-enabled"), Ok(false.into()));
    assert_eq!(actual.get("tab-enabled"), Ok(false.into()));
    assert!(!generated.get_copy_enabled());
    assert!(!generated.get_tab_enabled());

    actual
        .on("format-copy", Rc::new(|args| Ok(args.first().cloned())))
        .unwrap();
    actual
        .on("allow-edit", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    generated.on_format_copy(|text| text);
    generated.on_allow_edit(|| true);
    actual.set("copy-enabled", true.into()).unwrap();
    actual.set("tab-enabled", true.into()).unwrap();
    generated.set_copy_enabled(true);
    generated.set_tab_enabled(true);
    let move_column = ControlAction::MoveColumn { from: 0, to: 1 };
    assert!(actual.control_at(&scene, &path, move_column));
    assert!(generated.control_at(&compiled_scene, &path, move_column));
    assert_eq!(read(&actual, &scene, key, &[0, 1]), (None, None));
    assert_eq!(
        read(&generated, &compiled_scene, compiled_key, &[0, 1]),
        (None, None)
    );
    let reordered = actual.render_shared();
    let compiled_reordered = generated.render_shared();
    assert_eq!(
        read(&actual, &reordered, key, &[1, 0]),
        (Some("two\tone".into()), Some((0, 0)))
    );
    assert_eq!(
        read(&generated, &compiled_reordered, compiled_key, &[1, 0]),
        (Some("two\tone".into()), Some((0, 0)))
    );
    actual
        .set(
            "rows",
            Value::RecordList(RecordList::new(
                "HistoryCallbackRow",
                rows.model().snapshot(),
            )),
        )
        .unwrap();
    generated.set_rows(generated.get_rows());
    assert_eq!(read(&actual, &reordered, key, &[1, 0]), (None, None));
    assert_eq!(
        read(&generated, &compiled_reordered, compiled_key, &[1, 0]),
        (None, None)
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_copy_aborts_if_a_cell_projection_changes_the_model() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, RecordList, RowSelection, TableSelectionAction, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let read_rows = |ui: &Instance| {
        let Value::RecordList(rows) = ui.get("records").unwrap() else {
            panic!("expected rows");
        };
        rows
    };
    let copy = |ui: &dyn Component, scene: &Node| ui.copy_table_at(scene, &[0], &[0, 1]);
    for replace in [true, false] {
        let mut interpreted = program.create("ClipboardProbe").unwrap();
        let mut generated = expressions_ui::ClipboardProbe::new();
        let actual = interpreted.render_shared();
        let expected = generated.render_shared();
        let rows = read_rows(&interpreted);
        let compiled_rows = generated.model_records();
        let actual_calls = Rc::new(Cell::new(0));
        let compiled_calls = Rc::new(Cell::new(0));

        interpreted
            .on("format-copy", {
                let owner = Cell::new(Some(interpreted.clone()));
                let calls = actual_calls.clone();
                Rc::new(move |args| {
                    calls.set(calls.get() + 1);
                    if let Some(owner) = owner.take() {
                        let row = rows
                            .model()
                            .row(0)
                            .unwrap()
                            .with_field(&["text".into()], Value::String("updated".into()))
                            .unwrap();
                        if replace {
                            let replacement = RecordList::new("ClipboardProbeRow", vec![row]);
                            owner
                                .set("records", Value::RecordList(replacement))
                                .unwrap();
                        } else {
                            assert!(rows.model().set_row(0, row));
                        }
                    }
                    Ok(args.first().cloned())
                })
            })
            .unwrap();
        generated.on_format_copy({
            let owner = generated.as_weak();
            let calls = compiled_calls.clone();
            move |text| {
                let count = calls.get();
                calls.set(count + 1);
                if count == 0 {
                    let mut row = compiled_rows.row(0).unwrap();
                    row.text = "updated".into();
                    if replace {
                        owner
                            .upgrade()
                            .unwrap()
                            .bind_model_records(VecModel::from(vec![row]));
                    } else {
                        assert!(compiled_rows.set_row(0, row));
                    }
                }
                text
            }
        });
        assert_eq!(
            [copy(&interpreted, &actual), copy(&generated, &expected)],
            [None, None]
        );
        assert_eq!((actual_calls.get(), compiled_calls.get()), (1, 1));
        assert_eq!(
            read_rows(&interpreted)
                .model()
                .row(0)
                .unwrap()
                .field("text"),
            Some(&Value::String("updated".into()))
        );
        assert_eq!(generated.model_records().row(0).unwrap().text, "updated");

        interpreted
            .on("format-copy", Rc::new(|args| Ok(args.first().cloned())))
            .unwrap();
        generated.on_format_copy(|text| text);
        for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
            if replace {
                let scene = ui.render_shared();
                let select = ControlAction::TableSelection(TableSelectionAction::Row {
                    index: 0,
                    operation: RowSelection::Replace,
                });
                assert!(ui.control_at(&scene, &[0], select));
            }
            assert_eq!(
                copy(ui, &ui.render_shared()).as_deref(),
                Some("updated\tupdated next")
            );
        }
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn table_copy_stops_at_the_first_projection_error_and_can_retry() {
    use std::{
        cell::RefCell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_interpreter::Error;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ClipboardProbe")
        .unwrap();
    let mut generated = expressions_ui::ClipboardProbe::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("format-copy", {
            let calls = actual_calls.clone();
            Rc::new(move |arguments| {
                let [Value::String(text)] = arguments else {
                    panic!("expected cell text");
                };
                calls.borrow_mut().push(text.clone());
                Err(format!("cannot copy {text}"))
            })
        })
        .unwrap();
    generated.on_format_copy({
        let calls = generated_calls.clone();
        move |text| {
            calls.borrow_mut().push(text.clone());
            panic!("cannot copy {text}")
        }
    });
    let left = actual.render_shared();
    let right = generated.render_shared();
    let columns = [0, 1];
    assert!(
        catch_unwind(AssertUnwindSafe(|| generated.copy_table_at(
            &right,
            &[0],
            &columns
        )))
        .is_err()
    );
    assert_eq!(actual.copy_table_at(&left, &[0], &columns), None);
    assert_eq!(&*generated_calls.borrow(), &["item"]);
    assert_eq!(&*actual_calls.borrow(), &["item"]);
    assert_eq!(
        actual.take_error(),
        Some(Error::Evaluation("cannot copy item".into()))
    );

    actual
        .on(
            "format-copy",
            Rc::new(|arguments| Ok(arguments.first().cloned())),
        )
        .unwrap();
    generated.on_format_copy(|text| text);
    let expected = Some("item\titem next".to_owned());
    assert_eq!(actual.copy_table_at(&left, &[0], &columns), expected);
    assert_eq!(generated.copy_table_at(&right, &[0], &columns), expected);
    assert_eq!(actual.take_error(), None);

    // Changing the projection itself must also stop the current copy.
    actual
        .on("format-copy", {
            let owner = std::cell::Cell::new(Some(actual.clone()));
            Rc::new(move |args| {
                if let Some(owner) = owner.take() {
                    owner
                        .on(
                            "format-copy",
                            Rc::new(|_| Ok(Some(Value::String("new".into())))),
                        )
                        .unwrap();
                }
                Ok(args.first().cloned())
            })
        })
        .unwrap();
    generated.on_format_copy({
        let owner = generated.as_weak();
        move |text| {
            owner.upgrade().unwrap().on_format_copy(|_| "new".into());
            text
        }
    });
    assert_eq!(actual.copy_table_at(&left, &[0], &columns), None);
    assert_eq!(generated.copy_table_at(&right, &[0], &columns), None);
    let expected = Some("new\tnew".into());
    assert_eq!(actual.copy_table_at(&left, &[0], &columns), expected);
    assert_eq!(generated.copy_table_at(&right, &[0], &columns), expected);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_drag_autoscroll_copy_and_keyboard_selection_match_generated_ui() {
    use std::time::Instant;
    use xrack_layout::{Interaction, NavigationKey, Point, Size};
    use xrack_runtime::{KeyModifiers, RowSelection, SelectionTarget};

    let file = "examples/table/table.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/table/table.xr"),
        file,
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TableDemo")
        .unwrap();
    let mut expected = table_ui::TableDemo::new();
    let items: Vec<_> = (0..100).map(|row| format!("Row {row}")).collect();
    actual
        .set("records", Value::StringList(items.clone()))
        .unwrap();
    actual
        .set("target", Value::SelectionTarget(SelectionTarget::Cells))
        .unwrap();
    expected.set_records(items);
    expected.set_target(SelectionTarget::Cells);

    fn exercise(ui: &mut impl Component) -> (f32, String, [usize; 4]) {
        let mut input = Interaction::default();
        let size = Size::new(560.0, 370.0);
        let path = [0, 2];
        let (mut scene, mut layout) = prepare_list(ui, &input, size);
        let table = layout.at_path(&path).unwrap();
        let geometry = table.table.as_ref().unwrap();
        let x = geometry.columns[0].x + 24.0;
        let start = Point {
            x,
            y: table.children[0].bounds.y + 16.0,
        };
        let end = Point {
            x,
            y: geometry.body.y + geometry.body.height - 2.0,
        };
        let visible = scene.at_path(&path).unwrap().children.len();
        input.pointer_move(&scene, &layout, start);
        assert!(input.press_table_drag_selection(&scene, &layout, false));
        input.pointer_move(&scene, &layout, end);
        assert!(input.move_table_drag_selection(&layout, Instant::now()));
        for _ in 0..8 {
            let deadline = input
                .table_drag_selection_deadline(&scene, &layout)
                .unwrap();
            assert!(input.advance_table_drag_selection(&scene, &layout, deadline));
            (scene, layout) = prepare_list(ui, &input, size);
            input.reconcile(&scene, &layout);
        }
        let offset = input.scroll_offsets()[&path[..]];
        assert!(offset > 0.0);
        let drag = input.finish_table_drag_selection(&scene, &layout).unwrap();
        assert!(ui.control_at(&scene, &drag.path, drag.action));
        (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);

        let count = |scene: &Node| {
            scene
                .at_path(&path)
                .unwrap()
                .list_view()
                .selection
                .as_ref()
                .unwrap()
                .len()
        };
        let dragged = count(&scene);
        assert!(dragged > visible);
        let (table, columns) = input.table_copy_target(&scene, &layout).unwrap();
        let copied = ui.copy_table_at(&scene, &table, &columns).unwrap();
        assert!(copied.starts_with("Row 0\n"));
        assert_eq!(copied.lines().count(), dragged);

        let all = input
            .selection_key_action(
                &scene,
                &layout,
                "a",
                KeyModifiers {
                    control: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(ui.control_at(&scene, &all.path, all.action));
        (scene, layout) = prepare_list(ui, &input, size);
        let selected_all = count(&scene);
        assert_eq!(selected_all, 200);
        let clear = input
            .selection_key_action(&scene, &layout, "Escape", KeyModifiers::default())
            .unwrap();
        assert!(ui.control_at(&scene, &clear.path, clear.action));
        (scene, layout) = prepare_list(ui, &input, size);
        let cleared = count(&scene);
        assert_eq!(cleared, 0);
        let next = input
            .list_key_with_selection(&scene, &layout, NavigationKey::Down, RowSelection::Replace)
            .unwrap();
        assert!(ui.control_at(&scene, &next.path, next.action));
        let selected_next = count(&ui.render());
        assert_eq!(selected_next, 1);
        (
            offset,
            copied,
            [dragged, selected_all, cleared, selected_next],
        )
    }

    assert_eq!(exercise(&mut actual), exercise(&mut expected));
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());
}
