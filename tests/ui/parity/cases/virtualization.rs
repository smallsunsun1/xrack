use crate::*;

#[test]
fn host_bound_models_keep_row_keys_and_reset_to_the_declared_defaults() {
    use expressions_ui::{CallbackSnapshotRow, ListEqualityBindings};
    use xrack_runtime::{
        ListModel, PointerEvent, PointerEventKind, PointerHandle, RecordList, RecordValue, VecModel,
    };

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ListEqualityBindings")
        .unwrap();
    let mut generated = ListEqualityBindings::new();
    let row = |text: &str| {
        RecordValue::new(
            "CallbackSnapshotRow",
            [("text".into(), text.to_owned().into())].into(),
        )
    };
    let dynamic_rows = VecModel::from(vec![row("before")]);
    let compiled_rows = VecModel::from(vec![CallbackSnapshotRow {
        text: "before".into(),
    }]);
    let dynamic_key = dynamic_rows.row_key(0).unwrap();
    let compiled_key = compiled_rows.row_key(0).unwrap();
    actual
        .set(
            "rows",
            Value::RecordList(RecordList::from_model(
                "CallbackSnapshotRow",
                dynamic_rows.clone(),
            )),
        )
        .unwrap();
    generated.bind_model_rows(compiled_rows.clone());

    let pointer = PointerHandle::default();
    let points = pointer.touch_points();
    actual
        .set("points", Value::TouchPoints(points.clone()))
        .unwrap();
    generated.bind_model_points(points.clone());
    assert!(actual.record_model("points").is_err());
    assert!(actual.touch_points_model("rows").is_err());
    let check = || {
        let rows = actual.record_model("rows").unwrap();
        assert_eq!(rows.model(), &dynamic_rows);
        assert_eq!(rows.model().row_key(0), Some(dynamic_key));
    };
    check();
    assert_eq!(generated.model_rows(), compiled_rows);
    assert_eq!(generated.model_rows().row_key(0), Some(compiled_key));
    assert_eq!(actual.touch_points_model("points").unwrap(), points);
    assert_eq!(generated.model_points(), points);
    assert_same_scene(&actual.render(), &generated.render());

    let actual_cache = xrack_runtime::Property::default();
    let expected_cache = xrack_runtime::Property::default();
    let snapshot = || {
        let Value::RecordList(rows) = actual_cache.get(|| actual.get_snapshot("rows").unwrap())
        else {
            panic!("expected a record-list snapshot");
        };
        rows
    };
    let original = snapshot();
    let expected_original = expected_cache.get(|| generated.get_rows());
    assert_ne!(original.model(), &dynamic_rows);
    assert_eq!(
        original.model().snapshot(),
        vec![row(&expected_original[0].text)]
    );

    assert!(dynamic_rows.set_row(0, row("edited")));
    assert!(compiled_rows.set_row(
        0,
        CallbackSnapshotRow {
            text: "edited".into()
        }
    ));
    pointer.publish_event(&PointerEvent {
        kind: PointerEventKind::Down,
        is_touch: true,
        touch_finger_id: 1,
        ..Default::default()
    });
    check();
    assert!(actual_cache.is_dirty());
    assert!(expected_cache.is_dirty());
    let expected_snapshot = expected_cache.get(|| generated.get_rows());
    assert_eq!(
        snapshot().model().snapshot(),
        vec![row(&expected_snapshot[0].text)]
    );
    assert_eq!(original.model().snapshot(), vec![row("before")]);
    let Value::TouchPoints(snapshot_points) = actual.get_snapshot("points").unwrap() else {
        panic!("expected a touch-point snapshot");
    };
    assert_ne!(snapshot_points, points);
    assert_eq!(snapshot_points.snapshot(), generated.get_points());
    assert_eq!(
        actual.get_snapshot("strings"),
        Ok(Value::StringList(generated.get_strings()))
    );
    assert_eq!(generated.model_rows().row_key(0), Some(compiled_key));
    let touch_key = points.row_key(0);
    assert_eq!(
        actual.touch_points_model("points").unwrap().row_key(0),
        touch_key
    );
    assert_eq!(generated.model_points().row_key(0), touch_key);
    assert_same_scene(&actual.render(), &generated.render());
    assert_eq!(actual.get("different-rows"), Ok(true.into()));
    assert_eq!(actual.get("no-points"), Ok(false.into()));

    actual
        .set(
            "rows",
            Value::RecordList(RecordList::new("CallbackSnapshotRow", vec![row("before")])),
        )
        .unwrap();
    actual.reset("points").unwrap();
    generated.set_rows(vec![CallbackSnapshotRow {
        text: "before".into(),
    }]);
    generated.reset_points();
    assert_ne!(
        actual.record_model("rows").unwrap().model().row_key(0),
        Some(dynamic_key)
    );
    assert_ne!(generated.model_rows().row_key(0), Some(compiled_key));
    assert_eq!(actual.touch_points_model("points").unwrap().row_count(), 0);
    assert_eq!(generated.model_points().row_count(), 0);
    assert_same_scene(&actual.render(), &generated.render());
    assert_eq!(actual.get("different-rows"), Ok(false.into()));
    assert_eq!(actual.get("no-points"), Ok(true.into()));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn projected_virtual_rows_use_the_model_that_produced_their_indices() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for view in [0, 1] {
        let actual = program.create("VirtualModelSampleParity").unwrap();
        let mut compiled = expressions_ui::VirtualModelSampleParity::new();
        let actual_scene = actual.try_render().unwrap();
        let compiled_scene = compiled.render_shared();
        let actual_reads = Rc::new(RefCell::new(Vec::new()));
        let compiled_reads = Rc::new(RefCell::new(Vec::new()));
        actual
            .on("sample", {
                let owner = actual.as_weak();
                let reads = actual_reads.clone();
                Rc::new(move |args| {
                    let [Value::Int(revision), rows] = args else {
                        unreachable!()
                    };
                    reads.borrow_mut().push(*revision);
                    owner
                        .upgrade()
                        .unwrap()
                        .set("revision", (revision + 1).into())
                        .unwrap();
                    Ok(Some(rows.clone()))
                })
            })
            .unwrap();
        compiled.on_sample({
            let owner = compiled.as_weak();
            let reads = compiled_reads.clone();
            move |revision, rows| {
                reads.borrow_mut().push(revision);
                owner.upgrade().unwrap().set_revision(revision + 1);
                rows
            }
        });
        for (revision, label) in [(0, "first"), (1, "second")] {
            let rows = |scene: &Node| {
                scene.children[view]
                    .list_row_renderer()
                    .unwrap()
                    .render(0..1)
            };
            let interpreted = rows(&actual_scene);
            let generated = rows(&compiled_scene);
            assert_eq!(actual_reads.take(), [revision], "interpreted view {view}");
            assert_eq!(compiled_reads.take(), [revision], "generated view {view}");
            assert_eq!(interpreted[0].children[0].text("text"), Some(label));
            assert_same_scene(&interpreted[0], &generated[0]);
        }
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn virtual_views_skip_row_bindings_when_the_scene_order_is_stale() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for replace in [false, true] {
        let actual = program.create("VirtualSceneOrderParity").unwrap();
        let mut generated = expressions_ui::VirtualSceneOrderParity::new();
        let scenes = [actual.render_shared(), generated.render_shared()];
        let records = actual.record_model("rows").unwrap();
        let generated_rows = generated.model_rows();
        if replace {
            let model = RecordList::new("VirtualSceneRow", vec![records.model().row(1).unwrap()]);
            actual.set("rows", Value::RecordList(model)).unwrap();
            generated.bind_model_rows(VecModel::from(vec![generated_rows.row(1).unwrap()]));
        } else {
            assert!(records.model().sort_by(|left, right| {
                let id = |row: &xrack_runtime::RecordValue| match row.field("id") {
                    Some(Value::Int(id)) => *id,
                    _ => unreachable!(),
                };
                id(right).cmp(&id(left))
            }));
            assert!(generated_rows.sort_by(|left, right| right.id.cmp(&left.id)));
        }
        let reads = Rc::new(Cell::new(0));
        actual
            .on("row-text", {
                let reads = reads.clone();
                Rc::new(move |args| {
                    reads.set(reads.get() + 1);
                    Ok(args.first().cloned())
                })
            })
            .unwrap();
        generated.on_row_text({
            let reads = reads.clone();
            move |text| {
                reads.set(reads.get() + 1);
                text
            }
        });
        for (ui, stale) in [&actual as &dyn Component, &generated]
            .into_iter()
            .zip(scenes)
        {
            for view in 0..5 {
                assert!(
                    stale.list_rows_at(&[view], 0..2).is_empty(),
                    "view {view}, replace={replace}"
                );
            }
            assert_eq!(reads.replace(0), 0);
            for view in 0..5 {
                let rows = ui.list_rows(&[view], 0..2);
                assert_eq!(rows.len(), if replace { 1 } else { 2 });
                let label = if view < 3 {
                    &rows[0]
                } else {
                    &rows[0].children[0]
                };
                assert_eq!(label.text("text"), Some("second"));
            }
            assert!(reads.replace(0) > 0);
        }
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn virtual_row_rendering_stops_when_a_row_binding_removes_its_source() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for view in [0, 1, 3, 4] {
        let interpreted = program.create("VirtualSceneOrderParity").unwrap();
        let mut generated = expressions_ui::VirtualSceneOrderParity::new();
        let scenes = [interpreted.render_shared(), generated.render_shared()];
        let reads = Rc::new(Cell::new(0));
        let actual_model = interpreted.record_model("rows").unwrap().model().clone();
        let expected_model = generated.model_rows();
        let original_keys = [actual_model.row_key(1), expected_model.row_key(1)];
        interpreted
            .on("row-text", {
                let reads = reads.clone();
                Rc::new(move |args| {
                    reads.set(reads.get() + 1);
                    if actual_model.len() > 1 {
                        assert!(actual_model.remove(0).is_some());
                    }
                    Ok(args.first().cloned())
                })
            })
            .unwrap();
        generated.on_row_text({
            let reads = reads.clone();
            move |text| {
                reads.set(reads.get() + 1);
                if expected_model.len() > 1 {
                    assert!(expected_model.remove(0).is_some());
                }
                text
            }
        });
        for scene in scenes {
            assert!(scene.list_rows_at(&[view], 0..2).is_empty(), "view {view}");
            assert_eq!(reads.replace(0), 1);
        }
        for (ui, key) in [&interpreted as &dyn Component, &generated]
            .into_iter()
            .zip(original_keys)
        {
            let rows = ui.list_rows(&[view], 0..2);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].row_key, key);
            let label = if view < 2 {
                &rows[0]
            } else {
                &rows[0].children[0]
            };
            assert_eq!(label.text("text"), Some("second"));
            assert_eq!(reads.replace(0), 1);
        }
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn virtual_row_rendering_stops_when_a_row_binding_replaces_its_model() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for view in [0, 1, 3, 4] {
        let interpreted = program.create("VirtualSceneOrderParity").unwrap();
        let mut generated = expressions_ui::VirtualSceneOrderParity::new();
        let scenes = [interpreted.render_shared(), generated.render_shared()];
        let old = interpreted.record_model("rows").unwrap();
        let old_generated = generated.model_rows();
        let replacement = RecordList::new("VirtualSceneRow", vec![old.model().row(1).unwrap()]);
        let generated_replacement = VecModel::from(vec![old_generated.row(1).unwrap()]);
        let keys = [
            replacement.model().row_key(0),
            generated_replacement.row_key(0),
        ];
        let reads = Rc::new(Cell::new(0));
        interpreted
            .on("row-text", {
                let owner = interpreted.as_weak();
                let reads = reads.clone();
                let pending = Cell::new(Some(replacement));
                Rc::new(move |args| {
                    reads.set(reads.get() + 1);
                    if let Some(rows) = pending.take() {
                        owner
                            .upgrade()
                            .unwrap()
                            .set("rows", Value::RecordList(rows))
                            .unwrap();
                    }
                    Ok(args.first().cloned())
                })
            })
            .unwrap();
        generated.on_row_text({
            let owner = generated.as_weak();
            let reads = reads.clone();
            let pending = Cell::new(Some(generated_replacement));
            move |text| {
                reads.set(reads.get() + 1);
                if let Some(rows) = pending.take() {
                    owner.upgrade().unwrap().bind_model_rows(rows);
                }
                text
            }
        });
        for scene in scenes {
            assert!(scene.list_rows_at(&[view], 0..2).is_empty(), "view {view}");
            assert_eq!(reads.replace(0), 1);
        }
        for (ui, key) in [&interpreted as &dyn Component, &generated]
            .into_iter()
            .zip(keys)
        {
            let rows = ui.list_rows(&[view], 0..2);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].row_key, key);
            let label = if view < 2 {
                &rows[0]
            } else {
                &rows[0].children[0]
            };
            assert_eq!(label.text("text"), Some("second"));
            assert_eq!(reads.replace(0), 1);
        }
        assert_eq!(old.model().len(), 2);
        assert_eq!(old_generated.len(), 2);
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn virtual_rows_discard_a_batch_when_a_callback_changes_an_earlier_row() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    for (edited_row, cancelled) in [(0, true), (2, false)] {
        for view in [0, 1, 3, 4] {
            let interpreted = program.create("VirtualSceneOrderParity").unwrap();
            let mut generated = expressions_ui::VirtualSceneOrderParity::new();
            let records = interpreted.record_model("rows").unwrap();
            let model = generated.model_rows();
            records.model().push(
                records
                    .model()
                    .row(0)
                    .unwrap()
                    .with_field(&["id".into()], 3_i64.into())
                    .unwrap(),
            );
            let mut extra = model.row(0).unwrap();
            extra.id = 3;
            model.push(extra);
            let before = [interpreted.render_shared(), generated.render_shared()];
            let interpreted_write = Cell::new(true);
            interpreted
                .on(
                    "row-text",
                    Rc::new(move |args| {
                        if args[0] == Value::String("second".into())
                            && interpreted_write.replace(false)
                        {
                            let rows = records.model();
                            let row = rows
                                .row(edited_row)
                                .unwrap()
                                .with_field(&["text".into()], Value::String("changed".into()))
                                .unwrap();
                            assert!(rows.set_row(edited_row, row));
                        }
                        Ok(args.first().cloned())
                    }),
                )
                .unwrap();
            let generated_write = Cell::new(true);
            generated.on_row_text(move |text| {
                if text == "second" && generated_write.replace(false) {
                    let mut row = model.row(edited_row).unwrap();
                    row.text = "changed".into();
                    assert!(model.set_row(edited_row, row));
                }
                text
            });
            let label = |row: &Node| {
                let text = if view < 2 { row } else { &row.children[0] };
                text.text("text").unwrap().to_owned()
            };
            for (scene, ui) in before
                .into_iter()
                .zip([&interpreted as &dyn Component, &generated])
            {
                let rows = scene.list_rows_at(&[view], 0..2);
                assert_eq!(rows.is_empty(), cancelled, "view {view}, edit {edited_row}");
                let rows = ui.render_shared().list_rows_at(&[view], 0..2);
                assert_eq!(
                    rows.iter().map(label).collect::<Vec<_>>(),
                    [if cancelled { "changed" } else { "first" }, "second",]
                );
            }
            assert_eq!(interpreted.take_error(), None);
        }
    }
}

#[test]
fn ordinary_repeat_uses_one_model_sample_per_render() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RepeatModelReadParity")
        .unwrap();
    let mut generated = expressions_ui::RepeatModelReadParity::new();
    let interpreted_reads = Rc::new(RefCell::new(Vec::new()));
    let generated_reads = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("sample-count", {
            let weak = interpreted.as_weak();
            let reads = interpreted_reads.clone();
            Rc::new(move |args| {
                let [Value::Int(revision)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*revision);
                weak.upgrade()
                    .unwrap()
                    .set("revision", (revision + 1).into())
                    .unwrap();
                Ok(Some((revision + 2).into()))
            })
        })
        .unwrap();
    generated.on_sample_count({
        let weak = generated.as_weak();
        let reads = generated_reads.clone();
        move |revision| {
            reads.borrow_mut().push(revision);
            weak.upgrade().unwrap().set_revision(revision + 1);
            revision + 2
        }
    });
    for revision in 0..2 {
        let expected = generated.render_shared();
        let actual = interpreted.try_render().unwrap();
        assert_eq!(generated_reads.take(), [revision]);
        assert_eq!(interpreted_reads.take(), [revision]);
        assert_eq!(actual.children[0].children.len(), revision as usize + 2);
        assert_same_scene(&actual, &expected);
        assert!(interpreted.scene_dirty());
    }
}

#[test]
fn ordinary_repeat_stops_rendering_when_a_row_replaces_its_model() {
    use expressions_ui::OrdinaryRepeatSourceParity;
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("OrdinaryRepeatSourceParity")
        .unwrap();
    let mut compiled = OrdinaryRepeatSourceParity::new();
    let reads = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("describe", {
            let owner = interpreted.as_weak();
            let reads = reads.clone();
            Rc::new(move |args| {
                let [Value::Int(kind), Value::String(label)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push((*kind, label.clone()));
                if label == "first" {
                    let property = if *kind == 0 {
                        "text-rows"
                    } else {
                        "group-rows"
                    };
                    owner
                        .upgrade()
                        .unwrap()
                        .set(property, Value::StringList(vec!["replacement".into()]))
                        .unwrap();
                }
                Ok(Some(label.clone().into()))
            })
        })
        .unwrap();
    compiled.on_describe({
        let owner = compiled.as_weak();
        let reads = reads.clone();
        move |kind, label| {
            reads.borrow_mut().push((kind, label.clone()));
            if label == "first" {
                let mut ui = owner.upgrade().unwrap();
                if kind == 0 {
                    ui.set_text_rows(vec!["replacement".into()]);
                } else {
                    ui.set_group_rows(vec!["replacement".into()]);
                }
            }
            label
        }
    });
    for ui in [&interpreted as &dyn Component, &compiled] {
        let cancelled = ui.render_shared();
        assert_eq!(cancelled.children.len(), 2);
        assert!(cancelled.children.iter().all(|child| !child.is_visible()));
        assert_eq!(reads.take(), [(0, "first".into()), (1, "first".into())]);
        assert!(ui.scene_dirty());
        let recovered = ui.render_shared();
        assert_eq!(recovered.children.len(), 2);
        for (repeat, property) in recovered.children.iter().zip(["text", "title"]) {
            assert_eq!(repeat.children.len(), 1);
            assert_eq!(repeat.children[0].text(property), Some("replacement"));
        }
        assert_eq!(
            reads.take(),
            [(0, "replacement".into()), (1, "replacement".into())]
        );
        assert!(!ui.scene_dirty());
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn interpreted_empty_repeat_plans_keep_virtual_templates_and_event_slots() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("EmptyOrdinaryRepeats")
        .unwrap();
    let mut compiled = expressions_ui::EmptyOrdinaryRepeats::new();
    let reads = Rc::new(Cell::new(0));
    let generated_reads = Rc::new(Cell::new(0));
    interpreted
        .on("describe", {
            let reads = reads.clone();
            Rc::new(move |args| {
                let [Value::Int(index)] = args else {
                    panic!("expected row index");
                };
                reads.set(reads.get() + 1);
                Ok(Some(Value::String(format!("row {index}"))))
            })
        })
        .unwrap();
    compiled.on_describe({
        let generated_reads = generated_reads.clone();
        move |index| {
            generated_reads.set(generated_reads.get() + 1);
            format!("row {index}")
        }
    });
    let scene = interpreted.render();
    assert_same_scene(&scene, &compiled.render());
    assert!(
        scene.children[..4]
            .iter()
            .all(|child| child.kind == ItemKind::Empty)
    );
    assert_eq!(scene.children[4].list_view().metrics.unwrap().row_count, 0);
    assert!(scene.children[5].has_natural_paint_order());
    assert_eq!((reads.get(), generated_reads.get()), (0, 0));

    interpreted.set("count", Value::Int(2)).unwrap();
    compiled.set_count(2);
    let scene = interpreted.render();
    let generated = compiled.render();
    assert_same_scene(&scene, &generated);
    assert_eq!(scene.at_path(&[3, 1]).unwrap().text("text"), Some("row 1"));
    assert_eq!((reads.get(), generated_reads.get()), (2, 2));
    assert!(interpreted.dispatch_at(&scene, &[6], "clicked"));
    assert!(compiled.dispatch_at(&generated, &[6], "clicked"));
    assert_eq!(
        interpreted.get("clicks"),
        Ok(Value::Int(compiled.get_clicks()))
    );
}

#[test]
fn repeated_text_links_bind_the_clicked_row_in_both_engines() {
    use xrack_runtime::ControlAction::ActivateTextLink;

    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RepeatedLinkDemo")
        .unwrap();
    let mut generated = layout_ui::RepeatedLinkDemo::new();
    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&scene, &expected);
    for (row, path) in [(0, "counter.rs#source"), (1, "layout.rs#source")] {
        assert!(interpreted.control_at(&scene, &[0, 0, row], ActivateTextLink(0)));
        assert!(generated.control_at(&expected, &[0, 0, row], ActivateTextLink(0)));
        assert_eq!(interpreted.get("last-link"), Ok(path.to_owned().into()));
        assert_eq!(generated.get_last_link(), path);
    }
}

#[test]
fn nested_repeat_parameters_keep_distinct_dsl_names() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let actual = program.create("RepeatParameterNamesParity").unwrap();
    let expected = expressions_ui::RepeatParameterNamesParity::new();
    let scene = actual.try_render().unwrap();
    assert_same_scene(&scene, &expected.render());
    let inner = &scene.children[0].children[0].children[0].children;
    assert_eq!(inner[0].text("text"), Some("outer/0"));
    assert_eq!(inner[1].text("text"), Some("outer/1"));
}

