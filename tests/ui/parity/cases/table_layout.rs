use crate::*;

#[test]
fn interpreted_static_scenes_and_gradients_share_only_immutable_storage() {
    use std::sync::Arc;
    use xrack_runtime::Brush;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let a = program.create("InternedScenes").unwrap().render();
    let b = program.create("InternedScenes").unwrap().render();
    assert_same_scene(&a, &expressions_ui::InternedScenes::new().render());
    assert!(a.children[0].shares_storage_with(&a.children[1]));
    assert!(a.children[0].shares_storage_with(&b.children[1]));
    fn stops(node: &Node) -> &Arc<[xrack_runtime::GradientStop]> {
        let Some(xrack_runtime::PropertyRef::Brush(Brush::Linear { stops, .. })) =
            node.properties.get("background")
        else {
            panic!("expected linear gradient");
        };
        stops
    }
    assert!(Arc::ptr_eq(stops(&a.children[2]), stops(&b.children[3])));
    let mut changed = a.children[0].clone();
    changed.write_input("text", "changed");
    assert_eq!(b.children[1].text("text"), Some("Same"));
    assert!(!changed.shares_storage_with(&b.children[1]));
    assert_ne!(
        a.find("observed").unwrap().geometry_target(),
        b.find("observed").unwrap().geometry_target(),
    );

    let instance = program.create("ScenePlans").unwrap();
    let before = instance.render();
    instance
        .set("tint", Value::Color(xrack_runtime::Color(0x112233ff)))
        .unwrap();
    let after = instance.render();
    assert!(
        before
            .find("panel")
            .unwrap()
            .shares_storage_with(after.find("panel").unwrap())
    );
}

