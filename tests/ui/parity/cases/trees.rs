use crate::*;

#[test]
fn planned_visual_bindings_match_generated_updates_and_keep_branches_lazy() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ScenePlans")
        .unwrap();
    let serialized = xrack_compiler::mlir::Module::parse(&preview.module.to_mlir()).unwrap();
    let unplanned = Program::from_module(&serialized)
        .unwrap()
        .create("ScenePlans")
        .unwrap();
    let unplanned_calls = Rc::new(Cell::new(0));
    unplanned
        .on("describe", {
            let calls = unplanned_calls.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(Value::String("shared".into())))
            })
        })
        .unwrap();
    let mut expected = expressions_ui::ScenePlans::new();
    let actual_calls = Rc::new(Cell::new(0));
    let expected_calls = Rc::new(Cell::new(0));
    actual
        .on("describe", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(Value::String("shared".into())))
            })
        })
        .unwrap();
    expected.on_describe({
        let calls = expected_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            "shared".into()
        }
    });
    assert_same_scene(&actual.render(), &expected.render());
    assert_same_scene(&actual.render(), &unplanned.render());
    assert_eq!(
        (
            actual_calls.get(),
            expected_calls.get(),
            unplanned_calls.get()
        ),
        (0, 0, 0)
    );
    for show in [true, false, true] {
        actual.set("show-caption", Value::Bool(show)).unwrap();
        expected.set_show_caption(show);
        unplanned.set("show-caption", Value::Bool(show)).unwrap();
        assert_same_scene(&actual.render(), &expected.render());
        assert_same_scene(&actual.render(), &unplanned.render());
        assert_eq!(
            (
                actual_calls.get(),
                expected_calls.get(),
                unplanned_calls.get()
            ),
            (1, 1, 1)
        );
    }

    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RecordVisualCaches")
        .unwrap();
    let mut expected = expressions_ui::RecordVisualCaches::new();
    assert_same_scene(&actual.render(), &expected.render());
    let style = xrack_runtime::RecordValue::new(
        "VisualStrings",
        [
            ("prefix".into(), Value::String("new ".into())),
            ("suffix".into(), Value::String("tail".into())),
        ]
        .into(),
    );
    actual.set("style", Value::Record(style)).unwrap();
    expected.set_style(expressions_ui::VisualStrings {
        prefix: "new ".into(),
        suffix: "tail".into(),
    });
    assert_same_scene(&actual.render(), &expected.render());
}

#[test]
fn text_mlir_checks_translations_before_dead_branches_are_removed() {
    let source = r#"export component App inherits Window {
        title <- true ? "Fixed" : @tr("missing");
    }"#;
    let document = xrack_compiler::parse(source).unwrap();
    let filename = "missing-catalog.xr";
    let raw = xrack_compiler::mlir::lower_module(&document, filename).unwrap();
    let text = raw.to_mlir();
    assert!(text.contains("xr.translate"));
    let optimized = raw.optimize().unwrap();
    assert!(!optimized.to_mlir().contains("xr.translate"));

    let error = xrack_compiler::compile(source, filename).err().unwrap();
    assert!(error.to_string().contains("requires a translation catalog"));
    assert_eq!(
        xrack_interpreter::load_mlir(&text).err(),
        Some(xrack_interpreter::Error::Invalid(
            "@tr requires a translation catalog".into()
        ))
    );
}

#[test]
fn nested_tree_roles_from_text_mlir_route_edits_to_the_source_record() {
    use xrack_runtime::TreeCommand;

    fn edit(ui: &mut impl Component, tree: &[usize], cell: &[usize]) {
        let (scene, _) = prepare_list(
            ui,
            &xrack_layout::Interaction::default(),
            xrack_layout::Size::new(840.0, 580.0),
        );
        assert_eq!(tree_keys(&scene, tree), [1, 2]);
        assert_eq!(scene.at_path(cell).unwrap().text("text"), Some("Bin B"));
        assert!(ui.commit_table_cell(&scene, cell, "Bin B", "改名".into()));
        assert!(!ui.commit_table_cell(&scene, cell, "Bin B", "旧草稿".into()));
    }

    let file = "examples/table/records.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/table/records.xr"),
        file,
        Default::default(),
    )
    .unwrap();
    let mut interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("NestedRecordsDemo")
        .unwrap();
    let mut generated = records_ui::NestedRecordsDemo::new();
    let tree = [0, 1, 1];
    let cell = [0, 1, 1, 1, 0, 0];
    assert_eq!(tree_keys(&interpreted.render_shared(), &tree), [1]);
    assert_eq!(tree_keys(&generated.render_shared(), &tree), [1]);
    assert_eq!(
        interpreted.command_tree("shelves", TreeCommand::Expand(1)),
        Ok(true)
    );
    assert!(generated.command_tree("shelves", TreeCommand::Expand(1)));

    edit(&mut interpreted, &tree, &cell);
    edit(&mut generated, &tree, &cell);
    let rows = interpreted.record_model("records").unwrap();
    let title = ["location".into(), "title".into()];
    let generated_rows = generated.get_records();
    for (index, expected) in ["Repository A", "改名"].into_iter().enumerate() {
        assert_eq!(
            rows.model().row(index).unwrap().field_path(&title),
            Some(&Value::String(expected.into()))
        );
        assert_eq!(generated_rows[index].location.title, expected);
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn tree_dsl_commands_share_argument_order_and_expansion_results() {
    use expressions_ui::TreeInputParity;
    use std::{cell::RefCell, rc::Rc};

    let (actual, mut compiled) = tree_input_fixture();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let compiled_calls = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("query-key", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*tag);
                Ok(Some(1_i64.into()))
            })
        })
        .unwrap();
    compiled.on_query_key({
        let calls = compiled_calls.clone();
        move |tag| {
            calls.borrow_mut().push(tag);
            1
        }
    });

    for (name, invoke, expanded, expansions, collapses) in [
        (
            "expand-subtree",
            TreeInputParity::invoke_expand_subtree as fn(&mut TreeInputParity),
            true,
            1,
            0,
        ),
        (
            "collapse-all",
            TreeInputParity::invoke_collapse_all,
            false,
            1,
            1,
        ),
        (
            "reveal-child",
            TreeInputParity::invoke_reveal_child,
            true,
            2,
            1,
        ),
        (
            "reveal-child",
            TreeInputParity::invoke_reveal_child,
            true,
            2,
            1,
        ),
        (
            "toggle-root",
            TreeInputParity::invoke_toggle_root,
            false,
            2,
            2,
        ),
    ] {
        actual.invoke(name, &[]).unwrap();
        invoke(&mut compiled);
        let keys: &[i64] = if expanded { &[1, 11, 2, 3] } else { &[1, 2, 3] };
        assert_eq!(tree_keys(&actual.render(), &[0]), keys, "{name}");
        assert_eq!(tree_keys(&compiled.render(), &[0]), keys, "{name}");
        assert_eq!(actual.get("expansions"), Ok(Value::Int(expansions)));
        assert_eq!(actual.get("collapses"), Ok(Value::Int(collapses)));
        assert_eq!(compiled.get_expansions(), expansions);
        assert_eq!(compiled.get_collapses(), collapses);
    }
    assert_eq!(*actual_calls.borrow(), [6, 7]);
    assert_eq!(*compiled_calls.borrow(), [6, 7]);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tree_input_tracks_row_identity_and_rejects_an_outdated_range() {
    use xrack_runtime::{
        ControlAction, RecordValue, RowSelection, TreeAction, TreeSelectionAction,
    };

    let (mut actual, mut expected) = tree_input_fixture();
    let path = [0];
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected records");
    };
    let model = records.model();
    let expected_model = expected.model_records();
    let record_id = |row: &RecordValue| match row.field("id") {
        Some(Value::Int(id)) => *id,
        _ => panic!("missing record id"),
    };
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    assert!(model.sort_by(|a, b| record_id(b).cmp(&record_id(a))));
    assert!(expected_model.sort_by(|a, b| b.id.cmp(&a.id)));
    assert!(actual.control_at(&actual_scene, &path, ControlAction::Select(0)));
    assert!(expected.control_at(&expected_scene, &path, ControlAction::Select(0)));
    assert_eq!(actual.get("current"), Ok(1_i64.into()));
    assert_eq!(expected.get_current(), 1);

    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    actual.set("multiple", true.into()).unwrap();
    expected.set_multiple(true);
    assert!(!actual.control_at(&actual_scene, &path, ControlAction::Select(0)));
    assert!(!expected.control_at(&expected_scene, &path, ControlAction::Select(0)));

    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let extend = |scene: &Node| {
        let snapshot = scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap();
        let item = snapshot.rows()[0];
        ControlAction::Tree(TreeAction::Selection(TreeSelectionAction::Row {
            key: item.key,
            row: item.row,
            operation: RowSelection::Extend,
        }))
    };
    assert!(model.sort_by(|a, b| record_id(a).cmp(&record_id(b))));
    assert!(expected_model.sort_by(|a, b| a.id.cmp(&b.id)));
    assert!(!actual.control_at(&actual_scene, &path, extend(&actual_scene)));
    assert!(!expected.control_at(&expected_scene, &path, extend(&expected_scene)));
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    assert!(actual.control_at(&actual_scene, &path, ControlAction::Select(2)));
    assert!(expected.control_at(&expected_scene, &path, ControlAction::Select(2)));
    assert_eq!(actual.get("current"), Ok(3_i64.into()));
    assert_eq!(expected.get_current(), 3);
    assert_eq!(actual.get("changes"), Ok(2_i64.into()));
    assert_eq!(expected.get_changes(), 2);
    assert_eq!(actual.get("selected-count"), Ok(1_i64.into()));
    assert_eq!(expected.get_selected_count(), 1);

    assert!(model.sort_by(|a, b| record_id(b).cmp(&record_id(a))));
    assert!(expected_model.sort_by(|a, b| b.id.cmp(&a.id)));
    let all = ControlAction::Tree(TreeAction::Selection(TreeSelectionAction::All));
    assert!(actual.control_at(&actual_scene, &path, all));
    assert!(expected.control_at(&expected_scene, &path, all));
    assert_eq!(actual.get("selected-count"), Ok(3_i64.into()));
    assert_eq!(expected.get_selected_count(), 3);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tree_view_index_queries_sample_the_index_before_the_projection() {
    use std::{cell::RefCell, rc::Rc};

    for (property, read, input, expected, trace) in [
        (
            "queried-view-index",
            expressions_ui::TreeInputParity::get_queried_view_index
                as fn(&expressions_ui::TreeInputParity) -> i64,
            3,
            0,
            &["index", "root"][..],
        ),
        (
            "queried-view-index",
            expressions_ui::TreeInputParity::get_queried_view_index,
            -1,
            -1,
            &["index"][..],
        ),
        (
            "queried-source-index",
            expressions_ui::TreeInputParity::get_queried_source_index,
            0,
            3,
            &["index", "root"][..],
        ),
        (
            "queried-source-index",
            expressions_ui::TreeInputParity::get_queried_source_index,
            12,
            -1,
            &["index", "root"][..],
        ),
    ] {
        let (interpreted, mut compiled) = tree_input_fixture();
        let actual_calls = Rc::new(RefCell::new(Vec::new()));
        let compiled_calls = Rc::new(RefCell::new(Vec::new()));
        interpreted
            .on("query-key", {
                let calls = actual_calls.clone();
                Rc::new(move |_| {
                    calls.borrow_mut().push("index");
                    Ok(Some(input.into()))
                })
            })
            .unwrap();
        compiled.on_query_key({
            let calls = compiled_calls.clone();
            move |_| {
                calls.borrow_mut().push("index");
                input
            }
        });
        let root = |calls: &RefCell<Vec<&str>>| {
            let mut calls = calls.borrow_mut();
            let key = if calls.last() == Some(&"index") {
                1_i64
            } else {
                -1
            };
            calls.push("root");
            key
        };
        interpreted
            .on("query-root", {
                let calls = actual_calls.clone();
                Rc::new(move |_| Ok(Some(root(&calls).into())))
            })
            .unwrap();
        compiled.on_query_root({
            let calls = compiled_calls.clone();
            move || root(&calls)
        });
        assert_eq!(interpreted.get(property), Ok(expected.into()));
        assert_eq!(read(&compiled), expected);
        assert_eq!(actual_calls.borrow().as_slice(), trace);
        assert_eq!(compiled_calls.borrow().as_slice(), trace);
    }
}

