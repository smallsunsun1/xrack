use crate::*;

#[test]
fn tables_project_sort_filter_selection_and_live_record_edits() {
    use table_ui::RowVisibilityDemo;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, Length, ListMetrics};

    let mut interpreted = interpret_table_fixture("RowVisibilityDemo");
    let mut generated = RowVisibilityDemo::new();
    let Value::RecordList(records) = interpreted.get("records").unwrap() else {
        panic!("expected records");
    };
    let expected_model = generated.model_records();
    let size = Size::new(720.0, 320.0);
    let input = Interaction::default();
    interpreted.set("inspected-source", Value::Int(0)).unwrap();
    generated.set_inspected_source(0);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    let custom = [1];
    let standard = [2];
    assert_eq!(
        actual.at_path(&standard).unwrap().list_view().metrics,
        expected.at_path(&standard).unwrap().list_view().metrics
    );
    assert!(interpreted.control_at(&actual, &standard, ControlAction::SortColumn(1)));
    assert!(generated.control_at(&expected, &standard, ControlAction::SortColumn(1)));
    assert_eq!(interpreted.get("standard-visible"), Ok(Value::Int(1)));
    assert_eq!(
        interpreted.get("standard-visible"),
        Ok(Value::Int(generated.get_standard_visible()))
    );

    interpreted
        .invoke("resize-row", &[Value::Int(1), Length(52.0).into()])
        .unwrap();
    generated.invoke_resize_row(1, Length(52.0));
    interpreted
        .invoke("select-source", &[Value::Int(0), Value::Int(1)])
        .unwrap();
    generated.invoke_select_source(0, 1);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    let table = actual.at_path(&standard).unwrap();
    assert!(
        table
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .contains_cell(records.model().row_key(0).unwrap(), 1)
    );
    assert_eq!(
        interpreted.copy_table_at(&actual, &standard, &[0, 1]),
        generated.copy_table_at(&expected, &standard, &[0, 1])
    );
    assert_eq!(
        interpreted
            .copy_table_at(&actual, &standard, &[0, 1])
            .as_deref(),
        Some("3")
    );
    assert_eq!(
        ListMetrics::row_height_at(actual.at_path(&custom).unwrap(), 1),
        52.0
    );

    let cell = [1, 1, 0, 0];
    assert!(interpreted.commit_table_cell(&actual, &cell, "Workstation", "新工作站".into()));
    assert!(generated.commit_table_cell(&expected, &cell, "Workstation", "新工作站".into()));
    assert!(!interpreted.commit_table_cell(&actual, &cell, "Workstation", "过期修改".into()));
    assert_eq!(
        records.model().row(1).unwrap().field("name"),
        Some(&Value::String(expected_model.row(1).unwrap().name))
    );
    interpreted
        .set("query", Value::String("新".into()))
        .unwrap();
    generated.set_query("新".into());
    assert_eq!(interpreted.get("standard-visible"), Ok(Value::Int(-1)));
    assert_eq!(
        interpreted.get("standard-visible"),
        Ok(Value::Int(generated.get_standard_visible()))
    );
    assert!(!interpreted.control_at(&actual, &standard, ControlAction::SortColumn(1)));
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert_eq!(
        actual
            .at_path(&standard)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .row_count,
        1
    );
    assert_eq!(
        actual.at_path(&standard).unwrap().list_view().metrics,
        expected.at_path(&standard).unwrap().list_view().metrics
    );
}

