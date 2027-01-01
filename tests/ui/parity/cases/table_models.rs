use crate::*;

#[test]
fn standard_table_formats_and_sorts_nested_float_fields_in_both_backends() {
    use expressions_ui::LiveRecordValidationParity;
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("LiveRecordValidationParity")
        .unwrap();
    let mut generated = LiveRecordValidationParity::new();
    interpreted.set("mode", 1_i64.into()).unwrap();
    generated.set_mode(1);
    let interpreted_rows = interpreted.record_model("rows").unwrap();
    let generated_rows = generated.model_rows();
    for (index, score) in [0.0, -0.0].into_iter().enumerate() {
        let row = interpreted_rows
            .model()
            .row(index)
            .unwrap()
            .with_field(&["picture".into(), "score".into()], Value::Float(score))
            .unwrap();
        assert!(interpreted_rows.model().set_row(index, row));
        let mut row = generated_rows.row(index).unwrap();
        row.picture.score = score;
        assert!(generated_rows.set_row(index, row));
    }

    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        for expected in [["-0", "0"], ["0", "-0"]] {
            let scene = ui.render_shared();
            assert!(ui.control_at(&scene, &[1], ControlAction::SortColumn(0)));
            let rows = ui.list_rows(&[1], 0..2);
            let text: Vec<_> = rows
                .iter()
                .map(|row| row.child_at(0).unwrap().text("text").unwrap())
                .collect();
            assert_eq!(text, expected);
        }
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn keyed_tables_restore_rows_and_navigate_across_sorted_and_filtered_projections() {
    use table_ui::KeyedTableDemo;
    use xrack_layout::Size;
    use xrack_runtime::{Length, SelectionTarget};

    fn exercise<C: Component>(
        component: C,
        command: impl Fn(&mut C, &str, i64),
        keys: impl Fn(&C) -> [Vec<i64>; 2],
        state: impl Fn(&C) -> (i64, i64, i64),
        offset: impl Fn(&C) -> Length,
        filter: impl FnOnce(&mut C),
        mode: impl Fn(&mut C, SelectionTarget),
        single: impl FnOnce(&mut C),
    ) {
        let mut ui = ui_driver::UiDriver::new(component, FixedText, Size::new(720.0, 320.0));
        let expect_keys = |ui: &ui_driver::UiDriver<C, FixedText>, left: &[i64], right: &[i64]| {
            assert_eq!(keys(ui.component()), [left.to_vec(), right.to_vec()]);
        };
        assert_eq!(state(ui.component()), (1, -1, 0));
        ui.click("scroll-key");
        let scrolled = offset(ui.component());
        assert!(
            scrolled.0 < 0.0,
            "scroll by key left offset at {scrolled:?}"
        );
        assert_eq!(state(ui.component()), (1, -1, 0));
        ui.click("choose-keys");
        expect_keys(&ui, &[20, 30], &[]);
        ui.click("transfer-keys");
        expect_keys(&ui, &[20, 30], &[20, 30]);
        assert_eq!(state(ui.component()), (1, -1, 2));
        assert_eq!(offset(ui.component()), scrolled);

        ui.click("sort-keys");
        assert_eq!(state(ui.component()), (2, -1, 2));
        ui.click("scroll-key");
        assert_eq!(offset(ui.component()), Length(0.0));
        ui.update(filter);
        assert_eq!(state(ui.component()), (-1, -1, 2));
        ui.update(|ui| command(ui, "select-target", 20));
        expect_keys(&ui, &[20, 30], &[20, 30]);
        assert_eq!(state(ui.component()), (-1, -1, 2));
        ui.update(|ui| command(ui, "select-target", 30));
        expect_keys(&ui, &[20, 30], &[30]);
        assert_eq!(state(ui.component()), (-1, 0, 1));
        ui.click("restore-keys");
        expect_keys(&ui, &[20, 30], &[20, 30]);
        assert_eq!(state(ui.component()), (-1, 0, 2));

        for (target, mark) in [
            (SelectionTarget::Cells, "mark-cell"),
            (SelectionTarget::Columns, "mark-column"),
        ] {
            ui.update(|ui| mode(ui, target));
            ui.update(|ui| command(ui, mark, -1));
            expect_keys(&ui, &[20, 30], &[]);
            assert_eq!(state(ui.component()), (-1, 0, 1));
            ui.click("restore-keys");
            assert_eq!(state(ui.component()), (-1, 0, 1));
            expect_keys(&ui, &[20, 30], &[]);
        }

        ui.update(|ui| mode(ui, SelectionTarget::Rows));
        ui.update(single);
        ui.update(|ui| command(ui, "select-target", 30));
        expect_keys(&ui, &[20, 30], &[30]);
        ui.click("clear-keys");
        expect_keys(&ui, &[], &[]);
        assert_eq!(state(ui.component()), (-1, 0, 0));
    }

    exercise(
        KeyedTableDemo::new(),
        |ui, name, key| match name {
            "select-target" => ui.invoke_select_target(key),
            "mark-cell" => ui.invoke_mark_cell(),
            "mark-column" => ui.invoke_mark_column(),
            _ => panic!("unknown test command {name}"),
        },
        |ui| [ui.get_source_keys(), ui.get_target_keys()],
        |ui| (ui.get_found_row(), ui.get_current(), ui.get_target_count()),
        KeyedTableDemo::get_target_offset,
        |ui| ui.set_query("Implementation".into()),
        |ui, mode| ui.set_mode(mode),
        |ui| ui.set_multiple(false),
    );

    let int = |ui: &Instance, name| match ui.get(name).unwrap() {
        Value::Int(value) => value,
        other => panic!("expected int {name}, got {other:?}"),
    };
    exercise(
        interpret_table_fixture("KeyedTableDemo"),
        |ui, name, key| {
            let args = if name == "select-target" {
                vec![key.into()]
            } else {
                vec![]
            };
            ui.invoke(name, &args).unwrap();
        },
        |ui| {
            ["source-keys", "target-keys"].map(|name| match ui.get(name).unwrap() {
                Value::IntList(keys) => keys,
                other => panic!("expected [int] {name}, got {other:?}"),
            })
        },
        |ui| {
            (
                int(ui, "found-row"),
                int(ui, "current"),
                int(ui, "target-count"),
            )
        },
        |ui| match ui.get("target-offset").unwrap() {
            Value::Length(length) => length,
            other => panic!("expected a length, got {other:?}"),
        },
        |ui| {
            ui.set("query", Value::String("Implementation".into()))
                .unwrap()
        },
        |ui, mode| ui.set("mode", Value::SelectionTarget(mode)).unwrap(),
        |ui| ui.set("multiple", Value::Bool(false)).unwrap(),
    );
}

#[test]
fn shared_records_keep_independent_table_sorting_and_source_order() {
    use table_ui::TableSortViewsDemo;
    use xrack_layout::{Interaction, Size};

    let mut interpreted = interpret_table_fixture("TableSortViewsDemo");
    let mut generated = TableSortViewsDemo::new();
    let Value::RecordList(records) = interpreted.get("inventory").unwrap() else {
        panic!("expected an inventory model");
    };
    let expected_model = generated.model_inventory();
    let size = Size::new(680.0, 370.0);
    let input = Interaction::default();
    interpreted.set("left-current", Value::Int(0)).unwrap();
    generated.set_left_current(0);
    interpreted.invoke("initialize", &[]).unwrap();
    generated.invoke_initialize();
    assert_eq!(interpreted.get("left-current"), Ok(Value::Int(3)));
    assert_eq!(
        interpreted.get("left-current"),
        Ok(Value::Int(generated.get_left_current()))
    );
    let quantity = [0, 1, 0, 1];
    let name = [0, 1, 1, 1];
    let labels = |scene: &Node, path: &[usize]| {
        scene
            .at_path(path)
            .unwrap()
            .children
            .iter()
            .map(|row| {
                row.at_path(&[0, 0])
                    .unwrap()
                    .text("text")
                    .unwrap()
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert_eq!(
        labels(&actual, &quantity),
        ["Beta", "Alpha", "Gamma", "Zulu"]
    );
    assert_eq!(labels(&actual, &quantity), labels(&expected, &quantity));
    assert_eq!(labels(&actual, &name), labels(&expected, &name));
    let name_stamp = actual.at_path(&name).unwrap().model_stamp();

    let record = records
        .model()
        .row(1)
        .unwrap()
        .with_field(&["units".into()], Value::Int(40))
        .unwrap();
    assert!(records.model().set_row(1, record));
    let mut record = expected_model.row(1).unwrap();
    record.units = 40;
    assert!(expected_model.set_row(1, record));
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert_eq!(
        labels(&actual, &quantity),
        ["Beta", "Gamma", "Zulu", "Alpha"]
    );
    assert_eq!(labels(&actual, &quantity), labels(&expected, &quantity));
    assert_eq!(actual.at_path(&name).unwrap().model_stamp(), name_stamp);
    assert_eq!(labels(&actual, &name), labels(&expected, &name));

    assert!(interpreted.dispatch("clear-quantity-sort", "clicked"));
    assert!(generated.dispatch("clear-quantity-sort", "clicked"));
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert_eq!(
        labels(&actual, &quantity),
        ["Zulu", "Alpha", "Beta", "Gamma"]
    );
    assert_eq!(labels(&actual, &quantity), labels(&expected, &quantity));
    assert_eq!(labels(&actual, &name), ["Alpha", "Beta", "Gamma", "Zulu"]);
    assert_eq!(
        interpreted.get("left-current"),
        Ok(Value::Int(generated.get_left_current()))
    );
}

#[test]
fn projected_cell_commits_check_the_model_before_and_after_column_permission() {
    use expressions_ui::ProjectedPasteParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ProjectedPasteParity")
        .unwrap();
    let mut generated = ProjectedPasteParity::new();
    let read_rows = |ui: &Instance| {
        let Value::RecordList(rows) = ui.get("rows").unwrap() else {
            panic!("expected rows");
        };
        rows
    };
    let input = Interaction::default();
    let size = Size::new(430.0, 280.0);
    let path = [0, 0, 0, 1];
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert_eq!(actual.at_path(&path).unwrap().text("text"), Some("two"));

    let actual_calls = Rc::new(Cell::new(0));
    let expected_calls = Rc::new(Cell::new(0));
    interpreted
        .on("allow-second", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_allow_second({
        let calls = expected_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            true
        }
    });
    interpreted
        .set(
            "rows",
            Value::RecordList(RecordList::new(
                "ProjectedPasteRow",
                read_rows(&interpreted).model().snapshot(),
            )),
        )
        .unwrap();
    generated.bind_model_rows(VecModel::from(generated.get_rows()));
    assert!(!interpreted.commit_table_cell(&actual, &path, "two", "stale".into()));
    assert!(!generated.commit_table_cell(&expected, &path, "two", "stale".into()));
    let stale_checks = (actual_calls.get(), expected_calls.get());

    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    let previous = read_rows(&interpreted);
    let compiled_previous = generated.model_rows();
    interpreted
        .on("allow-second", {
            let replacement = RecordList::new("ProjectedPasteRow", previous.model().snapshot());
            let owner = Cell::new(Some(interpreted.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner
                        .set("rows", Value::RecordList(replacement.clone()))
                        .unwrap();
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_allow_second({
        let replacement = VecModel::from(compiled_previous.snapshot());
        let owner = generated.as_weak();
        move || {
            owner
                .upgrade()
                .unwrap()
                .bind_model_rows(replacement.clone());
            true
        }
    });
    assert_eq!(
        (
            stale_checks,
            [
                interpreted.commit_table_cell(&actual, &path, "two", "detached edit".into()),
                generated.commit_table_cell(&expected, &path, "two", "detached edit".into()),
            ]
        ),
        ((0, 0), [false, false])
    );
    assert_eq!(
        previous.model().row(0).unwrap().field("second"),
        Some(&Value::String("two".into()))
    );
    assert_eq!(compiled_previous.row(0).unwrap().second, "two");
    assert_eq!(
        read_rows(&interpreted)
            .model()
            .row(0)
            .unwrap()
            .field("second"),
        Some(&Value::String("two".into()))
    );
    assert_eq!(generated.model_rows().row(0).unwrap().second, "two");
    assert!(!interpreted.replay_table_edit_at(&interpreted.render_shared(), &[0], false));
    assert!(!generated.replay_table_edit_at(&generated.render_shared(), &[0], false));

    interpreted
        .on("allow-second", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    generated.on_allow_second(|| true);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert!(interpreted.commit_table_cell(&actual, &path, "two", "applied".into()));
    assert!(generated.commit_table_cell(&expected, &path, "two", "applied".into()));
    assert_eq!(
        read_rows(&interpreted)
            .model()
            .row(0)
            .unwrap()
            .field("second"),
        Some(&Value::String("applied".into()))
    );
    assert_eq!(generated.model_rows().row(0).unwrap().second, "applied");
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn projected_cell_commit_rechecks_table_enabled_after_column_callback() {
    use expressions_ui::ProjectedPasteParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ProjectedPasteParity")
        .unwrap();
    let mut generated = ProjectedPasteParity::new();
    let input = Interaction::default();
    let size = Size::new(430.0, 280.0);
    let path = [0, 0, 0, 1];
    let (actual_scene, _) = prepare_list(&actual, &input, size);
    let (generated_scene, _) = prepare_list(&generated, &input, size);
    let actual_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    actual
        .on("allow-second", {
            let calls = actual_calls.clone();
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                if let Some(owner) = owner.take() {
                    owner.set("table-enabled", false.into()).unwrap();
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_allow_second({
        let calls = generated_calls.clone();
        let owner = generated.as_weak();
        move || {
            calls.set(calls.get() + 1);
            owner.upgrade().unwrap().set_table_enabled(false);
            true
        }
    });

    actual.set("table-enabled", false.into()).unwrap();
    generated.set_table_enabled(false);
    assert!(!actual.commit_table_cell(&actual_scene, &path, "two", "disabled".into()));
    assert!(!generated.commit_table_cell(&generated_scene, &path, "two", "disabled".into()));
    assert_eq!((actual_calls.get(), generated_calls.get()), (0, 0));

    actual.set("table-enabled", true.into()).unwrap();
    generated.set_table_enabled(true);
    assert!(!actual.commit_table_cell(&actual_scene, &path, "two", "disabled during edit".into()));
    assert!(!generated.commit_table_cell(
        &generated_scene,
        &path,
        "two",
        "disabled during edit".into()
    ));
    assert_eq!((actual_calls.get(), generated_calls.get()), (1, 1));
    assert_eq!(actual.get("table-enabled"), Ok(false.into()));
    assert!(!generated.get_table_enabled());
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    assert_eq!(
        rows.model().row(0).unwrap().field("second"),
        Some(&Value::String("two".into()))
    );
    assert_eq!(generated.model_rows().row(0).unwrap().second, "two");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_projections_evaluate_each_state_selector_once_per_sampled_row() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::TableEditPosition;

    let actual = interpret_stateful_paste_fixture();
    let mut generated = expressions_ui::StatefulPasteParity::new();
    let counts = || std::array::from_fn::<_, 3, _>(|_| Rc::new(Cell::new(0)));
    let actual_calls = counts();
    let generated_calls = counts();
    for (name, calls) in ["hide-table", "hide-row", "hide-proxy"]
        .into_iter()
        .zip(&actual_calls)
    {
        let calls = calls.clone();
        actual
            .on(
                name,
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    Ok(Some(false.into()))
                }),
            )
            .unwrap();
    }
    generated.on_hide_table({
        let calls = generated_calls[0].clone();
        move || {
            calls.set(calls.get() + 1);
            false
        }
    });
    let counter = |calls: Rc<Cell<usize>>| {
        move |_: String| {
            calls.set(calls.get() + 1);
            false
        }
    };
    generated.on_hide_row(counter(generated_calls[1].clone()));
    generated.on_hide_proxy(counter(generated_calls[2].clone()));
    let assert_counts = |expected| {
        assert_eq!(
            generated_calls.each_ref().map(|calls| calls.get()),
            expected,
            "generated"
        );
        assert_eq!(
            actual_calls.each_ref().map(|calls| calls.get()),
            expected,
            "interpreted"
        );
    };

    let actual_scene = actual.render_shared();
    let generated_scene = generated.render_shared();
    assert_counts([1, 0, 0]);
    for (ui, scene) in [
        (&actual as &dyn Component, &actual_scene),
        (&generated as &dyn Component, &generated_scene),
    ] {
        let paste = ui.prepare_table_paste(scene, &[0], 0, vec![0, 2]).unwrap();
        assert!(paste("A\talpha\nB\tbeta"));
    }
    assert_counts([1, 2, 2]);

    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    let origin = |key| TableEditPosition {
        row: 0,
        column: 0,
        key,
    };
    let actual_next = actual
        .next_table_edit_cell(
            &actual_scene,
            &[0],
            origin(rows.model().row_key(0).unwrap()),
            &[0, 1],
            false,
        )
        .unwrap();
    let generated_next = generated
        .next_table_edit_cell(
            &generated_scene,
            &[0],
            origin(generated.model_rows().row_key(0).unwrap()),
            &[0, 1],
            false,
        )
        .unwrap();
    assert_eq!((actual_next.row, actual_next.column), (0, 1));
    assert_eq!((generated_next.row, generated_next.column), (0, 1));
    assert_counts([1, 3, 2]);

    assert_eq!(
        actual.copy_table_at(&actual_scene, &[0], &[0, 1]),
        Some("A\talpha".into())
    );
    assert_eq!(
        generated.copy_table_at(&generated_scene, &[0], &[0, 1]),
        Some("A\talpha".into())
    );
    assert_counts([1, 4, 2]);

    actual
        .on("hide-row", {
            let calls = actual_calls[1].clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_hide_row({
        let calls = generated_calls[1].clone();
        move |_| {
            calls.set(calls.get() + 1);
            true
        }
    });
    for ui in [&actual as &dyn Component, &generated] {
        let paste = ui
            .prepare_table_paste(&ui.render_shared(), &[0], 0, vec![2])
            .unwrap();
        assert!(!paste("hidden"));
    }
    assert_counts([1, 5, 2]);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn projected_table_tab_navigation_reads_live_column_permission() {
    use std::rc::Rc;
    use xrack_runtime::TableEditPosition;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ProjectedPasteParity")
        .unwrap();
    let mut generated = expressions_ui::ProjectedPasteParity::new();
    let actual = interpreted.render_shared();
    let expected = generated.render_shared();
    let Value::RecordList(rows) = interpreted.get("rows").unwrap() else {
        panic!("expected rows");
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

    for allow in [false, true] {
        interpreted
            .on("allow-second", Rc::new(move |_| Ok(Some(allow.into()))))
            .unwrap();
        generated.on_allow_second(move || allow);
        let actual_next = search(&interpreted, &actual, rows.model().row_key(0).unwrap());
        let compiled_next = search(
            &generated,
            &expected,
            generated.model_rows().row_key(0).unwrap(),
        );
        assert_eq!(
            actual_next.map(|target| (target.row, target.column)),
            allow.then_some((0, 1))
        );
        assert_eq!(
            compiled_next.map(|target| (target.row, target.column)),
            allow.then_some((0, 1))
        );
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn clipboard_named_input_and_table_projection_keep_their_own_bindings() {
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ClipboardBindingParity")
        .unwrap();
    let mut generated = expressions_ui::ClipboardBindingParity::new();
    assert_eq!(generated.get_observed(), 42);
    assert_eq!(interpreted.get("observed"), Ok(42_i64.into()));

    interpreted.set("source", 63_i64.into()).unwrap();
    generated.set_source(63);
    assert_eq!(interpreted.get("observed"), Ok(63_i64.into()));
    assert_eq!(generated.get_observed(), 63);
    let input = Interaction::default();
    let size = Size::new(400.0, 280.0);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert_same_scene(&actual, &expected);
    assert_eq!(
        actual.at_path(&[0, 0]).unwrap().text("text"),
        Some("stored 63")
    );
    let cell = [1, 0, 0, 0, 0];
    assert_eq!(
        actual.at_path(&cell).unwrap().text("text"),
        Some("stored 7")
    );
    let nested = [1, 0, 0, 1, 0, 0];
    assert_eq!(
        actual.at_path(&nested).unwrap().text("text"),
        Some("stored 63")
    );
    let table = &[1];
    for (ui, scene) in [
        (&interpreted as &dyn Component, &actual),
        (&generated, &expected),
    ] {
        assert_eq!(
            ui.copy_table_at(scene, table, &[0]).as_deref(),
            Some("copy projection")
        );
    }
    assert_eq!(interpreted.take_error(), None);

    let source = include_str!("../../../language/expressions.xr").replacen(
        "child := ClipboardNamedContent { clipboard-text <- root.source; }",
        "child := ClipboardNamedContent { clipboard-text: root.source; copy-value: 99; }",
        1,
    );
    let filename = "expressions.xr";
    let expected = "instance binds multiple inputs to the same property";
    let error = xrack_compiler::compile(&source, filename)
        .err()
        .expect("duplicate alias accepted");
    assert!(error.to_string().contains(expected), "{error}");
    let document = xrack_compiler::parse(&source).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, filename).unwrap();
    assert_eq!(
        xrack_interpreter::load_mlir(&raw)
            .err()
            .unwrap()
            .to_string(),
        error.to_string()
    );
}

#[test]
fn table_header_reorder_and_row_edge_scroll_preserve_the_same_records_in_both_modes() {
    use std::time::Instant;
    use table_ui::{InventoryRow, StandardTableDemo};
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::{ControlAction, Length, RecordList, RecordValue};

    let source = include_str!("../../../../examples/table/table.xr");
    let preview = xrack_compiler::prepare_preview(source, "table.xr", Default::default()).unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("StandardTableDemo")
        .unwrap();
    let mut expected = StandardTableDemo::new();
    let records: Vec<_> = (0..100)
        .map(|row| InventoryRow {
            name: format!("Record {row}"),
            ..Default::default()
        })
        .collect();
    let dynamic = records
        .iter()
        .map(|row| {
            RecordValue::new(
                "InventoryRow",
                [
                    ("name".into(), Value::String(row.name.clone())),
                    ("units".into(), Value::Int(row.units)),
                    ("available".into(), Value::Bool(row.available)),
                    ("refreshed".into(), Value::Time(row.refreshed)),
                ]
                .into(),
            )
        })
        .collect();
    actual
        .set(
            "inventory",
            Value::RecordList(RecordList::new("InventoryRow", dynamic)),
        )
        .unwrap();
    actual.set("current", Value::Int(0)).unwrap();
    actual.set("move-rows", Value::Bool(true)).unwrap();
    actual
        .set("row-header-size", Value::Length(Length(36.0)))
        .unwrap();
    expected.set_inventory(records);
    expected.set_current(0);
    expected.set_move_rows(true);
    expected.set_row_header_size(Length(36.0));

    fn exercise(ui: &mut impl Component) -> (usize, f32, usize) {
        let mut input = Interaction::default();
        let size = Size::new(620.0, 380.0);
        let path = [0, 1];
        let (mut scene, mut layout) = prepare_list(ui, &input, size);
        let table = layout.at_path(&path).unwrap().table.as_ref().unwrap();
        let header = |index: usize, fraction: f32| Point {
            x: table.columns[index].x + table.columns[index].width * fraction,
            y: table.header.y + table.header.height / 2.0,
        };
        input.pointer_move(&scene, &layout, header(0, 0.5));
        assert!(input.press_table_reorder(&scene, &layout));
        input.pointer_move(&scene, &layout, header(1, 0.85));
        assert!(input.table_column_move_drag(&layout, Instant::now()));
        let column = input.finish_table_column_move(&scene, &layout).unwrap();
        assert_eq!(column.action, ControlAction::MoveColumn { from: 0, to: 1 });
        assert!(ui.control_at(&scene, &column.path, column.action));
        (scene, layout) = prepare_list(ui, &input, size);

        let table = scene.at_path(&path).unwrap();
        let columns = table.table_view().header.as_ref().unwrap().columns.len();
        let first = table.children[0].row_key.unwrap();
        let visual = table
            .table_columns()
            .order
            .visual_index(columns, 0)
            .unwrap();
        assert_eq!(visual, 1);
        let item = layout.at_path(&path).unwrap();
        let gutter = item.table.as_ref().unwrap().row_header;
        let start = Point {
            x: gutter.x + 16.0,
            y: item.children[0].bounds.y + 16.0,
        };
        let edge = Point {
            y: gutter.y + gutter.height - 5.0,
            ..start
        };
        input.pointer_move(&scene, &layout, start);
        assert!(input.press_table_reorder(&scene, &layout));
        input.pointer_move(&scene, &layout, edge);
        assert!(input.table_row_move_drag(&layout, Instant::now()));
        for _ in 0..12 {
            let deadline = input.table_row_move_deadline(&scene, &layout).unwrap();
            assert!(input.advance_table_row_move(&scene, &layout, deadline));
            (scene, layout) = prepare_list(ui, &input, size);
            input.reconcile(&scene, &layout);
        }
        let offset = input.scroll_offsets()[&path[..]];
        assert!(offset > 0.0);
        let reorder = input.finish_table_row_move(&scene, &layout).unwrap();
        let ControlAction::MoveRow {
            from: 0, to, row, ..
        } = reorder.action
        else {
            panic!("expected a row move");
        };
        assert_eq!(row, first);
        assert!(ui.control_at(&scene, &reorder.path, reorder.action));
        let moved = ui.list_rows(&path, to..to + 1);
        assert_eq!(moved[0].row_key, Some(first));
        (visual, offset, to)
    }

    assert_eq!(exercise(&mut actual), exercise(&mut expected));
    assert_eq!(
        actual.get("moved-row-to"),
        Ok(Value::Int(expected.get_moved_row_to()))
    );
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());
}

#[test]
fn table_row_move_checks_sort_and_indices_before_reading_the_model() {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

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
    actual.invoke("sort", &[]).unwrap();
    generated.invoke_sort();
    assert_eq!(actual.get("sort-column"), Ok(0_i64.into()));
    assert_eq!(generated.get_sort_column(), 0);

    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    let rows = actual.get("rows").unwrap();
    actual
        .on("source", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.borrow_mut().push("model");
                Ok(Some(rows.clone()))
            })
        })
        .unwrap();
    generated.on_source({
        let rows = generated.get_rows();
        let calls = generated_calls.clone();
        move || {
            calls.borrow_mut().push("model");
            rows.clone()
        }
    });
    actual
        .on("automatic", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.borrow_mut().push("auto-sort");
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_automatic({
        let calls = generated_calls.clone();
        move || {
            calls.borrow_mut().push("auto-sort");
            true
        }
    });
    actual
        .invoke("move-row", &[0_i64.into(), 1_i64.into()])
        .unwrap();
    generated.invoke_move_row(0, 1);
    assert_eq!(generated_calls.take(), ["auto-sort"]);
    assert_eq!(actual_calls.take(), ["auto-sort"]);
    assert_eq!(actual.get("moves"), Ok(0_i64.into()));
    assert_eq!(generated.get_moves(), 0);

    actual
        .on("automatic", Rc::new(|_| Ok(Some(false.into()))))
        .unwrap();
    generated.on_automatic(|| false);
    actual
        .invoke("move-row", &[(-1_i64).into(), 0_i64.into()])
        .unwrap();
    generated.invoke_move_row(-1, 0);
    assert!(generated_calls.take().is_empty());
    assert!(actual_calls.take().is_empty());
    assert_eq!(actual.get("moves"), Ok(0_i64.into()));
    assert_eq!(generated.get_moves(), 0);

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
        .invoke("move-row", &[0_i64.into(), 1_i64.into()])
        .unwrap();
    generated.invoke_move_row(0, 1);
    assert_eq!(actual.get("events"), Ok(String::new().into()));
    assert_eq!(generated.get_events(), "");
    assert_eq!(actual.get("moves"), Ok(0_i64.into()));
    assert_eq!(generated.get_moves(), 0);

    actual
        .invoke("move-row", &[0_i64.into(), 1_i64.into()])
        .unwrap();
    generated.invoke_move_row(0, 1);
    assert_eq!(actual.get("moves"), Ok(1_i64.into()));
    assert_eq!(generated.get_moves(), 1);
    assert_eq!(
        actual.get("events"),
        Ok("cursor:1;move:0/0/1;".to_owned().into())
    );
    assert_eq!(generated.get_events(), "cursor:1;move:0/0/1;");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_projection_tracks_the_model_after_filter_changes_its_structure() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableFilterMutationParity")
        .unwrap();
    let mut generated = expressions_ui::TableFilterMutationParity::new();
    let records = interpreted.record_model("rows").unwrap();
    let generated_model = generated.model_rows();
    interpreted
        .on("filter", {
            let model = records.model().clone();
            let pending = Cell::new(true);
            Rc::new(move |_| {
                if pending.replace(false) {
                    assert!(model.remove(0).is_some());
                }
                Ok(Some("two".to_owned().into()))
            })
        })
        .unwrap();
    generated.on_filter({
        let model = generated_model.clone();
        let pending = Cell::new(true);
        move || {
            if pending.replace(false) {
                assert!(model.remove(0).is_some());
            }
            "two".into()
        }
    });

    for (ui, surviving_key) in [
        (
            &mut interpreted as &mut dyn Component,
            records.model().row_key(1).unwrap(),
        ),
        (&mut generated, generated_model.row_key(1).unwrap()),
    ] {
        let scene = ui.render();
        let table = scene.at_path(&[0]).unwrap();
        assert_eq!(table.list_view().metrics.unwrap().row_count, 1);
        assert_eq!(
            table.model_stamp(),
            ui.render().at_path(&[0]).unwrap().model_stamp()
        );
        let rows = scene.list_rows_at(&[0], 0..2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].row_key, Some(surviving_key));
        assert_eq!(rows[0].children[0].text("text"), Some("two"));
        assert!(ui.control_at(&scene, &[0], xrack_runtime::ControlAction::Select(0)));
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_projection_resolves_replaced_model_after_filter_binding() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableFilterMutationParity")
        .unwrap();
    let mut generated = expressions_ui::TableFilterMutationParity::new();
    let old_interpreted_scene = interpreted.render();
    let old_generated_scene = generated.render();
    let old_interpreted = interpreted.record_model("rows").unwrap();
    let old_generated = generated.model_rows();
    let row = old_interpreted.model().row(1).unwrap();
    let replacement = RecordList::new("TableMoveOrderRow", vec![row]);
    let generated_replacement = VecModel::from(vec![old_generated.row(1).unwrap()]);
    interpreted
        .on("filter", {
            let owner = interpreted.as_weak();
            let replacement = replacement.clone();
            let pending = Cell::new(true);
            Rc::new(move |_| {
                if pending.replace(false) {
                    owner
                        .upgrade()
                        .unwrap()
                        .set("rows", Value::RecordList(replacement.clone()))
                        .unwrap();
                }
                Ok(Some("two".to_owned().into()))
            })
        })
        .unwrap();
    generated.on_filter({
        let owner = generated.as_weak();
        let replacement = generated_replacement.clone();
        let pending = Cell::new(true);
        move || {
            if pending.replace(false) {
                owner
                    .upgrade()
                    .unwrap()
                    .bind_model_rows(replacement.clone());
            }
            "two".into()
        }
    });

    for (ui, old_scene, key) in [
        (
            &mut interpreted as &mut dyn Component,
            old_interpreted_scene,
            replacement.model().row_key(0),
        ),
        (
            &mut generated,
            old_generated_scene,
            generated_replacement.row_key(0),
        ),
    ] {
        let scene = ui.render();
        let rows = scene.list_rows_at(&[0], 0..2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].row_key, key);
        assert_eq!(rows[0].children[0].text("text"), Some("two"));
        assert!(!ui.control_at(&old_scene, &[0], ControlAction::Select(0)));
        assert!(ui.control_at(&scene, &[0], ControlAction::Select(0)));
    }
    assert_eq!(old_interpreted.model().len(), 2);
    assert_eq!(old_generated.len(), 2);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_projection_retries_a_failed_filter_binding_without_changing_inputs() {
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
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut compiled = expressions_ui::TableMoveOrderParity::new();
    let actual_scene = interpreted.try_render().unwrap();
    let compiled_scene = compiled.render_shared();
    let actual_calls = Rc::new(Cell::new(0));
    let compiled_calls = Rc::new(Cell::new(0));
    interpreted
        .on("filter", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                let count = calls.get();
                calls.set(count + 1);
                if count == 0 {
                    return Err("filter failed".into());
                }
                Ok(Some("two".to_owned().into()))
            })
        })
        .unwrap();
    compiled.on_filter({
        let calls = compiled_calls.clone();
        move |_| {
            let count = calls.get();
            calls.set(count + 1);
            assert_ne!(count, 0, "filter failed");
            "two".to_owned()
        }
    });

    let rows = |scene: &Node| scene.list_rows_at(&[0], 0..2);
    assert!(rows(&actual_scene).is_empty());
    assert!(catch_unwind(AssertUnwindSafe(|| rows(&compiled_scene))).is_err());
    assert!(rows(&actual_scene).is_empty());
    assert!(rows(&compiled_scene).is_empty());
    let actual = interpreted.list_rows(&[0], 0..2);
    let expected = compiled.list_rows(&[0], 0..2);
    assert_eq!(actual_calls.get(), 2);
    assert_eq!(compiled_calls.get(), 2);
    assert_eq!(actual.len(), 1);
    assert_eq!(expected.len(), 1);
    assert_eq!(actual[0].children[0].text("text"), Some("two"));
    assert_same_scene(&actual[0], &expected[0]);
    assert_eq!(
        interpreted.take_error(),
        Some(Error::Evaluation("filter failed".into()))
    );
    assert_eq!(interpreted.list_rows(&[0], 0..2).len(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_sort_can_retry_after_the_new_projection_fails() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_interpreter::Error;
    use xrack_runtime::TableSort;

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
    interpreted
        .on("filter", {
            let owner = interpreted.as_weak();
            let fail = Cell::new(true);
            Rc::new(move |_| {
                let owner = owner.upgrade().unwrap();
                if owner.get("sort-column").unwrap() == Value::Int(0) && fail.replace(false) {
                    return Err("sort filter failed".into());
                }
                Ok(Some(String::new().into()))
            })
        })
        .unwrap();
    generated.on_filter({
        let owner = generated.as_weak();
        let fail = Cell::new(true);
        move |_| {
            let owner = owner.upgrade().unwrap();
            assert!(
                owner.get_sort_column() != 0 || !fail.replace(false),
                "sort filter failed"
            );
            String::new()
        }
    });
    let sort = Some(TableSort {
        column: 0,
        descending: true,
    });

    assert_eq!(
        interpreted.set_table_sort("table", sort),
        Err(Error::Evaluation("sort filter failed".into()))
    );
    assert!(catch_unwind(AssertUnwindSafe(|| generated.set_table_sort("table", sort))).is_err());
    assert_eq!(interpreted.table_sort("table"), Ok(None));
    assert_eq!(generated.table_sort("table"), None);
    assert_eq!(interpreted.get("events"), Ok(String::new().into()));
    assert_eq!(generated.get_events(), "");

    assert_eq!(interpreted.set_table_sort("table", sort), Ok(true));
    assert!(generated.set_table_sort("table", sort));
    assert_eq!(interpreted.table_sort("table"), Ok(sort));
    assert_eq!(generated.table_sort("table"), sort);
    let events = "cursor:1;descending:0;";
    assert_eq!(interpreted.get("events"), Ok(events.to_owned().into()));
    assert_eq!(generated.get_events(), events);
    let actual = interpreted.list_rows(&[0], 0..2);
    let expected = generated.list_rows(&[0], 0..2);
    assert_eq!(actual.len(), 2);
    assert_eq!(expected.len(), 2);
    assert_eq!(actual[0].children[0].text("text"), Some("two"));
    for (actual, expected) in actual.iter().zip(&expected) {
        assert_same_scene(actual, expected);
    }
}

#[test]
fn rejected_table_header_input_does_not_read_the_row_model() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, TableSort};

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
    let sort = Some(TableSort {
        column: 0,
        descending: true,
    });
    assert_eq!(interpreted.set_table_sort("table", sort), Ok(true));
    assert!(generated.set_table_sort("table", sort));

    let actual_reads = Rc::new(Cell::new(0));
    let expected_reads = Rc::new(Cell::new(0));
    interpreted
        .on("source", {
            let rows = interpreted.get("rows").unwrap();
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

    for action in [ControlAction::SortColumn(0), ControlAction::Drawer(false)] {
        assert!(!interpreted.control_at(&scenes[0], &[0], action));
        assert!(!generated.control_at(&scenes[1], &[0], action));
    }
    assert_eq!([actual_reads.get(), expected_reads.get()], [0, 0]);
    assert_eq!(interpreted.table_sort("table"), Ok(sort));
    assert_eq!(generated.table_sort("table"), sort);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn table_drag_commits_check_live_resize_and_reorder_permissions() {
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableColumnEditorParity")
        .unwrap();
    let mut generated = expressions_ui::TableColumnEditorParity::new();
    let scenes = [interpreted.render_shared(), generated.render_shared()];
    let mut cases = Vec::new();
    for scene in &scenes {
        let table = &scene.children[0];
        let row = table.list_row_renderer().unwrap().render(0..1)[0]
            .row_key
            .unwrap();
        cases.push([
            ControlAction::ResizeColumn {
                column: 0,
                width: 180,
            },
            ControlAction::ResizeColumn {
                column: 0,
                width: 180,
            },
            ControlAction::ResizeRow {
                row: 0,
                key: row,
                height: 47,
            },
            ControlAction::MoveColumn { from: 0, to: 1 },
            ControlAction::MoveRow {
                from: 0,
                to: 1,
                row,
                stamp: table.model_stamp().unwrap(),
            },
        ]);
    }
    let path = [0];
    for (case, setter) in [
        (
            0,
            expressions_ui::TableColumnEditorParity::set_resize_columns as fn(&mut _, bool),
        ),
        (
            1,
            expressions_ui::TableColumnEditorParity::set_first_resizable,
        ),
        (2, expressions_ui::TableColumnEditorParity::set_resize_rows),
        (3, expressions_ui::TableColumnEditorParity::set_move_columns),
        (4, expressions_ui::TableColumnEditorParity::set_move_rows),
    ] {
        let flag = [
            "resize-columns",
            "first-resizable",
            "resize-rows",
            "move-columns",
            "move-rows",
        ][case];
        interpreted.set(flag, false.into()).unwrap();
        setter(&mut generated, false);
        let actual = interpreted.control_at(&scenes[0], &path, cases[0][case]);
        let expected = generated.control_at(&scenes[1], &path, cases[1][case]);
        assert_eq!([actual, expected], [false, false], "case {case}");
        interpreted.set(flag, true.into()).unwrap();
        setter(&mut generated, true);
    }
    for case in [1, 2, 3, 4] {
        assert!(interpreted.control_at(&scenes[0], &path, cases[0][case]));
        assert!(generated.control_at(&scenes[1], &path, cases[1][case]));
    }
    for (ui, old) in [
        (&mut interpreted as &mut dyn Component, &scenes[0]),
        (&mut generated, &scenes[1]),
    ] {
        let move_column = ControlAction::MoveColumn { from: 0, to: 1 };
        assert!(!ui.control_at(old, &path, move_column));
        let current = ui.render_shared();
        assert_eq!(
            current.children[0].table_columns().order.as_slice(2),
            Some(&[1, 0][..])
        );
        assert!(!ui.control_at(
            &current,
            &path,
            ControlAction::ResizeColumn {
                column: 0,
                width: 180
            }
        ));
    }
    let actual = interpreted.render();
    let expected = generated.render();
    assert_same_scene(&actual, &expected);
    assert_eq!(
        actual.children[0]
            .table_view()
            .header
            .as_ref()
            .unwrap()
            .column_widths
            .as_ref(),
        [Some(180)]
    );
    assert_eq!(
        actual.children[0].table_columns().order,
        expected.children[0].table_columns().order
    );
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn source_table_selection_uses_the_projection_that_resolves_the_source_row() {
    use std::{cell::Cell, rc::Rc};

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
    interpreted.set("query", "two".to_owned().into()).unwrap();
    generated.set_query("two".into());

    interpreted
        .on("selected", {
            let owner = Cell::new(Some(interpreted.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.set("query", String::new().into()).unwrap();
                }
                Ok(Some((-1_i64).into()))
            })
        })
        .unwrap();
    generated.on_selected({
        let owner = generated.as_weak();
        let clear = Cell::new(true);
        move || {
            if clear.replace(false) {
                owner.upgrade().unwrap().set_query(String::new());
            }
            -1
        }
    });

    interpreted
        .invoke("select-source", &[1_i64.into()])
        .unwrap();
    generated.invoke_select_source(1);
    assert_eq!(interpreted.get("query"), Ok(String::new().into()));
    assert_eq!(generated.get_query(), "");
    assert_eq!(interpreted.get("events"), Ok(String::new().into()));
    assert_eq!(generated.get_events(), "");

    interpreted
        .invoke("select-source", &[1_i64.into()])
        .unwrap();
    generated.invoke_select_source(1);
    assert_eq!(
        interpreted.get("events"),
        Ok("cursor:1;cell:1/0;".to_owned().into())
    );
    assert_eq!(generated.get_events(), "cursor:1;cell:1/0;");
    let actual = interpreted.render_shared();
    let expected = generated.render_shared();
    let actual_table = &actual.children[0];
    let expected_table = &expected.children[0];
    for table in [actual_table, expected_table] {
        let rows = table.list_rows_at(&[], 0..2);
        let key = rows[1].row_key.unwrap();
        assert_eq!(rows[1].children[0].text("text"), Some("two"));
        let selection = table.list_view().selection.as_ref().unwrap();
        assert_eq!(selection.len(), 1);
        assert!(selection.contains_cell(key, 0));
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn host_table_apis_match_generated_selection_sort_and_callbacks() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{RowSelection, TableSelectionAction, TableSort};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let text = rename_mlir_view_key(
        &preview.module.to_mlir(),
        "TableMoveOrderParity",
        "table",
        "table-key",
    );
    let mut actual = xrack_interpreter::load_mlir(&text)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    let id = "table";
    assert!(actual.table_selection("table-key").is_err());
    assert!(generated.table_selection("table-key").is_none());
    let actual_reads = Rc::new(Cell::new(0));
    let generated_reads = Rc::new(Cell::new(0));
    let actual_rows = actual.get_snapshot("rows").unwrap();
    actual
        .on("source", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(actual_rows.clone()))
            })
        })
        .unwrap();
    let generated_rows = generated.get_rows();
    generated.on_source({
        let reads = generated_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            generated_rows.clone()
        }
    });
    let check_sort = |actual: &Instance,
                      generated: &expressions_ui::TableMoveOrderParity,
                      column: i64,
                      descending| {
        assert_eq!(actual.get("sort-column"), Ok(column.into()));
        assert_eq!(generated.get_sort_column(), column);
        assert_eq!(actual.get("sort-descending"), Ok(Value::Bool(descending)));
        assert_eq!(generated.get_sort_descending(), descending);
    };
    check_sort(&actual, &generated, -1, false);
    assert_eq!(actual.get("can-undo"), Ok(false.into()));
    assert_eq!(actual.get("can-redo"), Ok(false.into()));
    assert!(!generated.get_can_undo());
    assert!(!generated.get_can_redo());
    assert_eq!([actual_reads.get(), generated_reads.get()], [0, 0]);
    let check_selection = |actual: &Instance,
                           generated: &expressions_ui::TableMoveOrderParity,
                           column: i64,
                           count: i64| {
        assert_eq!(actual.get("selected-column"), Ok(column.into()));
        assert_eq!(generated.get_selected_column(), column);
        assert_eq!(actual.get("selected-count"), Ok(count.into()));
        assert_eq!(generated.get_selected_count(), count);
        assert_eq!(actual.get("has-selection"), Ok((count > 0).into()));
        assert_eq!(generated.get_has_selection(), count > 0);
    };
    let action = TableSelectionAction::Cell {
        row: 1,
        column: 0,
        operation: RowSelection::Replace,
    };
    assert!(actual.select_table(id, action).unwrap());
    assert!(generated.select_table(id, action));
    check_selection(&actual, &generated, 0, 1);

    let sort = TableSort {
        column: 0,
        descending: true,
    };
    assert_eq!(actual.table_sort(id), Ok(None));
    assert_eq!(generated.table_sort(id), None);
    for (candidate, changed) in [(Some(sort), true), (Some(sort), false), (None, true)] {
        assert_eq!(actual.set_table_sort(id, candidate), Ok(changed));
        assert_eq!(generated.set_table_sort(id, candidate), changed);
        assert_eq!(actual.table_sort(id), Ok(candidate));
        assert_eq!(generated.table_sort(id), candidate);
        check_sort(
            &actual,
            &generated,
            candidate.map_or(-1, |_| 0),
            candidate.is_some(),
        );
        check_selection(&actual, &generated, 0, 1);

        let left = actual.table_selection(id).unwrap();
        let right = generated.table_selection(id).unwrap();
        assert_eq!(left.len(), right.len());
        assert_eq!(left.len(), 1);
        assert_eq!(left.current_column(), right.current_column());
        assert_eq!(left.current_column(), Some(0));
        let row = usize::from(candidate.is_none());
        for (key, selection) in [
            (
                actual.list_rows(&[0], row..row + 1)[0].row_key.unwrap(),
                left,
            ),
            (
                generated.list_rows(&[0], row..row + 1)[0].row_key.unwrap(),
                right,
            ),
        ] {
            assert!(selection.contains_cell(key, 0));
        }
    }

    let events = "cursor:1;cell:1/0;cursor:0;descending:0;cursor:1;";
    assert_eq!(actual.get("events"), Ok(events.to_owned().into()));
    assert_eq!(generated.get_events(), events);
    assert!(actual.table_selection("missing").is_err());
    assert!(actual.table_sort("root").is_err());
    assert!(actual.select_table("missing", action).is_err());
    assert!(actual.set_table_sort("root", Some(sort)).is_err());
    assert_eq!(actual.take_error(), None);
}