#[test]
fn tree_queries_evaluate_the_key_before_sampling_the_tree() {
    use std::{cell::RefCell, rc::Rc};

    for (property, tag, read, expected_value) in [
        (
            "queried-depth",
            1,
            expressions_ui::TreeInputParity::get_queried_depth
                as fn(&expressions_ui::TreeInputParity) -> i64,
            0,
        ),
        (
            "queried-row",
            2,
            expressions_ui::TreeInputParity::get_queried_row,
            0,
        ),
        (
            "queried-expanded",
            3,
            |ui| i64::from(ui.get_queried_expanded()),
            0,
        ),
    ] {
        let (interpreted, mut compiled) = tree_input_fixture();
        let actual_trace = Rc::new(RefCell::new(Vec::new()));
        let compiled_trace = Rc::new(RefCell::new(Vec::new()));
        interpreted
            .on("query-key", {
                let trace = actual_trace.clone();
                Rc::new(move |args| {
                    assert_eq!(args, &[Value::Int(tag)]);
                    trace.borrow_mut().push("key");
                    Ok(Some(11_i64.into()))
                })
            })
            .unwrap();
        compiled.on_query_key({
            let trace = compiled_trace.clone();
            move |argument| {
                assert_eq!(argument, tag);
                trace.borrow_mut().push("key");
                11
            }
        });
        let branch = |trace: &RefCell<Vec<&str>>| {
            let mut trace = trace.borrow_mut();
            let root = if trace.last() == Some(&"key") { 1 } else { -1 };
            trace.push("root");
            root
        };
        interpreted
            .on("query-root", {
                let trace = actual_trace.clone();
                Rc::new(move |_| Ok(Some(branch(&trace).into())))
            })
            .unwrap();
        compiled.on_query_root({
            let trace = compiled_trace.clone();
            move || branch(&trace)
        });

        let value = if tag == 3 {
            Value::Bool(false)
        } else {
            Value::Int(expected_value)
        };
        assert_eq!(interpreted.get(property), Ok(value), "{property}");
        assert_eq!(read(&compiled), expected_value, "{property}");
        assert_eq!(*actual_trace.borrow(), ["key", "root"], "{property}");
        assert_eq!(*compiled_trace.borrow(), ["key", "root"], "{property}");
    }
}