#[test]
fn table_edit_history_retains_the_same_batch_sizes_in_both_backends() {
    use expressions_ui::{ProjectedPasteParity, ProjectedPasteRow};
    use xrack_runtime::{RecordList, RecordValue};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for (count, retain_history) in [(1_000, true), (30_000, false)] {
        let interpreted = program.create("ProjectedPasteParity").unwrap();
        let mut generated = ProjectedPasteParity::new();
        let row = RecordValue::new(
            "ProjectedPasteRow",
            [
                ("first".into(), "one".to_owned().into()),
                ("second".into(), "two".to_owned().into()),
            ]
            .into(),
        );
        let rows = RecordList::new("ProjectedPasteRow", vec![row; count]);
        interpreted
            .set("rows", Value::RecordList(rows.clone()))
            .unwrap();
        generated.set_rows(vec![
            ProjectedPasteRow {
                first: "one".into(),
                second: "two".into()
            };
            count
        ]);
        let text = "edited\n".repeat(count);
        let path = [0];
        for ui in [&interpreted as &dyn Component, &generated] {
            let scene = ui.render_shared();
            assert!(ui.prepare_table_paste(&scene, &path, 0, vec![0]).unwrap()(
                &text
            ));
        }
        for ui in [&interpreted as &dyn Component, &generated] {
            let scene = ui.render_shared();
            assert_eq!(
                ui.replay_table_edit_at(&scene, &path, false),
                retain_history,
                "row count {count}"
            );
        }
        let first = if retain_history { "one" } else { "edited" };
        assert_eq!(
            rows.model().row(count - 1).unwrap().field("first"),
            Some(&first.to_owned().into())
        );
        assert_eq!(generated.model_rows().row(count - 1).unwrap().first, first);
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn programmatic_table_edit_follows_scroll_and_resolves_tab_target() {
    use table_ui::{InventoryRow, StandardTableDemo};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{FocusRequests, RecordList, RecordValue, ScrollRequests};

    let interpreted = interpret_table_fixture("StandardTableDemo");
    let mut generated = StandardTableDemo::new();
    interpreted.set("edit-columns", true.into()).unwrap();
    generated.set_edit_columns(true);
    let rows: Vec<_> = (0..64)
        .map(|index| InventoryRow {
            name: format!("row {index}"),
            units: index,
            ..InventoryRow::default()
        })
        .collect();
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
        .set("inventory", Value::RecordList(records))
        .unwrap();
    generated.set_inventory(rows);
    fn execute(
        component: &impl Component,
        scroll: ScrollRequests,
        focus: FocusRequests,
    ) -> (Vec<usize>, xrack_runtime::ScrollAction) {
        let mut input = Interaction::default();
        let size = Size::new(620.0, 380.0);
        let (scene, layout) = prepare_list(component, &input, size);
        assert!(input.apply_scroll_requests(&scene, &layout, scroll.drain()));
        let (scene, layout) = prepare_list(component, &input, size);
        input.apply_focus_requests(&scene, &layout, focus.drain());
        let target = input.focused.as_ref().unwrap();
        assert!(input.table_cell_editing(&target.path));
        assert_eq!(
            scene.at_path(&target.path).unwrap().text("text"),
            Some("42")
        );
        let origin = input.tab_edit_origin(&scene).unwrap();
        let next = input
            .next_table_edit_target(component, &scene, &layout, &origin, false)
            .unwrap();
        (target.path.clone(), next.scroll_request().action)
    }
    let make_requests = |start: &mut dyn FnMut()| {
        let scroll = ScrollRequests::default();
        let focus = FocusRequests::default();
        {
            let _scroll = scroll.enter();
            let _focus = focus.enter();
            start();
        }
        (scroll, focus)
    };
    let (scroll, focus) = make_requests(&mut || {
        interpreted
            .invoke("edit-inventory-cell", &[Value::Int(42), Value::Int(1)])
            .unwrap();
    });
    let actual = execute(&interpreted, scroll, focus);
    let (scroll, focus) = make_requests(&mut || generated.invoke_edit_inventory_cell(42, 1));
    assert_eq!(actual, execute(&generated, scroll, focus));
}

#[test]
fn custom_table_history_callback_cannot_edit_a_replaced_model() {
    use expressions_ui::HistoryCallbackParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let read_rows = |ui: &Instance| {
        let Value::RecordList(rows) = ui.get("rows").unwrap() else {
            panic!("expected rows");
        };
        rows
    };
    for linked in [false, true] {
        let mut actual = program.create("HistoryCallbackParity").unwrap();
        let mut generated = HistoryCallbackParity::new();
        let input = Interaction::default();
        let size = Size::new(420.0, 240.0);
        let (actual_scene, _) = prepare_list(&actual, &input, size);
        let (generated_scene, _) = prepare_list(&generated, &input, size);
        let previous = read_rows(&actual);
        let compiled_previous = generated.model_rows();
        let replacement = RecordList::new("HistoryCallbackRow", previous.model().snapshot());
        let compiled_replacement = VecModel::from(compiled_previous.snapshot());
        let actual_calls = Rc::new(Cell::new(0));
        let generated_calls = Rc::new(Cell::new(0));
        actual
            .on("record-history", {
                let owner = Cell::new(Some(actual.clone()));
                let replacement = replacement.clone();
                let calls = actual_calls.clone();
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    if let Some(owner) = owner.take() {
                        owner
                            .set("rows", Value::RecordList(replacement.clone()))
                            .unwrap();
                    }
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        generated.on_record_history({
            let owner = generated.as_weak();
            let replacement = compiled_replacement.clone();
            let calls = generated_calls.clone();
            let pending = Cell::new(true);
            move || {
                calls.set(calls.get() + 1);
                if pending.replace(false) {
                    owner
                        .upgrade()
                        .unwrap()
                        .bind_model_rows(replacement.clone());
                }
                true
            }
        });

        let accepted = if linked {
            let path = [0, 0, 0, 1, 0];
            [
                actual.edit_at(&actual_scene, &path, "edited".into()),
                generated.edit_at(&generated_scene, &path, "edited".into()),
            ]
        } else {
            let path = [0, 0, 0, 0];
            [
                actual.commit_table_cell(&actual_scene, &path, "one", "edited".into()),
                generated.commit_table_cell(&generated_scene, &path, "one", "edited".into()),
            ]
        };
        assert_eq!((actual_calls.get(), generated_calls.get()), (1, 1));
        assert_eq!(accepted, [linked; 2]);
        assert_eq!(read_rows(&actual), replacement);
        assert_eq!(generated.model_rows(), compiled_replacement);
        for rows in [&previous, &replacement] {
            let row = rows.model().row(0).unwrap();
            assert_eq!(row.field("direct"), Some(&Value::String("one".into())));
            assert_eq!(row.field("linked"), Some(&Value::String("two".into())));
        }
        for model in [&compiled_previous, &compiled_replacement] {
            let row = model.row(0).unwrap();
            assert_eq!(row.direct, "one");
            assert_eq!(row.linked, "two");
        }
        assert!(!actual.replay_table_edit_at(&actual.render_shared(), &[0], false));
        assert!(!generated.replay_table_edit_at(&generated.render_shared(), &[0], false));
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn linked_table_edit_preserves_field_changes_made_by_history_binding() {
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let size = Size::new(420.0, 240.0);
    let input = Interaction::default();
    let path = [0, 0, 0, 1, 0];
    for changed_field in ["linked", "direct"] {
        let mut interpreted = program.create("HistoryCallbackParity").unwrap();
        let mut compiled = expressions_ui::HistoryCallbackParity::new();
        let (scene, _) = prepare_list(&interpreted, &input, size);
        let (expected, _) = prepare_list(&compiled, &input, size);
        let actual_rows = interpreted.record_model("rows").unwrap();
        let generated_rows = compiled.model_rows();
        interpreted
            .on("record-history", {
                let model = actual_rows.model().clone();
                Rc::new(move |_| {
                    let row = model
                        .row(0)
                        .unwrap()
                        .with_field(&[changed_field.into()], "callback".to_owned().into())
                        .unwrap();
                    assert!(model.set_row(0, row));
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        compiled.on_record_history({
            let model = generated_rows.clone();
            move || {
                let mut row = model.row(0).unwrap();
                if changed_field == "linked" {
                    row.linked = "callback".into();
                } else {
                    row.direct = "callback".into();
                }
                assert!(model.set_row(0, row));
                true
            }
        });
        interpreted.edit_at(&scene, &path, "user".into());
        compiled.edit_at(&expected, &path, "user".into());
        let row = actual_rows.model().row(0).unwrap();
        let compiled_row = generated_rows.row(0).unwrap();
        let linked = if changed_field == "linked" {
            "callback"
        } else {
            "user"
        };
        assert_eq!(row.field("linked"), Some(&Value::String(linked.into())));
        assert_eq!(compiled_row.linked, linked);
        let direct = if changed_field == "direct" {
            "callback"
        } else {
            "one"
        };
        assert_eq!(row.field("direct"), Some(&Value::String(direct.into())));
        assert_eq!(compiled_row.direct, direct);
        interpreted
            .on("record-history", Rc::new(|_| Ok(Some(true.into()))))
            .unwrap();
        compiled.on_record_history(|| true);
        let recorded = changed_field == "direct";
        assert_eq!(
            interpreted.replay_table_edit_at(&scene, &[0], false),
            recorded
        );
        assert_eq!(
            compiled.replay_table_edit_at(&expected, &[0], false),
            recorded
        );
        if recorded {
            let row = actual_rows.model().row(0).unwrap();
            let compiled_row = generated_rows.row(0).unwrap();
            assert_eq!(row.field("direct"), Some(&Value::String("callback".into())));
            assert_eq!(row.field("linked"), Some(&Value::String("two".into())));
            assert_eq!(
                (compiled_row.direct.as_str(), compiled_row.linked.as_str()),
                ("callback", "two")
            );
        }
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn custom_table_edit_reuses_rendered_binding_cache() {
    use expressions_ui::TableBindingCacheParity;
    use std::{cell::RefCell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TableBindingCacheParity")
        .unwrap();
    let mut generated = TableBindingCacheParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let compiled_calls = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("sample", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(kind), Value::Bool(value)] = args else {
                    panic!("expected binding arguments");
                };
                calls.borrow_mut().push(*kind);
                Ok(Some((*value).into()))
            })
        })
        .unwrap();
    generated.on_sample({
        let calls = compiled_calls.clone();
        move |kind, value| {
            calls.borrow_mut().push(kind);
            value
        }
    });

    let input = Interaction::default();
    let size = Size::new(420.0, 240.0);
    let (scene, _) = prepare_list(&actual, &input, size);
    let (compiled_scene, _) = prepare_list(&generated, &input, size);
    assert_same_scene(&scene, &compiled_scene);
    let assert_calls = |expected: &[i64]| {
        assert_eq!(actual_calls.take(), expected, "interpreter");
        assert_eq!(compiled_calls.take(), expected, "generated Rust");
    };
    actual_calls.take();
    compiled_calls.take();

    let direct = [0, 0, 0, 0];
    let linked = [0, 0, 0, 1, 0];
    for (ui, old_scene) in [
        (&mut actual as &mut dyn Component, &*scene),
        (&mut generated, &*compiled_scene),
    ] {
        assert!(ui.commit_table_cell(old_scene, &direct, "one", "edited".into()));
        assert!(ui.edit_at(old_scene, &linked, "linked".into()));
    }
    assert_calls(&[]);

    let (scene, _) = prepare_list(&actual, &input, size);
    let (compiled_scene, _) = prepare_list(&generated, &input, size);
    assert_same_scene(&scene, &compiled_scene);
    assert_eq!(scene.at_path(&direct).unwrap().text("text"), Some("edited"));
    assert_eq!(scene.at_path(&linked).unwrap().text("text"), Some("linked"));
    assert_calls(&[]);

    actual.set("table-enabled", false.into()).unwrap();
    generated.set_table_enabled(false);
    assert!(!actual.commit_table_cell(&scene, &direct, "edited", "blocked".into()));
    assert!(!generated.commit_table_cell(&compiled_scene, &direct, "edited", "blocked".into()));
    assert_calls(&[2]);

    actual.set("table-enabled", true.into()).unwrap();
    generated.set_table_enabled(true);
    actual.set("mounted", false.into()).unwrap();
    generated.set_mounted(false);
    assert!(!actual.commit_table_cell(&scene, &direct, "edited", "blocked".into()));
    assert!(!generated.commit_table_cell(&compiled_scene, &direct, "edited", "blocked".into()));
    assert_calls(&[2, 1]);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn custom_table_rejects_edits_if_it_becomes_disabled_or_hidden() {
    use expressions_ui::{HistoryCallbackParity, PlainTableAvailability};
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let input = Interaction::default();
    let size = Size::new(420.0, 240.0);
    let direct = [0, 0, 0, 0];
    let linked = [0, 0, 0, 1, 0];
    let check = |ui: &mut dyn Component, scene: &Node| {
        assert!(!ui.commit_table_cell(scene, &direct, "one", "edited".into()));
        assert!(!ui.edit_at(scene, &linked, "edited".into()));
    };
    let read_rows = |ui: &Instance| match ui.get("rows").unwrap() {
        Value::RecordList(rows) => rows.model().snapshot(),
        _ => panic!("expected rows"),
    };

    let mut actual = program.create("PlainTableAvailability").unwrap();
    let mut generated = PlainTableAvailability::new();
    let original = read_rows(&actual);
    let compiled_original = generated.get_rows();
    let (scene, _) = prepare_list(&actual, &input, size);
    let (compiled_scene, _) = prepare_list(&generated, &input, size);
    actual.set("table-enabled", false.into()).unwrap();
    generated.set_table_enabled(false);
    check(&mut actual, &scene);
    check(&mut generated, &compiled_scene);
    assert_eq!(read_rows(&actual), original);
    assert_eq!(generated.get_rows(), compiled_original);

    for path in [&direct[..], &linked[..]] {
        let mut actual = program.create("HistoryCallbackParity").unwrap();
        let mut generated = HistoryCallbackParity::new();
        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled_scene, _) = prepare_list(&generated, &input, size);
        let actual_calls = Rc::new(Cell::new(0));
        let generated_calls = Rc::new(Cell::new(0));
        actual
            .on("record-history", {
                let calls = actual_calls.clone();
                let owner = Cell::new(Some(actual.clone()));
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    if let Some(owner) = owner.take() {
                        owner.set("table-visible", false.into()).unwrap();
                    }
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        generated.on_record_history({
            let calls = generated_calls.clone();
            let owner = generated.as_weak();
            move || {
                calls.set(calls.get() + 1);
                owner.upgrade().unwrap().set_table_visible(false);
                true
            }
        });

        actual.set("table-visible", false.into()).unwrap();
        generated.set_table_visible(false);
        check(&mut actual, &scene);
        check(&mut generated, &compiled_scene);
        assert_eq!((actual_calls.get(), generated_calls.get()), (0, 0));
        actual.set("table-visible", true.into()).unwrap();
        generated.set_table_visible(true);
        for (ui, old_scene) in [
            (&mut actual as &mut dyn Component, &*scene),
            (&mut generated, &*compiled_scene),
        ] {
            if path == direct {
                assert!(!ui.commit_table_cell(old_scene, path, "one", "edited".into()));
            } else {
                assert!(ui.edit_at(old_scene, path, "edited".into()));
            }
        }
        assert_eq!((actual_calls.get(), generated_calls.get()), (1, 1));
        assert_eq!(actual.get("table-visible"), Ok(false.into()));
        assert!(!generated.get_table_visible());
        assert_eq!(read_rows(&actual), original);
        assert_eq!(generated.get_rows(), compiled_original);
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn table_cell_commit_rechecks_parent_scope_through_edit_preparation() {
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
    for (column, original, callback) in [(0, "one", "record-history"), (1, "two", "allow-column")] {
        let mut actual = program.create("RoutedCellCommitParity").unwrap();
        let mut expected = RoutedCellCommitParity::new();
        let input = Interaction::default();
        let size = Size::new(640.0, 420.0);
        let (actual_scene, _) = prepare_list(&actual, &input, size);
        let (expected_scene, _) = prepare_list(&expected, &input, size);
        let path = [0, column, 0, 0, 0];
        actual.set("opened", false.into()).unwrap();
        expected.set_opened(false);
        assert!(!actual.commit_table_cell(&actual_scene, &path, original, "closed".into()));
        assert!(!expected.commit_table_cell(&expected_scene, &path, original, "closed".into()));
        actual.set("opened", true.into()).unwrap();
        expected.set_opened(true);

        actual
            .on(callback, {
                let owner = Cell::new(Some(actual.clone()));
                Rc::new(move |_| {
                    if let Some(owner) = owner.take() {
                        owner
                            .set("opened", false.into())
                            .map_err(|error| error.to_string())?;
                    }
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        let close = {
            let owner = expected.as_weak();
            move || {
                owner.upgrade().unwrap().set_opened(false);
                true
            }
        };
        if column == 0 {
            expected.on_record_history(close);
        } else {
            expected.on_allow_column(close);
        }
        assert!(!actual.commit_table_cell(&actual_scene, &path, original, "invalidated".into()));
        assert!(!expected.commit_table_cell(
            &expected_scene,
            &path,
            original,
            "invalidated".into()
        ));
        assert_eq!(actual.get("opened"), Ok(false.into()));
        assert!(!expected.get_opened());
        let Value::RecordList(rows) = actual.get("rows").unwrap() else {
            panic!("expected records");
        };
        let row = rows.model().row(0).unwrap();
        assert_eq!(row.field("direct"), Some(&Value::String("one".into())));
        assert_eq!(row.field("linked"), Some(&Value::String("two".into())));
        assert_eq!(expected.get_rows()[0].direct, "one");
        assert_eq!(expected.get_rows()[0].linked, "two");
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn stale_table_cell_drafts_skip_history_callbacks_in_both_backends() {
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
    for (view, field, original) in [(0, "direct", "one"), (1, "linked", "two")] {
        let mut actual = program.create("RoutedCellCommitParity").unwrap();
        let mut generated = RoutedCellCommitParity::new();
        let input = Interaction::default();
        let size = Size::new(640.0, 420.0);
        let (scene, _) = prepare_list(&actual, &input, size);
        let (expected, _) = prepare_list(&generated, &input, size);
        let rows = actual.record_model("rows").unwrap();
        let generated_rows = generated.model_rows();
        let path = [0, view, 0, 0, 0];
        let calls = Rc::new(Cell::new(0));
        let compiled_calls = Rc::new(Cell::new(0));
        actual
            .on("record-history", {
                let calls = calls.clone();
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        generated.on_record_history({
            let calls = compiled_calls.clone();
            move || {
                calls.set(calls.get() + 1);
                true
            }
        });
        let changed = rows
            .model()
            .row(0)
            .unwrap()
            .with_field(&[field.into()], "external".to_owned().into())
            .unwrap();
        assert!(rows.model().set_row(0, changed));
        let mut changed = generated_rows.row(0).unwrap();
        if view == 0 {
            changed.direct = "external".into();
        } else {
            changed.linked = "external".into();
        }
        assert!(generated_rows.set_row(0, changed));
        assert!(!actual.commit_table_cell(&scene, &path, original, "draft".into()));
        assert!(!generated.commit_table_cell(&expected, &path, original, "draft".into()));
        assert_eq!((calls.get(), compiled_calls.get()), (0, 0), "view {view}");
        assert_eq!(
            rows.model().row(0).unwrap().field(field),
            Some(&Value::String("external".into()))
        );
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn text_cell_commit_stops_when_preparation_invalidates_input() {
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let interaction = Interaction::default();
    let size = Size::new(640.0, 420.0);
    for (view, field, original, permission) in [
        (0, "direct", "one", "allow-direct-cell"),
        (1, "linked", "two", "allow-column"),
    ] {
        let mut interpreted = program.create("RoutedCellCommitParity").unwrap();
        let mut compiled = expressions_ui::RoutedCellCommitParity::new();
        let (actual, _) = prepare_list(&interpreted, &interaction, size);
        let (expected, _) = prepare_list(&compiled, &interaction, size);
        let path = [0, view, 0, 0, 0];
        let interpreted_reads = Rc::new(Cell::new(0));
        let compiled_reads = Rc::new(Cell::new(0));
        interpreted
            .on("record-history", {
                let reads = interpreted_reads.clone();
                Rc::new(move |_| {
                    reads.set(reads.get() + 1);
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        compiled.on_record_history({
            let reads = compiled_reads.clone();
            move || {
                reads.set(reads.get() + 1);
                true
            }
        });
        interpreted
            .on(permission, {
                let weak = interpreted.as_weak();
                Rc::new(move |_| {
                    let property = if view == 0 {
                        "direct-row-visible"
                    } else {
                        "opened"
                    };
                    weak.upgrade().unwrap().set(property, false.into()).unwrap();
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        let invalidate = {
            let weak = compiled.as_weak();
            move || {
                let mut ui = weak.upgrade().unwrap();
                if view == 0 {
                    ui.set_direct_row_visible(false);
                } else {
                    ui.set_opened(false);
                }
                true
            }
        };
        if view == 0 {
            compiled.on_allow_direct_cell(invalidate);
        } else {
            compiled.on_allow_column(invalidate);
        }
        assert!(!interpreted.commit_table_cell(&actual, &path, original, "discard".into()));
        assert!(!compiled.commit_table_cell(&expected, &path, original, "discard".into()));
        assert_eq!(
            (interpreted_reads.get(), compiled_reads.get()),
            (0, 0),
            "view {view}"
        );
        let rows = interpreted.record_model("rows").unwrap();
        let actual_text = || rows.model().row(0).unwrap().field(field).cloned();
        let compiled_text = |ui: &expressions_ui::RoutedCellCommitParity| {
            let row = ui.model_rows().row(0).unwrap();
            if view == 0 { row.direct } else { row.linked }
        };
        assert_eq!(actual_text(), Some(original.to_owned().into()));
        assert_eq!(compiled_text(&compiled), original);

        interpreted
            .on(permission, Rc::new(|_| Ok(Some(true.into()))))
            .unwrap();
        if view == 0 {
            compiled.on_allow_direct_cell(|| true);
            interpreted.set("direct-row-visible", true.into()).unwrap();
            compiled.set_direct_row_visible(true);
            interpreted
                .on("record-history", {
                    let weak = interpreted.as_weak();
                    Rc::new(move |_| {
                        weak.upgrade()
                            .unwrap()
                            .set("direct-row-visible", false.into())
                            .unwrap();
                        Ok(Some(true.into()))
                    })
                })
                .unwrap();
            compiled.on_record_history({
                let weak = compiled.as_weak();
                move || {
                    weak.upgrade().unwrap().set_direct_row_visible(false);
                    true
                }
            });
            assert!(!interpreted.commit_table_cell(&actual, &path, original, "discard".into()));
            assert!(!compiled.commit_table_cell(&expected, &path, original, "discard".into()));
            assert_eq!(actual_text(), Some(original.to_owned().into()));
            assert_eq!(compiled_text(&compiled), original);
            interpreted.set("direct-row-visible", true.into()).unwrap();
            compiled.set_direct_row_visible(true);
        } else {
            compiled.on_allow_column(|| true);
            interpreted.set("opened", true.into()).unwrap();
            compiled.set_opened(true);
        }
        interpreted
            .on("record-history", Rc::new(|_| Ok(Some(true.into()))))
            .unwrap();
        compiled.on_record_history(|| true);
        let table = [0, view];
        assert!(!interpreted.replay_table_edit_at(&actual, &table, false));
        assert!(!compiled.replay_table_edit_at(&expected, &table, false));
        assert!(interpreted.commit_table_cell(&actual, &path, original, "saved".into()));
        assert!(compiled.commit_table_cell(&expected, &path, original, "saved".into()));
        assert_eq!(actual_text(), Some("saved".to_owned().into()));
        assert_eq!(compiled_text(&compiled), "saved");
        assert!(interpreted.replay_table_edit_at(&actual, &table, false));
        assert!(compiled.replay_table_edit_at(&expected, &table, false));
        assert_eq!(actual_text(), Some(original.to_owned().into()));
        assert_eq!(compiled_text(&compiled), original);
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn table_cell_commit_rechecks_the_field_after_edit_permission() {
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
    for (view, field, accepted) in [
        (0, "direct", false),
        (0, "linked", true),
        (1, "linked", false),
        (1, "direct", true),
    ] {
        let permission = if view == 0 {
            "direct-read-only"
        } else {
            "allow-column"
        };
        let original = if view == 0 { "one" } else { "two" };
        let mut actual = program.create("RoutedCellCommitParity").unwrap();
        let mut generated = RoutedCellCommitParity::new();
        let input = Interaction::default();
        let size = Size::new(640.0, 420.0);
        let (scene, _) = prepare_list(&actual, &input, size);
        let (expected, _) = prepare_list(&generated, &input, size);
        let rows = actual.record_model("rows").unwrap();
        let compiled_rows = generated.model_rows();
        let calls = Rc::new(Cell::new(0));
        let compiled_calls = Rc::new(Cell::new(0));
        actual
            .on(permission, {
                let rows = rows.clone();
                let changed = rows
                    .model()
                    .row(0)
                    .unwrap()
                    .with_field(&[field.into()], "external".to_owned().into())
                    .unwrap();
                Rc::new(move |_| {
                    rows.model().set_row(0, changed.clone());
                    Ok(Some((view != 0).into()))
                })
            })
            .unwrap();
        let change_field = {
            let rows = compiled_rows.clone();
            let mut changed = rows.row(0).unwrap();
            if field == "linked" {
                changed.linked = "external".into();
            } else {
                changed.direct = "external".into();
            }
            move || {
                rows.set_row(0, changed.clone());
                view != 0
            }
        };
        if view == 0 {
            generated.on_direct_read_only(change_field);
        } else {
            generated.on_allow_column(change_field);
        }
        actual
            .on("record-history", {
                let calls = calls.clone();
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        generated.on_record_history({
            let calls = compiled_calls.clone();
            move || {
                calls.set(calls.get() + 1);
                true
            }
        });
        let path = [0, view, 0, 0, 0];
        assert_eq!(
            actual.commit_table_cell(&scene, &path, original, "draft".into()),
            accepted,
            "interpreted view {view}, changed field {field}"
        );
        assert_eq!(
            generated.commit_table_cell(&expected, &path, original, "draft".into()),
            accepted,
            "compiled view {view}, changed field {field}"
        );
        let count = usize::from(accepted);
        assert_eq!((calls.get(), compiled_calls.get()), (count, count));
        let compare = |direct, linked| {
            let row = rows.model().row(0).unwrap();
            let compiled = compiled_rows.row(0).unwrap();
            assert_eq!(
                row.field("direct"),
                Some(&Value::String(String::from(direct)))
            );
            assert_eq!(
                row.field("linked"),
                Some(&Value::String(String::from(linked)))
            );
            assert_eq!(
                (compiled.direct.as_str(), compiled.linked.as_str()),
                (direct, linked)
            );
        };
        match (view, accepted) {
            (0, true) => compare("draft", "external"),
            (0, false) => compare("external", "two"),
            (_, true) => compare("external", "draft"),
            (_, false) => compare("one", "external"),
        }
        for (ui, scene) in [(&actual as &dyn Component, &scene), (&generated, &expected)] {
            assert_eq!(ui.replay_table_edit_at(scene, &[0, view], false), accepted);
        }
        if accepted && view == 0 {
            compare("one", "external");
        } else if accepted {
            compare("external", "two");
        }
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn table_tab_navigation_aborts_when_permission_changes_the_model() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_runtime::{RecordList, TableEditPosition, VecModel};

    let read_rows = |ui: &Instance| {
        let Value::RecordList(rows) = ui.get("rows").unwrap() else {
            panic!("expected rows");
        };
        rows
    };
    let search = |ui: &dyn Component, scene: &Node, key| {
        ui.next_table_edit_cell(
            scene,
            &[0],
            TableEditPosition {
                row: 0,
                column: 0,
                key,
            },
            &[0, 1],
            false,
        )
    };
    let mut outcomes = Vec::new();
    for replace in [true, false] {
        let interpreted = interpret_stateful_paste_fixture();
        let mut generated = expressions_ui::StatefulPasteParity::new();
        let rows = read_rows(&interpreted);
        let compiled_model = generated.model_rows();
        let actual = interpreted.render_shared();
        let expected = generated.render_shared();

        let actual_calls = Rc::new(Cell::new(0));
        let compiled_calls = Rc::new(Cell::new(0));
        interpreted
            .on("may-edit", {
                let rows = rows.clone();
                let owner = Cell::new(Some(interpreted.clone()));
                let calls = actual_calls.clone();
                Rc::new(move |_| {
                    let count = calls.get();
                    calls.set(count + 1);
                    if let Some(owner) = owner.take() {
                        let mut data = rows.model().snapshot();
                        data[0] = data[0]
                            .with_field(&["note".into()], Value::String("updated".into()))
                            .unwrap();
                        if replace {
                            owner
                                .set(
                                    "rows",
                                    Value::RecordList(RecordList::new("StatefulPasteRow", data)),
                                )
                                .unwrap();
                        } else {
                            assert!(rows.model().set_row(0, data.remove(0)));
                        }
                    }
                    Ok(Some((count > 0).into()))
                })
            })
            .unwrap();
        generated.on_may_edit({
            let rows = compiled_model.clone();
            let owner = generated.as_weak();
            let calls = compiled_calls.clone();
            move |_| {
                let count = calls.get();
                calls.set(count + 1);
                if count == 0 {
                    let mut data = rows.snapshot();
                    data[0].note = "updated".into();
                    if replace {
                        owner
                            .upgrade()
                            .unwrap()
                            .bind_model_rows(VecModel::from(data));
                    } else {
                        assert!(rows.set_row(0, data.remove(0)));
                    }
                }
                count > 0
            }
        });
        let actual_result = catch_unwind(AssertUnwindSafe(|| {
            search(&interpreted, &actual, rows.model().row_key(0).unwrap())
        }));
        let compiled_result = catch_unwind(AssertUnwindSafe(|| {
            search(&generated, &expected, compiled_model.row_key(0).unwrap())
        }));
        outcomes.push((
            actual_result.ok(),
            compiled_result.ok(),
            actual_calls.get(),
            compiled_calls.get(),
        ));

        interpreted
            .on("may-edit", Rc::new(|_| Ok(Some(true.into()))))
            .unwrap();
        generated.on_may_edit(|_| true);
        assert_eq!(
            read_rows(&interpreted)
                .model()
                .row(0)
                .unwrap()
                .field("note"),
            Some(&Value::String("updated".into())),
        );
        assert_eq!(generated.model_rows().row(0).unwrap().note, "updated");
        let next = search(
            &interpreted,
            &interpreted.render_shared(),
            read_rows(&interpreted).model().row_key(0).unwrap(),
        )
        .unwrap();
        let compiled_next = search(
            &generated,
            &generated.render_shared(),
            generated.model_rows().row_key(0).unwrap(),
        )
        .unwrap();
        assert_eq!((next.row, next.column), (0, 1));
        assert_eq!((compiled_next.row, compiled_next.column), (0, 1));
        assert_eq!(interpreted.take_error(), None);
    }
    assert_eq!(outcomes, [(Some(None), Some(None), 1, 1); 2]);
}

#[test]
fn table_tab_navigation_stops_at_the_first_evaluation_error() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_runtime::TableEditPosition;

    let actual = interpret_stateful_paste_fixture();
    let mut generated = expressions_ui::StatefulPasteParity::new();
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected table rows");
    };
    let actual_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    actual
        .on("may-edit", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                calls.set(calls.get() + 1);
                if matches!(args, [Value::String(name)] if name == "first") {
                    return Err("edit guard failed".into());
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_may_edit({
        let calls = generated_calls.clone();
        move |name| {
            calls.set(calls.get() + 1);
            assert_ne!(name, "first", "edit guard failed");
            true
        }
    });
    let next = |ui: &dyn Component, key| {
        ui.next_table_edit_cell(
            &ui.render_shared(),
            &[0],
            TableEditPosition {
                row: 0,
                column: 0,
                key,
            },
            &[0, 1],
            false,
        )
    };
    assert!(
        catch_unwind(AssertUnwindSafe(|| next(
            &generated,
            generated.model_rows().row_key(0).unwrap()
        )))
        .is_err()
    );
    assert!(next(&actual, rows.model().row_key(0).unwrap()).is_none());
    assert_eq!((generated_calls.get(), actual_calls.get()), (1, 1));
    assert_eq!(
        actual.take_error(),
        Some(xrack_interpreter::Error::Evaluation(
            "edit guard failed".into()
        ))
    );
}

#[test]
fn scalar_table_cells_commit_by_row_identity() {
    use table_ui::TableDemo;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::VecModel;

    let mut actual = interpret_table_fixture("TableDemo");
    let mut expected = TableDemo::new();
    let model = VecModel::from(vec!["B".to_owned(), "A".to_owned()]);
    actual
        .set("records", Value::StringModel(model.clone()))
        .unwrap();
    expected.set_records(vec!["B".to_owned(), "A".to_owned()]);
    let expected_model = expected.model_records();
    let key = model.row_key(0);
    let size = Size::new(560.0, 370.0);
    let input = Interaction::default();
    let (scene, _) = prepare_list(&actual, &input, size);
    let (expected_scene, _) = prepare_list(&expected, &input, size);
    let first = [0, 2, 0, 0, 0];
    assert!(actual.commit_table_cell(&scene, &first, "B", "Changed".into()));
    assert!(expected.commit_table_cell(&expected_scene, &first, "B", "Changed".into()));
    assert_eq!(model.snapshot(), expected_model.snapshot());
    assert!(!actual.commit_table_cell(&scene, &first, "Changed", "Mismatched scene".into()));
    assert!(!expected.commit_table_cell(
        &expected_scene,
        &first,
        "Changed",
        "Mismatched scene".into()
    ));
    assert!(model.sort_by(String::cmp));
    assert!(expected_model.sort_by(String::cmp));
    assert!(!actual.commit_table_cell(&scene, &first, "B", "Stale".into()));
    let (scene, _) = prepare_list(&actual, &input, size);
    let (expected_scene, _) = prepare_list(&expected, &input, size);
    let second = [0, 2, 1, 0, 0];
    assert!(actual.commit_table_cell(&scene, &second, "Changed", "Moved".into()));
    assert!(expected.commit_table_cell(&expected_scene, &second, "Changed", "Moved".into()));
    assert_eq!(model.snapshot(), expected_model.snapshot());
    assert_eq!(model.row_key(1), key);
}

#[test]
fn stale_numeric_table_edits_skip_history_callbacks() {
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, RangeAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RowSpinOptionsParity")
        .unwrap();
    let mut compiled = expressions_ui::RowSpinOptionsParity::new();
    let input = Interaction::default();
    let size = Size::new(480.0, 250.0);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    let reads = Rc::new(Cell::new(0));
    let compiled_reads = Rc::new(Cell::new(0));
    interpreted
        .on("record-history", {
            let reads = reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    compiled.on_record_history({
        let reads = compiled_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            true
        }
    });
    let rows = interpreted.record_model("rows").unwrap();
    let model = rows.model();
    let row = model
        .row(0)
        .unwrap()
        .with_field(&["amount".into()], 12_i64.into())
        .unwrap()
        .with_field(&["level".into()], 15.0.into())
        .unwrap();
    assert!(model.set_row(0, row));
    let compiled_rows = compiled.model_rows();
    let mut row = compiled_rows.row(0).unwrap();
    row.amount = 12;
    row.level = 15.0;
    assert!(compiled_rows.set_row(0, row));
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &actual),
        (&mut compiled, &expected),
    ] {
        assert!(!ui.control_at(
            scene,
            &[0, 0, 0, 0],
            ControlAction::Spin(SpinAction::Increase)
        ));
        assert!(!ui.adjust_range_at(scene, &[0, 0, 0, 2], RangeAction::CommitFraction(0.4)));
    }
    assert_eq!((reads.get(), compiled_reads.get()), (0, 0));
    assert_eq!(model.row(0).unwrap().field("amount"), Some(&Value::Int(12)));
    assert_eq!(
        model.row(0).unwrap().field("level"),
        Some(&Value::Float(15.0))
    );
    assert_eq!(compiled_rows.row(0).unwrap().amount, 12);
    assert_eq!(compiled_rows.row(0).unwrap().level, 15.0);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn numeric_row_edit_skips_history_when_settings_disable_an_ancestor() {
    use expressions_ui::NumericEditScopeParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, RangeAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let interaction = Interaction::default();
    let size = Size::new(300.0, 180.0);
    for slider in [false, true] {
        let mut actual = program.create("NumericEditScopeParity").unwrap();
        let mut generated = NumericEditScopeParity::new();
        let scene = prepare_list(&actual, &interaction, size).0;
        let compiled = prepare_list(&generated, &interaction, size).0;
        let actual_history = Rc::new(Cell::new(0));
        let compiled_history = Rc::new(Cell::new(0));
        actual
            .on("record-history", {
                let calls = actual_history.clone();
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        generated.on_record_history({
            let calls = compiled_history.clone();
            move || {
                calls.set(calls.get() + 1);
                true
            }
        });
        let callback = if slider {
            "read-range-limit"
        } else {
            "read-limit"
        };
        actual
            .on(callback, {
                let owner = actual.as_weak();
                Rc::new(move |args| {
                    owner
                        .upgrade()
                        .unwrap()
                        .set("accepting-input", false.into())
                        .unwrap();
                    let [Value::Int(limit)] = args else {
                        unreachable!()
                    };
                    Ok(Some(if slider {
                        (*limit as f64).into()
                    } else {
                        (*limit).into()
                    }))
                })
            })
            .unwrap();
        if slider {
            let owner = generated.as_weak();
            generated.on_read_range_limit(move |limit| {
                owner.upgrade().unwrap().set_accepting_input(false);
                limit as f64
            });
        } else {
            let owner = generated.as_weak();
            generated.on_read_limit(move |limit| {
                owner.upgrade().unwrap().set_accepting_input(false);
                limit
            });
        }
        let edit = |ui: &mut dyn Component, scene: &Node| {
            if slider {
                ui.adjust_range_at(scene, &[0, 0, 0, 0, 1], RangeAction::CommitFraction(0.4))
            } else {
                ui.control_at(
                    scene,
                    &[0, 0, 0, 0, 0],
                    ControlAction::Spin(SpinAction::Increase),
                )
            }
        };
        assert!(!edit(&mut actual, &scene));
        assert!(!edit(&mut generated, &compiled));
        assert_eq!(actual.get("accepting-input"), Ok(false.into()));
        assert!(!generated.get_accepting_input());
        assert_eq!((actual_history.get(), compiled_history.get()), (0, 0));
        let rows = actual.record_model("rows").unwrap();
        let row = rows.model().row(0).unwrap();
        let compiled_row = generated.model_rows().row(0).unwrap();
        assert_eq!(row.field("amount"), Some(&Value::Int(10)));
        assert_eq!(row.field("level"), Some(&Value::Float(10.0)));
        assert_eq!(compiled_row.amount, 10);
        assert_eq!(compiled_row.level, 10.0);
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn configurable_table_selection_publishes_active_drag_and_commit_state() {
    use std::time::{Duration, Instant};
    use table_ui::SelectionHandlesDemo;
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size};
    use xrack_runtime::{ControlAction, SelectionGesture, TableSelectionAction};

    fn text(ui: &impl Component) -> String {
        ui.render()
            .find("gesture-state")
            .unwrap()
            .text("text")
            .unwrap()
            .to_owned()
    }

    fn exercise(ui: &mut impl Component, gesture: SelectionGesture) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(632.0, 350.0));
        let path = [1];
        let item = layout.at_path(&path).unwrap();
        let table = item.table.as_ref().unwrap();
        let start = Point {
            x: table.columns[0].x + 32.0,
            y: item.children[0].bounds.y + 14.0,
        };
        let end = Point {
            x: table.columns[1].x + 32.0,
            y: item.children[1].bounds.y + 14.0,
        };
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let kind = if gesture == SelectionGesture::PressAndHold {
            ScrollGestureKind::MouseControl
        } else {
            ScrollGestureKind::Touch
        };
        assert_eq!(text(ui), "No box selection");
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, kind));
        if gesture == SelectionGesture::PressAndHold {
            assert_eq!(input.table_touch_hold_deadline(), Some(at(360)));
            assert!(!input.advance_table_touch_hold(&scene, &layout, at(359)));
            let tap = input.end_scroll_gesture(&scene, &layout, start, at(359));
            assert!(tap.tap && tap.control.is_none());
            assert!(input.begin_scroll_gesture(&scene, &layout, start, now, kind));
            assert!(input.advance_table_touch_hold(&scene, &layout, at(360)));
            assert_eq!(text(ui), "Selecting");
        } else {
            assert!(input.table_touch_hold_deadline().is_none());
        }
        assert!(input.move_scroll_gesture(&scene, &layout, end, at(380)));
        assert!(input.scroll_table_drag_claimed());
        assert_eq!(text(ui), "Selecting");

        if gesture == SelectionGesture::Drag {
            assert!(input.cancel_scroll_table_drag());
            assert_eq!(text(ui), "No box selection");
        } else {
            let finish = input.end_scroll_gesture(&scene, &layout, end, at(395));
            let action = finish.control.unwrap();
            assert!(!finish.tap);
            assert_eq!(text(ui), "No box selection");
            assert!(ui.control_at(&scene, &action.path, action.action));
            assert_eq!(text(ui), "Selection committed");
            let fresh = ui.render();
            assert!(ui.control_at(
                &fresh,
                &path,
                ControlAction::TableSelection(TableSelectionAction::Clear)
            ));
            assert_eq!(text(ui), "No box selection");
        }
    }

    for gesture in [SelectionGesture::PressAndHold, SelectionGesture::Drag] {
        let mut interpreted = interpret_table_fixture("SelectionHandlesDemo");
        let mut generated = SelectionHandlesDemo::new();
        interpreted.set("gesture", gesture.into()).unwrap();
        interpreted.set("hold-ms", 360_i64.into()).unwrap();
        generated.set_gesture(gesture);
        generated.set_hold_ms(360);
        exercise(&mut interpreted, gesture);
        exercise(&mut generated, gesture);
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn standard_table_samples_editors_only_for_materialized_columns() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::TableColumnWindow;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableColumnEditorParity")
        .unwrap();
    let mut generated = expressions_ui::TableColumnEditorParity::new();
    let interpreted_scene = interpreted.render_shared();
    let generated_scene = generated.render_shared();
    let interpreted_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("editable-column", {
            let calls = interpreted_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(column)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*column);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_editable_column({
        let calls = generated_calls.clone();
        move |column| {
            calls.borrow_mut().push(column);
            true
        }
    });

    let renderer = |scene: &Node| scene.children[0].list_row_renderer().unwrap();
    for (window, expected) in [([false, true], 1), ([true, false], 0)] {
        let columns = TableColumnWindow::new(window);
        let mut previous: Option<[Node; 2]> = None;
        for frame in 0..3 {
            let left = renderer(&interpreted_scene).render_in_columns(0..2, &columns);
            let right = renderer(&generated_scene).render_in_columns(0..2, &columns);
            assert_eq!(left.len(), 2);
            assert_eq!(right.len(), 2);
            for (left, right) in left.iter().zip(&right) {
                assert_same_scene(left, right);
                assert_eq!(left.children.len(), 1);
                assert!(left.children[0].boolean("editable", false));
            }
            let cells = [left[0].children[0].clone(), right[0].children[0].clone()];
            if frame == 2 {
                for (current, previous) in cells.iter().zip(previous.as_ref().unwrap()) {
                    assert!(current.shares_storage_with(previous));
                }
            }
            previous = Some(cells);
            for calls in [generated_calls.take(), interpreted_calls.take()] {
                if frame == 0 {
                    assert_eq!(calls, [expected]);
                } else {
                    // A clean editor binding can return its value without
                    // invoking the callback again on a repeated projection.
                    assert!(calls.iter().all(|&column| column == expected));
                }
            }
        }
    }
    let columns = TableColumnWindow::new([true, false]);
    let interpreted_renderer = renderer(&interpreted_scene);
    let generated_renderer = renderer(&generated_scene);
    let before = [
        interpreted_renderer.render_in_columns(0..2, &columns),
        generated_renderer.render_in_columns(0..2, &columns),
    ];
    let interpreted_model = interpreted.record_model("rows").unwrap();
    let row = interpreted_model
        .model()
        .row(0)
        .unwrap()
        .with_field(&["name".into()], "Updated".to_owned().into())
        .unwrap();
    assert!(interpreted_model.model().set_row(0, row));
    let generated_model = generated.model_rows();
    let mut row = generated_model.row(0).unwrap();
    row.name = "Updated".into();
    assert!(generated_model.set_row(0, row));
    for (previous, renderer) in before
        .iter()
        .zip([&interpreted_renderer, &generated_renderer])
    {
        let after = renderer.render_in_columns(0..2, &columns);
        assert_eq!(after[0].children[0].text("text"), Some("Updated"));
        assert!(after[1].children[0].shares_storage_with(&previous[1].children[0]));
    }

    interpreted
        .on("editable-column", Rc::new(|_| Ok(Some(false.into()))))
        .unwrap();
    generated.on_editable_column(|_| false);
    let left = renderer(&interpreted_scene).render_in_columns(0..2, &columns);
    let right = renderer(&generated_scene).render_in_columns(0..2, &columns);
    assert_eq!(left.len(), 2);
    assert_eq!(right.len(), 2);
    for (left, right) in left.iter().zip(&right) {
        assert_same_scene(left, right);
        assert_eq!(left.children[0].cell_view().editor, None);
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn standard_table_discards_rows_if_column_editor_replaces_or_reorders_the_model() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for replace in [false, true] {
        let interpreted = program.create("TableColumnEditorParity").unwrap();
        let mut generated = expressions_ui::TableColumnEditorParity::new();
        let scenes = [interpreted.render_shared(), generated.render_shared()];
        let left = interpreted.record_model("rows").unwrap().model().clone();
        let right = generated.model_rows();
        let calls = Rc::new(RefCell::new(Vec::new()));
        interpreted
            .on("editable-column", {
                let owner = interpreted.as_weak();
                let model = left.clone();
                let calls = calls.clone();
                Rc::new(move |args| {
                    let [Value::Int(column)] = args else {
                        unreachable!()
                    };
                    calls.borrow_mut().push(*column);
                    if *column == 0 {
                        if replace {
                            let rows =
                                RecordList::new("TableMoveOrderRow", vec![model.row(1).unwrap()]);
                            owner
                                .upgrade()
                                .unwrap()
                                .set("rows", Value::RecordList(rows))
                                .unwrap();
                        } else {
                            assert!(model.sort_by(|left, right| {
                                let [Some(Value::String(left)), Some(Value::String(right))] =
                                    [left.field("name"), right.field("name")]
                                else {
                                    unreachable!()
                                };
                                right.cmp(left)
                            }));
                        }
                    }
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        generated.on_editable_column({
            let owner = generated.as_weak();
            let model = right.clone();
            let calls = calls.clone();
            move |column| {
                calls.borrow_mut().push(column);
                if column == 0 {
                    if replace {
                        owner
                            .upgrade()
                            .unwrap()
                            .bind_model_rows(VecModel::from(vec![model.row(1).unwrap()]));
                    } else {
                        assert!(model.sort_by(|left, right| right.name.cmp(&left.name)));
                    }
                }
                true
            }
        });
        for scene in scenes {
            assert!(
                scene.list_rows_at(&[0], 0..2).is_empty(),
                "replace={replace}"
            );
            assert_eq!(calls.take(), [0]);
        }
        interpreted
            .on("editable-column", Rc::new(|_| Ok(Some(true.into()))))
            .unwrap();
        generated.on_editable_column(|_| true);
        for ui in [&interpreted as &dyn Component, &generated] {
            let rows = ui.list_rows(&[0], 0..2);
            assert_eq!(rows.len(), if replace { 1 } else { 2 });
            assert_eq!(rows[0].children[0].text("text"), Some("two"));
            assert!(rows[0].children[0].boolean("editable", false));
        }
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn mirrored_table_retains_column_identity_through_scroll_resize_move_and_edit() {
    use crate::ui_driver::UiDriver;
    use std::time::Instant;
    use xrack_layout::{EditAction, EditSource, Interaction, NavigationKey, Point, Size};
    use xrack_runtime::{ControlAction, Orientation, RowSelection, TableSelectionAction};

    fn exercise<C: Component>(mut ui: C, units: impl Fn(&C) -> i64, rtl: bool) {
        if !rtl {
            assert!(ui.dispatch("flip", "clicked"));
        }
        let path = [2, 0];
        let size = Size::new(520.0, 300.0);
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(&ui, &input, size);
        let item = frame.at_path(&path).unwrap();
        let table = item.table.as_ref().unwrap();
        assert_eq!(table.row_header.x > table.body.x, rtl);
        assert_eq!(table.columns[0].x > table.columns[1].x, rtl);
        assert!(table.is_frozen(0));
        let frozen = table.columns[0];
        let scrollable = table.columns[1];
        let first_thumb = item
            .scroll_bars(scene.at_path(&path).unwrap())
            .find(|bar| bar.orientation == Orientation::Horizontal)
            .unwrap()
            .thumb;
        let x = table.body.x + table.body.width * 0.5;
        input.pointer_move(
            &scene,
            &frame,
            Point {
                x,
                y: table.body.y + 12.0,
            },
        );
        let forward = if rtl { -1.0 } else { 1.0 };
        assert!(input.scroll_x(&frame, 40.0 * forward));
        let (scene, frame) = prepare_list(&ui, &input, size);
        let item = frame.at_path(&path).unwrap();
        let table = item.table.as_ref().unwrap();
        assert_eq!(table.horizontal.offset, 40.0);
        assert_eq!(table.columns[0], frozen);
        assert_eq!(table.columns[1].x, scrollable.x - 40.0 * forward);
        let thumb = item
            .scroll_bars(scene.at_path(&path).unwrap())
            .find(|bar| bar.orientation == Orientation::Horizontal)
            .unwrap()
            .thumb;
        assert_eq!(thumb.x > first_thumb.x, !rtl);

        let edge = if rtl {
            frozen.x + 2.0
        } else {
            frozen.x + frozen.width - 2.0
        };
        let grip = Point {
            x: edge,
            y: table.header.y + 12.0,
        };
        input.pointer_move(&scene, &frame, grip);
        assert!(input.table_resize_cursor());
        input.pointer_press_in_scene(&scene, &frame);
        input.pointer_move(
            &scene,
            &frame,
            Point {
                x: grip.x + 20.0 * forward,
                ..grip
            },
        );
        let resize = input.table_resize_drag(&scene, &frame).unwrap();
        assert_eq!(
            resize.action,
            ControlAction::ResizeColumn {
                column: 0,
                width: 148
            }
        );
        assert!(ui.control_at(&scene, &resize.path, resize.action));
        assert!(input.finish_table_resize());
        assert!(input.accessibility_scroll_to(&frame, &path, Orientation::Horizontal, 0.0));

        let (scene, frame) = prepare_list(&ui, &input, size);
        let table = frame.at_path(&path).unwrap().table.as_ref().unwrap();
        let [_, units_column, available, _] = <[_; 4]>::try_from(table.columns.as_slice()).unwrap();
        let origin = Point {
            x: units_column.x + units_column.width * 0.5,
            y: units_column.y + 14.0,
        };
        input.pointer_move(&scene, &frame, origin);
        input.pointer_press_in_scene(&scene, &frame);
        let x = if rtl {
            available.x + 6.0
        } else {
            available.x + available.width - 6.0
        };
        input.pointer_move(&scene, &frame, Point { x, ..origin });
        assert!(input.table_column_move_drag(&frame, Instant::now()));
        let action = input.finish_table_column_move(&scene, &frame).unwrap();
        assert_eq!(action.action, ControlAction::MoveColumn { from: 1, to: 2 });
        assert!(ui.control_at(&scene, &action.path, action.action));

        let (scene, frame) = prepare_list(&ui, &input, size);
        let table = frame.at_path(&path).unwrap().table.as_ref().unwrap();
        assert_eq!(table.visual_columns().collect::<Vec<_>>(), [0, 2, 1, 3]);
        let at_available = ControlAction::TableSelection(TableSelectionAction::Cell {
            row: 0,
            column: 2,
            operation: RowSelection::Replace,
        });
        assert!(ui.control_at(&scene, &path, at_available));
        let (scene, frame) = prepare_list(&ui, &input, size);
        let target = input.accessibility_target(&scene, &frame, &path).unwrap();
        input.accessibility_focus(target);
        let forward = if rtl {
            NavigationKey::Left
        } else {
            NavigationKey::Right
        };
        let action = input
            .list_key_with_selection(&scene, &frame, forward, RowSelection::Replace)
            .unwrap();
        assert_eq!(
            action.action,
            ControlAction::TableSelection(TableSelectionAction::Cell {
                row: 0,
                column: 1,
                operation: RowSelection::Replace,
            })
        );
        assert!(ui.control_at(&scene, &action.path, action.action));

        let (scene, frame) = prepare_list(&ui, &input, size);
        assert!(input.begin_table_edit(&scene, &frame));
        assert_eq!(input.focused.as_ref().unwrap().path.last(), Some(&1));
        let now = Instant::now();
        input.edit_text(
            &mut ui,
            &scene,
            EditAction::SelectAll,
            EditSource::Atomic,
            now,
        );
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::Insert("37"),
            EditSource::Atomic,
            now
        ));
        assert!(input.commit_table_edit(&mut ui, &scene));
        assert_eq!(units(&ui), 37);

        let mut driver = UiDriver::new(ui, FixedText, size);
        driver.click("reveal");
        let (_, frame) = prepare_list(driver.component(), driver.input(), size);
        let table = frame.at_path(&path).unwrap().table.as_ref().unwrap();
        let last = table.columns[3];
        assert_eq!(table.column_clip(3, table.header).intersect(last), last);
    }

    for rtl in [true, false] {
        exercise(
            table_ui::DirectionalTableDemo::new(),
            |ui| ui.model_inventory().row(0).unwrap().units,
            rtl,
        );
        exercise(
            interpret_table_fixture("DirectionalTableDemo"),
            |ui| {
                let Value::RecordList(rows) = ui.get("inventory").unwrap() else {
                    panic!("inventory list");
                };
                let row = rows.model().row(0).unwrap();
                let Some(Value::Int(units)) = row.field("units") else {
                    panic!("inventory count");
                };
                assert_eq!(ui.take_error(), None);
                *units
            },
            rtl,
        );
    }
}

#[test]
fn prepared_virtual_table_matches_fresh_layout_while_editing_in_both_backends() {
    use records_ui::{PreparedTableDemo, StockRow};
    use xrack_layout::{
        FrameCache, FramePreparation, Interaction, LabelLayout, Point, Size,
        prepare_scene_with_input,
    };
    use xrack_runtime::{Color, Length, RecordList, RecordValue, VecModel};

    fn exercise<C: Component>(ui: C, mut update: impl FnMut(&mut C, usize)) {
        use xrack_layout::TextMeasurer;

        let viewport = Size::new(420.0, 260.0);
        let mut driver = ui_driver::UiDriver::headless(ui, viewport);
        assert!(driver.scroll("stock", Point { x: 0.0, y: 1280.0 }));
        let row = driver
            .node("stock")
            .children
            .iter()
            .find(|row| row.at_path(&[0, 0]).and_then(|cell| cell.text("text")) == Some("Row 20"))
            .and_then(|row| row.row_key)
            .expect("row 20 should be in the scrolled viewport");
        let cell = driver.find_table_cell_path("stock", row, 0).unwrap();
        driver.click_at_path(&cell);
        assert!(driver.begin_table_edit());
        let draft = "Edited while scrolled";
        driver.fill_focused(draft);
        let table_path = [0, 0];
        let mut cache = FrameCache::default();
        let mut previous_generation = 0;
        let mut initial_lines = 0;
        for step in 0..4 {
            if step > 0 {
                driver.update(|ui| update(ui, step));
            }
            let ui = driver.component();
            let input = driver.input();
            let focus = input.focused.as_ref().unwrap();
            assert_eq!(focus.row_key, Some(row));
            assert!(input.table_cell_editing(&focus.path));
            let base = ui.render_shared();
            let prepared = cache.prepare(base.clone(), viewport, input, |base| {
                prepare_scene_with_input(ui, base, viewport, &mut ui_driver::FixedText, input)
            });
            assert!(!prepared.uses_base_scene());
            assert_eq!(
                prepared.preparation(),
                if step == 1 {
                    FramePreparation::Reused
                } else {
                    FramePreparation::LaidOut
                },
                "prepared table step {step}"
            );
            assert!(prepared.generation() > previous_generation);
            previous_generation = prepared.generation();
            let (scene, layout) = prepared.parts();
            let (fresh_scene, fresh_layout) = prepare_scene_with_input(
                ui,
                base.clone(),
                viewport,
                &mut ui_driver::FixedText,
                input,
            );
            assert_eq!(layout.as_ref(), &fresh_layout);
            assert_eq!(driver.prepared_frame().layout().as_ref(), &fresh_layout);
            let edited = prepared.item_at(&focus.path).unwrap();
            assert_eq!(input.editor_value(edited.node), draft);
            let root = prepared.item_at(&[]).unwrap();
            assert!(std::ptr::eq(root.node, scene.as_ref()));
            assert!(std::ptr::eq(root.layout, layout.as_ref()));

            let table = prepared.item_at(&table_path).unwrap();
            let listed = table.node.list_view().metrics.unwrap();
            assert!(listed.first_row > 0, "verify a materialized scrolled range");
            assert!(table.node.children.len() < listed.row_count);
            assert!(table.child_at(listed.row_count - 1).is_none());
            assert!(
                prepared
                    .item_at(&[table_path[0], table_path[1], listed.row_count - 1])
                    .is_none()
            );

            let cell = edited.layout;
            let center = cell.map_to_window(Point {
                x: cell.bounds.x + cell.bounds.width * 0.5,
                y: cell.bounds.y + cell.bounds.height * 0.5,
            });
            let hit = |scene: &Node, layout: &xrack_layout::LayoutNode| {
                let mut input = Interaction::default();
                input.pointer_move(scene, layout, center);
                input.hovered
            };
            let actual_hit = hit(scene, layout);
            assert_eq!(
                actual_hit.as_ref().map(|target| target.path.as_slice()),
                Some(focus.path.as_slice()),
                "the edited cell remains hittable",
            );
            assert_eq!(actual_hit, hit(&fresh_scene, &fresh_layout));

            let mut note_path = focus.path.clone();
            *note_path.last_mut().unwrap() = 1;
            let note_item = prepared.item_at(&note_path).unwrap();
            let note = note_item.node;
            let note_width = note_item.layout.bounds.width;
            let mut text = ui_driver::FixedText;
            let lines = LabelLayout::new(note, Size::new(note_width, f32::INFINITY), |line| {
                text.measure_node(note, line, f32::MAX).width
            })
            .lines
            .len();
            if step == 0 {
                initial_lines = lines;
            } else if step == 3 {
                assert!(lines > initial_lines, "column resize must wrap the notes");
            }

            let reused = cache.prepare(base, viewport, input, |_| {
                panic!("the same virtual frame should keep its materialized rows")
            });
            assert_eq!(reused.preparation(), FramePreparation::Reused);
            assert_eq!(reused.generation(), prepared.generation());
            assert!(std::rc::Rc::ptr_eq(reused.parts().0, scene));
            assert!(std::rc::Rc::ptr_eq(reused.parts().1, layout));
        }
        assert_eq!(
            driver.finish_table_edit(),
            ui_driver::TableEditCommit::Changed
        );
        let cell = driver.find_table_cell_path("stock", row, 0).unwrap();
        assert_eq!(
            driver.scene().at_path(&cell).unwrap().text("text"),
            Some(draft)
        );
    }

    let source = include_str!("../../../../examples/table/records.xr");
    let module = xrack_compiler::prepare_preview(source, "records.xr", Default::default()).unwrap();
    let interpreted = Program::from_module(&module.module)
        .unwrap()
        .create("PreparedTableDemo")
        .unwrap();
    let mut aot = PreparedTableDemo::new();
    let rows: Vec<_> = (0..96)
        .map(|index| StockRow {
            name: format!("Row {index}"),
            owner: "A long note with several words that wrap in a narrow column".to_owned(),
            units: index,
            available: true,
            load: 0.0,
        })
        .collect();
    let record = |row: &StockRow| {
        RecordValue::new(
            "StockRow",
            [
                ("name".into(), row.name.clone().into()),
                ("owner".into(), row.owner.clone().into()),
                ("units".into(), row.units.into()),
                ("available".into(), row.available.into()),
                ("load".into(), row.load.into()),
            ]
            .into_iter()
            .collect(),
        )
    };
    interpreted
        .set(
            "records",
            Value::RecordList(RecordList::new(
                "StockRow",
                rows.iter().map(record).collect(),
            )),
        )
        .unwrap();
    aot.bind_model_records(VecModel::from(rows));

    exercise(interpreted, |ui, step| match step {
        1 => ui.set("panel-color", Color(0x26374aff).into()).unwrap(),
        2 => ui.set("panel-angle", 13.0.into()).unwrap(),
        3 => ui.set("note-width", Length(104.0).into()).unwrap(),
        _ => unreachable!(),
    });
    exercise(aot, |ui, step| match step {
        1 => ui.set_panel_color(Color(0x26374aff)),
        2 => ui.set_panel_angle(13.0),
        3 => ui.set_note_width(Length(104.0)),
        _ => unreachable!(),
    });
}