#[test]
fn sectioned_lists_push_headers_without_changing_row_indices_in_both_backends() {
    use ui_driver::UiDriver;
    use xrack_layout::{Point, Size};

    fn exercise<C: Component>(ui: C, hide_first: impl FnOnce(&mut C)) {
        let size = Size::new(530.0, 246.0);
        let mut driver = UiDriver::new(ui, FixedText, size);
        let views = [("agenda", [2]), ("custom", [3])];
        let (_, frame) = prepare_list(driver.component(), driver.input(), size);
        for (_, path) in views {
            let view = frame.at_path(&path).unwrap();
            let headers = view.list_section_headers();
            assert_eq!(headers.len(), 1);
            assert_eq!(headers[0].label.as_ref(), "To do");
            assert_eq!(headers[0].bounds.y, view.bounds.y);
            assert_eq!(view.children[0].bounds.y, view.bounds.y + 26.0);
            assert_eq!(view.scroll.unwrap().max_offset, 208.0);
        }

        for (id, _) in views {
            assert!(driver.scroll(id, Point { x: 0.0, y: 96.0 }));
        }
        let (scene, frame) = prepare_list(driver.component(), driver.input(), size);
        for (_, path) in views {
            let view = frame.at_path(&path).unwrap();
            let headers = view.list_section_headers();
            assert_eq!(headers[0].label.as_ref(), "To do");
            assert!(headers[0].pinned);
            assert_eq!(headers[1].label.as_ref(), "In progress");
            assert_eq!(headers[1].first_row, 3);
            if path == [3] {
                let first = headers[0].content().unwrap().0;
                let second = headers[1].content().unwrap().0;
                assert_eq!(first.text("accessible-name"), Some("To do, 3 items"));
                assert_eq!(
                    first.color("background"),
                    Some(xrack_runtime::Color(0x815329ff))
                );
                assert_eq!(
                    second.children[0].text("text"),
                    Some("In progress · 3 items")
                );
                assert_eq!(
                    second.color("background"),
                    Some(xrack_runtime::Color(0x304565ff))
                );
            }
            assert_eq!(headers[0].bounds.y + 26.0, headers[1].bounds.y);
            assert!(headers[0].bounds.y < view.bounds.y);
            assert!(
                view.children
                    .iter()
                    .all(|row| row.clip.y >= headers[1].bounds.y)
            );
            assert_eq!(
                scene
                    .at_path(&path)
                    .unwrap()
                    .list_view()
                    .metrics
                    .unwrap()
                    .row_count,
                8
            );
        }

        driver.click("jump");
        let (scene, frame) = prepare_list(driver.component(), driver.input(), size);
        for (_, path) in views {
            let view = frame.at_path(&path).unwrap();
            assert_eq!(view.scroll.unwrap().offset, 116.0);
            assert_eq!(view.list_section_headers()[0].label.as_ref(), "In progress");
            assert_eq!(
                scene
                    .at_path(&path)
                    .unwrap()
                    .list_view()
                    .metrics
                    .unwrap()
                    .first_row,
                3
            );
            assert_eq!(view.children[0].bounds.y, view.bounds.y + 26.0);
        }

        driver.click("pin");
        for (id, _) in views {
            assert!(driver.scroll(id, Point { x: 0.0, y: 32.0 }));
        }
        let (_, frame) = prepare_list(driver.component(), driver.input(), size);
        for (_, path) in views {
            let headers = frame.at_path(&path).unwrap().list_section_headers();
            assert!(
                headers
                    .iter()
                    .all(|header| !header.pinned && header.label.as_ref() != "In progress")
            );
        }

        driver.update(hide_first);
        for (id, _) in views {
            assert!(driver.scroll(id, Point { x: 0.0, y: -500.0 }));
        }
        let (scene, frame) = prepare_list(driver.component(), driver.input(), size);
        for (_, path) in views {
            let list = scene.at_path(&path).unwrap();
            assert_eq!(list.list_view().metrics.unwrap().row_count, 7);
            assert_eq!(
                frame.at_path(&path).unwrap().list_section_headers()[1].first_row,
                2
            );
            if path == [3] {
                let first = frame.at_path(&path).unwrap().list_section_headers()[0]
                    .content()
                    .unwrap()
                    .0;
                assert_eq!(first.text("accessible-name"), Some("To do, 2 items"));
            }
            let sections = list.list_view().sections.as_ref().unwrap();
            assert_eq!(sections.last().unwrap().label.as_ref(), "");
            assert_eq!(sections.last().unwrap().heading_count, 3);
        }
    }

    exercise(list_ui::SectionedListDemo::new(), |ui| {
        let model = ui.model_records();
        let mut first = model.row(0).unwrap();
        first.shown = false;
        assert!(model.set_row(0, first));
    });
    exercise(interpret_list_fixture("SectionedListDemo"), |ui| {
        let Value::RecordList(rows) = ui.get("records").unwrap() else {
            panic!("expected records");
        };
        let first = rows
            .model()
            .row(0)
            .unwrap()
            .with_field(&["shown".into()], false.into())
            .unwrap();
        assert!(rows.model().set_row(0, first));
        assert_eq!(ui.take_error(), None);
    });
}

#[test]
fn section_header_style_is_tracked_by_the_prepared_frame_in_both_backends() {
    use std::rc::Rc;
    use xrack_layout::{Interaction, LayoutNode, Point, Size};
    use xrack_runtime::{Color, Property};

    fn exercise<C: Component>(mut ui: C, change: impl FnOnce(&mut C, Color)) {
        let size = Size::new(530.0, 246.0);
        let base = ui.render_shared();
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(&ui, &input, size);
        input.pointer_move(&scene, &layout, Point { x: 360.0, y: 112.0 });
        assert!(input.scroll_y(&layout, 48.0));
        let frame = Property::<Rc<LayoutNode>>::default();
        let color = |ui: &C| {
            let layout = frame.get(|| {
                Rc::new(
                    xrack_layout::prepare_scene_with_input(
                        ui,
                        base.clone(),
                        size,
                        &mut FixedText,
                        &input,
                    )
                    .1,
                )
            });
            let header = &layout.at_path(&[3]).unwrap().list_section_headers()[0];
            assert!(header.pinned);
            header.content().unwrap().0.color("background")
        };
        assert_eq!(color(&ui), Some(Color(0x815329ff)));
        let next = Color(0x137d60ff);
        change(&mut ui, next);
        assert!(Rc::ptr_eq(&base, &ui.render_shared()));
        assert!(frame.is_dirty());
        assert_eq!(color(&ui), Some(next));
    }

    exercise(list_ui::SectionedListDemo::new(), |ui, accent| {
        ui.set_section_accent(accent)
    });
    exercise(interpret_list_fixture("SectionedListDemo"), |ui, accent| {
        ui.set("section-accent", Value::Color(accent)).unwrap();
    });
}