#[test]
fn static_repeat_snapshots_match_dynamic_rendering_and_keep_row_keys() {
    let source = include_str!("../../../language/expressions.xr");
    let document = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower_module(&document, "expressions.xr").unwrap();
    let ordinary = Program::from_module(&raw)
        .unwrap()
        .create("StaticRepeatScenes")
        .unwrap();
    let raw_scene = ordinary.try_render().unwrap();
    let optimized = raw.optimize().unwrap();
    let interpreted = Program::from_module(&optimized)
        .unwrap()
        .create("StaticRepeatScenes")
        .unwrap();
    let mut generated = expressions_ui::StaticRepeatScenes::new();
    let before = interpreted.try_render().unwrap();
    let generated_before = generated.render();
    assert_same_scene(&raw_scene, &before);
    assert_same_scene(&before, &generated_before);

    for scene in [&before, &generated_before] {
        let first = &scene.children[1];
        let second = &scene.children[2];
        assert_eq!(first.children.len(), 48);
        assert!(first.shares_storage_with(second));
        assert!(first.children[0].children[0].shares_storage_with(&first.children[47].children[0]));
        for (expected, row) in raw_scene.children[1].children.iter().zip(&first.children) {
            assert!(row.row_key.is_some());
            assert_eq!(row.row_key, expected.row_key);
        }
        assert_eq!(scene.children[3].kind, ItemKind::Rectangle);
        assert_eq!(scene.children[3].children[0].length("x"), Some(2.0));
        assert_eq!(scene.children[4].children[2].text("text"), Some("Row 2"));
    }

    interpreted
        .set("caption", Value::String("After".into()))
        .unwrap();
    generated.set_caption("After".into());
    let after = interpreted.try_render().unwrap();
    let generated_after = generated.render();
    assert_same_scene(&after, &generated_after);
    assert_eq!(after.children[0].text("text"), Some("After"));
    assert!(before.children[1].shares_storage_with(&after.children[1]));
    assert!(generated_before.children[1].shares_storage_with(&generated_after.children[1]));
}

#[test]
fn verified_visibility_guards_apply_in_order_to_normal_and_repeated_elements() {
    use std::{cell::RefCell, rc::Rc};

    for repeated in [false, true] {
        let repeat = if repeated {
            r#"%count = "xr.literal"() {value = "2"} : () -> !xr.int
               "xr.repeat"(%count) {name = "model", item = "row", index = ""} : (!xr.int) -> ()"#
        } else {
            ""
        };
        let text = format!(
            r#"
        module {{
          "xr.component"() ({{
            "xr.callback"() ({{
              %value = "xr.literal"() {{value = "true"}} : () -> !xr.bool
              "xr.return"(%value) {{name = "result"}} : (!xr.bool) -> ()
              "xr.end"() : () -> ()
            }}) {{name = "first", parameters = "[]", pure = "true"}} : () -> ()
            "xr.callback"() ({{
              %value = "xr.literal"() {{value = "false"}} : () -> !xr.bool
              "xr.return"(%value) {{name = "result"}} : (!xr.bool) -> ()
              "xr.end"() : () -> ()
            }}) {{name = "second", parameters = "[]", pure = "true"}} : () -> ()
            "xr.element"() ({{
              "xr.element"() ({{
                {repeat}
                %first = "xr.call"() {{owner = "root", value = "first"}} : () -> !xr.bool
                "xr.show_if"(%first) {{name = "visible"}} : (!xr.bool) -> ()
                %second = "xr.call"() {{owner = "root", value = "second"}} : () -> !xr.bool
                "xr.show_if"(%second) {{name = "visible"}} : (!xr.bool) -> ()
                "xr.end"() : () -> ()
              }}) {{id = "", key = "guarded", kind = "Rectangle"}} : () -> ()
              "xr.end"() : () -> ()
            }}) {{id = "root", key = "root", kind = "Window"}} : () -> ()
            "xr.end"() : () -> ()
          }}) {{sym_name = "GuardedScene", exported = "true"}} : () -> ()
        }}"#
        );
        let raw = xrack_compiler::mlir::Module::parse(&text).unwrap();
        let optimized = xrack_compiler::mlir::Module::parse(&text)
            .unwrap()
            .optimize()
            .unwrap();
        for module in [&raw, &optimized] {
            let rust = xrack_compiler::codegen::generate(module)
                .unwrap()
                .to_string();
            let render = rust
                .split("fn __render_scene")
                .nth(1)
                .unwrap()
                .split("fn __copy_table_path")
                .next()
                .unwrap();
            let first = render.find("__xr_invoke_cb_726f6f74_first ()").unwrap();
            let second = render.find("__xr_invoke_cb_726f6f74_second ()").unwrap();
            assert!(
                first < second && render[first..second].contains("&&"),
                "{render}"
            );
            let ui = Program::from_module(module)
                .unwrap()
                .create("GuardedScene")
                .unwrap();
            let calls = Rc::new(RefCell::new(Vec::new()));
            for (name, result) in [("first", false), ("second", true)] {
                let calls = calls.clone();
                ui.on(
                    name,
                    Rc::new(move |_| {
                        calls.borrow_mut().push(name);
                        Ok(Some(result.into()))
                    }),
                )
                .unwrap();
            }
            let scene = ui.try_render().unwrap();
            let child = &scene.children[0];
            if repeated {
                assert_eq!(child.children.len(), 2);
                assert!(child.children.iter().all(|row| !row.is_visible()));
                assert_eq!(*calls.borrow(), ["first", "first"]);
            } else {
                assert!(!child.is_visible());
                assert_eq!(*calls.borrow(), ["first"]);
            }
        }
    }
}

#[test]
fn repeated_state_selectors_match_compiler_independently_for_each_index() {
    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("StatesDemo")
        .unwrap();
    let mut generated = layout_ui::StatesDemo::new();

    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    for button in ["warning", "critical", "normal"] {
        assert!(interpreted.dispatch(button, "clicked"));
        assert!(generated.dispatch(button, "clicked"));
        assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    }
}

#[test]
fn virtual_list_multi_selection_keeps_record_identity_and_separates_the_cursor() {
    use xrack_layout::{Interaction, NavigationKey, Size};
    use xrack_runtime::{ControlAction, KeyModifiers, RowSelection, TableSelectionAction};

    fn exercise<C: Component>(
        mut ui: C,
        state: impl Fn(&C) -> [i64; 4],
        reorder_and_hide: impl FnOnce(&mut C),
        remove: impl FnOnce(&mut C),
    ) {
        let size = Size::new(560.0, 254.0);
        let list = [2];
        let grid = [3];
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(&ui, &input, size);
        let target = input.accessibility_target(&scene, &layout, &list).unwrap();
        input.focus_target(&scene, &layout, target);
        for (key, operation, expected) in [
            (NavigationKey::Home, RowSelection::Replace, [0, 1, -1, 0]),
            (NavigationKey::Down, RowSelection::Move, [1, 1, -1, 0]),
            (NavigationKey::End, RowSelection::Extend, [5, 6, -1, 0]),
        ] {
            let (scene, layout) = prepare_list(&ui, &input, size);
            let action = input
                .list_key_with_selection(&scene, &layout, key, operation)
                .unwrap();
            assert!(ui.control_at(&scene, &action.path, action.action));
            assert_eq!(state(&ui), expected);
        }
        for (key, modifiers, expected_count) in [
            ("Escape", KeyModifiers::default(), 0),
            (
                " ",
                KeyModifiers {
                    control: true,
                    ..Default::default()
                },
                1,
            ),
            (
                "a",
                KeyModifiers {
                    meta: true,
                    ..Default::default()
                },
                6,
            ),
        ] {
            let (scene, layout) = prepare_list(&ui, &input, size);
            let action = input
                .selection_key_action(&scene, &layout, key, modifiers)
                .unwrap();
            assert!(ui.control_at(&scene, &action.path, action.action));
            assert_eq!(state(&ui)[..2], [5, expected_count]);
        }

        for (index, operation) in [(0, RowSelection::Replace), (2, RowSelection::Toggle)] {
            let (scene, _) = prepare_list(&ui, &input, size);
            assert!(ui.control_at(
                &scene,
                &grid,
                ControlAction::TableSelection(TableSelectionAction::Row { index, operation })
            ));
        }
        assert_eq!(state(&ui)[2..], [40, 2]);
        let (old_scene, _) = prepare_list(&ui, &input, size);
        let keys = |scene: &Node| {
            scene
                .at_path(&grid)
                .unwrap()
                .list_view()
                .selection
                .as_ref()
                .unwrap()
                .keys()
                .clone()
        };
        let before = keys(&old_scene);
        assert_eq!(before.len(), 2);
        reorder_and_hide(&mut ui);
        assert!(!ui.control_at(
            &old_scene,
            &grid,
            ControlAction::TableSelection(TableSelectionAction::Row {
                index: 0,
                operation: RowSelection::Toggle
            })
        ));
        let (scene, _) = prepare_list(&ui, &input, size);
        assert_eq!(keys(&scene), before);
        assert_eq!(state(&ui)[2], 40);

        remove(&mut ui);
        let (scene, _) = prepare_list(&ui, &input, size);
        let remaining = keys(&scene);
        assert_eq!(remaining.len(), 1);
        assert!(remaining.is_subset(&before));
    }

    exercise(
        list_ui::MultiSelectDemo::new(),
        |ui| {
            [
                ui.get_current(),
                ui.get_list_selection(),
                ui.get_tile_key(),
                ui.get_grid_selection(),
            ]
        },
        |ui| {
            let model = ui.model_records();
            assert!(model.sort_by(|a, b| b.id.cmp(&a.id)));
            let mut first = model.row(6).unwrap();
            assert_eq!(first.id, 10);
            first.shown = false;
            assert!(model.set_row(6, first));
        },
        |ui| {
            assert_eq!(ui.model_records().remove(3).unwrap().id, 40);
        },
    );

    fn record_id(row: &xrack_runtime::RecordValue) -> i64 {
        match row.field("id") {
            Some(Value::Int(id)) => *id,
            _ => panic!("missing record id"),
        }
    }

    exercise(
        interpret_list_fixture("MultiSelectDemo"),
        |ui| {
            ["current", "list-selection", "tile-key", "grid-selection"].map(|name| {
                match ui.get(name).unwrap() {
                    Value::Int(value) => value,
                    _ => panic!("expected integer {name}"),
                }
            })
        },
        |ui| {
            let Value::RecordList(model) = ui.get("records").unwrap() else {
                panic!("expected records");
            };
            let rows = model.model();
            assert!(rows.sort_by(|a, b| record_id(b).cmp(&record_id(a))));
            let first = rows.row(6).unwrap();
            assert_eq!(record_id(&first), 10);
            assert!(rows.set_row(
                6,
                first.with_field(&["shown".into()], false.into()).unwrap()
            ));
        },
        |ui| {
            let Value::RecordList(model) = ui.get("records").unwrap() else {
                panic!("expected records");
            };
            assert_eq!(record_id(&model.model().remove(3).unwrap()), 40);
            assert_eq!(ui.take_error(), None);
        },
    );
}

#[test]
fn scroll_commands_position_virtual_rows_after_model_update() {
    use list_ui::ScrollPositionDemo;
    use xrack_layout::Size;
    use xrack_runtime::Length;

    let source = include_str!("../../../../examples/list/list.xr");
    let module = xrack_compiler::prepare_preview(source, "list.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("ScrollPositionDemo")
        .unwrap();
    let size = Size::new(540.0, 300.0);
    let mut instance = ui_driver::UiDriver::new(instance, FixedText, size);
    let mut generated = ui_driver::UiDriver::new(ScrollPositionDemo::new(), FixedText, size);
    let compare = |instance: &Instance, generated: &ScrollPositionDemo| {
        for (name, expected) in [
            ("records-y", generated.get_records_y().into()),
            ("records-target", generated.get_records_target().into()),
            ("records-height", generated.get_records_height().into()),
            ("preview-x", generated.get_preview_x().into()),
            ("preview-y", generated.get_preview_y().into()),
            (
                "records-scrolls",
                Value::Int(generated.get_records_scrolls()),
            ),
        ] {
            assert_eq!(instance.get(name), Ok(expected), "{name}");
        }
    };
    instance.update(|ui| assert!(ui.dispatch("jump", "clicked")));
    generated.update(|ui| assert!(ui.dispatch("jump", "clicked")));
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.component().get("records-y"),
        Ok(Length(-215_952.0).into())
    );
    let list = &instance.scene().children[2];
    assert_eq!(list.list_view().metrics.unwrap().first_row, 8_998);
    assert!(list.children.len() < 10);

    instance.update(|ui| {
        ui.invoke("resize-and-position", &[Value::Int(18), Value::Int(17)])
            .unwrap();
    });
    generated.update(|ui| ui.invoke_resize_and_position(18, 17));
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.scene().children[2]
            .list_view()
            .metrics
            .unwrap()
            .row_count,
        18
    );
    assert_eq!(
        instance.component().get("records-y"),
        Ok(Length(-312.0).into())
    );
}

#[test]
fn keyed_list_selection_transfers_across_filtered_views_in_both_backends() {
    use list_ui::ListSelectionTransferDemo;

    fn exercise<C>(
        mut ui: C,
        command: impl Fn(&mut C, &str, Vec<i64>),
        selected: impl Fn(&C) -> [Vec<i64>; 3],
        saved: impl Fn(&C) -> Vec<i64>,
        state: impl Fn(&C) -> (i64, i64, i64),
        set_current: impl FnOnce(&mut C),
        reorder: impl FnOnce(&mut C),
        set_key: impl Fn(&mut C, usize, i64),
    ) {
        let expect_all = |ui: &C, keys: &[i64]| {
            assert_eq!(selected(ui), std::array::from_fn(|_| keys.to_vec()));
        };

        expect_all(&ui, &[]);
        command(&mut ui, "choose", vec![20, 10, 20]);
        assert_eq!(selected(&ui), [vec![10, 20], vec![], vec![]]);
        assert_eq!(state(&ui), (-1, 2, 1));
        set_current(&mut ui);
        command(&mut ui, "transfer", vec![]);
        expect_all(&ui, &[10, 20]);
        assert_eq!(saved(&ui), [10, 20]);
        assert_eq!(state(&ui), (30, 2, 1));

        reorder(&mut ui);
        expect_all(&ui, &[10, 20]);
        command(&mut ui, "clear", vec![]);
        expect_all(&ui, &[]);
        command(&mut ui, "restore", vec![]);
        expect_all(&ui, &[10, 20]);
        assert_eq!(state(&ui), (30, 2, 3));

        // The selected hidden record retains its identity when its key changes.
        set_key(&mut ui, 2, 25);
        expect_all(&ui, &[10, 25]);
        assert_eq!(saved(&ui), [10, 20]);
        // Make an unselected record collide with an existing selected key.
        set_key(&mut ui, 0, 10);
        expect_all(&ui, &[25]);
        command(&mut ui, "choose", vec![30, 10]);
        expect_all(&ui, &[25]);
        assert_eq!(state(&ui), (30, 2, 3));
        set_key(&mut ui, 0, 40);
        expect_all(&ui, &[10, 25]);

        command(&mut ui, "clear", vec![]);
        command(&mut ui, "restore", vec![]);
        expect_all(&ui, &[]);
        assert_eq!(state(&ui), (30, 0, 4));
    }

    exercise(
        ListSelectionTransferDemo::new(),
        |ui, name, keys| match name {
            "choose" => ui.invoke_choose(keys),
            "transfer" => ui.invoke_transfer(),
            "clear" => ui.invoke_clear(),
            "restore" => ui.invoke_restore(),
            _ => panic!("unknown command: {name}"),
        },
        |ui| [ui.get_source_keys(), ui.get_list_keys(), ui.get_grid_keys()],
        ListSelectionTransferDemo::get_saved,
        |ui| {
            (
                ui.get_source_current(),
                ui.get_source_count(),
                ui.get_source_events(),
            )
        },
        |ui| ui.set_source_current(30),
        |ui| assert!(ui.model_records().sort_by(|a, b| b.id.cmp(&a.id))),
        |ui, index, id| {
            let model = ui.model_records();
            let mut row = model.row(index).unwrap();
            row.id = id;
            assert!(model.set_row(index, row));
        },
    );

    fn key(row: &xrack_runtime::RecordValue) -> i64 {
        match row.field("id") {
            Some(Value::Int(number)) => *number,
            other => panic!("expected a key, got {other:?}"),
        }
    }
    let ints = |ui: &Instance, name| match ui.get(name).unwrap() {
        Value::IntList(keys) => keys,
        other => panic!("expected keys, got {other:?}"),
    };
    exercise(
        interpret_list_fixture("ListSelectionTransferDemo"),
        |ui, name, keys| {
            let args = if name == "choose" {
                vec![Value::IntList(keys)]
            } else {
                vec![]
            };
            ui.invoke(name, &args).unwrap();
        },
        |ui| ["source-keys", "list-keys", "grid-keys"].map(|name| ints(ui, name)),
        |ui| ints(ui, "saved"),
        |ui| {
            let int = |name| match ui.get(name).unwrap() {
                Value::Int(number) => number,
                result => panic!("expected an int, got {result:?}"),
            };
            (
                int("source-current"),
                int("source-count"),
                int("source-events"),
            )
        },
        |ui| ui.set("source-current", 30_i64.into()).unwrap(),
        |ui| {
            let records = ui.record_model("records").unwrap();
            assert!(records.model().sort_by(|a, b| key(b).cmp(&key(a))));
        },
        |ui, index, id| {
            let records = ui.record_model("records").unwrap();
            let model = records.model();
            let row = model.row(index).unwrap();
            let replacement = row.with_field(&["id".into()], Value::Int(id)).unwrap();
            assert!(model.set_row(index, replacement));
        },
    );
}