#[test]
fn tree_root_callback_changes_are_included_in_the_first_projection() {
    use std::{cell::Cell, rc::Rc};

    let (interpreted, mut generated) = tree_input_fixture();
    let rows = interpreted.record_model("records").unwrap();
    interpreted
        .on("query-root", {
            let model = rows.model().clone();
            let pending = Cell::new(true);
            Rc::new(move |_| {
                if pending.replace(false) {
                    assert!(model.remove(0).is_some());
                }
                Ok(Some((-1_i64).into()))
            })
        })
        .unwrap();
    generated.on_query_root({
        let model = generated.model_records();
        let pending = Cell::new(true);
        move || {
            if pending.replace(false) {
                assert!(model.remove(0).is_some());
            }
            -1
        }
    });

    for tree in [
        interpreted.tree_snapshot("branches").unwrap(),
        generated.tree_snapshot("branches").unwrap(),
    ] {
        let visible: Vec<_> = tree
            .rows()
            .iter()
            .map(|row| (row.key, row.model_index))
            .collect();
        assert_eq!(visible, [(2, 0), (3, 1), (11, 2)]);
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn tree_projection_uses_the_replacement_model_for_rows_and_editing() {
    use expressions_ui::{TreeInputParityRow, TreeModelReplacementParity};
    use std::rc::Rc;
    use xrack_runtime::{RecordList, RecordValue, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for filtering in [false, true] {
        let mut actual = program.create("TreeModelReplacementParity").unwrap();
        let mut generated = TreeModelReplacementParity::new();
        actual.set("filtering", filtering.into()).unwrap();
        generated.set_filtering(filtering);
        let original = actual.record_model("rows").unwrap();
        let original_compiled = generated.model_rows();
        let replacement = RecordList::new(
            "TreeInputParityRow",
            vec![RecordValue::new(
                "TreeInputParityRow",
                [
                    ("id".into(), 2_i64.into()),
                    ("parent".into(), (-1_i64).into()),
                    ("label".into(), "new".to_owned().into()),
                ]
                .into(),
            )],
        );
        let compiled_replacement = VecModel::from(vec![TreeInputParityRow {
            id: 2,
            parent: -1,
            label: "new".into(),
        }]);
        actual
            .on(
                if filtering {
                    "query-text"
                } else {
                    "query-root"
                },
                {
                    let owner = actual.as_weak();
                    let replacement = replacement.clone();
                    Rc::new(move |_| {
                        owner
                            .upgrade()
                            .unwrap()
                            .set("rows", Value::RecordList(replacement.clone()))
                            .unwrap();
                        Ok(Some(if filtering {
                            "new".to_owned().into()
                        } else {
                            (-1_i64).into()
                        }))
                    })
                },
            )
            .unwrap();
        let replace = {
            let owner = generated.as_weak();
            let replacement = compiled_replacement.clone();
            move || {
                owner
                    .upgrade()
                    .unwrap()
                    .bind_model_rows(replacement.clone())
            }
        };
        if filtering {
            generated.on_query_text(move || {
                replace();
                "new".into()
            });
        } else {
            generated.on_query_root(move || {
                replace();
                -1
            });
        }

        let view = usize::from(filtering);
        let path = [view, 0, 0, 0];
        // A host query samples the tree before ordinary scene bindings run.
        let id = if filtering { "filtered" } else { "plain" };
        assert_eq!(actual.tree_snapshot(id).unwrap().rows()[0].key, 2);
        assert_eq!(generated.tree_snapshot(id).unwrap().rows()[0].key, 2);
        let input = xrack_layout::Interaction::default();
        let size = xrack_layout::Size::new(320.0, 200.0);
        let (scene, _) = prepare_list(&actual, &input, size);
        let (expected, _) = prepare_list(&generated, &input, size);
        for (ui, scene) in [
            (&mut actual as &mut dyn Component, &scene),
            (&mut generated, &expected),
        ] {
            assert_eq!(tree_keys(scene, &[view]), [2]);
            assert_eq!(scene.at_path(&path).unwrap().text("text"), Some("new"));
            assert!(ui.commit_table_cell(scene, &path, "new", "new label".into()));
        }
        let label = |rows: &RecordList| rows.model().row(0).unwrap().field("label").cloned();
        assert_eq!(label(&replacement), Some("new label".to_owned().into()));
        assert_eq!(compiled_replacement.row(0).unwrap().label, "new label");
        assert_eq!(label(&original), Some("old".to_owned().into()));
        assert_eq!(original_compiled.row(0).unwrap().label, "old");
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn tree_input_rechecks_availability_and_model_before_committing() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction::Select;

    let (mut actual, mut expected) = tree_input_fixture();
    let path = [0];
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let expand = tree_disclosure(&actual_scene, &path, 1, true);
    let expected_expand = tree_disclosure(&expected_scene, &path, 1, true);
    actual.set("allowed", false.into()).unwrap();
    expected.set_allowed(false);
    assert!(!actual.control_at(&actual_scene, &path, expand));
    assert!(!expected.control_at(&expected_scene, &path, expected_expand));
    actual.set("allowed", true.into()).unwrap();
    expected.set_allowed(true);
    assert!(actual.control_at(&actual_scene, &path, expand));
    assert!(expected.control_at(&expected_scene, &path, expected_expand));

    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected records");
    };
    let model = records.model();
    let expected_model = expected.model_records();
    actual
        .on("read-key", {
            let model = Cell::new(Some(model.clone()));
            Rc::new(move |_| {
                if let Some(model) = model.take() {
                    assert!(model.remove(3).is_some());
                }
                Ok(Some((-1_i64).into()))
            })
        })
        .unwrap();
    expected.on_read_key({
        let model = Cell::new(Some(expected_model.clone()));
        move || {
            if let Some(model) = model.take() {
                assert!(model.remove(3).is_some());
            }
            -1
        }
    });
    assert_eq!(tree_keys(&actual_scene, &path), [1, 11, 2, 3]);
    assert!(!actual.control_at(&actual_scene, &path, Select(1)));
    assert!(!expected.control_at(&expected_scene, &path, Select(1)));
    assert_eq!(model.len(), 3);
    assert_eq!(expected_model.len(), 3);
    assert_eq!(actual.get("current"), Ok((-1_i64).into()));
    assert_eq!(expected.get_current(), -1);
    assert_eq!(actual.get("changes"), Ok(0_i64.into()));
    assert_eq!(expected.get_changes(), 0);
    assert_eq!(actual.get("expansions"), Ok(1_i64.into()));
    assert_eq!(expected.get_expansions(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tree_commands_reveal_paths_and_restore_current_on_collapse() {
    use tree_ui::TreeCommandsDemo;
    use xrack_layout::Size;

    let actual = interpret_tree_fixture("TreeCommandsDemo");
    let expected = TreeCommandsDemo::new();
    let size = Size::new(610.0, 440.0);
    let mut actual = ui_driver::UiDriver::new(actual, FixedText, size);
    let mut expected = ui_driver::UiDriver::new(expected, FixedText, size);
    let path = [0, 2];
    let compare = |actual: &ui_driver::UiDriver<Instance, FixedText>,
                   expected: &ui_driver::UiDriver<TreeCommandsDemo, FixedText>| {
        assert_eq!(
            tree_keys(actual.scene(), &path),
            tree_keys(expected.scene(), &path)
        );
        for (name, value) in [
            ("current", expected.component().get_current()),
            ("expansions", expected.component().get_expansions()),
            ("collapses", expected.component().get_collapses()),
            ("last-event-key", expected.component().get_last_event_key()),
        ] {
            assert_eq!(
                actual.component().get(name),
                Ok(Value::Int(value)),
                "{name}"
            );
        }
    };
    compare(&actual, &expected);
    actual.update(|ui| {
        ui.invoke("reveal", &[Value::Int(103)]).unwrap();
    });
    expected.update(|ui| ui.invoke_reveal(103));
    compare(&actual, &expected);
    let tree = actual
        .scene()
        .at_path(&path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap();
    assert_eq!(tree.depth(103), Some(3));
    assert!(tree.is_expanded(10));
    assert_eq!(actual.component().get("current"), Ok(Value::Int(103)));
    let actual_scene = actual.scene().clone();
    let expected_scene = expected.scene().clone();
    actual.update(|ui| {
        assert!(ui.control_at(
            &actual_scene,
            &path,
            tree_disclosure(&actual_scene, &path, 100, false)
        ))
    });
    expected.update(|ui| {
        assert!(ui.control_at(
            &expected_scene,
            &path,
            tree_disclosure(&expected_scene, &path, 100, false)
        ))
    });
    compare(&actual, &expected);
    assert_eq!(actual.component().get("current"), Ok(Value::Int(100)));
    actual.update(|ui| assert!(ui.dispatch("collapse-all", "clicked")));
    expected.update(|ui| assert!(ui.dispatch("collapse-all", "clicked")));
    compare(&actual, &expected);
    assert_eq!(tree_keys(actual.scene(), &path), [1, 2]);
    assert_eq!(actual.component().get("current"), Ok(Value::Int(1)));
}

#[test]
fn programmatic_tree_selection_keeps_hidden_keys_and_uses_live_rows() {
    use tree_ui::TreeCommandsDemo;

    fn exercise<C>(
        mut ui: C,
        command: impl Fn(&mut C, &str, i64),
        filter: impl Fn(&mut C, &str),
        state: impl Fn(&C) -> (i64, i64, bool, bool, i64),
        selected: impl Fn(&mut C, i64) -> bool,
        delete_record: impl FnOnce(&mut C),
        disable_multiple: impl FnOnce(&mut C),
    ) {
        let flags = |key, count, target, events| (key, count, count > 0, target, events);
        assert_eq!(state(&ui), flags(-1, 0, false, 0));
        command(&mut ui, "select-node", 103);
        assert_eq!(state(&ui), flags(-1, 0, false, 0));
        command(&mut ui, "select-row", 0);
        assert_eq!(state(&ui), flags(1, 1, false, 1));
        command(&mut ui, "reveal", 103);
        command(&mut ui, "toggle-row", 3);
        assert_eq!(state(&ui), flags(103, 2, true, 2));
        assert!(selected(&mut ui, 3));

        command(&mut ui, "collapse-all", 0);
        assert_eq!(state(&ui), flags(1, 2, true, 2));
        assert!(selected(&mut ui, 0));
        assert!(!selected(&mut ui, 3));
        assert!(!selected(&mut ui, -1));

        filter(&mut ui, "window.rs");
        command(&mut ui, "select-displayed", 0);
        assert_eq!(state(&ui), flags(1, 4, true, 3));
        command(&mut ui, "clear-selection", 0);
        assert_eq!(state(&ui), flags(1, 0, false, 4));
        command(&mut ui, "select-source", 3);
        command(&mut ui, "select-node", 103);
        assert_eq!(state(&ui), flags(103, 1, true, 5));

        filter(&mut ui, "accessibility.rs");
        assert_eq!(state(&ui), flags(103, 1, true, 5));
        assert!(!selected(&mut ui, 3));
        command(&mut ui, "select-node", 104);
        assert_eq!(state(&ui), flags(104, 1, false, 6));
        assert!(selected(&mut ui, 3));
        delete_record(&mut ui);
        assert_eq!(state(&ui), flags(104, 0, false, 6));

        disable_multiple(&mut ui);
        filter(&mut ui, "");
        command(&mut ui, "select-row", 1);
        assert_eq!(state(&ui), flags(2, 1, false, 6));
        command(&mut ui, "toggle-row", 0);
        command(&mut ui, "select-displayed", 0);
        command(&mut ui, "clear-selection", 0);
        assert_eq!(state(&ui), flags(2, 1, false, 6));
        assert!(selected(&mut ui, 1));
    }

    exercise(
        TreeCommandsDemo::new(),
        |ui, name, arg| match name {
            "reveal" => ui.invoke_reveal(arg),
            "select-node" => ui.invoke_select_node(arg),
            "select-row" => ui.invoke_select_row(arg),
            "toggle-row" => ui.invoke_toggle_row(arg),
            "select-source" => ui.invoke_select_source(arg),
            "select-displayed" => ui.invoke_select_displayed(),
            "clear-selection" => ui.invoke_clear_selection(),
            "collapse-all" => assert!(ui.dispatch("collapse-all", "clicked")),
            _ => panic!("unknown command: {name}"),
        },
        |ui, query| ui.set_query(query.into()),
        |ui| {
            (
                ui.get_current(),
                ui.get_selected_count(),
                ui.get_has_selection(),
                ui.get_target_selected(),
                ui.get_selection_events(),
            )
        },
        |ui, row| ui.invoke_row_selected(row),
        |ui| assert!(ui.model_records().remove(4).is_some()),
        |ui| ui.set_multiple(false),
    );

    exercise(
        interpret_tree_fixture("TreeCommandsDemo"),
        |ui, name, arg| match name {
            "collapse-all" => assert!(ui.dispatch("collapse-all", "clicked")),
            "select-displayed" | "clear-selection" => {
                ui.invoke(name, &[]).unwrap();
            }
            _ => {
                ui.invoke(name, &[arg.into()]).unwrap();
            }
        },
        |ui, query| ui.set("query", Value::String(query.into())).unwrap(),
        |ui| {
            let int = |name| match ui.get(name).unwrap() {
                Value::Int(number) => number,
                value => panic!("expected integer {name}, got {value:?}"),
            };
            let bool = |name| match ui.get(name).unwrap() {
                Value::Bool(flag) => flag,
                value => panic!("expected boolean {name}, got {value:?}"),
            };
            (
                int("current"),
                int("selected-count"),
                bool("has-selection"),
                bool("target-selected"),
                int("selection-events"),
            )
        },
        |ui, row| ui.invoke("row-selected", &[row.into()]).unwrap() == Some(true.into()),
        |ui| {
            assert!(
                ui.record_model("records")
                    .unwrap()
                    .model()
                    .remove(4)
                    .is_some()
            )
        },
        |ui| ui.set("multiple", false.into()).unwrap(),
    );
}

#[test]
fn tree_batch_selection_round_trips_live_integer_keys_in_both_backends() {
    use tree_ui::TreeBatchSelectionDemo;

    fn exercise<C>(
        mut ui: C,
        replace: impl Fn(&mut C, Vec<i64>),
        saved: impl Fn(&C) -> Vec<i64>,
        selected: impl Fn(&C) -> Vec<i64>,
        metrics: impl Fn(&C) -> (i64, i64, i64, i64),
        save_restore: impl Fn(&mut C, bool),
        tune: impl Fn(&mut C, i64, i64, &str, bool),
        reorder: impl FnOnce(&mut C),
        remove_leaf: impl FnOnce(&mut C),
        echo: impl Fn(&mut C, Vec<i64>) -> Vec<i64>,
    ) {
        assert_eq!(echo(&mut ui, vec![8, -2]), [8, -2]);
        assert!(echo(&mut ui, Vec::new()).is_empty());
        assert_eq!(metrics(&ui), (-1, -1, 0, 0));
        tune(&mut ui, 8, -1, "", true);
        replace(&mut ui, vec![3, 1, 3]);
        assert_eq!(selected(&ui), [1, 3]);
        assert_eq!(metrics(&ui), (8, 1, 1, 2));

        save_restore(&mut ui, false);
        assert_eq!(saved(&ui), [1, 3]);
        reorder(&mut ui);
        assert_eq!(selected(&ui), [1, 3]);
        tune(&mut ui, 8, 8, "Build", true);
        replace(&mut ui, Vec::new());
        assert!(selected(&ui).is_empty());
        assert_eq!(metrics(&ui), (8, -1, 2, 0));
        save_restore(&mut ui, true);
        assert_eq!(selected(&ui), [1, 3]);
        assert_eq!(metrics(&ui), (8, 1, 3, 2));

        replace(&mut ui, vec![9, 9000]);
        replace(&mut ui, vec![1, 3]);
        assert_eq!(selected(&ui), [1, 3]);
        assert_eq!(metrics(&ui), (8, 1, 3, 2));
        remove_leaf(&mut ui);
        assert_eq!(selected(&ui), [1]);
        assert_eq!(saved(&ui), [1, 3]);
        save_restore(&mut ui, true);
        assert_eq!(selected(&ui), [1]);
        assert_eq!(metrics(&ui), (8, 1, 3, 1));

        tune(&mut ui, 8, -1, "", false);
        assert_eq!(selected(&ui), [8]);
        replace(&mut ui, vec![9]);
        assert_eq!(selected(&ui), [8]);
        assert_eq!(metrics(&ui), (8, 8, 3, 1));
    }

    exercise(
        TreeBatchSelectionDemo::new(),
        |ui, keys| ui.invoke_replace(keys),
        TreeBatchSelectionDemo::get_saved_keys,
        TreeBatchSelectionDemo::get_selected_keys,
        |ui| {
            (
                ui.get_current(),
                ui.get_first_key(),
                ui.get_changes(),
                ui.get_last_replacement_count(),
            )
        },
        |ui, restore| {
            if restore {
                ui.invoke_restore()
            } else {
                ui.invoke_save()
            }
        },
        |ui, current, branch, query, multiple| {
            ui.set_current(current);
            ui.set_branch(branch);
            ui.set_query(query.into());
            ui.set_multiple(multiple);
        },
        |ui| assert!(ui.model_records().sort_by(|a, b| b.key.cmp(&a.key))),
        |ui| assert_eq!(ui.model_records().remove(2).unwrap().key, 3),
        |ui, keys| ui.invoke_echo_keys(keys),
    );

    let ints = |value| match value {
        Value::IntList(ints) => ints,
        other => panic!("expected an [int] model, got {other:?}"),
    };
    exercise(
        interpret_tree_fixture("TreeBatchSelectionDemo"),
        |ui, keys| {
            ui.invoke("replace", &[Value::IntList(keys)]).unwrap();
        },
        |ui| ints(ui.get("saved-keys").unwrap()),
        |ui| ints(ui.get("selected-keys").unwrap()),
        |ui| {
            let int = |name| match ui.get(name).unwrap() {
                Value::Int(number) => number,
                other => panic!("expected an int, got {other:?}"),
            };
            (
                int("current"),
                int("first-key"),
                int("changes"),
                int("last-replacement-count"),
            )
        },
        |ui, restore| {
            ui.invoke(if restore { "restore" } else { "save" }, &[])
                .unwrap();
        },
        |ui, current, branch, query, multiple| {
            ui.set("current", current.into()).unwrap();
            ui.set("branch", branch.into()).unwrap();
            ui.set("query", Value::String(query.into())).unwrap();
            ui.set("multiple", multiple.into()).unwrap();
        },
        |ui| {
            ui.record_model("records").unwrap().model().sort_by(|a, b| {
                let key = |row: &xrack_runtime::RecordValue| match row.field("key") {
                    Some(Value::Int(key)) => *key,
                    other => panic!("expected a tree key, got {other:?}"),
                };
                key(b).cmp(&key(a))
            });
        },
        |ui| {
            assert!(
                ui.record_model("records")
                    .unwrap()
                    .model()
                    .remove(2)
                    .is_some()
            )
        },
        |ui, keys| {
            ints(
                ui.invoke("echo-keys", &[Value::IntList(keys)])
                    .unwrap()
                    .unwrap(),
            )
        },
    );
}

#[test]
fn rtl_tree_mirrors_disclosure_navigation_and_keeps_the_live_row_editor() {
    use tree_ui::DirectionalTreeDemo;
    use xrack_layout::{
        EditAction, EditSource, Interaction, NavigationKey, Point, Size, TreeRowGeometry,
    };
    use xrack_runtime::{LayoutDirection, RowSelection};

    fn exercise<C: Component>(
        mut ui: C,
        current: impl Fn(&C) -> i64,
        label: impl Fn(&C) -> String,
    ) {
        let path = [1, 0];
        let root = [1, 0, 0];
        let size = Size::new(380.0, 220.0);
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(&ui, &input, size);
        let item = frame.at_path(&root).unwrap();
        let point = Point {
            x: item.bounds.x + item.bounds.width - 15.0,
            y: item.bounds.y + item.bounds.height * 0.5,
        };
        input.pointer_move(&scene, &frame, point);
        input.pointer_press_in_scene(&scene, &frame);
        let target = input.pointer_release_target().unwrap();
        let expand = input.tree_pointer_action(&scene, &frame, &target).unwrap();
        assert!(ui.control_at(&scene, &expand.path, expand.action));

        let (scene, frame) = prepare_list(&ui, &input, size);
        assert_eq!(tree_keys(&scene, &path), [1, 2, 4, 5, 6]);
        let view = frame.at_path(&path).unwrap();
        let bar = view
            .scroll_bars(scene.at_path(&path).unwrap())
            .next()
            .expect("expanded branches overflow the viewport");
        assert_eq!(view.layout_direction, LayoutDirection::RightToLeft);
        assert!(bar.track.x + bar.track.width < view.bounds.x + view.bounds.width * 0.5);
        let row = |slot| [1, 0, slot];
        let geometry = |slot| {
            let path = row(slot);
            let item = frame.at_path(&path).unwrap();
            let geometry =
                TreeRowGeometry::for_layout(scene.at_path(&path).unwrap(), item).unwrap();
            assert_eq!(item.children[0].bounds, geometry.content);
            geometry
        };
        assert_eq!(geometry(0).indicator.x - geometry(1).indicator.x, 20.0);
        let tree = input.accessibility_target(&scene, &frame, &path).unwrap();
        input.focus_target(&scene, &frame, tree);
        let home = input.list_key(&scene, &frame, NavigationKey::Home).unwrap();
        assert!(ui.control_at(&scene, &home.path, home.action));
        assert_eq!(current(&ui), 1);

        for (key, expected) in [
            (NavigationKey::Left, 2),
            (NavigationKey::Left, 2),
            (NavigationKey::Left, 3),
            (NavigationKey::Right, 2),
        ] {
            let (scene, frame) = prepare_list(&ui, &input, size);
            let event = input
                .tree_key_with_selection(&scene, &frame, key, RowSelection::Replace)
                .unwrap();
            assert!(ui.control_at(&scene, &event.path, event.action));
            assert_eq!(current(&ui), expected);
        }
        let (scene, frame) = prepare_list(&ui, &input, size);
        input.pointer_move(&scene, &frame, Point { x: 150.0, y: 100.0 });
        assert!(input.scroll_y(&frame, 34.0));
        let (scene, frame) = prepare_list(&ui, &input, size);
        let keys = tree_keys(&scene, &path);
        assert_eq!(keys, [1, 2, 3, 4, 5, 6]);
        let offset = frame.at_path(&path).unwrap().scroll.unwrap().offset;
        assert!(offset > 0.0);
        let selected = scene.at_path(&path).unwrap().tree_view().selection.clone();
        assert!(input.begin_table_edit(&scene, &frame));
        let row = input.focused.as_ref().unwrap().row_key.unwrap();
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::Insert("src"),
            EditSource::Atomic,
            std::time::Instant::now()
        ));

        assert!(ui.dispatch("flip", "clicked"));
        let (scene, frame) = prepare_list(&ui, &input, size);
        input.reconcile(&scene, &frame);
        assert_eq!(tree_keys(&scene, &path), keys);
        assert_eq!(
            scene.at_path(&path).unwrap().tree_view().selection,
            selected
        );
        assert_eq!(current(&ui), 2);
        assert_eq!(frame.at_path(&path).unwrap().scroll.unwrap().offset, offset);
        assert_eq!(input.focused.as_ref().unwrap().row_key, Some(row));
        assert!(input.commit_table_edit(&mut ui, &scene));
        assert_eq!(label(&ui), "src");

        let (scene, frame) = prepare_list(&ui, &input, size);
        let view = frame.at_path(&path).unwrap();
        let bar = view
            .scroll_bars(scene.at_path(&path).unwrap())
            .next()
            .unwrap();
        assert_eq!(view.layout_direction, LayoutDirection::LeftToRight);
        assert!(bar.track.x > view.bounds.x + view.bounds.width * 0.5);
        let collapse = input.tree_key(&scene, &frame, NavigationKey::Left).unwrap();
        assert!(ui.control_at(&scene, &collapse.path, collapse.action));
        let (scene, _) = prepare_list(&ui, &input, size);
        assert_eq!(tree_keys(&scene, &path), [1, 2, 4, 5, 6]);
    }

    exercise(
        DirectionalTreeDemo::new(),
        DirectionalTreeDemo::get_current,
        |ui| ui.model_branches().row(1).unwrap().label,
    );
    exercise(
        interpret_tree_fixture("DirectionalTreeDemo"),
        |ui| match ui.get("current").unwrap() {
            Value::Int(key) => key,
            value => panic!("unexpected current key {value:?}"),
        },
        |ui| {
            let Value::RecordList(rows) = ui.get("branches").unwrap() else {
                panic!("expected branch records");
            };
            let record = rows.model().row(1).unwrap();
            let Some(Value::String(label)) = record.field("label") else {
                panic!("expected a branch label");
            };
            assert_eq!(ui.take_error(), None);
            label.clone()
        },
    );
}

#[test]
fn custom_tree_disclosure_follows_the_live_branch_through_input_and_filtering() {
    use xrack_layout::{
        EditAction, EditSource, Interaction, NavigationKey, Point, Size, TreeRowGeometry,
    };

    fn exercise<C: Component>(
        mut ui: C,
        set_query: impl Fn(&mut C, &str),
        label: impl Fn(&C) -> String,
    ) {
        let path = [2, 0];
        let row = |slot| [2, 0, slot];
        let part = |slot| [2, 0, slot, 0, 0];
        let size = Size::new(360.0, 214.0);
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(&ui, &input, size);
        assert_eq!(tree_keys(&scene, &path), [1, 4, 6, 7]);
        assert!(!frame.at_path(&part(2)).unwrap().visible);
        assert!(!frame.at_path(&[2, 0, 2, 0, 0, 0]).unwrap().visible);
        let first = scene.at_path(&part(0)).unwrap();
        assert!(first.is_control_part());
        assert_eq!(first.children[0].text("text"), Some("+"));
        let row_item = frame.at_path(&row(0)).unwrap();
        let geometry =
            TreeRowGeometry::for_layout(scene.at_path(&row(0)).unwrap(), row_item).unwrap();
        let bounds = frame.at_path(&part(0)).unwrap().bounds;
        assert_eq!(bounds, geometry.indicator);
        let cell = frame.at_path(&[2, 0, 0, 0, 1]).unwrap().bounds;
        assert_eq!(cell.x, geometry.content.x);
        assert!(cell.x + cell.width <= bounds.x);
        let point = Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        };
        input.pointer_move(&scene, &frame, point);
        input.pointer_press_in_scene(&scene, &frame);
        let target = input.pointer_release_target().unwrap();
        assert_eq!(target.path, row(0));
        let expand = input.tree_pointer_action(&scene, &frame, &target).unwrap();
        assert!(ui.control_at(&scene, &expand.path, expand.action));
        let (scene, frame) = prepare_list(&ui, &input, size);
        assert_eq!(tree_keys(&scene, &path), [1, 2, 4, 6, 7]);
        assert_eq!(
            scene.at_path(&part(0)).unwrap().children[0].text("text"),
            Some("−")
        );
        let target = input.accessibility_target(&scene, &frame, &path).unwrap();
        input.focus_target(&scene, &frame, target);
        let home = input.list_key(&scene, &frame, NavigationKey::Home).unwrap();
        assert!(ui.control_at(&scene, &home.path, home.action));
        let (scene, frame) = prepare_list(&ui, &input, size);
        let child = input.tree_key(&scene, &frame, NavigationKey::Left).unwrap();
        assert!(ui.control_at(&scene, &child.path, child.action));
        let (scene, frame) = prepare_list(&ui, &input, size);
        assert_eq!(scene.at_path(&path).unwrap().int("current-key"), Some(2));
        assert!(input.begin_table_edit(&scene, &frame));
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::Insert("Edited source"),
            EditSource::Atomic,
            std::time::Instant::now()
        ));
        assert!(input.commit_table_edit(&mut ui, &scene));
        assert_eq!(label(&ui), "Edited source");

        set_query(&mut ui, "main.rs");
        let (scene, frame) = prepare_list(&ui, &input, size);
        assert_eq!(tree_keys(&scene, &path), [1, 2, 3]);
        assert_eq!(
            scene.at_path(&part(1)).unwrap().children[0].text("text"),
            Some("−")
        );
        assert!(!frame.at_path(&part(2)).unwrap().visible);
        let target = input.accessibility_target(&scene, &frame, &row(1)).unwrap();
        assert!(
            input
                .tree_row_expansion(&scene, &frame, &target, false)
                .is_none()
        );

        set_query(&mut ui, "");
        assert!(ui.dispatch("flip", "clicked"));
        let (scene, frame) = prepare_list(&ui, &input, size);
        assert_eq!(tree_keys(&scene, &path), [1, 2, 4, 6, 7]);
        assert_eq!(
            scene.at_path(&part(1)).unwrap().children[0].text("text"),
            Some("+")
        );
        let bounds = frame.at_path(&part(0)).unwrap().bounds;
        let content = frame.at_path(&[2, 0, 0, 0, 1]).unwrap().bounds;
        assert!(bounds.x + bounds.width <= content.x);
    }

    exercise(
        tree_ui::TreeDisclosureDemo::new(),
        |ui, query| ui.set_query(query.into()),
        |ui| ui.model_branches().row(1).unwrap().label,
    );
    exercise(
        interpret_tree_fixture("TreeDisclosureDemo"),
        |ui, query| ui.set("query", Value::String(query.into())).unwrap(),
        |ui| {
            let Value::RecordList(rows) = ui.get("branches").unwrap() else {
                panic!("expected branch model");
            };
            let record = rows.model().row(1).unwrap();
            let Some(Value::String(label)) = record.field("label") else {
                panic!("expected branch label");
            };
            assert_eq!(ui.take_error(), None);
            label.clone()
        },
    );
}

#[test]
fn tree_row_requests_clip_the_end_to_the_visible_rows() {
    let actual = interpret_tree_fixture("VisibilityTreeDemo");
    let mut generated = tree_ui::VisibilityTreeDemo::new();
    actual.invoke("initialize", &[]).unwrap();
    generated.invoke_initialize();
    let path = [1];
    let scene = actual.try_render().unwrap();
    let generated_scene = generated.render_shared();
    let count = scene
        .at_path(&path)
        .unwrap()
        .list_view()
        .metrics
        .unwrap()
        .row_count;
    assert!(count > 1);
    let wanted = actual.list_rows(&path, 1..count);
    assert_eq!(wanted.len(), count - 1);
    let actual_rows = actual.list_rows(&path, 1..usize::MAX);
    let generated_rows = generated.list_rows(&path, 1..usize::MAX);
    assert_eq!(actual_rows.len(), wanted.len());
    assert_eq!(generated_rows.len(), wanted.len());
    for ((actual, generated), expected) in actual_rows.iter().zip(&generated_rows).zip(&wanted) {
        assert_same_scene(actual, expected);
        assert_same_scene(actual, generated);
    }

    actual
        .set("query", "Release notes".to_owned().into())
        .unwrap();
    generated.set_query("Release notes".into());
    let visible = actual.list_rows(&path, 0..usize::MAX);
    assert!(!visible.is_empty() && visible.len() < count);
    let from_old_scene = scene.list_rows_at(&path, 0..usize::MAX);
    let from_old_generated = generated_scene.list_rows_at(&path, 0..usize::MAX);
    assert!(from_old_scene.is_empty());
    assert!(from_old_generated.is_empty());
    let generated_rows = generated.list_rows(&path, 0..usize::MAX);
    assert_eq!(generated_rows.len(), visible.len());
    for (actual, generated) in visible.iter().zip(&generated_rows) {
        assert_same_scene(actual, generated);
    }
}

#[test]
fn tree_filter_and_branch_changes_preserve_identity_and_reject_hidden_edits() {
    use tree_ui::VisibilityTreeDemo;
    use xrack_layout::{Interaction, Size};

    let mut actual = interpret_tree_fixture("VisibilityTreeDemo");
    let mut expected = VisibilityTreeDemo::new();
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected records")
    };
    let model = records.model();
    let expected_model = expected.model_records();
    let size = Size::new(540.0, 312.0);
    let input = Interaction::default();
    let path = [1];
    actual.invoke("initialize", &[]).unwrap();
    expected.invoke_initialize();
    actual.invoke("select-source", &[Value::Int(2)]).unwrap();
    expected.invoke_select_source(2);
    assert_eq!(
        actual.get("current"),
        Ok(Value::Int(expected.get_current()))
    );
    assert_eq!(actual.get("current"), Ok(Value::Int(3)));
    let (before, _) = prepare_list(&actual, &input, size);
    let (expected_before, _) = prepare_list(&expected, &input, size);
    assert_eq!(tree_keys(&before, &path), [1, 2, 3, 4, 5]);
    let leaf = model.row_key(2).unwrap();
    let field = ["visibility".into(), "shown".into()];
    let set_shown = |shown| {
        let row = model
            .row(1)
            .unwrap()
            .with_field(&field, Value::Bool(shown))
            .unwrap();
        assert!(model.set_row(1, row));
        let mut row = expected_model.row(1).unwrap();
        row.visibility.shown = shown;
        assert!(expected_model.set_row(1, row));
    };
    set_shown(false);
    let leaf_path = [1, 2, 0, 0];
    assert!(!actual.commit_table_cell(&before, &leaf_path, "Plan document", "Stale edit".into()));
    assert!(!expected.commit_table_cell(
        &expected_before,
        &leaf_path,
        "Plan document",
        "Stale edit".into()
    ));
    let (hidden, _) = prepare_list(&actual, &input, size);
    let (expected_hidden, _) = prepare_list(&expected, &input, size);
    assert_eq!(tree_keys(&hidden, &path), [1, 4, 5]);
    assert_eq!(
        tree_keys(&hidden, &path),
        tree_keys(&expected_hidden, &path)
    );
    assert_eq!(actual.get("visible-index"), Ok(Value::Int(-1)));
    set_shown(true);
    actual.set("branch-root", Value::Int(1)).unwrap();
    expected.set_branch_root(1);
    actual.set("query", "Plan".to_owned().into()).unwrap();
    expected.set_query("Plan".into());
    let (filtered, _) = prepare_list(&actual, &input, size);
    let (expected_filtered, _) = prepare_list(&expected, &input, size);
    assert_eq!(tree_keys(&filtered, &path), [2, 3]);
    assert_eq!(
        tree_keys(&filtered, &path),
        tree_keys(&expected_filtered, &path)
    );
    let node = filtered.at_path(&path).unwrap();
    assert!(node.tree_view().snapshot.as_ref().unwrap().is_filtering());
    assert_eq!(
        node.tree_view().selection.as_ref().unwrap().get(&3),
        Some(&leaf)
    );
    assert_eq!(
        actual.get("visible-index"),
        Ok(Value::Int(expected.get_visible_index()))
    );
    assert_eq!(
        actual.get("source-index"),
        Ok(Value::Int(expected.get_source_index()))
    );

    actual.set("query", String::new().into()).unwrap();
    expected.set_query(String::new());
    actual.set("branch-root", Value::Int(-1)).unwrap();
    expected.set_branch_root(-1);
    actual
        .set(
            "records",
            Value::RecordList(xrack_runtime::RecordList::new(
                "VisibilityBranch",
                model.snapshot(),
            )),
        )
        .unwrap();
    expected.set_records(expected_model.snapshot());
    let (replaced, _) = prepare_list(&actual, &input, size);
    let (expected_replaced, _) = prepare_list(&expected, &input, size);
    assert_eq!(tree_keys(&replaced, &path), [1, 5]);
    assert_eq!(
        tree_keys(&replaced, &path),
        tree_keys(&expected_replaced, &path)
    );
    assert!(
        replaced
            .at_path(&path)
            .unwrap()
            .tree_view()
            .selection
            .as_ref()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn tree_cell_stops_reading_descendants_when_the_row_invalidates_input() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TreeEditScopeParity")
        .unwrap();
    let mut compiled = expressions_ui::TreeEditScopeParity::new();
    let input = xrack_layout::Interaction::default();
    let size = xrack_layout::Size::new(320.0, 200.0);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    let path = [0, 0, 0, 0];
    assert_eq!(actual.at_path(&path).unwrap().kind, ItemKind::TreeCell);
    assert_same_scene(&actual, &expected);

    let actual_reads = Rc::new(Cell::new(0));
    let compiled_reads = Rc::new(Cell::new(0));
    interpreted
        .on("cell-enabled", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    compiled.on_cell_enabled({
        let reads = compiled_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            true
        }
    });
    interpreted
        .on("row-visible", {
            let owner = interpreted.as_weak();
            Rc::new(move |_| {
                owner.upgrade().unwrap().set("shown", false.into()).unwrap();
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    compiled.on_row_visible({
        let owner = compiled.as_weak();
        move || {
            owner.upgrade().unwrap().set_shown(false);
            true
        }
    });
    assert!(!interpreted.commit_table_cell(&actual, &path, "original", "discard".into()));
    assert!(!compiled.commit_table_cell(&expected, &path, "original", "discard".into()));
    assert_eq!((actual_reads.get(), compiled_reads.get()), (0, 0));
    let rows = interpreted.record_model("rows").unwrap();
    let label = || rows.model().row(0).unwrap().field("label").cloned();
    assert_eq!(label(), Some("original".to_owned().into()));
    assert_eq!(compiled.get_rows()[0].label, "original");

    interpreted
        .on("row-visible", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    compiled.on_row_visible(|| true);
    interpreted.set("shown", true.into()).unwrap();
    compiled.set_shown(true);
    assert!(interpreted.commit_table_cell(&actual, &path, "original", "saved".into()));
    assert!(compiled.commit_table_cell(&expected, &path, "original", "saved".into()));
    assert_eq!((actual_reads.get(), compiled_reads.get()), (1, 1));
    assert_eq!(label(), Some("saved".to_owned().into()));
    assert_eq!(compiled.get_rows()[0].label, "saved");
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn tree_delegate_edit_and_callback_use_the_source_row() {
    use tree_ui::DelegateTreeDemo;
    use xrack_layout::{Interaction, Size};

    let mut actual = interpret_tree_fixture("DelegateTreeDemo");
    let mut expected = DelegateTreeDemo::new();
    let size = Size::new(360.0, 250.0);
    let input = Interaction::default();
    let (before, _) = prepare_list(&actual, &input, size);
    let (expected_before, _) = prepare_list(&expected, &input, size);
    assert!(actual.control_at(&before, &[0], tree_disclosure(&before, &[0], 1, true)));
    assert!(expected.control_at(
        &expected_before,
        &[0],
        tree_disclosure(&expected_before, &[0], 1, true)
    ));
    let (expanded, _) = prepare_list(&actual, &input, size);
    let (expected_expanded, _) = prepare_list(&expected, &input, size);
    let editor = [0, 1, 0, 0, 0, 0];
    assert_eq!(
        expanded.at_path(&editor).unwrap().text("text"),
        Some("Child record")
    );
    assert!(actual.edit_at(&expanded, &editor, "Edited".into()));
    assert!(expected.edit_at(&expected_expanded, &editor, "Edited".into()));
    assert!(actual.dispatch_at(&expanded, &editor, "accepted"));
    assert!(expected.dispatch_at(&expected_expanded, &editor, "accepted"));
    assert_eq!(
        actual.get("committed-index"),
        Ok(Value::Int(expected.get_committed_index()))
    );
    assert_eq!(actual.get("committed-index"), Ok(Value::Int(0)));
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected records")
    };
    assert_eq!(
        records.model().row(0).unwrap().field("label"),
        Some(&Value::String(
            expected.model_records().row(0).unwrap().label
        ))
    );

    assert!(actual.control_at(&expanded, &[0], tree_disclosure(&expanded, &[0], 1, false)));
    assert!(expected.control_at(
        &expected_expanded,
        &[0],
        tree_disclosure(&expected_expanded, &[0], 1, false)
    ));
    assert_eq!(
        [
            actual.edit_at(&expanded, &editor, "stale edit".into()),
            expected.edit_at(&expected_expanded, &editor, "stale edit".into()),
        ],
        [false, false]
    );
    assert!(!actual.dispatch_at(&expanded, &editor, "accepted"));
    assert!(!expected.dispatch_at(&expected_expanded, &editor, "accepted"));
    assert_eq!(
        records.model().row(0).unwrap().field("label"),
        Some(&"Edited".to_owned().into())
    );
    assert_eq!(expected.model_records().row(0).unwrap().label, "Edited");
    assert_eq!(actual.take_error(), None);

    let (collapsed, _) = prepare_list(&actual, &input, size);
    let (expected_collapsed, _) = prepare_list(&expected, &input, size);
    assert!(actual.control_at(&collapsed, &[0], tree_disclosure(&collapsed, &[0], 1, true)));
    assert!(expected.control_at(
        &expected_collapsed,
        &[0],
        tree_disclosure(&expected_collapsed, &[0], 1, true)
    ));
    let (reopened, _) = prepare_list(&actual, &input, size);
    let (expected_reopened, _) = prepare_list(&expected, &input, size);
    assert!(actual.edit_at(&reopened, &editor, "Edited again".into()));
    assert!(expected.edit_at(&expected_reopened, &editor, "Edited again".into()));
    assert_eq!(
        records.model().row(0).unwrap().field("label"),
        Some(&Value::String(
            expected.model_records().row(0).unwrap().label
        ))
    );
}

#[test]
fn tree_row_height_projection_keeps_topology_cached() {
    use std::sync::Arc;
    use tree_ui::SizedTreeDemo;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{Length, ListMetrics};

    let mut actual = interpret_tree_fixture("SizedTreeDemo");
    let mut expected = SizedTreeDemo::new();
    let size = Size::new(320.0, 240.0);
    let input = Interaction::default();
    let (before, _) = prepare_list(&actual, &input, size);
    let (expected_before, _) = prepare_list(&expected, &input, size);
    assert!(actual.control_at(&before, &[0], tree_disclosure(&before, &[0], 1, true)));
    assert!(expected.control_at(
        &expected_before,
        &[0],
        tree_disclosure(&expected_before, &[0], 1, true)
    ));
    let (expanded, _) = prepare_list(&actual, &input, size);
    let (expected_expanded, _) = prepare_list(&expected, &input, size);
    let node = expanded.child_at(0).unwrap();
    assert_eq!(ListMetrics::row_height_at(node, 1), 76.0);
    assert_eq!(
        ListMetrics::row_height_at(expected_expanded.child_at(0).unwrap(), 1),
        76.0
    );
    let tree = node.tree_view().snapshot.as_ref().unwrap().clone();
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected records")
    };
    let model = records.model();
    let row = model
        .row(1)
        .unwrap()
        .with_field(&["height".into()], Length(92.0).into())
        .unwrap();
    assert!(model.set_row(1, row));
    let (updated, _) = prepare_list(&actual, &input, size);
    let node = updated.child_at(0).unwrap();
    assert_eq!(ListMetrics::row_height_at(node, 1), 92.0);
    assert!(Arc::ptr_eq(
        &tree,
        node.tree_view().snapshot.as_ref().unwrap()
    ));
}

#[test]
fn queued_tree_scroll_tracks_source_identity_across_expansion_and_insertion() {
    use tree_ui::{BranchVisibility, VisibilityBranch, VisibilityTreeDemo};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::ScrollRequests;

    let actual = interpret_tree_fixture("VisibilityTreeDemo");
    let mut expected = VisibilityTreeDemo::new();
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected records")
    };
    let model = records.model();
    let expected_model = expected.model_records();
    let key_field = ["key".into()];
    let label_field = ["label".into()];
    let dynamic = |key, label: &str| {
        model
            .row(0)
            .unwrap()
            .with_field(&key_field, Value::Int(key))
            .unwrap()
            .with_field(&label_field, Value::String(label.into()))
            .unwrap()
    };
    let compiled = |key, label: &str| VisibilityBranch {
        key,
        parent: -1,
        label: label.into(),
        visibility: BranchVisibility { shown: true },
    };
    for key in 6..40 {
        model.push(dynamic(key, "Row"));
        expected_model.push(compiled(key, "Row"));
    }
    let key = model.row_key(2).unwrap();
    let expected_key = expected_model.row_key(2).unwrap();
    let requests = ScrollRequests::default();
    let expected_requests = ScrollRequests::default();
    {
        let _active = requests.enter();
        actual.invoke("locate-source", &[Value::Int(2)]).unwrap();
    }
    {
        let _active = expected_requests.enter();
        expected.invoke_locate_source(2);
    }
    actual.invoke("initialize", &[]).unwrap();
    expected.invoke_initialize();
    assert!(model.insert(0, dynamic(100, "Inserted")));
    assert!(expected_model.insert(0, compiled(100, "Inserted")));
    let size = Size::new(540.0, 312.0);
    let mut input = Interaction::default();
    let mut expected_input = Interaction::default();
    let (scene, layout) = prepare_list(&actual, &input, size);
    let (expected_scene, expected_layout) = prepare_list(&expected, &expected_input, size);
    assert!(input.apply_scroll_requests(&scene, &layout, requests.drain()));
    assert!(expected_input.apply_scroll_requests(
        &expected_scene,
        &expected_layout,
        expected_requests.drain()
    ));
    let (scene, layout) = prepare_list(&actual, &input, size);
    let (expected_scene, expected_layout) = prepare_list(&expected, &expected_input, size);
    assert_eq!(scene.at_path(&[1, 0]).unwrap().row_key, Some(key));
    assert_eq!(
        expected_scene.at_path(&[1, 0]).unwrap().row_key,
        Some(expected_key)
    );
    let offset = layout.at_path(&[1]).unwrap().scroll.unwrap().offset;
    assert_eq!(
        offset,
        expected_layout
            .at_path(&[1])
            .unwrap()
            .scroll
            .unwrap()
            .offset
    );
    assert_eq!(offset, 84.0);
}

#[test]
fn tree_numeric_edits_sample_view_state_once_per_input() {
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, SpinAction};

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
    let hidden = Rc::new(Cell::new(false));
    let reads = Rc::new(Cell::new(0));
    let compiled_reads = Rc::new(Cell::new(0));
    interpreted
        .on("tree-hidden", {
            let hidden = hidden.clone();
            let reads = reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(hidden.get().into()))
            })
        })
        .unwrap();
    compiled.on_tree_hidden({
        let hidden = hidden.clone();
        let reads = compiled_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            hidden.get()
        }
    });
    let input = Interaction::default();
    let size = Size::new(480.0, 250.0);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    reads.set(0);
    compiled_reads.set(0);
    let path = [1, 0, 0, 0];
    for (blocked, allowed) in [(true, false), (false, true)] {
        hidden.set(blocked);
        let spin = ControlAction::Spin(SpinAction::Increase);
        assert_eq!(interpreted.control_at(&actual, &path, spin), allowed);
        assert_eq!(compiled.control_at(&expected, &path, spin), allowed);
        assert_eq!((reads.replace(0), compiled_reads.replace(0)), (1, 1));
    }
    let rows = interpreted.record_model("rows").unwrap();
    assert_eq!(
        rows.model().row(0).unwrap().field("amount"),
        Some(&Value::Int(11))
    );
    assert_eq!(compiled.model_rows().row(0).unwrap().amount, 11);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn stale_tree_numeric_edits_skip_control_settings() {
    use expressions_ui::RowSpinOptionsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut actual = program.create("RowSpinOptionsParity").unwrap();
    let mut expected = RowSpinOptionsParity::new();
    let input = Interaction::default();
    let size = Size::new(480.0, 250.0);
    let old_actual = prepare_list(&actual, &input, size).0;
    let old_expected = prepare_list(&expected, &input, size).0;
    let reads = Rc::new(Cell::new(0));
    let compiled_reads = Rc::new(Cell::new(0));
    actual
        .on("read-limit", {
            let reads = reads.clone();
            Rc::new(move |args| {
                reads.set(reads.get() + 1);
                Ok(args.first().cloned())
            })
        })
        .unwrap();
    expected.on_read_limit({
        let reads = compiled_reads.clone();
        move |limit| {
            reads.set(reads.get() + 1);
            limit
        }
    });
    let records = actual.record_model("rows").unwrap();
    let model = records.model();
    let row = model
        .row(0)
        .unwrap()
        .with_field(&["amount".into()], 12_i64.into())
        .unwrap();
    assert!(model.set_row(0, row));
    let generated = expected.model_rows();
    let mut row = generated.row(0).unwrap();
    row.amount = 12;
    assert!(generated.set_row(0, row));

    let path = [1, 0, 0, 0];
    let action = ControlAction::Spin(SpinAction::Increase);
    assert!(!actual.control_at(&old_actual, &path, action));
    assert!(!expected.control_at(&old_expected, &path, action));
    assert_eq!((reads.get(), compiled_reads.get()), (0, 0));
    assert_eq!(model.row(0).unwrap().field("amount"), Some(&Value::Int(12)));
    assert_eq!(generated.row(0).unwrap().amount, 12);
    let current_actual = prepare_list(&actual, &input, size).0;
    let current_expected = prepare_list(&expected, &input, size).0;
    assert!(actual.control_at(&current_actual, &path, action));
    assert!(expected.control_at(&current_expected, &path, action));
    assert_eq!(model.row(0).unwrap().field("amount"), Some(&Value::Int(13)));
    assert_eq!(generated.row(0).unwrap().amount, 13);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tree_source_selection_cancels_if_cursor_read_removes_the_target() {
    use std::{cell::Cell, rc::Rc};

    let (actual, mut generated) = tree_input_fixture();
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected a record model");
    };
    actual
        .on("read-key", {
            let model = Cell::new(Some(records.model().clone()));
            Rc::new(move |_| {
                if let Some(model) = model.take() {
                    assert!(model.remove(1).is_some());
                }
                Ok(Some((-1_i64).into()))
            })
        })
        .unwrap();
    generated.on_read_key({
        let model = Cell::new(Some(generated.model_records()));
        move || {
            if let Some(model) = model.take() {
                assert!(model.remove(1).is_some());
            }
            -1
        }
    });

    actual.invoke("select-source", &[1_i64.into()]).unwrap();
    generated.invoke_select_source(1);
    assert_eq!(actual.get("current"), Ok((-1_i64).into()));
    assert_eq!(generated.get_current(), -1);
    assert_eq!(actual.get("changes"), Ok(0_i64.into()));
    assert_eq!(generated.get_changes(), 0);

    actual.invoke("select-source", &[1_i64.into()]).unwrap();
    generated.invoke_select_source(1);
    assert_eq!(actual.get("current"), Ok(3_i64.into()));
    assert_eq!(generated.get_current(), 3);
    assert_eq!(actual.get("changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_changes(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tree_collapse_cancels_when_the_current_key_read_changes_the_model() {
    use std::{cell::Cell, rc::Rc};

    let (actual, mut generated) = tree_input_fixture();
    actual.invoke("expand-root", &[]).unwrap();
    generated.invoke_expand_root();
    let Value::RecordList(records) = actual.get("records").unwrap() else {
        panic!("expected a record model");
    };
    actual
        .on("read-key", {
            let model = Cell::new(Some(records.model().clone()));
            Rc::new(move |_| {
                if let Some(model) = model.take() {
                    assert!(model.remove(2).is_some());
                }
                Ok(Some(11_i64.into()))
            })
        })
        .unwrap();
    generated.on_read_key({
        let model = Cell::new(Some(generated.model_records()));
        move || {
            if let Some(model) = model.take() {
                assert!(model.remove(2).is_some());
            }
            11
        }
    });

    actual.invoke("collapse-root", &[]).unwrap();
    generated.invoke_collapse_root();
    assert_eq!(tree_keys(&actual.render(), &[0]), [1, 11, 2]);
    assert_eq!(tree_keys(&generated.render(), &[0]), [1, 11, 2]);
    assert_eq!(actual.get("collapses"), Ok(0_i64.into()));
    assert_eq!(generated.get_collapses(), 0);

    actual.invoke("collapse-root", &[]).unwrap();
    generated.invoke_collapse_root();
    assert_eq!(tree_keys(&actual.render(), &[0]), [1, 2]);
    assert_eq!(tree_keys(&generated.render(), &[0]), [1, 2]);
    for (name, expected) in [
        ("current", generated.get_current()),
        ("current-at-collapse", generated.get_current_at_collapse()),
        ("changes", generated.get_changes()),
        ("collapses", generated.get_collapses()),
    ] {
        assert_eq!(expected, 1, "{name}");
        assert_eq!(actual.get(name), Ok(expected.into()), "{name}");
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn host_tree_commands_match_generated_snapshots_and_callbacks() {
    use xrack_runtime::TreeCommand::{Collapse, Expand};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let text = rename_mlir_view_key(
        &preview.module.to_mlir(),
        "TreeInputParity",
        "branches",
        "tree-key",
    );
    let mut interpreted = xrack_interpreter::load_mlir(&text)
        .unwrap()
        .create("TreeInputParity")
        .unwrap();
    let mut generated = expressions_ui::TreeInputParity::new();
    assert!(interpreted.tree_snapshot("tree-key").is_err());
    assert!(generated.tree_snapshot("tree-key").is_none());
    let id = "branches";
    interpreted.set("current", 11_i64.into()).unwrap();
    generated.set_current(11);

    for (command, changed, keys) in [
        (Expand(1), true, &[1, 11, 2, 3][..]),
        (Expand(1), false, &[1, 11, 2, 3]),
        (Collapse(1), true, &[1, 2, 3]),
        (Collapse(99), false, &[1, 2, 3]),
    ] {
        assert_eq!(interpreted.command_tree(id, command), Ok(changed));
        assert_eq!(generated.command_tree(id, command), changed);
        let interpreted = interpreted.tree_snapshot(id).unwrap();
        let generated = generated.tree_snapshot(id).unwrap();
        for snapshot in [&interpreted, &generated] {
            assert!(
                snapshot
                    .rows()
                    .iter()
                    .map(|item| item.key)
                    .eq(keys.iter().copied())
            );
        }
        assert_eq!(interpreted.is_expanded(1), generated.is_expanded(1));
    }
    assert_eq!(generated.get_current(), 1);
    assert_eq!(generated.get_current_at_collapse(), 1);
    for (name, value) in [
        ("current", generated.get_current()),
        ("current-at-collapse", generated.get_current_at_collapse()),
        ("changes", generated.get_changes()),
        ("expansions", generated.get_expansions()),
        ("collapses", generated.get_collapses()),
    ] {
        assert_eq!(value, 1, "{name}");
        assert_eq!(interpreted.get(name), Ok(value.into()), "{name}");
    }
    assert!(interpreted.tree_snapshot("root").is_err());
    assert!(interpreted.command_tree("missing", Expand(1)).is_err());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn branch_drop_moves_the_entire_subtree_in_both_backends() {
    use std::rc::Rc;
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::{DragAction, RecordValue, TreeSnapshot};
    let mut compiled = tree_ui::BranchMoveDemo::new();
    let mut interpreted = interpret_tree_fixture("BranchMoveDemo");
    compiled.invoke_initialize();
    interpreted.invoke("initialize", &[]).unwrap();
    let resolve = |tree: &TreeSnapshot, key| tree.rows()[tree.visible_index(key).unwrap()];
    let weak = compiled.as_weak();
    compiled.on_move_into(move |from, to| {
        let ui = weak.upgrade().unwrap();
        let tree = ui.tree_snapshot("directory").unwrap();
        tree.reparent(
            &ui.model_files(),
            resolve(&tree, from),
            (to != -1).then(|| resolve(&tree, to)),
            |file| (file.key, file.parent),
            |file, parent| file.parent = parent,
        )
    });
    let weak = interpreted.as_weak();
    interpreted
        .on(
            "move-into",
            Rc::new(move |args| {
                let [Value::Int(from), Value::Int(to)] = args else {
                    panic!("invalid move request")
                };
                let ui = weak.upgrade().unwrap();
                let tree = ui.tree_snapshot("directory").unwrap();
                let list = ui.record_model("files").unwrap();
                let roles = |file: &RecordValue| {
                    let (Some(Value::Int(key)), Some(Value::Int(parent))) =
                        (file.field("key"), file.field("parent"))
                    else {
                        panic!("invalid tree row")
                    };
                    (*key, *parent)
                };
                let moved = tree.reparent(
                    list.model(),
                    resolve(&tree, *from),
                    (*to != -1).then(|| resolve(&tree, *to)),
                    roles,
                    |file, parent| {
                        *file = file.with_field(&["parent".into()], parent.into()).unwrap();
                    },
                );
                Ok(Some(moved.into()))
            }),
        )
        .unwrap();

    fn drag(ui: &mut impl Component, from: i64, to: i64) {
        let mut input = Interaction::default();
        let size = Size::new(520., 428.);
        let (scene, layout) = prepare_list(ui, &input, size);
        let point = |key| {
            if key == -1 {
                return Point { x: 180., y: 379. };
            }
            let tree = scene.children[1].tree_view().snapshot.as_deref().unwrap();
            let item = layout
                .at_path(&[1, tree.visible_index(key).unwrap()])
                .unwrap();
            Point {
                x: 180.,
                y: item.bounds.y + 16.,
            }
        };
        let start = point(from);
        let end = point(to);
        input.pointer_move(&scene, &layout, start);
        input.pointer_press_in_scene(&scene, &layout);
        input.arm_drag(&scene, &layout, start);
        let action = Some(DragAction::Move);
        let motion = input.drag_motion(&scene, &layout, end, action);
        assert!(motion.captured, "start {start:?} end {end:?}");
        for event in motion.events {
            event.apply(ui, &scene);
        }
        let (scene, layout) = prepare_list(ui, &input, size);
        let release = input.finish_drag(&scene, &layout, end, action);
        assert!(release.captured);
        for event in release.events {
            event.apply(ui, &scene);
        }
    }
    for (source, target, count, expected) in [
        (1, 2, 0, vec![1, 2, 3, 4, 5, 6]),
        (2, 5, 1, vec![1, 4, 5, 2, 3, 6]),
        (2, -1, 2, vec![1, 4, 2, 3, 5, 6]),
    ] {
        drag(&mut compiled, source, target);
        drag(&mut interpreted, source, target);
        assert_eq!(interpreted.take_error(), None);
        assert_eq!(compiled.get_moves(), count, "{source} -> {target}");
        assert_eq!(interpreted.get("moves").unwrap(), Value::Int(count));
        assert_eq!(compiled.get_dragging(), -1);
        let aot = compiled.render_shared();
        let live = interpreted.render_shared();
        assert_eq!(tree_keys(&aot, &[1]), expected);
        assert_eq!(tree_keys(&live, &[1]), expected);
        assert_same_scene(&live, &aot);
    }
}