#[test]
fn table_history_replay_keeps_the_displayed_model_and_live_availability() {
    use expressions_ui::HistoryCallbackParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::RecordList;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("HistoryCallbackParity")
        .unwrap();
    let mut generated = HistoryCallbackParity::new();
    let input = Interaction::default();
    let size = Size::new(420.0, 240.0);
    let table = [0];
    let cell = [0, 0, 0, 0];
    let (scene, _) = prepare_list(&actual, &input, size);
    let (compiled_scene, _) = prepare_list(&generated, &input, size);
    assert!(actual.commit_table_cell(&scene, &cell, "one", "edited".into()));
    assert!(generated.commit_table_cell(&compiled_scene, &cell, "one", "edited".into()));
    let read_rows = |ui: &Instance| match ui.get("rows").unwrap() {
        Value::RecordList(rows) => rows,
        _ => panic!("expected a table model"),
    };
    let old_model = read_rows(&actual);
    let compiled_old = generated.model_rows();
    let assert_text = |text: &str| {
        assert_eq!(
            old_model.model().row(0).unwrap().field("direct"),
            Some(&Value::String(text.into()))
        );
        assert_eq!(compiled_old.row(0).unwrap().direct, text);
    };

    actual.set("table-enabled", false.into()).unwrap();
    generated.set_table_enabled(false);
    assert!(!actual.replay_table_edit_at(&scene, &table, false));
    assert!(!generated.replay_table_edit_at(&compiled_scene, &table, false));
    assert_text("edited");
    actual.set("table-enabled", true.into()).unwrap();
    generated.set_table_enabled(true);

    let actual_calls = Rc::new(Cell::new(0));
    let compiled_calls = Rc::new(Cell::new(0));
    actual
        .on("record-history", {
            let owner = Cell::new(Some(actual.clone()));
            let calls = actual_calls.clone();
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
        let owner = generated.as_weak();
        let calls = compiled_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            owner.upgrade().unwrap().set_table_visible(false);
            true
        }
    });
    assert!(!actual.replay_table_edit_at(&scene, &table, false));
    assert!(!generated.replay_table_edit_at(&compiled_scene, &table, false));
    assert_eq!((actual_calls.get(), compiled_calls.get()), (1, 1));
    assert_text("edited");

    actual.set("table-visible", true.into()).unwrap();
    generated.set_table_visible(true);
    actual
        .on("record-history", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    generated.on_record_history(|| true);
    old_model.model().push(old_model.model().row(0).unwrap());
    compiled_old.push(compiled_old.row(0).unwrap());
    assert!(actual.replay_table_edit_at(&scene, &table, false));
    assert!(generated.replay_table_edit_at(&compiled_scene, &table, false));
    assert_text("one");

    actual
        .set(
            "rows",
            Value::RecordList(RecordList::new(
                "HistoryCallbackRow",
                old_model.model().snapshot(),
            )),
        )
        .unwrap();
    generated.set_rows(compiled_old.snapshot());
    let (new_scene, _) = prepare_list(&actual, &input, size);
    let (compiled_new_scene, _) = prepare_list(&generated, &input, size);
    assert!(actual.commit_table_cell(&new_scene, &cell, "one", "new".into()));
    assert!(generated.commit_table_cell(&compiled_new_scene, &cell, "one", "new".into()));
    assert!(!actual.replay_table_edit_at(&scene, &table, false));
    assert!(!generated.replay_table_edit_at(&compiled_scene, &table, false));
    assert!(actual.replay_table_edit_at(&new_scene, &table, false));
    assert!(generated.replay_table_edit_at(&compiled_new_scene, &table, false));
    assert!(actual.replay_table_edit_at(&new_scene, &table, true));
    assert!(generated.replay_table_edit_at(&compiled_new_scene, &table, true));
    assert_eq!(
        read_rows(&actual).model().row(0).unwrap().field("direct"),
        Some(&Value::String("new".into()))
    );
    assert_eq!(generated.get_rows()[0].direct, "new");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_history_does_not_sample_read_only_model_bindings() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ReadOnlyTableHistoryParity")
        .unwrap();
    let mut generated = expressions_ui::ReadOnlyTableHistoryParity::new();
    let actual_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    for (name, value) in [
        ("rows", Value::Int(2)),
        ("history-enabled", Value::Bool(true)),
    ] {
        let calls = actual_calls.clone();
        actual
            .on(
                name,
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    Ok(Some(value.clone()))
                }),
            )
            .unwrap();
    }
    generated.on_rows({
        let calls = generated_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            2
        }
    });
    generated.on_history_enabled({
        let calls = generated_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            true
        }
    });

    assert!(!generated.get_undo_available());
    assert!(!generated.get_redo_available());
    assert!(!generated.get_touch_undo_available());
    assert!(!generated.get_touch_redo_available());
    for name in [
        "undo-available",
        "redo-available",
        "touch-undo-available",
        "touch-redo-available",
    ] {
        assert_eq!(actual.get(name), Ok(false.into()));
    }
    generated.invoke_undo();
    actual.invoke("undo", &[]).unwrap();
    assert_eq!(generated_calls.get(), 0);
    assert_eq!(actual_calls.get(), 0);

    let actual_scene = actual.render_shared();
    let generated_scene = generated.render_shared();
    actual_calls.set(0);
    generated_calls.set(0);
    for (ui, scene) in [
        (&actual as &dyn Component, &*actual_scene),
        (&generated, &*generated_scene),
    ] {
        for path in [[0], [1]] {
            assert!(ui.prepare_table_paste(scene, &path, 0, vec![0]).is_none());
            for redo in [false, true] {
                assert!(!ui.replay_table_edit_at(scene, &path, redo));
            }
        }
    }
    assert_eq!(generated_calls.get(), 0);
    assert_eq!(actual_calls.get(), 0);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn table_delegate_input_rechecks_live_row_ancestors() {
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{EventResult, FocusEvent, FocusReason, KeyEvent, KeyPhase};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableDelegateInputParity")
        .unwrap();
    let mut compiled = expressions_ui::TableDelegateInputParity::new();
    let interaction = Interaction::default();
    let size = Size::new(320.0, 200.0);
    let (actual, _) = prepare_list(&interpreted, &interaction, size);
    let (expected, _) = prepare_list(&compiled, &interaction, size);
    let path = [0, 0, 0, 0, 0, 0];
    assert_eq!(actual.at_path(&path).unwrap().kind, ItemKind::FocusScope);
    assert_eq!(expected.at_path(&path).unwrap().kind, ItemKind::FocusScope);
    let key = KeyEvent {
        key: "x".into(),
        ..Default::default()
    };
    let press = |ui: &mut dyn Component, scene: &Node| {
        ui.key_event_at(scene, &path, KeyPhase::Pressed, &key)
    };
    assert_eq!(press(&mut interpreted, &actual), EventResult::Accept);
    assert_eq!(press(&mut compiled, &expected), EventResult::Accept);
    interpreted.set("pane-enabled", false.into()).unwrap();
    compiled.set_pane_enabled(false);
    assert_eq!(press(&mut interpreted, &actual), EventResult::Reject);
    assert_eq!(
        press(&mut compiled, &expected),
        EventResult::Reject,
        "disabled row ancestor"
    );
    interpreted.set("pane-enabled", true.into()).unwrap();
    compiled.set_pane_enabled(true);
    interpreted.set("delegate-visible", false.into()).unwrap();
    compiled.set_delegate_visible(false);
    assert_eq!(press(&mut interpreted, &actual), EventResult::Reject);
    assert_eq!(
        press(&mut compiled, &expected),
        EventResult::Reject,
        "hidden row instance"
    );
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &*actual),
        (&mut compiled, &*expected),
    ] {
        assert!(ui.focus_event_at(scene, &path, FocusEvent::Lost(FocusReason::LayoutChange)));
    }
    assert_eq!(compiled.get_events(), "key A@0;lost A@0;");
    assert_eq!(interpreted.get("events"), Ok(compiled.get_events().into()));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn tab_widget_keeps_header_focus_and_restores_the_last_tab_stop_on_entry() {
    use navigation_ui::ModelTabsDemo;
    use xrack_layout::{Interaction, NavigationKey, Point, Size};

    fn exercise(ui: &mut impl Component) {
        let mut input = Interaction::default();
        let size = Size::new(560.0, 334.0);
        let (scene, frame) = prepare_list(ui, &input, size);
        let details = input
            .accessibility_target(&scene, &frame, &[0, 1, 0, 2])
            .unwrap();
        input.focus_target(&scene, &frame, details);

        navigation_fixture_shortcut(ui, &mut input, &scene, &frame, "F6");
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&[0, 2, 0, 1]));
        let note = input
            .accessibility_target(&scene, &frame, &[0, 2, 0, 2])
            .unwrap();
        input.focus_target(&scene, &frame, note);
        navigation_fixture_shortcut(ui, &mut input, &scene, &frame, "F6");
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&[0, 1, 0, 2]));

        let notes = frame.at_path(&[0, 2]).unwrap().tab_header.unwrap();
        input.pointer_move(
            &scene,
            &frame,
            Point {
                x: notes.x + notes.width * 0.5,
                y: notes.y + notes.height * 0.5,
            },
        );
        input.pointer_press_in_scene(&scene, &frame);
        let header = input.pointer_release_target().unwrap();
        let select = input.select_group_option(&scene, &frame, &header).unwrap();
        assert!(ui.control_at(&scene, &select.path, select.action));
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&[0, 2]));
        let previous = input
            .group_key(&scene, &frame, NavigationKey::Left)
            .unwrap();
        assert!(ui.control_at(&scene, &previous.path, previous.action));
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&[0, 1]));

        input.focus_next(&scene, &frame, false);
        assert!(input.is_focused(&[0, 1, 0, 2]));
        input.focus_next(&scene, &frame, true);
        assert!(input.is_focused(&[0, 1, 0, 1]));
    }

    let mut actual = interpret_navigation_fixture("ModelTabsDemo");
    exercise(&mut actual);
    exercise(&mut ModelTabsDemo::new());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn negative_table_height_index_does_not_read_the_model() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::Length;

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

    for (row, height) in [(-1_i64, 50.0), (0, f64::INFINITY), (0, f64::NAN)] {
        interpreted
            .invoke("set-height", &[row.into(), Length(height).into()])
            .unwrap();
        generated.invoke_set_height(row, Length(height));
    }
    assert_eq!([actual_reads.get(), expected_reads.get()], [0, 0]);

    for height in [50.0, -1.0] {
        interpreted
            .invoke("set-height", &[0_i64.into(), Length(height).into()])
            .unwrap();
        generated.invoke_set_height(0, Length(height));
        let actual = interpreted.try_render().unwrap();
        let expected = generated.render_shared();
        for scene in [&*actual, &*expected] {
            let height_override = scene.children[0]
                .list_view()
                .row_heights
                .as_ref()
                .map(|rows| rows.height(0));
            assert_eq!(height_override, (height >= 0.0).then_some(height as f32));
        }
    }
}