#[test]
fn filtered_list_delegates_keep_source_index_height_and_state() {
    use list_ui::ListVisibilityDemo;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, Length, ListMetrics, Property};

    let mut interpreted = interpret_list_fixture("ListVisibilityDemo");
    let mut generated = ListVisibilityDemo::new();
    let Value::RecordList(records) = interpreted.get("records").unwrap() else {
        panic!("expected a record list");
    };
    let actual_model = records.model();
    let expected_model = generated.model_records();
    let input = Interaction::default();
    let size = Size::new(660.0, 320.0);
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    for slot in 1..=3 {
        let actual = &actual.children[slot];
        let expected = &expected.children[slot];
        assert_eq!(actual.list_view().metrics, expected.list_view().metrics);
        assert_eq!(actual.list_view().metrics.unwrap().row_count, 3);
        assert_eq!(actual.children[1].row_key, actual_model.row_key(2));
        assert_eq!(expected.children[1].row_key, expected_model.row_key(2));
    }
    let tile = [2, 1, 0];
    let check = [1, 1, 0];
    assert!(interpreted.dispatch_at(&actual, &tile, "clicked"));
    assert!(generated.dispatch_at(&expected, &tile, "clicked"));
    assert_eq!(
        interpreted.get("last-source-index"),
        Ok(Value::Int(generated.get_last_source_index()))
    );
    assert_eq!(interpreted.get("last-source-index"), Ok(Value::Int(2)));
    assert!(interpreted.dispatch_at(&actual, &check, "clicked"));
    assert!(generated.dispatch_at(&expected, &check, "clicked"));
    assert!(!interpreted.dispatch_at(&actual, &tile, "clicked"));
    assert!(!interpreted.control_at(&actual, &[3], ControlAction::Select(1)));
    assert_eq!(interpreted.get("visible-index"), Ok(Value::Int(-1)));
    assert_eq!(generated.get_visible_index(), -1);
    interpreted
        .invoke("select-source", &[Value::Int(2)])
        .unwrap();
    generated.invoke_select_source(2);
    assert_eq!(interpreted.get("standard-index"), Ok(Value::Int(0)));
    assert_eq!(generated.get_standard_index(), 0);

    let flags = ["flags".into(), "shown".into()];
    let row = actual_model.row(2).unwrap();
    assert_eq!(row.field_path(&flags), Some(&Value::Bool(false)));
    assert!(actual_model.set_row(2, row.with_field(&flags, true.into()).unwrap()));
    let mut row = expected_model.row(2).unwrap();
    row.flags.shown = true;
    assert!(expected_model.set_row(2, row));
    interpreted
        .invoke("select-source", &[Value::Int(2)])
        .unwrap();
    generated.invoke_select_source(2);
    assert_eq!(interpreted.get("standard-index"), Ok(Value::Int(1)));
    assert_eq!(
        interpreted.get("selected-source"),
        Ok(Value::Int(generated.get_selected_source()))
    );
    assert_eq!(interpreted.get("selected-source"), Ok(Value::Int(2)));

    let visible_index = Property::default();
    assert_eq!(
        visible_index.get(|| interpreted.get("visible-index")),
        Ok(Value::Int(1))
    );
    let height = ["height".into()];
    let row = actual_model
        .row(2)
        .unwrap()
        .with_field(&height, Length(67.0).into())
        .unwrap();
    assert!(actual_model.set_row(2, row));
    let mut row = expected_model.row(2).unwrap();
    row.height = Length(67.0);
    assert!(expected_model.set_row(2, row));
    assert!(!visible_index.is_dirty());
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    assert_eq!(
        actual.at_path(&tile).unwrap().text("text"),
        Some("Image · 1")
    );
    assert_eq!(
        actual.at_path(&tile).unwrap().text("text"),
        expected.at_path(&tile).unwrap().text("text")
    );
    for slot in [1, 3] {
        assert_eq!(ListMetrics::row_height_at(&actual.children[slot], 1), 67.0);
        assert_eq!(
            ListMetrics::row_height_at(&expected.children[slot], 1),
            67.0
        );
    }
}

#[test]
fn queued_source_scroll_uses_row_key_after_the_projection_changes() {
    use list_ui::{ListVisibilityDemo, ListVisibilityFlags, ListVisibilityRecord};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{Length, RecordList, RecordValue, ScrollRequests, VecModel};

    let interpreted = interpret_list_fixture("ListVisibilityDemo");
    let mut generated = ListVisibilityDemo::new();
    let items: Vec<_> = (0..64)
        .map(|index| ListVisibilityRecord {
            label: format!("record {index}"),
            height: Length(24.0),
            flags: ListVisibilityFlags {
                shown: index % 4 != 1,
            },
        })
        .collect();
    let dynamic = |items: &[ListVisibilityRecord]| {
        RecordList::new(
            "ListVisibilityRecord",
            items
                .iter()
                .map(|item| {
                    let flags = RecordValue::new(
                        "ListVisibilityFlags",
                        [("shown".into(), item.flags.shown.into())].into(),
                    );
                    RecordValue::new(
                        "ListVisibilityRecord",
                        [
                            ("label".into(), item.label.clone().into()),
                            ("height".into(), item.height.into()),
                            ("flags".into(), Value::Record(flags)),
                        ]
                        .into(),
                    )
                })
                .collect(),
        )
    };
    let records = dynamic(&items);
    interpreted
        .set("records", Value::RecordList(records.clone()))
        .unwrap();
    generated.set_records(items.clone());
    let actual_model = records.model();
    let expected_model = generated.model_records();
    let actual_requests = ScrollRequests::default();
    let expected_requests = ScrollRequests::default();
    let size = Size::new(660.0, 320.0);
    {
        let _context = actual_requests.enter();
        interpreted
            .invoke("locate-source", &[Value::Int(30)])
            .unwrap();
    }
    {
        let _context = expected_requests.enter();
        generated.invoke_locate_source(30);
    }
    let row = actual_model
        .row(0)
        .unwrap()
        .with_field(&["flags".into(), "shown".into()], false.into())
        .unwrap();
    assert!(actual_model.set_row(0, row));
    let mut row = expected_model.row(0).unwrap();
    row.flags.shown = false;
    assert!(expected_model.set_row(0, row));

    let mut actual_input = Interaction::default();
    let mut expected_input = Interaction::default();
    let (actual, layout) = prepare_list(&interpreted, &actual_input, size);
    assert!(actual_input.apply_scroll_requests(&actual, &layout, actual_requests.drain()));
    let (expected, layout) = prepare_list(&generated, &expected_input, size);
    assert!(expected_input.apply_scroll_requests(&expected, &layout, expected_requests.drain()));
    let (actual, _) = prepare_list(&interpreted, &actual_input, size);
    let (expected, _) = prepare_list(&generated, &expected_input, size);
    for slot in 1..=3 {
        let actual = &actual.children[slot];
        let expected = &expected.children[slot];
        assert_eq!(actual.list_view().metrics, expected.list_view().metrics);
        assert!(
            actual
                .children
                .iter()
                .any(|row| row.row_key == actual_model.row_key(30))
        );
        assert!(
            expected
                .children
                .iter()
                .any(|row| row.row_key == expected_model.row_key(30))
        );
    }

    {
        let _context = actual_requests.enter();
        interpreted
            .invoke("locate-source", &[Value::Int(30)])
            .unwrap();
    }
    {
        let _context = expected_requests.enter();
        generated.invoke_locate_source(30);
    }
    interpreted
        .set("records", Value::RecordList(dynamic(&items)))
        .unwrap();
    generated.bind_model_records(VecModel::from(items));
    let mut fresh = Interaction::default();
    let (actual, layout) = prepare_list(&interpreted, &fresh, size);
    assert!(!fresh.apply_scroll_requests(&actual, &layout, actual_requests.drain()));
    let (expected, layout) = prepare_list(&generated, &fresh, size);
    assert!(!fresh.apply_scroll_requests(&expected, &layout, expected_requests.drain()));
}

#[test]
fn nested_virtual_list_callbacks_reach_the_correct_outer_delegate() {
    use list_ui::NestedListsDemo;
    use xrack_layout::{Interaction, Size};

    let mut interpreted = interpret_list_fixture("NestedListsDemo");
    let mut generated = NestedListsDemo::new();
    let size = Size::new(580.0, 330.0);
    let input = Interaction::default();
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    for (outer, album) in [(0, "Documents"), (1, "Image")] {
        let path = [1, outer, 0, 1, 0, 0];
        assert!(interpreted.dispatch_at(&actual, &path, "clicked"));
        assert!(generated.dispatch_at(&expected, &path, "clicked"));
        assert_eq!(
            interpreted.get("last-played"),
            Ok(generated.get_last_played().into())
        );
        assert_eq!(
            interpreted.get("last-played"),
            Ok(format!("{album} · Entry 0").into())
        );
    }
}

#[test]
fn instance_visibility_overrides_apply_to_virtual_row_editors() {
    use expressions_ui::InstanceRowEditorVisibilityParity;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, SpinAction};

    fn prepare(ui: &impl Component) -> Rc<Node> {
        prepare_list(ui, &Interaction::default(), Size::new(480.0, 260.0)).0
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut actual = program.create("InstanceRowEditorVisibilityParity").unwrap();
    let mut expected = InstanceRowEditorVisibilityParity::new();
    let table_text = [0, 0, 0, 0];
    let linked_text = [0, 0, 0, 1, 0];
    let check = [0, 0, 0, 2];
    let table_spin = [0, 0, 0, 3];
    let tree_text = [1, 0, 0, 0];
    let tree_spin = [1, 0, 0, 1];
    let spin = ControlAction::Spin(SpinAction::Increase);
    let scenes = [prepare(&expected), prepare(&actual)];
    for (ui, scene) in [&mut expected as &mut dyn Component, &mut actual]
        .into_iter()
        .zip(&scenes)
    {
        assert!(ui.commit_table_cell(scene, &table_text, "before", "table".into()));
        assert!(ui.edit_at(scene, &linked_text, "linked".into()));
        assert!(ui.dispatch_at(scene, &check, "clicked"));
        assert!(ui.control_at(scene, &table_spin, spin));
    }
    let assert_row =
        |actual: &Instance, expected: &InstanceRowEditorVisibilityParity, title, amount| {
            let generated = expected.model_rows().row(0).unwrap();
            let row = actual.record_model("rows").unwrap().model().row(0).unwrap();
            assert_eq!(generated.title, title);
            assert_eq!(generated.linked, "linked");
            assert!(generated.checked);
            assert_eq!(generated.amount, amount);
            assert_eq!(row.field("title"), Some(&generated.title.into()));
            assert_eq!(row.field("linked"), Some(&generated.linked.into()));
            assert_eq!(row.field("checked"), Some(&generated.checked.into()));
            assert_eq!(row.field("amount"), Some(&generated.amount.into()));
        };
    assert_row(&actual, &expected, "table", 11);
    let scenes = [prepare(&expected), prepare(&actual)];
    for (ui, scene) in [&mut expected as &mut dyn Component, &mut actual]
        .into_iter()
        .zip(&scenes)
    {
        assert!(ui.commit_table_cell(scene, &tree_text, "table", "tree".into()));
        assert!(ui.control_at(scene, &tree_spin, spin));
    }
    assert_row(&actual, &expected, "tree", 12);
    let scenes = [prepare(&expected), prepare(&actual)];
    actual
        .on("record-history", {
            let owner = actual.as_weak();
            Rc::new(move |_| {
                owner.upgrade().unwrap().set("shown", false.into()).unwrap();
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    expected.on_record_history({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_shown(false);
            true
        }
    });
    // The delegate handles the text event, but the model write must be canceled.
    assert!(expected.edit_at(&scenes[0], &linked_text, "invalidated".into()));
    assert!(actual.edit_at(&scenes[1], &linked_text, "invalidated".into()));
    assert!(!expected.get_shown());
    assert_eq!(actual.get("shown"), Ok(false.into()));
    assert_row(&actual, &expected, "tree", 12);
    for (ui, scene) in [&mut expected as &mut dyn Component, &mut actual]
        .into_iter()
        .zip(&scenes)
    {
        assert!(!ui.commit_table_cell(scene, &table_text, "tree", "stale".into()));
        assert!(!ui.edit_at(scene, &linked_text, "stale".into()));
        assert!(!ui.dispatch_at(scene, &check, "clicked"));
        assert!(!ui.control_at(scene, &table_spin, spin));
        assert!(!ui.commit_table_cell(scene, &tree_text, "tree", "stale".into()));
        assert!(!ui.control_at(scene, &tree_spin, spin));
    }
    assert_row(&actual, &expected, "tree", 12);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn linked_wrappers_and_string_delegates_keep_one_model_and_route_writes() {
    use stepper_ui::LinkedControlsDemo;
    use xrack_layout::{Interaction, Size};

    let mut actual = interpret_stepper_fixture("LinkedControlsDemo");
    let mut expected = LinkedControlsDemo::new();
    let first = [0, 1, 0, 1];
    let second = [0, 2, 0, 1];
    for path in [&first, &second] {
        assert_eq!(
            actual.render_shared().at_path(path).unwrap().text("text"),
            Some("Shared draft")
        );
    }
    assert!(actual.edit_at(&actual.render_shared(), &first, "Linked write".into()));
    assert!(expected.edit_at(&expected.render_shared(), &first, "Linked write".into()));
    assert_eq!(actual.get("read-back"), Ok(expected.get_read_back().into()));
    assert_eq!(
        actual
            .render_shared()
            .at_path(&second)
            .unwrap()
            .text("text"),
        Some("Linked write")
    );
    assert!(actual.dispatch_at(&actual.render_shared(), &first, "accepted"));
    assert!(expected.dispatch_at(&expected.render_shared(), &first, "accepted"));
    assert_eq!(
        actual.get("last-submitted"),
        Ok(expected.get_last_submitted().into())
    );
    actual.invoke("reset-through-second", &[]).unwrap();
    expected.invoke_reset_through_second();
    assert_eq!(actual.get("shared"), Ok(expected.get_shared().into()));

    let actual_tags = actual.string_model("tags").unwrap();
    let expected_tags = expected.model_tags();
    let key = actual_tags.row_key(0).unwrap();
    let input = Interaction::default();
    let size = Size::new(560.0, 340.0);
    let (actual_scene, _) = prepare_list(&actual, &input, size);
    let (expected_scene, _) = prepare_list(&expected, &input, size);
    let tag = [0, 5, 1, 0, 0, 1];
    assert!(actual.edit_at(&actual_scene, &tag, "Tag written by editor".into()));
    assert!(expected.edit_at(&expected_scene, &tag, "Tag written by editor".into()));
    assert_eq!(actual_tags.snapshot(), expected_tags.snapshot());
    assert_eq!(
        actual.get("tags"),
        Ok(Value::StringList(expected.get_tags()))
    );
    assert_eq!(actual_tags.row_key(0), Some(key));

    assert!(actual_tags.insert(0, "Inserted".into()));
    assert!(expected_tags.insert(0, "Inserted".into()));
    assert!(!actual.edit_at(&actual_scene, &tag, "Stale".into()));
    let (current, _) = prepare_list(&actual, &input, size);
    let moved = [0, 5, 1, 1, 0, 1];
    assert!(actual.edit_at(&current, &moved, "Moved row".into()));
    assert_eq!(actual_tags.row_key(1), Some(key));
    assert_eq!(actual_tags.row(1).as_deref(), Some("Moved row"));
    actual
        .set("tags", Value::StringList(actual_tags.snapshot()))
        .unwrap();
    assert!(!actual.edit_at(&current, &moved, "Old model".into()));
    assert_eq!(actual_tags.row(1).as_deref(), Some("Moved row"));
}

#[test]
fn integer_delegate_drafts_reject_model_changes_without_recording_an_edit() {
    use records_ui::DelegateTableDemo;
    use xrack_layout::{EditAction, Interaction, Size};
    use xrack_runtime::{ControlAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/table/records.xr"),
        "records.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("DelegateTableDemo")
        .unwrap();
    let mut generated = DelegateTableDemo::new();
    let Value::RecordList(records) = interpreted.get("records").unwrap() else {
        panic!("expected records");
    };
    let model = records.model();
    let compiled_model = generated.model_records();
    let spin = [0, 1, 0, 0, 1, 0, 0];
    let table = [0, 1];
    let size = Size::new(620.0, 338.0);
    let input = Interaction::default();
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    let draft =
        |original, value| ControlAction::Spin(SpinAction::CommitIfCurrent { original, value });
    assert_eq!(actual.at_path(&spin).unwrap().int("value"), Some(12));
    assert_eq!(expected.at_path(&spin).unwrap().int("value"), Some(12));

    let change_row = |units, owner: &str| {
        let record = model
            .row(0)
            .unwrap()
            .with_field(&["units".into()], Value::Int(units))
            .unwrap()
            .with_field(&["owner".into()], Value::String(owner.into()))
            .unwrap();
        assert!(model.set_row(0, record));
        let mut compiled_row = compiled_model.row(0).unwrap();
        compiled_row.units = units;
        compiled_row.owner = owner.into();
        assert!(compiled_model.set_row(0, compiled_row));
    };
    change_row(34, "外部更新");

    assert_eq!(
        [
            interpreted.control_at(&actual, &spin, draft(12, 47)),
            generated.control_at(&expected, &spin, draft(12, 47)),
        ],
        [false, false]
    );
    let check_row = |units, owner: &str| {
        let row = model.row(0).unwrap();
        let compiled = compiled_model.row(0).unwrap();
        assert_eq!(row.field("units"), Some(&Value::Int(units)));
        assert_eq!(compiled.units, units);
        assert_eq!(row.field("owner"), Some(&Value::String(owner.into())));
        assert_eq!(compiled.owner, owner);
    };
    check_row(34, "外部更新");
    assert_eq!(interpreted.get("committed-units"), Ok((-1_i64).into()));
    assert_eq!(generated.get_committed_units(), -1);
    assert!(!interpreted.replay_table_edit_at(&interpreted.render_shared(), &table, false));
    assert!(!generated.replay_table_edit_at(&generated.render_shared(), &table, false));

    let (actual, actual_layout) = prepare_list(&interpreted, &input, size);
    let (expected, expected_layout) = prepare_list(&generated, &input, size);
    change_row(34, "负责人更新");
    for (ui, scene, layout) in [
        (
            &mut interpreted as &mut dyn Component,
            &*actual,
            &actual_layout,
        ),
        (&mut generated, &*expected, &expected_layout),
    ] {
        let mut input = Interaction::default();
        let target = input.accessibility_target(scene, layout, &spin).unwrap();
        input.accessibility_focus(target);
        input.edit_spin(scene.at_path(&spin).unwrap(), EditAction::ReplaceAll("47"));
        let commit = input.commit_spin_draft().unwrap();
        assert_eq!(commit.path, spin);
        assert_eq!(commit.action, draft(34, 47));
        assert!(ui.control_at(scene, &commit.path, commit.action));
    }
    check_row(47, "负责人更新");
    assert_eq!(interpreted.get("committed-units"), Ok(47_i64.into()));
    assert_eq!(generated.get_committed_units(), 47);
    assert!(interpreted.replay_table_edit_at(&interpreted.render_shared(), &table, false));
    assert!(generated.replay_table_edit_at(&generated.render_shared(), &table, false));
    check_row(34, "负责人更新");
    assert!(interpreted.replay_table_edit_at(&interpreted.render_shared(), &table, true));
    assert!(generated.replay_table_edit_at(&generated.render_shared(), &table, true));
    check_row(47, "负责人更新");
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn demo_delegate_initializes_text_once_per_model_row() {
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::VecModel;

    fn exercise(ui: &mut impl Component, model: &VecModel<String>) {
        let input = Interaction::default();
        let size = Size::new(630.0, 396.0);
        let field = [0, 2, 0, 0, 1];
        let (initial, _) = prepare_list(ui, &input, size);
        assert_eq!(
            initial.at_path(&field).unwrap().text("text"),
            Some("Original")
        );
        assert!(ui.edit_at(&initial, &field, "Edited".into()));
        assert!(model.insert(0, "Inserted".into()));
        let (moved, _) = prepare_list(ui, &input, size);
        assert_eq!(
            moved.at_path(&field).unwrap().text("text"),
            Some("Inserted")
        );
        assert_eq!(
            moved.at_path(&[0, 2, 1, 0, 1]).unwrap().text("text"),
            Some("Edited")
        );
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/delegates/delegates.xr"),
        "delegates.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("DelegatesDemo")
        .unwrap();
    let interpreted_model = VecModel::from(vec!["Original".into()]);
    interpreted
        .set("records", Value::StringModel(interpreted_model.clone()))
        .unwrap();
    exercise(&mut interpreted, &interpreted_model);
    assert_eq!(interpreted.take_error(), None);

    let mut generated = delegates_ui::DelegatesDemo::new();
    generated.set_records(vec!["Original".into()]);
    let generated_model = generated.model_records();
    exercise(&mut generated, &generated_model);
}

#[test]
fn regular_button_repeat_routes_pointer_keyboard_touch_and_actions_in_both_backends() {
    use controls_ui::RepeatButtonsDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{ActivationKey, Interaction, Point, ScrollGestureKind, Size, Target};

    const SIZE: Size = Size::new(476.0, 232.0);
    const INCREMENT: &[usize] = &[0, 1, 0];
    const DECREMENT: &[usize] = &[0, 1, 1];
    const ACTION: &[usize] = &[0, 1, 2];

    fn center(layout: &xrack_layout::LayoutNode, path: &[usize]) -> Point {
        let bounds = layout.at_path(path).unwrap().bounds;
        Point {
            x: bounds.x + bounds.width / 2.0,
            y: bounds.y + bounds.height / 2.0,
        }
    }

    fn exercise<C: Component>(
        mut ui: C,
        state: impl Fn(&C) -> (i64, i64, i64),
        disable_increment: impl FnOnce(&mut C),
    ) {
        let mut input = Interaction::default();
        let start = Instant::now();
        let time = |ms| start + Duration::from_millis(ms);
        let press = |ui: &C, input: &mut Interaction, at| {
            let (scene, layout) = prepare_list(ui, input, SIZE);
            assert_eq!(
                scene.at_path(INCREMENT).unwrap().element_id(),
                Some("increment")
            );
            input.pointer_move(&scene, &layout, center(&layout, INCREMENT));
            input.pointer_press_in_scene(&scene, &layout);
            assert!(input.begin_pointer_button_hold(&scene, &layout, at));
        };
        let advance = |ui: &mut C, input: &mut Interaction, at| {
            let (scene, layout) = prepare_list(ui, input, SIZE);
            let Some((target, event)) = input.advance_button_hold(&scene, &layout, at) else {
                return false;
            };
            assert_eq!(event, xrack_layout::ButtonHoldEvent::Repeat);
            assert!(ui.dispatch_at(&scene, &target.path, event.handler()));
            true
        };

        press(&ui, &mut input, time(0));
        assert!(!advance(&mut ui, &mut input, time(299)));
        let target = input.pointer_release_target().unwrap();
        assert!(ui.dispatch_at(&ui.render_shared(), &target.path, "clicked"));
        assert_eq!(state(&ui), (1, 1, 0));
        assert!(input.button_hold_deadline().is_none());

        press(&ui, &mut input, time(1000));
        assert_eq!(input.button_hold_deadline(), Some(time(1300)));
        assert!(advance(&mut ui, &mut input, time(1300)));
        assert!(!advance(&mut ui, &mut input, time(1399)));
        assert!(advance(&mut ui, &mut input, time(1400)));
        assert!(advance(&mut ui, &mut input, time(1900)));
        assert!(!advance(&mut ui, &mut input, time(1900)));
        assert_eq!(input.button_hold_deadline(), Some(time(2000)));
        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        input.pointer_move(&scene, &layout, Point { x: 1.0, y: 1.0 });
        assert!(input.button_hold_deadline().is_none());
        input.pointer_move(&scene, &layout, center(&layout, INCREMENT));
        assert!(input.pointer_release_target().is_none());
        assert_eq!(state(&ui), (4, 4, 0));

        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        let target = scene.at_path(DECREMENT).unwrap();
        input.accessibility_focus(Target::from_node(DECREMENT.to_vec(), target, true, None));
        input.key_press_with_scene(&scene, ActivationKey::Space);
        input.begin_key_button_hold(&scene, &layout, ActivationKey::Space, time(3000));
        assert!(advance(&mut ui, &mut input, time(3300)));
        let (scene, _) = prepare_list(&ui, &input, SIZE);
        input.accessibility_focus(Target::from_node(
            INCREMENT.to_vec(),
            scene.at_path(INCREMENT).unwrap(),
            true,
            None,
        ));
        assert!(input.button_hold_deadline().is_none());
        assert!(
            input
                .key_release_with_scene(&scene, ActivationKey::Space)
                .is_none()
        );
        assert_eq!(state(&ui), (3, 5, 0));

        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        let point = center(&layout, ACTION);
        assert!(input.begin_scroll_gesture(
            &scene,
            &layout,
            point,
            time(4000),
            ScrollGestureKind::Touch
        ));
        assert!(advance(&mut ui, &mut input, time(4300)));
        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        assert!(
            !input
                .end_scroll_gesture(&scene, &layout, point, time(4350))
                .tap
        );
        assert!(input.button_hold_deadline().is_none());
        assert_eq!(state(&ui), (3, 5, 1));

        assert!(input.begin_scroll_gesture(
            &scene,
            &layout,
            point,
            time(5000),
            ScrollGestureKind::Touch
        ));
        let moved = Point {
            x: point.x,
            y: point.y + 10.0,
        };
        input.move_scroll_gesture(&scene, &layout, moved, time(5010));
        assert!(!advance(&mut ui, &mut input, time(5300)));
        assert!(
            !input
                .end_scroll_gesture(&scene, &layout, moved, time(5350))
                .tap
        );

        press(&ui, &mut input, time(6000));
        disable_increment(&mut ui);
        assert!(!advance(&mut ui, &mut input, time(6300)));
        assert!(input.button_hold_deadline().is_none());
        assert_eq!(state(&ui), (3, 5, 1));
    }

    exercise(
        RepeatButtonsDemo::new(),
        |ui| (ui.get_value(), ui.get_activations(), ui.get_commands()),
        |ui| ui.set_limit(ui.get_value()),
    );
    exercise(
        interpret_controls_fixture("RepeatButtonsDemo"),
        |ui| {
            let int = |name| match ui.get(name).unwrap() {
                Value::Int(value) => value,
                other => panic!("expected an int, got {other:?}"),
            };
            (int("value"), int("activations"), int("commands"))
        },
        |ui| ui.set("limit", ui.get("value").unwrap()).unwrap(),
    );
}

#[test]
fn button_press_and_hold_is_one_shot_and_preserves_short_click_and_repeat_paths() {
    use controls_ui::RepeatButtonsDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{
        ActivationKey, ButtonHoldEvent, Interaction, LayoutNode, Point, ScrollGestureKind, Size,
        Target,
    };

    const SIZE: Size = Size::new(476.0, 260.0);
    const INCREMENT: &[usize] = &[0, 1, 0];
    const DECREMENT: &[usize] = &[0, 1, 1];
    const ACTION: &[usize] = &[0, 1, 2];

    fn center(layout: &LayoutNode, path: &[usize]) -> Point {
        let bounds = layout.at_path(path).unwrap().bounds;
        Point {
            x: bounds.x + bounds.width / 2.0,
            y: bounds.y + bounds.height / 2.0,
        }
    }

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (i64, i64, i64, i64),
        configure: impl Fn(&mut C, bool, i64),
    ) {
        let mut input = Interaction::default();
        let start = Instant::now();
        let time = |ms| start + Duration::from_millis(ms);
        let press = |ui: &C, input: &mut Interaction, at| {
            let (scene, layout) = prepare_list(ui, input, SIZE);
            input.pointer_move(&scene, &layout, center(&layout, INCREMENT));
            input.pointer_press_in_scene(&scene, &layout);
            input.begin_pointer_button_hold(&scene, &layout, at)
        };
        let advance = |ui: &mut C, input: &mut Interaction, at| {
            let (scene, layout) = prepare_list(ui, input, SIZE);
            let (target, event) = input.advance_button_hold(&scene, &layout, at)?;
            assert!(ui.dispatch_at(&scene, &target.path, event.handler()));
            Some(event)
        };
        let release = |ui: &mut C, input: &mut Interaction| {
            let target = input.pointer_release_target().unwrap();
            assert!(ui.dispatch_at(&ui.render_shared(), &target.path, "clicked"));
        };

        configure(&mut ui, false, 800);
        assert!(press(&ui, &mut input, time(0)));
        assert_eq!(advance(&mut ui, &mut input, time(799)), None);
        release(&mut ui, &mut input);
        assert_eq!(read(&ui), (1, 1, 0, 0));
        assert!(press(&ui, &mut input, time(1000)));
        assert_eq!(
            advance(&mut ui, &mut input, time(1800)),
            Some(ButtonHoldEvent::PressAndHold)
        );
        assert_eq!(advance(&mut ui, &mut input, time(2500)), None);
        assert!(input.pointer_release_target().is_none());
        assert_eq!(read(&ui), (0, 1, 0, 1));

        assert!(press(&ui, &mut input, time(3000)));
        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        let point = center(&layout, INCREMENT);
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: point.x + 8.0,
                y: point.y,
            },
        );
        input.pointer_move(&scene, &layout, point);
        assert_eq!(advance(&mut ui, &mut input, time(3800)), None);
        release(&mut ui, &mut input);
        assert_eq!(read(&ui), (1, 2, 0, 1));

        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        let point = center(&layout, ACTION);
        assert!(input.begin_scroll_gesture(
            &scene,
            &layout,
            point,
            time(4000),
            ScrollGestureKind::Touch
        ));
        assert_eq!(
            advance(&mut ui, &mut input, time(4800)),
            Some(ButtonHoldEvent::PressAndHold)
        );
        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        assert!(
            !input
                .end_scroll_gesture(&scene, &layout, point, time(4900))
                .tap
        );
        assert_eq!(read(&ui), (1, 2, 0, 2));

        let node = scene.at_path(DECREMENT).unwrap();
        input.accessibility_focus(Target::from_node(DECREMENT.to_vec(), node, true, None));
        input.key_press_with_scene(&scene, ActivationKey::Enter);
        input.begin_key_button_hold(&scene, &layout, ActivationKey::Enter, time(5000));
        assert_eq!(
            advance(&mut ui, &mut input, time(5800)),
            Some(ButtonHoldEvent::PressAndHold)
        );
        assert!(
            input
                .key_release_with_scene(&ui.render_shared(), ActivationKey::Enter)
                .is_none()
        );
        assert_eq!(read(&ui), (1, 2, 0, 3));

        configure(&mut ui, true, 50);
        assert!(press(&ui, &mut input, time(6000)));
        assert_eq!(advance(&mut ui, &mut input, time(6050)), None);
        assert_eq!(
            advance(&mut ui, &mut input, time(6300)),
            Some(ButtonHoldEvent::Repeat)
        );
        assert!(input.pointer_release_target().is_none());
        assert_eq!(read(&ui), (2, 3, 0, 3));

        configure(&mut ui, false, 0);
        assert!(!press(&ui, &mut input, time(7000)));
        assert_eq!(advance(&mut ui, &mut input, time(8000)), None);
        release(&mut ui, &mut input);
        assert_eq!(read(&ui), (3, 4, 0, 3));

        configure(&mut ui, false, 800);
        let (scene, layout) = prepare_list(&ui, &input, SIZE);
        let point = center(&layout, ACTION);
        assert!(input.begin_scroll_gesture(
            &scene,
            &layout,
            point,
            time(9000),
            ScrollGestureKind::Touch
        ));
        let shifted = Point {
            x: point.x,
            y: point.y + 7.0,
        };
        input.move_scroll_gesture(&scene, &layout, shifted, time(9010));
        assert_eq!(advance(&mut ui, &mut input, time(9800)), None);
        assert!(
            input
                .end_scroll_gesture(&scene, &layout, shifted, time(9810))
                .tap
        );
    }

    exercise(
        RepeatButtonsDemo::new(),
        |ui| {
            (
                ui.get_value(),
                ui.get_activations(),
                ui.get_commands(),
                ui.get_holds(),
            )
        },
        |ui, repeating, interval| {
            ui.set_repeating(repeating);
            ui.set_hold_interval(interval);
        },
    );
    exercise(
        interpret_controls_fixture("RepeatButtonsDemo"),
        |ui| {
            let int = |name| match ui.get(name).unwrap() {
                Value::Int(value) => value,
                other => panic!("expected an int, got {other:?}"),
            };
            (
                int("value"),
                int("activations"),
                int("commands"),
                int("holds"),
            )
        },
        |ui, repeating, interval| {
            ui.set("repeating", repeating.into()).unwrap();
            ui.set("hold-interval", interval.into()).unwrap();
        },
    );
}

#[test]
fn checkable_buttons_commit_before_callbacks_and_keep_state_by_row_key() {
    use controls_ui::CheckableButtonsDemo;
    use xrack_layout::{ActivationKey, Interaction, Point, Size};

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (bool, String, i64),
        filter_events: impl Fn(&C) -> String,
        configure: impl Fn(&mut C, &str, bool),
        reorder: impl FnOnce(&mut C),
    ) {
        let mut input = Interaction::default();
        let size = Size::new(440.0, 245.0);
        let pin = [0, 0];
        let tool = [0, 1];
        let first = [0, 2, 0, 0];
        let second = [0, 2, 0, 1];
        let (scene, layout) = prepare_list(&ui, &input, size);
        let bounds = layout.at_path(&pin).unwrap().bounds;
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: bounds.x + bounds.width / 2.0,
                y: bounds.y + bounds.height / 2.0,
            },
        );
        input.pointer_press_in_scene(&scene, &layout);
        assert_eq!(input.pointer_release_target().unwrap().path, pin);
        assert!(ui.dispatch_at(&scene, &pin, "clicked"));
        assert_eq!(read(&ui), (true, "on click-on ".into(), 0));

        let (scene, _) = prepare_list(&ui, &input, size);
        input.key_press_with_scene(&scene, ActivationKey::Space);
        assert_eq!(
            input.key_release_target(ActivationKey::Space).unwrap().path,
            pin
        );
        assert!(ui.dispatch_at(&scene, &pin, "clicked"));
        assert_eq!(read(&ui), (false, "on click-on off click-off ".into(), 0));

        configure(&mut ui, "pin-checkable", false);
        assert!(ui.dispatch("pin", "clicked"));
        configure(&mut ui, "allow-pin", false);
        assert!(!ui.dispatch_at(&scene, &pin, "clicked"));
        assert!(!ui.dispatch("pin", "clicked"));
        assert_eq!(
            read(&ui),
            (false, "on click-on off click-off click-off ".into(), 0)
        );
        configure(&mut ui, "pinned", true);
        assert_eq!(
            read(&ui),
            (true, "on click-on off click-off click-off ".into(), 0)
        );
        assert!(scene.at_path(&tool).unwrap().boolean("checked", false));
        assert!(ui.dispatch_at(&scene, &tool, "clicked"));
        assert!(
            !ui.render_shared()
                .at_path(&tool)
                .unwrap()
                .boolean("checked", true)
        );

        assert!(ui.dispatch_at(&scene, &first, "clicked"));
        let changed = ui.render_shared();
        assert!(changed.at_path(&first).unwrap().boolean("checked", false));
        assert!(!changed.at_path(&second).unwrap().boolean("checked", true));
        assert_eq!(read(&ui).2, 1);
        assert_eq!(filter_events(&ui), "Documents on click-on ");
        let marker = |scene: &xrack_runtime::Node, row: [usize; 4]| {
            scene
                .at_path(&[row.as_slice(), &[0, 0, 0]].concat())
                .and_then(|node| node.text("text"))
                .map(str::to_owned)
        };
        assert_eq!(marker(&changed, first).as_deref(), Some("●"));
        assert_eq!(marker(&changed, second).as_deref(), Some("○"));
        reorder(&mut ui);
        assert!(!ui.dispatch_at(&scene, &first, "clicked"));
        let reordered = ui.render_shared();
        assert_eq!(
            reordered.at_path(&second).unwrap().text("text"),
            Some("Documents ✓")
        );
        assert!(
            reordered
                .at_path(&second)
                .unwrap()
                .boolean("checked", false)
        );
        assert!(!reordered.at_path(&first).unwrap().boolean("checked", true));
        assert_eq!(marker(&reordered, second).as_deref(), Some("●"));
        assert_eq!(marker(&reordered, first).as_deref(), Some("○"));
        assert_eq!(read(&ui).2, 1);
        configure(&mut ui, "select-video", true);
        let initialized = ui.render_shared();
        assert_eq!(
            initialized.at_path(&first).unwrap().text("text"),
            Some("Video ✓")
        );
        assert_eq!(marker(&initialized, first).as_deref(), Some("●"));
        assert!(ui.dispatch_at(&initialized, &second, "clicked"));
        assert_eq!(
            filter_events(&ui),
            "Documents on click-on Documents off click-off "
        );
    }

    exercise(
        CheckableButtonsDemo::new(),
        |ui| (ui.get_pinned(), ui.get_events(), ui.get_filter_toggles()),
        CheckableButtonsDemo::get_filter_events,
        |ui, name, value| match name {
            "pinned" => ui.set_pinned(value),
            "pin-checkable" => ui.set_pin_checkable(value),
            "allow-pin" => ui.set_allow_pin(value),
            "select-video" => ui.set_select_video(value),
            _ => unreachable!(),
        },
        |ui| {
            assert!(
                ui.model_filters()
                    .sort_by(|left, right| right.label.cmp(&left.label))
            );
        },
    );
    exercise(
        interpret_controls_fixture("CheckableButtonsDemo"),
        |ui| {
            let Value::String(events) = ui.get("events").unwrap() else {
                unreachable!()
            };
            let Value::Int(toggles) = ui.get("filter-toggles").unwrap() else {
                unreachable!()
            };
            (ui.get("pinned") == Ok(true.into()), events, toggles)
        },
        |ui| match ui.get("filter-events").unwrap() {
            Value::String(events) => events,
            other => panic!("expected filter events, got {other:?}"),
        },
        |ui, name, value| ui.set(name, value.into()).unwrap(),
        |ui| {
            assert!(
                ui.record_model("filters")
                    .unwrap()
                    .model()
                    .sort_by(|left, right| {
                        let label = |row: &xrack_runtime::RecordValue| match row.field("label") {
                            Some(Value::String(label)) => label.clone(),
                            _ => unreachable!(),
                        };
                        label(right).cmp(&label(left))
                    })
            );
        },
    );
}

#[test]
fn terminal_events_follow_the_original_delegate_after_a_model_reorder() {
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{
        DragAction, DragEvent, EventResult, FocusEvent, FocusReason, KeyEvent, KeyPhase,
        PointerEvent, PointerEventKind,
    };

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("MovedFocusRowParity")
        .unwrap();
    let mut generated = expressions_ui::MovedFocusRowParity::new();
    let size = Size::new(360.0, 240.0);
    let input = Interaction::default();
    let (actual, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&generated, &input, size);
    let path = [0, 0, 0, 0];
    let pointer = [0, 0, 0, 1];
    let drag = [0, 0, 0, 2];
    let cancel = PointerEvent {
        kind: PointerEventKind::Cancel,
        ..Default::default()
    };
    let finished = DragEvent::Finished(DragAction::Copy);
    assert_eq!(actual.at_path(&path).unwrap().kind, ItemKind::FocusScope);
    assert_eq!(expected.at_path(&path).unwrap().kind, ItemKind::FocusScope);
    for model in [
        interpreted.string_model("labels").unwrap(),
        generated.model_labels(),
    ] {
        assert!(model.sort_by(|left, right| right.cmp(left)));
    }
    let key = KeyEvent {
        key: "x".into(),
        ..Default::default()
    };
    let loss = FocusEvent::Lost(FocusReason::LayoutChange);
    let mut delivered = Vec::new();
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &*actual),
        (&mut generated, &*expected),
    ] {
        assert_eq!(
            ui.key_event_at(scene, &path, KeyPhase::Pressed, &key),
            EventResult::Reject
        );
        assert!(!ui.pointer_event_at(
            scene,
            &pointer,
            &PointerEvent {
                kind: PointerEventKind::Down,
                ..Default::default()
            }
        ));
        assert!(!ui.drag_event_at(scene, &drag, &DragEvent::Started));
        delivered.push([
            ui.focus_event_at(scene, &path, loss),
            ui.pointer_event_at(scene, &pointer, &cancel),
            ui.drag_event_at(scene, &drag, &finished),
        ]);
    }
    assert_eq!(delivered, [[true; 3]; 2]);
    assert_eq!(
        interpreted.get("events"),
        Ok(Value::String("lost A@1;pointer A@1;drag A@1;".into()))
    );
    assert_eq!(generated.get_events(), "lost A@1;pointer A@1;drag A@1;");

    let replacement = vec!["A".into(), "B".into()];
    interpreted
        .set("labels", Value::StringList(replacement.clone()))
        .unwrap();
    generated.set_labels(replacement);
    assert!(!interpreted.focus_event_at(&actual, &path, loss));
    assert!(!generated.focus_event_at(&expected, &path, loss));
    assert!(!interpreted.pointer_event_at(&actual, &pointer, &cancel));
    assert!(!generated.pointer_event_at(&expected, &pointer, &cancel));
    assert!(!interpreted.drag_event_at(&actual, &drag, &finished));
    assert!(!generated.drag_event_at(&expected, &drag, &finished));
    assert_eq!(
        interpreted.get("events"),
        Ok(Value::String("lost A@1;pointer A@1;drag A@1;".into()))
    );
    assert_eq!(generated.get_events(), "lost A@1;pointer A@1;drag A@1;");
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn repeated_input_samples_each_state_predicate_once_per_route() {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{EventResult, KeyEvent, KeyPhase};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TableRowStatePredicateParity")
        .unwrap();
    let mut compiled = expressions_ui::TableRowStatePredicateParity::new();
    let locked = Rc::new(Cell::new(false));
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let compiled_reads = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("row-locked", {
            let locked = locked.clone();
            let reads = actual_reads.clone();
            Rc::new(move |args| {
                let [Value::Int(row)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*row);
                Ok(Some(locked.get().into()))
            })
        })
        .unwrap();
    compiled.on_row_locked({
        let locked = locked.clone();
        let reads = compiled_reads.clone();
        move |row| {
            reads.borrow_mut().push(row);
            locked.get()
        }
    });
    let interaction = Interaction::default();
    let size = Size::new(320.0, 200.0);
    let (actual_scene, _) = prepare_list(&actual, &interaction, size);
    let (compiled_scene, _) = prepare_list(&compiled, &interaction, size);
    actual_reads.take();
    compiled_reads.take();

    let path = [0, 0, 0, 0, 0, 0];
    let key = KeyEvent {
        key: "x".into(),
        ..Default::default()
    };
    for (value, expected) in [
        (true, EventResult::Reject),
        (false, EventResult::Accept),
        (true, EventResult::Reject),
    ] {
        locked.set(value);
        assert_eq!(
            compiled.key_event_at(&compiled_scene, &path, KeyPhase::Pressed, &key),
            expected
        );
        assert_eq!(
            actual.key_event_at(&actual_scene, &path, KeyPhase::Pressed, &key),
            expected
        );
        assert_eq!(compiled_reads.take(), [0]);
        assert_eq!(actual_reads.take(), [0]);
    }
    assert_eq!(compiled.get_events(), "key A;");
    assert_eq!(actual.get("events"), Ok("key A;".to_owned().into()));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn ordinary_repeated_group_boxes_toggle_by_row_identity() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RepeatedGroupParity")
        .unwrap();
    let mut generated = expressions_ui::RepeatedGroupParity::new();
    let first = [0, 0];
    let second = [0, 1];
    let nested = [0, 0, 0, 0];
    let old = interpreted.render_shared();
    let compiled_old = generated.render_shared();
    assert_same_scene(&old, &compiled_old);
    interpreted.set("allow-rows", false.into()).unwrap();
    generated.set_allow_rows(false);
    assert!(!interpreted.dispatch_at(&old, &first, "clicked"));
    assert!(!generated.dispatch_at(&compiled_old, &first, "clicked"));
    interpreted.set("allow-rows", true.into()).unwrap();
    generated.set_allow_rows(true);
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &*old),
        (&mut generated as &mut dyn Component, &*compiled_old),
    ] {
        assert!(ui.dispatch_at(scene, &nested, "clicked"));
        assert!(ui.dispatch_at(scene, &first, "clicked"));
        assert!(!ui.dispatch_at(scene, &nested, "clicked"));
        assert!(ui.dispatch_at(scene, &second, "clicked"));
        assert!(ui.dispatch_at(scene, &second, "clicked"));
    }
    let reordered = interpreted.string_model("labels").unwrap();
    assert!(reordered.sort_by(|left, right| right.cmp(left)));
    assert!(
        generated
            .model_labels()
            .sort_by(|left, right| right.cmp(left))
    );
    assert!(!interpreted.dispatch_at(&old, &first, "clicked"));
    assert!(!generated.dispatch_at(&compiled_old, &first, "clicked"));
    let actual = interpreted.render_shared();
    let expected = generated.render_shared();
    assert_same_scene(&actual, &expected);
    assert!(actual.at_path(&first).unwrap().boolean("checked", false));
    assert!(!actual.at_path(&second).unwrap().boolean("checked", true));
    assert!(
        !actual
            .at_path(&[0, 1, 0, 0])
            .unwrap()
            .boolean("checked", true)
    );
    assert!(actual.at_path(&nested).unwrap().boolean("checked", false));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn virtual_list_group_boxes_route_clicks_and_keep_state_by_row_identity() {
    use expressions_ui::VirtualListGroupParity;
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("VirtualListGroupParity")
        .unwrap();
    let mut expected = VirtualListGroupParity::new();
    let input = Interaction::default();
    let size = Size::new(320.0, 270.0);
    let old = [
        prepare_list(&actual, &input, size).0,
        prepare_list(&expected, &input, size).0,
    ];
    assert_same_scene(&old[0], &old[1]);

    actual.set("allow-rows", false.into()).unwrap();
    expected.set_allow_rows(false);
    for (ui, scene) in [&mut actual as &mut dyn Component, &mut expected]
        .into_iter()
        .zip(&old)
    {
        for view in [0, 1] {
            assert!(!ui.dispatch_at(scene, &[view, 0, 0], "clicked"));
        }
    }
    actual.set("allow-rows", true.into()).unwrap();
    expected.set_allow_rows(true);
    for (ui, scene) in [&mut actual as &mut dyn Component, &mut expected]
        .into_iter()
        .zip(&old)
    {
        for view in [0, 1] {
            assert!(
                ui.dispatch_at(scene, &[view, 0, 0, 0, 0], "clicked"),
                "nested group in view {view}"
            );
            assert!(
                ui.dispatch_at(scene, &[view, 0, 0], "clicked"),
                "root group in view {view}"
            );
            assert!(!ui.dispatch_at(scene, &[view, 0, 0, 0, 0], "clicked"));
            assert!(ui.dispatch_at(scene, &[view, 1, 0], "clicked"));
            assert!(ui.dispatch_at(scene, &[view, 1, 0], "clicked"));
        }
    }
    for model in [
        actual.string_model("labels").unwrap(),
        expected.model_labels(),
    ] {
        assert!(model.sort_by(|left, right| right.cmp(left)));
    }
    for (ui, scene) in [&mut actual as &mut dyn Component, &mut expected]
        .into_iter()
        .zip(&old)
    {
        for view in [0, 1] {
            assert!(!ui.dispatch_at(scene, &[view, 0, 0], "clicked"));
        }
    }
    let actual_scene = prepare_list(&actual, &input, size).0;
    let expected_scene = prepare_list(&expected, &input, size).0;
    assert_same_scene(&actual_scene, &expected_scene);
    for view in [0, 1] {
        assert!(
            actual_scene
                .at_path(&[view, 0, 0])
                .unwrap()
                .boolean("checked", false)
        );
        assert!(
            !actual_scene
                .at_path(&[view, 1, 0])
                .unwrap()
                .boolean("checked", true)
        );
        assert!(
            !actual_scene
                .at_path(&[view, 1, 0, 0, 0])
                .unwrap()
                .boolean("checked", true)
        );
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn linked_group_boxes_route_clicks_in_ordinary_and_filtered_repeats() {
    use expressions_ui::LinkedGroupRepeatParity;
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("LinkedGroupRepeatParity")
        .unwrap();
    let mut expected = LinkedGroupRepeatParity::new();
    let input = Interaction::default();
    let size = Size::new(320.0, 230.0);
    let old = [
        prepare_list(&actual, &input, size).0,
        prepare_list(&expected, &input, size).0,
    ];
    assert_same_scene(&old[0], &old[1]);
    let visible = [1, 0, 0];
    assert_eq!(
        old[0].at_path(&visible).unwrap().text("title"),
        Some("visible")
    );

    assert!(actual.dispatch_at(&old[0], &[0, 1], "clicked"));
    assert!(expected.dispatch_at(&old[1], &[0, 1], "clicked"));
    assert_eq!(actual.get("expanded"), Ok(false.into()));
    assert!(!expected.get_expanded());
    assert!(actual.dispatch_at(&old[0], &visible, "clicked"));
    assert!(expected.dispatch_at(&old[1], &visible, "clicked"));
    assert_eq!(actual.get("expanded"), Ok(true.into()));
    assert!(expected.get_expanded());

    let rows = actual.record_model("rows").unwrap();
    let next = rows
        .model()
        .row(0)
        .unwrap()
        .with_field(&["shown".into()], true.into())
        .unwrap();
    assert!(rows.model().set_row(0, next));
    let rows = expected.model_rows();
    let mut next = rows.row(0).unwrap();
    next.shown = true;
    assert!(rows.set_row(0, next));
    assert!(!actual.dispatch_at(&old[0], &visible, "clicked"));
    assert!(!expected.dispatch_at(&old[1], &visible, "clicked"));
    assert_eq!(actual.get("expanded"), Ok(true.into()));
    assert!(expected.get_expanded());

    let scenes = [
        prepare_list(&actual, &input, size).0,
        prepare_list(&expected, &input, size).0,
    ];
    assert_same_scene(&scenes[0], &scenes[1]);
    assert_eq!(
        scenes[0].at_path(&visible).unwrap().text("title"),
        Some("hidden")
    );
    assert!(actual.dispatch_at(&scenes[0], &visible, "clicked"));
    assert!(expected.dispatch_at(&scenes[1], &visible, "clicked"));
    assert_eq!(actual.get("expanded"), Ok(false.into()));
    assert!(!expected.get_expanded());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn action_bound_item_delegate_rechecks_live_row_for_both_activation_routes() {
    use expressions_ui::ItemActionRouteParity;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::ControlAction::ActivateAction;

    let raw = xrack_compiler::mlir::lower(
        &xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap(),
        "expressions.xr",
    )
    .unwrap();
    let mut actual = xrack_interpreter::load_mlir(&raw)
        .unwrap()
        .create("ItemActionRouteParity")
        .unwrap();
    let mut expected = ItemActionRouteParity::new();
    let input = Interaction::default();
    let size = Size::new(300.0, 120.0);
    let (interpreted, _) = prepare_list(&actual, &input, size);
    let (compiled, _) = prepare_list(&expected, &input, size);
    let first = [0, 0, 0];
    let second = [0, 1, 0];
    let dynamic_rows = actual.record_model("rows").unwrap();
    let compiled_rows = expected.model_rows();
    let row = dynamic_rows.model().row(0).unwrap();
    assert!(dynamic_rows.model().set_row(
        0,
        row.with_field(&["allowed".into()], false.into()).unwrap()
    ));
    let mut record = compiled_rows.row(0).unwrap();
    record.allowed = false;
    assert!(compiled_rows.set_row(0, record));

    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &interpreted),
        (&mut expected, &compiled),
    ] {
        assert!(!ui.dispatch_at(scene, &first, "clicked"));
        assert!(!ui.control_at(scene, &first, ActivateAction));
        assert!(ui.dispatch_at(scene, &second, "clicked"));
        assert!(ui.control_at(scene, &second, ActivateAction));
    }
    actual.set("command-enabled", false.into()).unwrap();
    expected.set_command_enabled(false);
    assert!(!actual.control_at(&interpreted, &second, ActivateAction));
    assert!(!expected.control_at(&compiled, &second, ActivateAction));
    assert_eq!(actual.get("activations"), Ok(2_i64.into()));
    assert_eq!(expected.get_activations(), 2);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn action_bound_item_delegate_rejects_row_changes_during_command_preparation() {
    use expressions_ui::ItemActionRouteParity;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::ControlAction::ActivateAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let input = Interaction::default();
    let size = Size::new(300.0, 120.0);
    for (change, accepted) in [
        ("disable", false),
        ("remove", false),
        ("reorder", false),
        ("unrelated", true),
    ] {
        let mut actual = program.create("ItemActionRouteParity").unwrap();
        let mut expected = ItemActionRouteParity::new();
        let (interpreted, _) = prepare_list(&actual, &input, size);
        let (compiled, _) = prepare_list(&expected, &input, size);
        let index = usize::from(change == "unrelated");
        let actual_rows = actual.record_model("rows").unwrap().model().clone();
        let replacement = actual_rows
            .row(index)
            .unwrap()
            .with_field(&["allowed".into()], false.into())
            .unwrap();
        actual
            .on(
                "prepare-action",
                Rc::new(move |_| {
                    match change {
                        "remove" => {
                            actual_rows.remove(0).unwrap();
                        }
                        "reorder" => {
                            assert!(actual_rows.sort_by(|left, right| {
                                let label =
                                    |row: &xrack_runtime::RecordValue| match row.field("label") {
                                        Some(Value::String(label)) => label.clone(),
                                        _ => unreachable!(),
                                    };
                                label(right).cmp(&label(left))
                            }));
                        }
                        _ => {
                            assert!(actual_rows.set_row(index, replacement.clone()));
                        }
                    }
                    Ok(Some(true.into()))
                }),
            )
            .unwrap();
        let compiled_rows = expected.model_rows();
        let mut replacement = compiled_rows.row(index).unwrap();
        replacement.allowed = false;
        expected.on_prepare_action(move || {
            match change {
                "remove" => {
                    compiled_rows.remove(0).unwrap();
                }
                "reorder" => {
                    assert!(compiled_rows.sort_by(|left, right| right.label.cmp(&left.label)));
                }
                _ => {
                    assert!(compiled_rows.set_row(index, replacement.clone()));
                }
            }
            true
        });
        assert_eq!(
            actual.control_at(&interpreted, &[0, 0, 0], ActivateAction),
            accepted,
            "{change}"
        );
        assert_eq!(
            expected.control_at(&compiled, &[0, 0, 0], ActivateAction),
            accepted,
            "{change}"
        );
        assert_eq!(actual.get("activations"), Ok(i64::from(accepted).into()));
        assert_eq!(expected.get_activations(), i64::from(accepted));
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn item_delegate_activation_checks_live_row_bindings() {
    use expressions_ui::ItemActivationParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{RecordValue, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ItemActivationParity")
        .unwrap();
    let mut generated = ItemActivationParity::new();
    let actual_calls = Rc::new(Cell::new(0));
    let compiled_calls = Rc::new(Cell::new(0));
    actual
        .on("allow-row", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                calls.set(calls.get() + 1);
                Ok(args.first().cloned())
            })
        })
        .unwrap();
    generated.on_allow_row({
        let calls = compiled_calls.clone();
        move |allowed| {
            calls.set(calls.get() + 1);
            allowed
        }
    });
    let input = Interaction::default();
    let size = Size::new(300.0, 120.0);
    let (scene, _) = prepare_list(&actual, &input, size);
    let (compiled_scene, _) = prepare_list(&generated, &input, size);
    assert_eq!((actual_calls.replace(0), compiled_calls.replace(0)), (2, 2));
    let first = [0, 0, 0];
    let second = [0, 1, 0];
    assert!(actual.dispatch_at(&scene, &first, "clicked"));
    assert!(generated.dispatch_at(&compiled_scene, &first, "clicked"));
    assert_eq!((actual_calls.get(), compiled_calls.get()), (0, 0));

    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected rows");
    };
    let model = rows.model();
    let compiled_model = generated.model_rows();
    let set_allowed = |model: &VecModel<RecordValue>, allowed| {
        let row = model
            .row(0)
            .unwrap()
            .with_field(&["allowed".into()], Value::Bool(allowed))
            .unwrap();
        assert!(model.set_row(0, row));
    };
    set_allowed(model, false);
    let mut row = compiled_model.row(0).unwrap();
    row.allowed = false;
    assert!(compiled_model.set_row(0, row));
    assert!(!actual.dispatch_at(&scene, &first, "clicked"));
    assert!(!generated.dispatch_at(&compiled_scene, &first, "clicked"));
    assert!(!actual.dispatch_at(&scene, &first, "clicked"));
    assert!(!generated.dispatch_at(&compiled_scene, &first, "clicked"));
    assert_eq!((actual_calls.replace(0), compiled_calls.replace(0)), (1, 1));
    assert!(actual.dispatch_at(&scene, &second, "clicked"));
    assert!(generated.dispatch_at(&compiled_scene, &second, "clicked"));
    assert_eq!((actual_calls.get(), compiled_calls.get()), (0, 0));

    set_allowed(model, true);
    let mut row = compiled_model.row(0).unwrap();
    row.allowed = true;
    assert!(compiled_model.set_row(0, row));
    actual.set("locked", true.into()).unwrap();
    generated.set_locked(true);
    assert!(!actual.dispatch_at(&scene, &first, "clicked"));
    assert!(!generated.dispatch_at(&compiled_scene, &first, "clicked"));
    assert_eq!((actual_calls.get(), compiled_calls.get()), (0, 0));

    actual.set("locked", false.into()).unwrap();
    generated.set_locked(false);
    actual
        .on("allow-row", {
            let model = model.clone();
            Rc::new(move |args| {
                model.remove(0).unwrap();
                Ok(args.first().cloned())
            })
        })
        .unwrap();
    generated.on_allow_row({
        let model = compiled_model.clone();
        move |allowed| {
            model.remove(0).unwrap();
            allowed
        }
    });
    assert!(!actual.dispatch_at(&scene, &first, "clicked"));
    assert!(!generated.dispatch_at(&compiled_scene, &first, "clicked"));
    assert_eq!(model.len(), 1);
    assert_eq!(compiled_model.len(), 1);
    assert_eq!(actual.get("activations"), Ok(2_i64.into()));
    assert_eq!(generated.get_activations(), 2);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn shortcut_chords_repeat_conflict_and_modal_scope_match_compiled_mode() {
    use menu_ui::ShortcutDemo;
    use std::time::Instant;
    use xrack_layout::{Interaction, ShortcutOutcome, Size};
    use xrack_runtime::{ControlAction, DialogRole};

    let mut actual = interpret_menu_fixture("ShortcutDemo");
    let mut expected = ShortcutDemo::new();
    let mut actual_input = Interaction::default();
    let mut expected_input = Interaction::default();
    let size = Size::new(532.0, 344.0);
    let now = Instant::now();
    fn press_pair(
        (actual, actual_input): (&mut Instance, &mut Interaction),
        (expected, expected_input): (&mut ShortcutDemo, &mut Interaction),
        key: &str,
        repeat: bool,
        size: Size,
        now: Instant,
    ) -> ShortcutOutcome {
        let outcome = deliver_shortcut(actual, actual_input, key, repeat, size, now);
        assert_eq!(
            outcome,
            deliver_shortcut(expected, expected_input, key, repeat, size, now)
        );
        outcome
    }

    macro_rules! press {
        ($key:literal, $repeat:literal) => {
            press_pair(
                (&mut actual, &mut actual_input),
                (&mut expected, &mut expected_input),
                $key,
                $repeat,
                size,
                now,
            )
        };
    }
    assert_eq!(press!("Primary+K", false), ShortcutOutcome::Consumed);
    assert!(matches!(
        press!("Primary+P", false),
        ShortcutOutcome::Activate(_)
    ));
    assert!(matches!(press!("F9", false), ShortcutOutcome::Activate(_)));
    assert_eq!(press!("F9", true), ShortcutOutcome::Consumed);
    assert!(matches!(press!("F7", true), ShortcutOutcome::Activate(_)));
    assert_eq!(press!("F8", false), ShortcutOutcome::Unmatched);

    let (scene, layout) = prepare_list(&actual, &actual_input, size);
    let (expected_scene, expected_layout) = prepare_list(&expected, &expected_input, size);
    let entry = [4, 3, 0];
    actual_input.accessibility_focus(
        actual_input
            .accessibility_target(&scene, &layout, &entry)
            .unwrap(),
    );
    expected_input.accessibility_focus(
        expected_input
            .accessibility_target(&expected_scene, &expected_layout, &entry)
            .unwrap(),
    );
    assert!(matches!(press!("F8", false), ShortcutOutcome::Activate(_)));

    actual.set("conflict", Value::Bool(true)).unwrap();
    expected.set_conflict(true);
    assert!(
        matches!(press!("F6", false), ShortcutOutcome::Ambiguous(actions) if actions.len() == 2)
    );
    actual.set("dialog-open", Value::Bool(true)).unwrap();
    expected.set_dialog_open(true);
    assert!(matches!(press!("F6", false), ShortcutOutcome::Activate(_)));
    assert_eq!(press!("F9", false), ShortcutOutcome::Unmatched);

    assert_eq!(actual.get("commands").unwrap(), Value::Int(2));
    assert_eq!(actual.get("repeats").unwrap(), Value::Int(1));
    assert_eq!(actual.get("focused-hits").unwrap(), Value::Int(1));
    assert_eq!(actual.get("conflicts").unwrap(), Value::Int(2));
    assert_eq!(actual.get("dialog-hits").unwrap(), Value::Int(1));
    assert_eq!(actual.get("window-hits").unwrap(), Value::Int(0));
    let scene = actual.render();
    let expected_scene = expected.render();
    let dialog = [5];
    assert_eq!(
        expected_scene.at_path(&dialog).unwrap().element_id(),
        Some("shortcut-dialog")
    );
    assert!(actual.control_at(&scene, &dialog, ControlAction::Dialog(DialogRole::Reject)));
    assert!(expected.control_at(
        &expected_scene,
        &dialog,
        ControlAction::Dialog(DialogRole::Reject)
    ));
    assert_eq!(actual.get("dialog-open").unwrap(), Value::Bool(false));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn virtual_numeric_editors_recheck_row_availability() {
    use std::rc::Rc;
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
    for view in [0, 1] {
        let mut interpreted = program.create("RowSpinOptionsParity").unwrap();
        let mut compiled = expressions_ui::RowSpinOptionsParity::new();
        let size = Size::new(480.0, 250.0);
        let (actual, _) = prepare_list(&interpreted, &interaction, size);
        let (expected, _) = prepare_list(&compiled, &interaction, size);
        let spin = [view, 0, 0, 0];
        let slider = [view, 0, 0, 2];
        let click_spin = |ui: &mut dyn Component, scene: &Node| {
            ui.control_at(scene, &spin, ControlAction::Spin(SpinAction::Increase))
        };
        let move_slider = |ui: &mut dyn Component, scene: &Node| {
            ui.adjust_range_at(scene, &slider, RangeAction::CommitFraction(0.4))
        };
        interpreted.set("row-visible", false.into()).unwrap();
        compiled.set_row_visible(false);
        assert!(!click_spin(&mut interpreted, &actual));
        assert!(
            !click_spin(&mut compiled, &expected),
            "hidden row in view {view}"
        );
        assert!(!move_slider(&mut interpreted, &actual));
        assert!(
            !move_slider(&mut compiled, &expected),
            "hidden row in view {view}"
        );
        interpreted.set("row-visible", true.into()).unwrap();
        compiled.set_row_visible(true);
        if view == 0 {
            interpreted
                .on("record-history", {
                    let weak = interpreted.as_weak();
                    Rc::new(move |_| {
                        weak.upgrade()
                            .unwrap()
                            .set("row-visible", false.into())
                            .unwrap();
                        Ok(Some(true.into()))
                    })
                })
                .unwrap();
            compiled.on_record_history({
                let weak = compiled.as_weak();
                move || {
                    weak.upgrade().unwrap().set_row_visible(false);
                    true
                }
            });
            assert!(!move_slider(&mut interpreted, &actual));
            assert!(!move_slider(&mut compiled, &expected));
            interpreted.set("row-visible", true.into()).unwrap();
            compiled.set_row_visible(true);
            interpreted
                .on("record-history", Rc::new(|_| Ok(Some(true.into()))))
                .unwrap();
            compiled.on_record_history(|| true);
        }
        let rows = interpreted.record_model("rows").unwrap();
        assert_eq!(
            rows.model().row(0).unwrap().field("amount"),
            Some(&Value::Int(10))
        );
        assert_eq!(compiled.model_rows().row(0).unwrap().amount, 10);
        assert_eq!(
            rows.model().row(0).unwrap().field("level"),
            Some(&Value::Float(10.0))
        );
        assert_eq!(compiled.model_rows().row(0).unwrap().level, 10.0);
        assert!(move_slider(&mut interpreted, &actual));
        assert!(move_slider(&mut compiled, &expected));
        assert_eq!(
            rows.model().row(0).unwrap().field("level"),
            Some(&Value::Float(40.0))
        );
        assert_eq!(compiled.model_rows().row(0).unwrap().level, 40.0);
        let (actual, _) = prepare_list(&interpreted, &interaction, size);
        let (expected, _) = prepare_list(&compiled, &interaction, size);
        assert!(click_spin(&mut interpreted, &actual));
        assert!(click_spin(&mut compiled, &expected));
        assert_eq!(
            rows.model().row(0).unwrap().field("amount"),
            Some(&Value::Int(11))
        );
        assert_eq!(compiled.model_rows().row(0).unwrap().amount, 11);
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn virtual_range_commits_recheck_row_limits_and_history_callbacks() {
    use expressions_ui::RowSpinOptionsParity;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::RangeAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let input = Interaction::default();
    let size = Size::new(480.0, 250.0);
    for (view, column, kind) in [
        (0, 2, "Slider"),
        (1, 2, "Slider"),
        (0, 3, "Dial"),
        (1, 3, "Dial"),
    ] {
        let mut actual = program.create("RowSpinOptionsParity").unwrap();
        let mut generated = RowSpinOptionsParity::new();
        let range = [view, 0, 0, column];
        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled_scene, _) = prepare_list(&generated, &input, size);
        assert_eq!(scene.at_path(&range).unwrap().kind, kind);
        assert_eq!(compiled_scene.at_path(&range).unwrap().kind, kind);

        if kind == "Dial" {
            actual.set("dial-wrap", true.into()).unwrap();
            generated.set_dial_wrap(true);
            assert!(!actual.adjust_range_at(&scene, &range, RangeAction::Increase));
            assert!(!generated.adjust_range_at(&compiled_scene, &range, RangeAction::Increase));
            actual.set("dial-wrap", false.into()).unwrap();
            generated.set_dial_wrap(false);
        }

        let Value::RecordList(rows) = actual.get("rows").unwrap() else {
            panic!("expected rows");
        };
        let model = rows.model();
        let compiled_model = generated.model_rows();
        let set_limit = |model: &xrack_runtime::VecModel<xrack_runtime::RecordValue>,
                         limit: i64| {
            let row = model
                .row(0)
                .unwrap()
                .with_field(&["limit".into()], limit.into())
                .unwrap();
            assert!(model.set_row(0, row));
        };
        set_limit(model, 20);
        let mut row = compiled_model.row(0).unwrap();
        row.limit = 20;
        assert!(compiled_model.set_row(0, row));
        let commit = RangeAction::CommitFraction(0.75);
        assert!(!actual.adjust_range_at(&scene, &range, commit), "{kind}");
        assert!(
            !generated.adjust_range_at(&compiled_scene, &range, commit),
            "{kind}"
        );
        assert_eq!(
            model.row(0).unwrap().field("level"),
            Some(&Value::Float(10.0))
        );
        assert_eq!(compiled_model.row(0).unwrap().level, 10.0);

        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled_scene, _) = prepare_list(&generated, &input, size);
        assert!(actual.adjust_range_at(&scene, &range, commit), "{kind}");
        assert!(
            generated.adjust_range_at(&compiled_scene, &range, commit),
            "{kind}"
        );
        assert_eq!(
            model.row(0).unwrap().field("level"),
            Some(&Value::Float(15.0))
        );
        assert_eq!(compiled_model.row(0).unwrap().level, 15.0);

        if view == 0 {
            let (scene, _) = prepare_list(&actual, &input, size);
            let (compiled_scene, _) = prepare_list(&generated, &input, size);
            actual
                .on("record-history", {
                    let model = model.clone();
                    Rc::new(move |_| {
                        set_limit(&model, 5);
                        Ok(Some(true.into()))
                    })
                })
                .unwrap();
            generated.on_record_history({
                let model = compiled_model.clone();
                move || {
                    let mut row = model.row(0).unwrap();
                    row.limit = 5;
                    assert!(model.set_row(0, row));
                    true
                }
            });
            let commit = RangeAction::CommitFraction(0.5);
            assert!(!actual.adjust_range_at(&scene, &range, commit), "{kind}");
            assert!(
                !generated.adjust_range_at(&compiled_scene, &range, commit),
                "{kind}"
            );
            let row = model.row(0).unwrap();
            assert_eq!(row.field("limit"), Some(&Value::Int(5)));
            assert_eq!(row.field("level"), Some(&Value::Float(15.0)));
            assert_eq!(compiled_model.row(0).unwrap().limit, 5);
            assert_eq!(compiled_model.row(0).unwrap().level, 15.0);

            actual
                .on("record-history", Rc::new(|_| Ok(Some(true.into()))))
                .unwrap();
            generated.on_record_history(|| true);
            let actual_scene = actual.render_shared();
            let compiled_scene = generated.render_shared();
            assert!(actual.replay_table_edit_at(&actual_scene, &[0], false));
            assert!(generated.replay_table_edit_at(&compiled_scene, &[0], false));
            assert_eq!(
                model.row(0).unwrap().field("level"),
                Some(&Value::Float(10.0))
            );
            assert_eq!(compiled_model.row(0).unwrap().level, 10.0);
            assert_eq!(model.row(0).unwrap().field("limit"), Some(&Value::Int(5)));
            assert_eq!(compiled_model.row(0).unwrap().limit, 5);
        }
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn virtual_spin_commits_recheck_row_limits_and_precision() {
    use expressions_ui::RowSpinOptionsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, SpinAction, SpinDecimal};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let input = Interaction::default();
    let size = Size::new(480.0, 250.0);
    let integer_commit = ControlAction::Spin(SpinAction::CommitIfCurrent {
        original: 10,
        value: 75,
    });
    let decimal_commit = |original, value| {
        ControlAction::Spin(SpinAction::CommitDecimalIfCurrent {
            original: SpinDecimal::new(original),
            value: SpinDecimal::new(value).unwrap(),
        })
    };
    for view in [0, 1] {
        let mut actual = program.create("RowSpinOptionsParity").unwrap();
        let mut generated = RowSpinOptionsParity::new();
        let integer = [view, 0, 0, 0];
        let decimal = [view, 0, 0, 1];
        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled_scene, _) = prepare_list(&generated, &input, size);
        let Value::RecordList(rows) = actual.get("rows").unwrap() else {
            panic!("expected rows");
        };
        let row = rows
            .model()
            .row(0)
            .unwrap()
            .with_field(&["limit".into()], 20_i64.into())
            .unwrap();
        assert!(rows.model().set_row(0, row));
        let mut row = generated.model_rows().row(0).unwrap();
        row.limit = 20;
        assert!(generated.model_rows().set_row(0, row));
        for (ui, old_scene) in [
            (&mut actual as &mut dyn Component, &*scene),
            (&mut generated, &*compiled_scene),
        ] {
            assert!(!ui.control_at(old_scene, &integer, integer_commit));
            assert!(!ui.control_at(old_scene, &decimal, decimal_commit(10.0, 75.0)));
        }
        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled_scene, _) = prepare_list(&generated, &input, size);
        for (ui, current) in [
            (&mut actual as &mut dyn Component, &*scene),
            (&mut generated, &*compiled_scene),
        ] {
            assert!(ui.control_at(current, &integer, integer_commit));
            assert!(ui.control_at(current, &decimal, decimal_commit(10.0, 75.0)));
        }
        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled_scene, _) = prepare_list(&generated, &input, size);
        actual.set("precision", 1_i64.into()).unwrap();
        generated.set_precision(1);
        let commit = decimal_commit(20.0, 12.345);
        assert!(!actual.control_at(&scene, &decimal, commit));
        assert!(!generated.control_at(&compiled_scene, &decimal, commit));
        let (scene, _) = prepare_list(&actual, &input, size);
        let (compiled_scene, _) = prepare_list(&generated, &input, size);
        assert!(actual.control_at(&scene, &decimal, commit));
        assert!(generated.control_at(&compiled_scene, &decimal, commit));
        let row = rows.model().row(0).unwrap();
        assert_eq!(row.field("amount"), Some(&Value::Int(20)));
        assert_eq!(row.field("level"), Some(&Value::Float(12.3)));
        assert_eq!(generated.get_rows()[0].amount, 20);
        assert_eq!(generated.get_rows()[0].level, 12.3);
        if view == 0 {
            let (scene, _) = prepare_list(&actual, &input, size);
            let (compiled_scene, _) = prepare_list(&generated, &input, size);
            actual
                .on("record-history", {
                    let owner = Cell::new(Some(actual.clone()));
                    Rc::new(move |_| {
                        if let Some(owner) = owner.take() {
                            owner.set("precision", 2_i64.into()).unwrap();
                        }
                        Ok(Some(true.into()))
                    })
                })
                .unwrap();
            generated.on_record_history({
                let owner = generated.as_weak();
                move || {
                    owner.upgrade().unwrap().set_precision(2);
                    true
                }
            });
            let commit = decimal_commit(12.3, 11.11);
            assert!(!actual.control_at(&scene, &decimal, commit));
            assert!(!generated.control_at(&compiled_scene, &decimal, commit));
            assert_eq!(actual.get("precision"), Ok(2_i64.into()));
            assert_eq!(generated.get_precision(), 2);
            assert_eq!(
                rows.model().row(0).unwrap().field("level"),
                Some(&Value::Float(12.3))
            );
            assert_eq!(generated.get_rows()[0].level, 12.3);
        }
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn decimal_spin_commit_guards_live_values_and_virtual_record_fields() {
    use controls_ui::{DecimalPrice, DecimalSpinDemo};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, SpinAction, SpinDecimal};

    let mut actual = interpret_controls_fixture("DecimalSpinDemo");
    let mut expected = DecimalSpinDemo::new();
    let path = [1];
    let decimal = |original, value| {
        ControlAction::Spin(SpinAction::CommitDecimalIfCurrent {
            original: SpinDecimal::new(original),
            value: SpinDecimal::new(value).unwrap(),
        })
    };
    for action in [
        ControlAction::Spin(SpinAction::Increase),
        decimal(0.3, -1.236),
    ] {
        assert!(actual.control_at(&actual.render(), &path, action));
        assert!(expected.control_at(&expected.render(), &path, action));
    }
    assert_eq!(actual.get("level").unwrap(), Value::Float(-1.24));
    let scene = actual.render();
    let expected_scene = expected.render();
    actual.set("level", Value::Float(1.1)).unwrap();
    expected.set_level(1.1);
    assert!(!actual.control_at(&scene, &path, decimal(-1.24, 1.5)));
    assert!(!expected.control_at(&expected_scene, &path, decimal(-1.24, 1.5)));

    let Value::RecordList(prices) = actual.get("prices").unwrap() else {
        panic!("expected prices model")
    };
    let model = prices.model();
    let expected_model = expected.model_prices();
    let input = Interaction::default();
    let size = Size::new(480.0, 306.0);
    let cell = [5, 0, 0, 1];
    let (scene, _) = prepare_list(&actual, &input, size);
    let (expected_scene, _) = prepare_list(&expected, &input, size);
    let row = model
        .row(0)
        .unwrap()
        .with_field(&["label".into()], Value::String("已改名".into()))
        .unwrap();
    assert!(model.set_row(0, row));
    assert!(expected_model.set_row(
        0,
        DecimalPrice {
            label: "已改名".into(),
            price: 12.5
        }
    ));
    let commit = decimal(12.5, 12.75);
    assert!(actual.control_at(&scene, &cell, commit));
    assert!(expected.control_at(&expected_scene, &cell, commit));
    assert!(!actual.control_at(&scene, &cell, commit));
    assert!(!expected.control_at(&expected_scene, &cell, commit));
    let row = model.row(0).unwrap();
    assert_eq!(row.field("label"), Some(&Value::String("已改名".into())));
    assert_eq!(row.field("price"), Some(&Value::Float(12.75)));
    assert_eq!(
        actual.get("edits").unwrap(),
        Value::Int(expected.get_edits())
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn keyed_stack_layout_mounts_one_page_and_preserves_its_row_on_reorder() {
    use navigation_ui::ModelStackLayoutDemo;
    use xrack_layout::{Interaction, Size};
    let mut actual = interpret_navigation_fixture("ModelStackLayoutDemo");
    let mut generated = ModelStackLayoutDemo::new();
    fn exercise(ui: &mut impl Component) {
        let mut input = Interaction::default();
        let size = Size::new(520.0, 282.0);
        let (scene, _) = prepare_list(ui, &input, size);
        let key = scene.row_key_at(&[1, 1]).unwrap();
        let editors = |scene: &Node| {
            scene.children[1]
                .children
                .iter()
                .filter(|row| !row.children.is_empty())
                .count()
        };
        assert_eq!(editors(&scene), 1);
        assert!(ui.dispatch_at(&scene, &[1, 1, 0, 1], "clicked"));
        let (scene, layout) = prepare_list(ui, &input, size);
        let target = input
            .accessibility_target(&scene, &layout, &[1, 1, 0, 2])
            .unwrap();
        input.focus_target(&scene, &layout, target);
        assert!(input.is_focused(&[1, 1, 0, 2]));
        navigation_fixture_shortcut(ui, &mut input, &scene, &layout, "F6");
        let (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);
        assert!(input.is_focused(&[1, 2, 0, 1]));

        navigation_fixture_shortcut(ui, &mut input, &scene, &layout, "F7");
        let (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);
        assert!(input.is_focused(&[1, 2, 0, 1]));
        navigation_fixture_shortcut(ui, &mut input, &scene, &layout, "F6");
        let (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);
        assert_eq!(editors(&scene), 1);
        assert_eq!(scene.row_key_at(&[1, 0]), Some(key));
        assert!(input.is_focused(&[1, 0, 0, 2]));
        assert_eq!(
            scene.find("editor-title").unwrap().text("text"),
            Some("Draft · Edit 1 times")
        );
    }
    exercise(&mut actual);
    exercise(&mut generated);
    assert_eq!(actual.get("active-index"), Ok(0_i64.into()));
    assert_eq!(generated.get_active_index(), 0);
    assert_eq!(actual.get("selected"), Ok("draft".to_owned().into()));
    assert_eq!(generated.get_selected(), "draft");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn repeated_swipe_pages_mount_lazily_and_keep_state_by_model_row() {
    use navigation_ui::{ModelSwipeDemo, WorkspaceTab};
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{ControlAction, group_index};

    let mut actual = interpret_navigation_fixture("ModelSwipeDemo");
    let mut generated = ModelSwipeDemo::new();
    let actual_reads = Rc::new(RefCell::new(Vec::<String>::new()));
    let generated_reads = Rc::new(RefCell::new(Vec::<String>::new()));
    actual
        .on("content-title", {
            let reads = actual_reads.clone();
            Rc::new(move |args| {
                let [Value::String(title)] = args else {
                    panic!("expected one page title");
                };
                reads.borrow_mut().push(title.clone());
                Ok(Some(title.clone().into()))
            })
        })
        .unwrap();
    generated.on_content_title({
        let reads = generated_reads.clone();
        move |title| {
            reads.borrow_mut().push(title.clone());
            title
        }
    });

    let check = |ui: &dyn Component, index: usize, title: &str| {
        let scene = ui.render();
        let bar = scene.at_path(&[0]).unwrap();
        let pages = scene.at_path(&[1]).unwrap();
        assert_eq!(group_index(bar), Some(index));
        assert_eq!(group_index(pages), Some(index));
        assert_eq!(
            pages
                .children
                .iter()
                .filter(|row| !row.children.is_empty())
                .count(),
            1
        );
        assert_eq!(
            scene.find("editor-title").unwrap().text("text"),
            Some(title)
        );
        scene
    };
    check(&actual, 1, "Draft · Edit 0 times");
    check(&generated, 1, "Draft · Edit 0 times");
    assert!(
        !actual_reads.borrow().is_empty()
            && actual_reads.borrow().iter().all(|title| title == "Draft")
    );
    assert!(
        !generated_reads.borrow().is_empty()
            && generated_reads
                .borrow()
                .iter()
                .all(|title| title == "Draft")
    );

    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        let first = ui.render();
        assert!(ui.dispatch_at(&first, &[1, 1, 0, 1], "clicked"));
        check(ui, 1, "Draft · Edit 1 times");

        assert!(ui.control_at(&ui.render(), &[1], ControlAction::Select(2)));
        check(ui, 2, "Notes · Edit 0 times");
        assert!(!ui.dispatch_at(&first, &[1, 1, 0, 1], "clicked"));
        assert!(ui.control_at(&ui.render(), &[0], ControlAction::Select(1)));
        check(ui, 1, "Draft · Edit 1 times");
    }
    assert!(
        !actual_reads
            .borrow()
            .iter()
            .any(|title| title == "Overview")
    );
    assert!(
        !generated_reads
            .borrow()
            .iter()
            .any(|title| title == "Overview")
    );

    let Value::RecordList(rows) = actual.get("documents").unwrap() else {
        panic!("expected documents");
    };
    let actual_model = rows.model();
    let model = generated.model_documents();
    let old_actual = actual.render();
    let old_generated = generated.render();
    assert!(actual_model.remove(0).is_some());
    assert!(model.remove(0).is_some());
    check(&actual, 0, "Draft · Edit 1 times");
    check(&generated, 0, "Draft · Edit 1 times");
    assert!(!actual.dispatch_at(&old_actual, &[1, 1, 0, 1], "clicked"));
    assert!(!generated.dispatch_at(&old_generated, &[1, 1, 0, 1], "clicked"));

    let draft = actual_model.remove(0).unwrap();
    assert!(model.remove(0).is_some());
    assert!(actual.render().find("editor-title").is_none());
    assert!(generated.render().find("editor-title").is_none());
    assert_eq!(actual.get("page-index"), Ok((-1_i64).into()));
    assert_eq!(generated.get_page_index(), -1);

    actual_model.push(draft);
    model.push(WorkspaceTab {
        title: "Draft".into(),
        id: "draft".into(),
    });
    check(&actual, 1, "Draft · Edit 0 times");
    check(&generated, 1, "Draft · Edit 0 times");
    assert_eq!(actual.get("page-changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_page_changes(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn virtual_check_delegates_dispatch_after_committing_the_row() {
    use expressions_ui::ToggleDelegateEvents;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::CheckState;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ToggleDelegateEvents")
        .unwrap();
    let mut generated = ToggleDelegateEvents::new();
    let input = Interaction::default();
    let size = Size::new(240.0, 180.0);
    let checked = [0, 0, 0];
    let tristate = [1, 0, 0];

    let (scene, _) = prepare_list(&actual, &input, size);
    let (generated_scene, _) = prepare_list(&generated, &input, size);
    for scene in [&scene, &generated_scene] {
        assert_eq!(
            scene
                .dispatch_target(&checked, "clicked")
                .map(|node| node.kind),
            Some(ItemKind::CheckBox)
        );
    }
    assert!(
        actual.dispatch_at(&scene, &checked, "clicked"),
        "{:?}",
        actual.take_error()
    );
    assert!(generated.dispatch_at(&generated_scene, &checked, "clicked"));
    assert!(!actual.dispatch_at(&scene, &checked, "clicked"));
    assert!(!generated.dispatch_at(&generated_scene, &checked, "clicked"));
    assert_eq!(actual.get("trace"), Ok(Value::Int(13)));
    assert_eq!(generated.get_trace(), 13);

    let (scene, _) = prepare_list(&actual, &input, size);
    let (generated_scene, _) = prepare_list(&generated, &input, size);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, scene),
        (&mut generated, generated_scene),
    ] {
        assert!(ui.dispatch_at(&scene, &checked, "toggled"));
        assert!(ui.dispatch_at(&scene, &tristate, "clicked"));
    }
    assert_eq!(actual.get("trace"), Ok(Value::Int(13156)));
    assert_eq!(generated.get_trace(), 13156);
    let row = &generated.get_rows()[0];
    assert!(row.enabled);
    assert_eq!(row.state, CheckState::PartiallyChecked);
    assert_same_scene(
        &prepare_list(&actual, &input, size).0,
        &prepare_list(&generated, &input, size).0,
    );
    let (scene, _) = prepare_list(&actual, &input, size);
    let (generated_scene, _) = prepare_list(&generated, &input, size);
    actual.set("three-states", false.into()).unwrap();
    generated.set_three_states(false);
    assert!(!actual.dispatch_at(&scene, &tristate, "clicked"));
    assert!(!generated.dispatch_at(&generated_scene, &tristate, "clicked"));
    assert_eq!(actual.get("trace"), Ok(13156_i64.into()));
    assert_eq!(generated.get_trace(), 13156);
    actual
        .on("copy-rows", Rc::new(|args| Ok(args.first().cloned())))
        .unwrap();
    generated.on_copy_rows(|rows| rows);
    actual.invoke("reload-rows", &[]).unwrap();
    generated.invoke_reload_rows();
    let (scene, _) = prepare_list(&actual, &input, size);
    let (generated_scene, _) = prepare_list(&generated, &input, size);
    assert_same_scene(&scene, &generated_scene);
    assert!(actual.dispatch_at(&scene, &checked, "clicked"));
    assert!(generated.dispatch_at(&generated_scene, &checked, "clicked"));
    assert_eq!(actual.get("trace"), Ok(Value::Int(1315613)));
    assert_eq!(generated.get_trace(), 1315613);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn toggle_delegate_state_is_rechecked_if_a_callback_removes_the_row() {
    use expressions_ui::ToggleDelegateEvents;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ToggleDelegateEvents")
        .unwrap();
    let mut compiled = ToggleDelegateEvents::new();
    let rows = interpreted.record_model("rows").unwrap().model().clone();
    rows.push(
        rows.row(0)
            .unwrap()
            .with_field(&["enabled".into()], Value::Bool(true))
            .unwrap(),
    );
    interpreted
        .on(
            "before-observe",
            Rc::new(move |_| {
                assert!(rows.remove(0).is_some());
                Ok(None)
            }),
        )
        .unwrap();
    let rows = compiled.model_rows();
    let mut next = rows.row(0).unwrap();
    next.enabled = true;
    rows.push(next);
    compiled.on_before_observe(move || {
        assert!(rows.remove(0).is_some());
    });
    let input = Interaction::default();
    let size = Size::new(240.0, 180.0);
    let (interpreted_scene, _) = prepare_list(&interpreted, &input, size);
    let (compiled_scene, _) = prepare_list(&compiled, &input, size);
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, interpreted_scene),
        (&mut compiled, compiled_scene),
    ] {
        assert!(ui.dispatch_at(&scene, &[0, 0, 0], "clicked"));
    }
    assert_eq!(compiled.get_trace(), 24);
    assert_eq!(interpreted.get("trace"), Ok(Value::Int(24)));
    assert!(compiled.model_rows().row(0).unwrap().enabled);
    assert_eq!(
        interpreted
            .record_model("rows")
            .unwrap()
            .model()
            .row(0)
            .unwrap()
            .field("enabled"),
        Some(&Value::Bool(true))
    );
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn stale_check_delegate_clicks_skip_tristate_settings() {
    use expressions_ui::ToggleDelegateEvents;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::CheckState;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut actual = program.create("ToggleDelegateEvents").unwrap();
    let mut expected = ToggleDelegateEvents::new();
    let input = Interaction::default();
    let size = Size::new(240.0, 180.0);
    let old_actual = prepare_list(&actual, &input, size).0;
    let old_expected = prepare_list(&expected, &input, size).0;
    let reads = Rc::new(Cell::new(0));
    let compiled_reads = Rc::new(Cell::new(0));
    actual
        .on("read-three-states", {
            let reads = reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    expected.on_read_three_states({
        let reads = compiled_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            true
        }
    });
    let records = actual.record_model("rows").unwrap();
    let model = records.model();
    let row = model
        .row(0)
        .unwrap()
        .with_field(&["state".into()], CheckState::Checked.into())
        .unwrap();
    assert!(model.set_row(0, row));
    let generated = expected.model_rows();
    let mut row = generated.row(0).unwrap();
    row.state = CheckState::Checked;
    assert!(generated.set_row(0, row));

    let path = [1, 0, 0];
    assert!(!actual.dispatch_at(&old_actual, &path, "clicked"));
    assert!(!expected.dispatch_at(&old_expected, &path, "clicked"));
    assert_eq!((reads.get(), compiled_reads.get()), (0, 0));
    assert_eq!(actual.get("trace"), Ok(0_i64.into()));
    assert_eq!(expected.get_trace(), 0);
    // Explicit notification has no expected field value to validate.
    assert!(actual.dispatch_at(&old_actual, &path, "toggled"));
    assert!(expected.dispatch_at(&old_expected, &path, "toggled"));
    assert_eq!((reads.get(), compiled_reads.get()), (0, 0));
    assert_eq!(actual.get("trace"), Ok(7_i64.into()));
    assert_eq!(expected.get_trace(), 7);
    assert_eq!(
        model.row(0).unwrap().field("state"),
        Some(&CheckState::Checked.into())
    );
    assert_eq!(generated.row(0).unwrap().state, CheckState::Checked);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn check_delegate_rechecks_projection_and_field_after_tristate_binding() {
    use expressions_ui::ToggleDelegateEvents;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::CheckState;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let input = Interaction::default();
    let size = Size::new(240.0, 180.0);
    for (field, value, accepted) in [
        ("enabled", Value::Bool(true), true),
        ("shown", Value::Bool(false), false),
        ("state", Value::CheckState(CheckState::Checked), false),
    ] {
        let mut actual = program.create("ToggleDelegateEvents").unwrap();
        let mut generated = ToggleDelegateEvents::new();
        let scene = prepare_list(&actual, &input, size).0;
        let compiled = prepare_list(&generated, &input, size).0;
        let records = actual.record_model("rows").unwrap();
        let model = records.model();
        let compiled_model = generated.model_rows();
        let calls = Rc::new(Cell::new(0));
        let compiled_calls = Rc::new(Cell::new(0));
        actual
            .on("read-three-states", {
                let model = model.clone();
                let row = model
                    .row(0)
                    .unwrap()
                    .with_field(&[field.into()], value.clone())
                    .unwrap();
                let calls = calls.clone();
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    assert!(model.set_row(0, row.clone()));
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        generated.on_read_three_states({
            let model = compiled_model.clone();
            let mut row = model.row(0).unwrap();
            match field {
                "enabled" => row.enabled = true,
                "shown" => row.shown = false,
                _ => row.state = CheckState::Checked,
            }
            let calls = compiled_calls.clone();
            move || {
                calls.set(calls.get() + 1);
                assert!(model.set_row(0, row.clone()));
                true
            }
        });
        let path = [1, 0, 0];
        assert_eq!(
            actual.dispatch_at(&scene, &path, "clicked"),
            accepted,
            "interpreted {field}"
        );
        assert_eq!(
            generated.dispatch_at(&compiled, &path, "clicked"),
            accepted,
            "compiled {field}"
        );
        assert_eq!((calls.get(), compiled_calls.get()), (1, 1));
        let row = model.row(0).unwrap();
        let compiled_row = compiled_model.row(0).unwrap();
        let state = match field {
            "enabled" => CheckState::PartiallyChecked,
            "state" => CheckState::Checked,
            _ => CheckState::Unchecked,
        };
        assert_eq!(row.field(field), Some(&value));
        assert_eq!(row.field("state"), Some(&state.into()));
        assert_eq!(compiled_row.enabled, field == "enabled");
        assert_eq!(compiled_row.shown, field != "shown");
        assert_eq!(compiled_row.state, state);
        assert_eq!(
            actual.get("trace"),
            Ok(if accepted { 56_i64 } else { 0 }.into())
        );
        assert_eq!(generated.get_trace(), if accepted { 56 } else { 0 });
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn check_delegate_rejects_a_replaced_or_reordered_model_during_click() {
    use expressions_ui::ToggleDelegateEvents;
    use std::rc::Rc;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{CheckState, RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let input = Interaction::default();
    let size = Size::new(240.0, 180.0);
    for replace_model in [false, true] {
        let mut interpreted = program.create("ToggleDelegateEvents").unwrap();
        let mut compiled = ToggleDelegateEvents::new();
        let rows = interpreted.record_model("rows").unwrap();
        let model = rows.model();
        let compiled_model = compiled.model_rows();
        let second = model
            .row(0)
            .unwrap()
            .with_field(&["enabled".into()], true.into())
            .unwrap();
        model.push(second);
        let mut second = compiled_model.row(0).unwrap();
        second.enabled = true;
        compiled_model.push(second);
        let scene = prepare_list(&interpreted, &input, size).0;
        let compiled_scene = prepare_list(&compiled, &input, size).0;
        interpreted
            .on("read-three-states", {
                let model = model.clone();
                let replacement = RecordList::new(rows.name(), model.snapshot());
                let owner = interpreted.as_weak();
                Rc::new(move |_| {
                    if replace_model {
                        owner
                            .upgrade()
                            .unwrap()
                            .set("rows", Value::RecordList(replacement.clone()))
                            .unwrap();
                    } else {
                        assert!(model.sort_by(|a, b| {
                            let enabled = |row: &xrack_runtime::RecordValue| {
                                row.field("enabled") == Some(&true.into())
                            };
                            enabled(b).cmp(&enabled(a))
                        }));
                    }
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        compiled.on_read_three_states({
            let model = compiled_model.clone();
            let replacement = VecModel::from(model.snapshot());
            let owner = compiled.as_weak();
            move || {
                if replace_model {
                    owner
                        .upgrade()
                        .unwrap()
                        .bind_model_rows(replacement.clone());
                } else {
                    assert!(model.sort_by(|a, b| b.enabled.cmp(&a.enabled)));
                }
                true
            }
        });
        let path = [1, 0, 0];
        assert!(!interpreted.dispatch_at(&scene, &path, "clicked"));
        assert!(!compiled.dispatch_at(&compiled_scene, &path, "clicked"));
        let live = interpreted.record_model("rows").unwrap();
        let compiled_live = compiled.model_rows();
        assert_eq!(live.model() == model, !replace_model);
        assert_eq!(compiled_live == compiled_model, !replace_model);
        for index in 0..2 {
            for rows in [model, live.model()] {
                let row = rows.row(index).unwrap();
                assert_eq!(row.field("state"), Some(&CheckState::Unchecked.into()));
                assert_eq!(
                    row.field("enabled"),
                    Some(&((index == 1) == replace_model).into())
                );
            }
            for rows in [&compiled_model, &compiled_live] {
                let row = rows.row(index).unwrap();
                assert_eq!(row.state, CheckState::Unchecked);
                assert_eq!(row.enabled, (index == 1) == replace_model);
            }
        }
        assert_eq!(interpreted.get("trace"), Ok(0_i64.into()));
        assert_eq!(compiled.get_trace(), 0);
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn item_delegates_share_selection_and_preserve_record_fields() {
    use list_ui::ItemDelegatesDemo;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{CheckState, ControlAction};

    let mut actual = interpret_list_fixture("ItemDelegatesDemo");
    let mut expected = ItemDelegatesDemo::new();
    let input = Interaction::default();
    let size = Size::new(644.0, 398.0);
    let (scene, _) = prepare_list(&actual, &input, size);
    let (expected_scene, _) = prepare_list(&expected, &input, size);
    assert_same_scene(&scene, &expected_scene);
    let radio_label = |scene: &Node, index| {
        scene
            .at_path(&[0, 0, 1, 1, index, 0])
            .unwrap()
            .text("text")
            .unwrap()
            .to_owned()
    };
    assert_eq!(radio_label(&scene, 0), "Detailed ✓");
    assert_eq!(radio_label(&scene, 1), "Compact");
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, scene),
        (&mut expected, expected_scene),
    ] {
        assert!(ui.control_at(&scene, &[0, 0, 0, 1], ControlAction::Select(2)));
        assert!(ui.dispatch_at(&scene, &[0, 0, 0, 1, 2, 0], "clicked"));
        assert!(ui.control_at(&scene, &[0, 0, 1, 1], ControlAction::Select(1)));
        assert!(ui.dispatch_at(&scene, &[0, 1, 0, 1, 0, 0], "clicked"));
    }
    assert_eq!(
        actual.get("last-action").unwrap(),
        Value::String(expected.get_last_action())
    );
    assert_eq!(actual.get("current-mode").unwrap(), Value::Int(1));
    let Value::RecordList(settings) = actual.get("settings").unwrap() else {
        panic!("expected settings")
    };
    assert_eq!(
        settings.model().row(0).unwrap().field("selected"),
        Some(&Value::CheckState(CheckState::PartiallyChecked))
    );
    assert_eq!(actual.get("edits").unwrap(), Value::Int(1));
    assert_eq!(
        radio_label(&prepare_list(&actual, &input, size).0, 1),
        "Compact ✓"
    );
    assert_same_scene(
        &prepare_list(&actual, &input, size).0,
        &prepare_list(&expected, &input, size).0,
    );
    for shown in [false, true] {
        actual.set("show-compact-mode", shown.into()).unwrap();
        expected.set_show_compact_mode(shown);
        let scene = prepare_list(&actual, &input, size).0;
        assert_same_scene(&scene, &prepare_list(&expected, &input, size).0);
        assert_eq!(
            radio_label(&scene, 1),
            if shown {
                "Compact ✓"
            } else {
                "Filename only"
            }
        );
        assert_eq!(actual.get("current-mode").unwrap(), Value::Int(1));
    }
    assert_eq!(actual.take_error(), None);
}

#[test]
fn swipe_delegate_updates_a_two_way_row_property_and_dispatches_the_exposed_button() {
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ControlAction, SwipeSide};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/delegates/delegates.xr"),
        "delegates.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("SwipeDemo")
        .unwrap();
    let mut expected = delegates_ui::SwipeDemo::new();
    actual
        .set("messages", Value::StringList(vec!["Inbox".into()]))
        .unwrap();
    expected.set_messages(vec!["Inbox".into()]);

    fn archive(ui: &mut impl Component) -> std::rc::Rc<Node> {
        let input = Interaction::default();
        let size = Size::new(560.0, 370.0);
        let row = [0, 2, 0, 0];
        let button = [0, 2, 0, 0, 2, 0];
        let (closed, _) = prepare_list(ui, &input, size);
        assert!(ui.control_at(
            &closed,
            &row,
            ControlAction::SwipeDelegate(SwipeSide::Right)
        ));
        assert!(!ui.control_at(&closed, &row, ControlAction::SwipeDelegate(SwipeSide::Left)));
        let (opened, _) = prepare_list(ui, &input, size);
        assert_eq!(opened.at_path(&row).unwrap().swipe_side(), SwipeSide::Right);
        assert!(ui.dispatch_at(&opened, &button, "clicked"));
        let (archived, _) = prepare_list(ui, &input, size);
        assert_eq!(
            archived.at_path(&row).unwrap().swipe_side(),
            SwipeSide::Closed
        );
        archived
    }

    assert_same_scene(&archive(&mut actual), &archive(&mut expected));
}

#[test]
fn virtual_drop_delivers_only_to_the_row_that_owns_the_capture() {
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::DragEvent;

    fn first_drop(ui: &mut impl Component, reorder: impl FnOnce()) -> std::rc::Rc<Node> {
        let mut input = Interaction::default();
        let size = Size::new(360.0, 180.0);
        let (scene, layout) = prepare_list(ui, &input, size);
        let point = Point { x: 194.0, y: 32.0 };
        input.arm_drag(&scene, &layout, Point { x: 68.0, y: 34.0 });
        assert!(input.drag_motion(&scene, &layout, point, None).captured);
        let event = input
            .finish_drag(&scene, &layout, point, None)
            .events
            .into_iter()
            .find(|event| matches!(event.event, DragEvent::Dropped { .. }))
            .unwrap();
        let target = event.target.path.clone();
        assert!(event.target.row_key.is_some());
        assert!(ui.drag_event_at(&scene, &target, &event.event));
        let (received, _) = prepare_list(ui, &input, size);
        assert_eq!(
            received.at_path(&target).unwrap().children[0].text("text"),
            Some("old:ticket")
        );
        reorder();
        let (reordered, _) = prepare_list(ui, &input, size);
        assert!(!event.apply(ui, &reordered));
        assert_eq!(
            reordered.at_path(&target).unwrap().children[0].text("text"),
            Some("new:")
        );
        reordered
    }

    let mut actual = interpret_form_fixture("VirtualDragDemo");
    let mut expected = form_ui::VirtualDragDemo::new();
    let interpreted = actual.string_model("items").unwrap();
    let generated = expected.model_items();
    let left = first_drop(&mut actual, || {
        assert!(interpreted.sort_by(|a, b| a.cmp(b)))
    });
    let right = first_drop(&mut expected, || {
        assert!(generated.sort_by(|a, b| a.cmp(b)))
    });
    assert_same_scene(&left, &right);
}

#[test]
fn a_swipe_delegate_without_a_binding_keeps_its_open_side() {
    use xrack_runtime::{ControlAction, SwipeSide};

    let source = r#"
        export component Inbox inherits Window {
            row := SwipeDelegate {
                SwipeContent {}
                SwipeRight { width <- 60px; Button { text <- "Archive"; } }
            }
        }
    "#;
    let preview = xrack_compiler::prepare_preview(source, "inbox.xr", Default::default()).unwrap();
    let mut ui = Program::from_module(&preview.module)
        .unwrap()
        .create("Inbox")
        .unwrap();
    let closed = ui.try_render().unwrap();
    assert!(ui.control_at(
        &closed,
        &[0],
        ControlAction::SwipeDelegate(SwipeSide::Right)
    ));
    let opened = ui.try_render().unwrap();
    assert_eq!(opened.children[0].swipe_side(), SwipeSide::Right);
    assert!(ui.control_at(
        &opened,
        &[0],
        ControlAction::SwipeDelegate(SwipeSide::Closed)
    ));
    assert_eq!(
        ui.try_render().unwrap().children[0].swipe_side(),
        SwipeSide::Closed
    );
}

#[test]
fn keyed_selection_survives_model_replacement_filtering_and_row_moves() {
    use xrack_runtime::ControlAction;

    fn positions(ui: &impl Component) -> [i64; 3] {
        let scene = ui.render_shared();
        ["entries", "tiles", "summary"]
            .map(|name| scene.find(name).unwrap().int("current-index").unwrap())
    }

    fn choose(ui: &mut dyn Component, view: &str, index: usize) -> bool {
        let scene = ui.render_shared();
        let position = scene
            .children
            .iter()
            .position(|node| node.element_id() == Some(view))
            .unwrap();
        ui.control_at(&scene, &[position], ControlAction::Select(index))
    }

    let mut interpreted = interpret_list_fixture("ViewCountsDemo");
    let mut generated = list_ui::ViewCountsDemo::new();
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        assert!(choose(ui, "entries", 0));
    }
    let check = |actual: &Instance,
                 expected: &list_ui::ViewCountsDemo,
                 key: i64,
                 index: i64,
                 events: i64| {
        assert_eq!(actual.get("selected-key"), Ok(key.into()));
        assert_eq!(actual.get("selection-events"), Ok(events.into()));
        assert_eq!(expected.get_selected_key(), key);
        assert_eq!(expected.get_selection_events(), events);
        assert_eq!(positions(actual), [index; 3]);
        assert_eq!(positions(expected), [index; 3]);
    };
    check(&interpreted, &generated, 1, 0, 1);

    for (command, index) in [("reorder", 1), ("hide", -1), ("restore", 0)] {
        for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
            let stale = ui.render_shared();
            assert!(ui.dispatch(command, "clicked"));
            assert!(!ui.control_at(&stale, &[1], ControlAction::Select(0)));
        }
        check(&interpreted, &generated, 1, index, 1);
    }

    let Value::RecordList(actual_model) = interpreted.get("records").unwrap() else {
        panic!("expected a record model");
    };
    let actual_model = actual_model.model();
    let expected_model = generated.model_records();
    let key = |row: &xrack_runtime::RecordValue| match row.field("key") {
        Some(Value::Int(key)) => *key,
        _ => panic!("expected a business key"),
    };
    actual_model.sort_by(|a, b| key(b).cmp(&key(a)));
    expected_model.sort_by(|a, b| b.key.cmp(&a.key));
    check(&interpreted, &generated, 1, 1, 1);

    actual_model.push(actual_model.row(2).unwrap());
    expected_model.push(expected_model.row(2).unwrap());
    check(&interpreted, &generated, 1, -1, 1);
    assert!(!choose(&mut interpreted, "tiles", 1));
    assert!(!choose(&mut generated, "tiles", 1));
    actual_model.remove(3).unwrap();
    expected_model.remove(3).unwrap();
    check(&interpreted, &generated, 1, 1, 1);

    let inserted = actual_model
        .row(0)
        .unwrap()
        .with_field(&["key".into()], 4_i64.into())
        .unwrap();
    assert!(actual_model.insert(0, inserted));
    let mut inserted = expected_model.row(0).unwrap();
    inserted.key = 4;
    assert!(expected_model.insert(0, inserted));
    check(&interpreted, &generated, 1, 2, 1);
    actual_model.remove(0).unwrap();
    expected_model.remove(0).unwrap();

    interpreted
        .invoke("select-source", &[0_i64.into()])
        .unwrap();
    generated.invoke_select_source(0);
    check(&interpreted, &generated, 3, 0, 2);
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        assert!(choose(ui, "tiles", 1));
    }
    check(&interpreted, &generated, 1, 1, 3);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn keyed_view_scroll_resolves_the_latest_model_and_selection_is_independent() {
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{ScrollAction, ScrollAlignment, ScrollRequests};

    fn exercise<C: Component>(
        ui: &mut C,
        reveal: impl Fn(&mut C),
        select: impl Fn(&mut C),
        replace: impl FnOnce(&mut C),
        hide: impl FnOnce(&mut C),
        status: impl Fn(&C) -> (i64, i64, i64),
    ) {
        let mut input = Interaction::default();
        let size = Size::new(480.0, 260.0);
        let queue = ScrollRequests::default();
        let _context = queue.enter();

        assert_eq!(status(ui), (-1, -1, 0));
        reveal(ui);
        let requests = queue.drain();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].action,
            ScrollAction::ToBusinessKey {
                key: 80,
                alignment: ScrollAlignment::Beginning,
            }
        );

        replace(ui);
        let (scene, layout) = prepare_list(ui, &input, size);
        assert!(input.apply_scroll_requests(&scene, &layout, requests));
        let (scene, layout) = prepare_list(ui, &input, size);
        let view = scene
            .children
            .iter()
            .position(|node| node.element_id() == Some("entries"))
            .unwrap();
        assert_eq!(
            layout.at_path(&[view]).unwrap().scroll.unwrap().offset,
            84.0
        );
        assert_eq!(
            scene.children[view].list_view().metrics.unwrap().first_row,
            3
        );
        assert_eq!(status(ui), (-1, -1, 0));

        select(ui);
        assert_eq!(status(ui), (80, 3, 1));
        select(ui);
        assert_eq!(status(ui), (80, 3, 1));

        hide(ui);
        let (scene, layout) = prepare_list(ui, &input, size);
        assert_eq!(status(ui), (80, -1, 1));
        reveal(ui);
        assert!(!input.apply_scroll_requests(&scene, &layout, queue.drain()));
        select(ui);
        assert_eq!(status(ui), (80, -1, 1));
    }

    let mut compiled = list_ui::KeyNavigationDemo::new();
    exercise(
        &mut compiled,
        |ui| ui.invoke_reveal_target(80),
        |ui| ui.invoke_select_target(80),
        |ui| {
            let source = ui.model_records();
            let mut rows = (0..source.len())
                .map(|index| source.row(index).unwrap())
                .collect::<Vec<_>>();
            rows.rotate_left(4);
            ui.set_records(rows);
        },
        |ui| {
            let model = ui.model_records();
            let mut row = model.row(3).unwrap();
            row.shown = false;
            assert!(model.set_row(3, row));
        },
        |ui| {
            (
                ui.get_selected_key(),
                ui.get_selection_position(),
                ui.get_changed_count(),
            )
        },
    );
    let mut interpreter = interpret_list_fixture("KeyNavigationDemo");
    exercise(
        &mut interpreter,
        |ui| {
            ui.invoke("reveal-target", &[80_i64.into()]).unwrap();
        },
        |ui| {
            ui.invoke("select-target", &[80_i64.into()]).unwrap();
        },
        |ui| {
            let Value::RecordList(source) = ui.get("records").unwrap() else {
                panic!("expected a record model");
            };
            let model = source.model();
            let mut rows = (0..model.len())
                .map(|index| model.row(index).unwrap())
                .collect::<Vec<_>>();
            rows.rotate_left(4);
            ui.set(
                "records",
                Value::RecordList(xrack_runtime::RecordList::new("ViewCountRow", rows)),
            )
            .unwrap();
        },
        |ui| {
            let Value::RecordList(source) = ui.get("records").unwrap() else {
                panic!("expected a record model");
            };
            let model = source.model();
            let row = model
                .row(3)
                .unwrap()
                .with_field(&["shown".into()], false.into())
                .unwrap();
            assert!(model.set_row(3, row));
        },
        |ui| {
            let read = |name| match ui.get(name).unwrap() {
                Value::Int(value) => value,
                other => panic!("expected integer selection data, got {other:?}"),
            };
            (
                read("selected-key"),
                read("selection-position"),
                read("changed-count"),
            )
        },
    );
    assert_eq!(interpreter.take_error(), None);
}

#[test]
fn switch_delegate_drag_updates_the_bound_model_row_in_both_backends() {
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size, ToggleGeometry};
    use xrack_runtime::ControlAction;

    fn exercise<C: Component>(mut ui: C, edits: impl Fn(&C) -> i64) {
        let mut input = Interaction::default();
        let size = Size::new(644.0, 398.0);
        let path = [0, 1, 1, 1, 0, 0];
        let (scene, frame) = prepare_list(&ui, &input, size);
        let node = scene.at_path(&path).unwrap();
        assert_eq!(node.kind, ItemKind::Switch);
        let item = frame.at_path(&path).unwrap();
        let geometry = ToggleGeometry::new(node, item.bounds, item.layout_direction);
        let start = Point {
            x: geometry.indicator.x + geometry.indicator.width * 0.5,
            y: geometry.indicator.y + geometry.indicator.height * 0.5,
        };
        let before = node.boolean("checked", false);
        let end = Point {
            x: start.x + if before { -16.0 } else { 16.0 },
            ..start
        };
        let now = Instant::now();
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        let release =
            input.end_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(30));
        let action = release.control.unwrap();
        assert_eq!(action.path, path);
        assert_eq!(action.action, ControlAction::SetSwitch(!before));
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(edits(&ui), 1);
        let (scene, _) = prepare_list(&ui, &input, size);
        assert_eq!(
            scene.at_path(&path).unwrap().boolean("checked", false),
            !before
        );
        assert!(!ui.control_at(&scene, &action.path, action.action));
        assert_eq!(edits(&ui), 1);
    }

    exercise(list_ui::ItemDelegatesDemo::new(), |ui| ui.get_edits());
    exercise(interpret_list_fixture("ItemDelegatesDemo"), |ui| {
        let Value::Int(edits) = ui.get("edits").unwrap() else {
            panic!("expected model edits");
        };
        assert_eq!(ui.take_error(), None);
        edits
    });
}

#[test]
fn repeat_instance_plan_tracks_membership_without_changing_scene_or_hit_order() {
    let document = xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap();
    let raw = xrack_compiler::mlir::lower_module(&document, "expressions.xr").unwrap();
    let reference = Program::from_module(&raw)
        .unwrap()
        .create("InstanceFillRows")
        .unwrap();
    let module = raw.optimize().unwrap();
    let live = Program::from_module(&module)
        .unwrap()
        .create("InstanceFillRows")
        .unwrap();
    let mut generated = expressions_ui::InstanceFillRows::new();
    for n in [32, 1, 17] {
        reference.set("count", Value::Int(n)).unwrap();
        live.set("count", Value::Int(n)).unwrap();
        generated.set_count(n);
        let input = reference.try_render().unwrap();
        let interpreted = live.try_render().unwrap();
        let native = generated.render();
        assert_same_scene(&input, &interpreted);
        assert_same_scene(&interpreted, &native);
        for scene in [&interpreted, &native] {
            assert_eq!(scene.children[0].children.len(), n as usize);
            assert!(
                scene.children[0]
                    .children
                    .iter()
                    .all(Node::is_instance_fill)
            );
            assert!(
                scene.children[1]
                    .children
                    .iter()
                    .all(|r| !r.is_instance_fill())
            );
        }
        assert!(!input.children[0].children[0].is_instance_fill());
    }
}