#[test]
fn standard_table_materializes_only_the_model_order_of_its_scene() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{RecordList, VecModel};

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
    let scenes = [interpreted.render_shared(), generated.render_shared()];
    let rows = interpreted.record_model("rows").unwrap();
    let row = rows.model().row(1).unwrap();
    let replacement = RecordList::new("TableMoveOrderRow", vec![row]);
    let generated_replacement = VecModel::from(vec![generated.model_rows().row(1).unwrap()]);
    let reads = Rc::new(Cell::new(0));
    interpreted
        .on("editable-column", {
            let reads = reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_editable_column({
        let reads = reads.clone();
        move |_| {
            reads.set(reads.get() + 1);
            true
        }
    });
    interpreted
        .set("rows", Value::RecordList(replacement.clone()))
        .unwrap();
    generated.bind_model_rows(generated_replacement.clone());

    for scene in scenes {
        assert!(scene.list_rows_at(&[0], 0..2).is_empty());
        assert_eq!(reads.replace(0), 0, "stale scene sampled column editors");
    }
    for (ui, key) in [
        (
            &interpreted as &dyn Component,
            replacement.model().row_key(0),
        ),
        (&generated, generated_replacement.row_key(0)),
    ] {
        let rows = ui.list_rows(&[0], 0..2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].row_key, key);
        assert_eq!(rows[0].children[0].text("text"), Some("two"));
        assert_eq!(reads.replace(0), 2);
    }
    assert_eq!(interpreted.take_error(), None);
}
