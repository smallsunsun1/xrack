use crate::*;

#[test]
fn ordinary_row_scene_cache_handles_visibility_reorder_and_routes_the_live_row() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let component = preview
        .module
        .operations()
        .find(|op| op.attribute("sym_name") == Some("OrdinaryRowSceneCache"))
        .unwrap();
    let template = component
        .children()
        .find(|op| op.item_kind() == Some(ItemKind::Window))
        .unwrap()
        .children()
        .find(|op| op.item_kind() == Some(ItemKind::VerticalLayout))
        .unwrap();
    assert_eq!(template.attribute("xr.row_scene_cache"), Some("indexed"));

    let program = Program::from_module(&preview.module).unwrap();
    let mut interpreted = program.create("OrdinaryRowSceneCache").unwrap();
    let mut generated = expressions_ui::OrdinaryRowSceneCache::new();
    let interpreted_rows = interpreted.string_model("rows").unwrap();
    let generated_rows = generated.model_rows();
    for index in 0..128 {
        let row = format!("history {index}");
        interpreted_rows.push(row.clone());
        generated_rows.push(row);
    }
    let render = |interpreted: &Instance, generated: &expressions_ui::OrdinaryRowSceneCache| {
        let actual = interpreted.try_render().unwrap();
        let compiled = generated.render_shared();
        assert_same_scene(&actual, &compiled);
        [actual, compiled]
    };
    let before = render(&interpreted, &generated);
    assert_eq!(before[0].children[0].children.len(), generated_rows.len());
    for rows in [&interpreted_rows, &generated_rows] {
        assert!(rows.set_row(1, String::new()));
    }
    let hidden = render(&interpreted, &generated);
    for (before, hidden) in before.iter().zip(&hidden) {
        assert!(
            before.children[0].children[0].shares_storage_with(&hidden.children[0].children[0])
        );
        assert_eq!(
            hidden.children[0].children[1].children[0].kind,
            ItemKind::Empty
        );
    }
    for rows in [&interpreted_rows, &generated_rows] {
        assert!(rows.set_row(1, "streamed".into()));
        assert!(rows.move_row(1, 0));
    }
    interpreted.set("suffix", "?".to_owned().into()).unwrap();
    generated.set_suffix("?".into());
    let moved = render(&interpreted, &generated);
    for (before, moved) in before.iter().zip(&moved) {
        let row = &moved.children[0].children[0];
        assert_eq!(row.row_key, before.children[0].children[1].row_key);
        assert_eq!(row.children[0].text("text"), Some("0:streamed?"));
    }
    assert!(interpreted.dispatch_at(&moved[0], &[0, 1, 0], "clicked"));
    assert!(generated.dispatch_at(&moved[1], &[0, 1, 0], "clicked"));
    assert_eq!(interpreted.get("clicked-index").unwrap(), 1_i64.into());
    assert_eq!(generated.get_clicked_index(), 1);
}

#[test]
fn pull_to_refresh_handles_short_lists_and_rejects_duplicate_or_canceled_pulls() {
    use std::time::{Duration, Instant};
    use ui_driver::UiDriver;
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size};

    fn exercise(component: impl Component) {
        let mut ui = UiDriver::headless(component, Size::new(390.0, 540.0));
        assert_eq!(
            ui.layout_at(&ui.path("feed"))
                .unwrap()
                .scroll
                .unwrap()
                .max_offset,
            0.0
        );
        assert!(ui.node("feed").viewport_handle().is_some());
        fn pull<C: Component>(ui: &mut UiDriver<C>, points: &[f32], cancel: bool) -> usize {
            let scene = ui.scene().clone();
            let mut layout = ui.layout().clone();
            let bounds = layout.at_path(&ui.path("feed")).unwrap().bounds;
            let start = Point {
                x: bounds.x + bounds.width * 0.5,
                y: bounds.y + 28.0,
            };
            let mut input = Interaction::default();
            input.set_reduce_motion(true);
            let time = Instant::now();
            assert!(input.begin_scroll_gesture(
                &scene,
                &layout,
                start,
                time,
                ScrollGestureKind::Touch
            ));
            let mut point = start;
            for (sample, distance) in points.iter().enumerate() {
                point.y = start.y + distance;
                input.move_scroll_gesture(
                    &scene,
                    &layout,
                    point,
                    time + Duration::from_millis(50 * (sample as u64 + 1)),
                );
                layout = xrack_layout::layout_with_input(
                    &scene,
                    Size::new(390.0, 540.0),
                    &mut FixedText,
                    &input,
                );
                input.reconcile(&scene, &layout);
            }
            if cancel {
                input.cancel_scroll_gesture();
            } else {
                input.end_scroll_gesture(&scene, &layout, point, time + Duration::from_millis(160));
            }
            let deliveries = input.take_scroll_events(&scene, &layout);
            ui.update(|component| {
                for event in &deliveries {
                    assert!(event.apply(component, &scene));
                }
            });
            deliveries.len()
        }
        fn finish_refresh<C: Component>(ui: &mut UiDriver<C>) {
            ui.update(|component| {
                let started = Instant::now();
                let mut timers = xrack_runtime::TimerQueue::default();
                sync_test_timers(&mut timers, component, started);
                let deadline = started + Duration::from_millis(2200);
                assert_eq!(timers.deadline(), Some(deadline));
                assert!(timers.next_due(deadline).unwrap().fire());
            });
        }
        let idle = ui.node("refresh-status").text("text");
        assert_eq!(idle, Some("Completed refreshes: 0"));
        assert_eq!(pull(&mut ui, &[40.0], false), 0);
        assert_eq!(pull(&mut ui, &[110.0, 35.0], false), 0);
        assert_eq!(pull(&mut ui, &[110.0], true), 0);
        assert_eq!(pull(&mut ui, &[110.0], false), 1);
        assert_eq!(ui.node("refresh-status").text("text"), Some("Refreshing…"));
        assert_eq!(pull(&mut ui, &[110.0], false), 0);
        finish_refresh(&mut ui);
        assert_eq!(
            ui.node("refresh-status").text("text"),
            Some("Completed refreshes: 1")
        );
        assert_eq!(pull(&mut ui, &[110.0], false), 1);
        finish_refresh(&mut ui);
        assert_eq!(
            ui.node("refresh-status").text("text"),
            Some("Completed refreshes: 2")
        );

        let mut input = Interaction::default();
        let scene = ui.scene().clone();
        let viewport = ui.node("feed").viewport_handle().unwrap();
        assert!(!input.request_viewport_refresh(
            &scene,
            ui.layout(),
            &xrack_runtime::ViewportHandle::default(),
        ));
        assert!(input.request_viewport_refresh(&scene, ui.layout(), &viewport));
        assert!(!input.request_viewport_refresh(&scene, ui.layout(), &viewport));
        let deliveries = input.take_scroll_events(&scene, ui.layout());
        assert_eq!(deliveries.len(), 1);
        ui.update(|component| assert!(deliveries[0].apply(component, &scene)));
        assert_eq!(ui.node("refresh-status").text("text"), Some("Refreshing…"));
        assert!(!input.request_viewport_refresh(ui.scene(), ui.layout(), &viewport));
        finish_refresh(&mut ui);
        assert_eq!(
            ui.node("refresh-status").text("text"),
            Some("Completed refreshes: 3")
        );
        ui.click("refresh-button");
        assert_eq!(ui.node("refresh-status").text("text"), Some("Refreshing…"));
    }

    exercise(list_ui::RefreshDemo::new());
    exercise(interpret_list_fixture("RefreshDemo"));
}

#[test]
fn list_selection_uses_live_rows_and_emits_changed_once() {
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
    let mut generated = expressions_ui::ListSelectionParity::new();
    let actual_model = actual.string_model("labels").unwrap();
    let generated_model = generated.model_labels();

    let before_remove = actual.render_shared();
    let expected_before_remove = generated.render_shared();
    actual.set("allowed", false.into()).unwrap();
    generated.set_allowed(false);
    assert!(!actual.control_at(&before_remove, &[0], Select(2)));
    assert!(!generated.control_at(&expected_before_remove, &[0], Select(2)));
    actual.set("allowed", true.into()).unwrap();
    generated.set_allowed(true);
    assert_eq!(actual_model.remove(2), Some("C".into()));
    assert_eq!(generated_model.remove(2), Some("C".into()));
    assert!(!actual.control_at(&before_remove, &[0], Select(2)));
    assert!(!generated.control_at(&expected_before_remove, &[0], Select(2)));
    assert_eq!(actual.get("selected"), Ok(Value::Int(-1)));
    assert_eq!(generated.get_selected(), -1);

    let before_sort = actual.render_shared();
    let expected_before_sort = generated.render_shared();
    assert!(actual_model.sort_by(|a, b| b.cmp(a)));
    assert!(generated_model.sort_by(|a, b| b.cmp(a)));
    assert!(!actual.control_at(&before_sort, &[0], Select(1)));
    assert!(!generated.control_at(&expected_before_sort, &[0], Select(1)));

    let current = actual.render_shared();
    let expected_current = generated.render_shared();
    assert!(actual_model.set_row(1, "updated A".into()));
    assert!(generated_model.set_row(1, "updated A".into()));
    assert!(actual.control_at(&current, &[0], Select(1)));
    assert!(generated.control_at(&expected_current, &[0], Select(1)));
    assert!(!actual.control_at(&current, &[0], Select(1)));
    assert!(!generated.control_at(&expected_current, &[0], Select(1)));
    assert_eq!(actual.get("selected"), Ok(Value::Int(1)));
    assert_eq!(generated.get_selected(), 1);
    assert_eq!(actual.get("changes"), Ok(Value::Int(1)));
    assert_eq!(generated.get_changes(), 1);

    let selected_scene = actual.render_shared();
    let expected_selected_scene = generated.render_shared();
    actual.set("selected", 0.into()).unwrap();
    generated.set_selected(0);
    assert!(actual.control_at(&selected_scene, &[0], Select(1)));
    assert!(generated.control_at(&expected_selected_scene, &[0], Select(1)));
    assert_eq!(actual.get("changes"), Ok(Value::Int(2)));
    assert_eq!(generated.get_changes(), 2);

    let replacement = xrack_runtime::VecModel::from(actual_model.snapshot());
    let expected_replacement = xrack_runtime::VecModel::from(generated_model.snapshot());
    actual
        .set("labels", Value::StringModel(replacement))
        .unwrap();
    generated.bind_model_labels(expected_replacement);
    assert!(!actual.control_at(&selected_scene, &[0], Select(0)));
    assert!(!generated.control_at(&expected_selected_scene, &[0], Select(0)));
    assert_eq!(actual.get("selected"), Ok(Value::Int(1)));
    assert_eq!(generated.get_selected(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn programmatic_row_toggles_keep_local_and_linked_state_consistent() {
    use controls_ui::CheckableButtonsDemo;
    use xrack_layout::{Interaction, Size};

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (String, i64, bool),
        reorder: impl FnOnce(&mut C),
    ) {
        let path = |row, button| [0, 4, 0, row, button];
        let checked = |scene: &xrack_runtime::Node, row, button| {
            scene
                .at_path(&path(row, button))
                .unwrap()
                .boolean("checked", false)
        };
        let (scene, layout) = prepare_list(&ui, &Interaction::default(), Size::new(440.0, 455.0));
        for row in 0..3 {
            for button in 0..2 {
                let item = layout.at_path(&path(row, button)).unwrap();
                assert!(item.visible_window_bounds(item.bounds).height > 0.0);
            }
        }
        assert!(ui.dispatch_at(&scene, &path(0, 0), "clicked"));
        assert_eq!(read(&ui), ("Documents on ".into(), 0, false));
        let changed = ui.render_shared();
        assert!(checked(&changed, 0, 0));
        assert!(!checked(&changed, 1, 0));

        reorder(&mut ui);
        assert!(!ui.dispatch_at(&changed, &path(0, 0), "clicked"));
        let reordered = ui.render_shared();
        assert_eq!(
            reordered.at_path(&path(1, 0)).unwrap().text("text"),
            Some("Documents ✓")
        );
        assert!(!checked(&reordered, 0, 0));
        assert!(ui.dispatch_at(&reordered, &path(1, 0), "clicked"));
        assert_eq!(read(&ui), ("Documents on Documents off ".into(), 0, false));

        let scene = ui.render_shared();
        assert!(ui.dispatch_at(&scene, &path(2, 1), "clicked"));
        assert_eq!(read(&ui), ("Documents on Documents off ".into(), 0, true));
        let shared = ui.render_shared();
        for row in 0..3 {
            assert!(checked(&shared, row, 1));
            assert!(!checked(&shared, row, 0));
        }
        assert!(ui.dispatch_at(&shared, &path(0, 1), "clicked"));
        assert_eq!(read(&ui), ("Documents on Documents off ".into(), 0, false));
    }

    exercise(
        CheckableButtonsDemo::new(),
        |ui| {
            (
                ui.get_manual_events(),
                ui.get_manual_notifications(),
                ui.get_shared_filter(),
            )
        },
        |ui| {
            assert!(
                ui.model_filters()
                    .sort_by(|left, right| right.label.cmp(&left.label))
            )
        },
    );
    exercise(
        interpret_controls_fixture("CheckableButtonsDemo"),
        |ui| match (
            ui.get("manual-events"),
            ui.get("manual-notifications"),
            ui.get("shared-filter"),
        ) {
            (Ok(Value::String(events)), Ok(Value::Int(notifications)), Ok(Value::Bool(shared))) => {
                (events, notifications, shared)
            }
            other => panic!("unexpected row toggle state: {other:?}"),
        },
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
            )
        },
    );
}

#[test]
fn nested_terminal_events_follow_both_rows_after_reordering() {
    use expressions_ui::NestedMovedFocusParity;
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{EventResult, FocusEvent, FocusReason, KeyEvent, KeyPhase};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("NestedMovedFocusParity")
        .unwrap();
    let mut generated = NestedMovedFocusParity::new();
    let input = Interaction::default();
    let size = Size::new(360.0, 240.0);
    let (actual_scene, _) = prepare_list(&actual, &input, size);
    let (generated_scene, _) = prepare_list(&generated, &input, size);
    let scope = [0, 0, 0, 0, 0, 0, 0];
    assert_eq!(
        actual_scene.at_path(&scope).unwrap().kind,
        ItemKind::FocusScope
    );
    assert_eq!(
        generated_scene.at_path(&scope).unwrap().kind,
        ItemKind::FocusScope
    );
    let inner = [0, 0, 0, 0];
    let actual_rows = actual_scene.list_rows_at(&inner, 1..usize::MAX);
    let generated_rows = generated_scene.list_rows_at(&inner, 1..usize::MAX);
    assert_eq!(actual_rows.len(), 1);
    assert_eq!(generated_rows.len(), 1);
    assert_same_scene(&actual_rows[0], &generated_rows[0]);
    for model in [
        actual.string_model("groups").unwrap(),
        actual.string_model("labels").unwrap(),
        generated.model_groups(),
        generated.model_labels(),
    ] {
        assert!(model.sort_by(|left, right| right.cmp(left)));
    }
    let key = KeyEvent {
        key: "x".into(),
        ..Default::default()
    };
    let loss = FocusEvent::Lost(FocusReason::LayoutChange);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut generated, &*generated_scene),
    ] {
        assert_eq!(
            ui.key_event_at(scene, &scope, KeyPhase::Pressed, &key),
            EventResult::Reject
        );
        assert!(ui.focus_event_at(scene, &scope, loss));
    }
    assert_eq!(generated.get_events(), "lost A@1/first@1;");
    assert_eq!(actual.get("events"), Ok(generated.get_events().into()));

    let replacement = vec!["A".into(), "B".into()];
    actual
        .set("labels", Value::StringList(replacement.clone()))
        .unwrap();
    generated.set_labels(replacement);
    assert!(!actual.focus_event_at(&actual_scene, &scope, loss));
    assert!(!generated.focus_event_at(&generated_scene, &scope, loss));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn file_event_list_parameters_use_the_by_value_callback_boundary() {
    use std::sync::Arc;
    use xrack_runtime::{DragEvent, NativeDialogResult};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("FileEventListParity")
        .unwrap();
    let mut compiled = expressions_ui::FileEventListParity::new();
    let paths = vec!["original.txt".to_owned()];
    actual.invoke("open-picker", &[]).unwrap();
    compiled.invoke_open_picker();
    for ui in [&mut actual as &mut dyn Component, &mut compiled] {
        let scene = ui.render_shared();
        assert!(
            scene.native_dialogs()[0]
                .clone()
                .deliver(NativeDialogResult::Files(paths.clone()))
        );
    }
    let verify = |actual: &Instance, compiled: &expressions_ui::FileEventListParity| {
        let first = actual.string_model("first").unwrap();
        let second = actual.string_model("second").unwrap();
        let compiled_first = compiled.model_first();
        let compiled_second = compiled.model_second();
        for (first, second) in [(first, second), (compiled_first, compiled_second)] {
            assert_eq!(first.snapshot(), paths);
            assert_eq!(second.snapshot(), paths);
            // Both properties are outputs. VecModel equality compares backing
            // storage, so independence can be checked without mutating an output.
            assert_ne!(first, second);
            assert_ne!(first.row_key(0), second.row_key(0));
            assert!(first.is_read_only() && second.is_read_only());
            assert!(!first.set_row(0, "changed.txt".into()));
            assert_eq!(first.snapshot(), paths);
            assert_eq!(second.snapshot(), paths);
        }
    };
    verify(&actual, &compiled);

    let dropped = DragEvent::FilesDropped(Arc::from(paths.clone()));
    for ui in [&mut actual as &mut dyn Component, &mut compiled] {
        let scene = ui.render_shared();
        assert!(ui.drag_event_at(&scene, &[0], &dropped));
    }
    verify(&actual, &compiled);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn row_toggle_input_rechecks_permissions_settings_and_history() {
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
    let size = Size::new(420.0, 300.0);
    fn prepare(ui: &impl Component, size: Size) -> Rc<Node> {
        prepare_list(ui, &Interaction::default(), size).0
    }
    for view in [0, 1] {
        let mut interpreted = program.create("RowToggleInputParity").unwrap();
        let mut compiled = expressions_ui::RowToggleInputParity::new();
        let checked = [0, view, 0, 0, 0];
        let state = [0, view, 0, 0, 1];
        let actual = prepare(&interpreted, size);
        let expected = prepare(&compiled, size);
        let actual_rows = interpreted.record_model("rows").unwrap();
        let compiled_rows = compiled.model_rows();
        let assert_row = |checked, state| {
            let row = actual_rows.model().row(0).unwrap();
            assert_eq!(row.field("checked"), Some(&Value::Bool(checked)));
            assert_eq!(row.field("state"), Some(&Value::CheckState(state)));
            let row = compiled_rows.row(0).unwrap();
            assert_eq!((row.checked, row.state), (checked, state));
        };
        assert_eq!(actual.at_path(&state).unwrap().kind, ItemKind::CheckBox);
        assert_eq!(expected.at_path(&state).unwrap().kind, ItemKind::CheckBox);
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
        interpreted.set("allowed", false.into()).unwrap();
        compiled.set_allowed(false);
        assert!(!interpreted.dispatch_at(&actual, &checked, "clicked"));
        assert!(
            !compiled.dispatch_at(&expected, &checked, "clicked"),
            "view {view} used stale enabled"
        );
        interpreted.set("allowed", true.into()).unwrap();
        compiled.set_allowed(true);
        interpreted.set("three-states", false.into()).unwrap();
        compiled.set_three_states(false);
        assert!(
            !interpreted.dispatch_at(&actual, &state, "clicked"),
            "view {view} used stale tristate"
        );
        assert!(
            !compiled.dispatch_at(&expected, &state, "clicked"),
            "view {view} used stale tristate"
        );
        assert_eq!((reads.get(), compiled_reads.get()), (0, 0));
        assert_row(false, CheckState::Unchecked);

        let actual = prepare(&interpreted, size);
        let expected = prepare(&compiled, size);
        if view == 0 {
            interpreted
                .on("record-history", {
                    let weak = interpreted.as_weak();
                    Rc::new(move |_| {
                        weak.upgrade()
                            .unwrap()
                            .set("allowed", false.into())
                            .unwrap();
                        Ok(Some(true.into()))
                    })
                })
                .unwrap();
            compiled.on_record_history({
                let weak = compiled.as_weak();
                move || {
                    weak.upgrade().unwrap().set_allowed(false);
                    true
                }
            });
            assert!(!interpreted.dispatch_at(&actual, &checked, "clicked"));
            assert!(!compiled.dispatch_at(&expected, &checked, "clicked"));
            assert_row(false, CheckState::Unchecked);
            interpreted.set("allowed", true.into()).unwrap();
            compiled.set_allowed(true);
            interpreted
                .on("record-history", Rc::new(|_| Ok(Some(true.into()))))
                .unwrap();
            compiled.on_record_history(|| true);
        }
        assert!(interpreted.dispatch_at(&actual, &checked, "clicked"));
        assert!(compiled.dispatch_at(&expected, &checked, "clicked"));
        let actual = prepare(&interpreted, size);
        let expected = prepare(&compiled, size);
        assert!(interpreted.dispatch_at(&actual, &state, "clicked"));
        assert!(compiled.dispatch_at(&expected, &state, "clicked"));
        assert_row(true, CheckState::Checked);
        if view == 0 {
            for (ui, scene) in [
                (&interpreted as &dyn Component, &*actual),
                (&compiled, &*expected),
            ] {
                assert!(ui.replay_table_edit_at(scene, &[0, view], false));
            }
            assert_row(true, CheckState::Unchecked);
        }
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn tab_widget_drag_and_keyboard_reorder_preserve_the_page_and_focus() {
    use navigation_ui::ModelTabsDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, NavigationKey, Point, ScrollGestureKind, Size};
    use xrack_runtime::{ControlAction, group_index};

    fn exercise(ui: &mut impl Component, kind: ScrollGestureKind) {
        let size = Size::new(560.0, 312.0);
        let mut input = Interaction::default();
        let (scene, _) = prepare_list(ui, &input, size);
        let key = scene.row_key_at(&[0, 1]).unwrap();
        assert!(ui.dispatch_at(&scene, &[0, 1, 0, 1], "clicked"));
        let (scene, layout) = prepare_list(ui, &input, size);
        let edit_path = &[0, 1, 0, 1];
        let editor = input
            .accessibility_target(&scene, &layout, edit_path)
            .unwrap();
        input.focus_target(&scene, &layout, editor);
        assert!(input.is_focused(edit_path));
        let center = |slot| {
            let header = layout.at_path(&[0, slot]).unwrap().tab_header.unwrap();
            Point {
                x: header.x + header.width / 2.0,
                y: header.y + header.height / 2.0,
            }
        };
        let now = Instant::now();
        let (start, end) = (center(1), center(2));
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, kind));
        assert!(input.move_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(20)));
        assert!(
            input
                .tab_move_marker(&scene.children[0], &layout.children[0], &[0])
                .is_some()
        );
        let release =
            input.end_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(40));
        let action = release.control.unwrap();
        let ControlAction::MoveTab(movement) = action.action else {
            panic!("expected a move action")
        };
        assert_eq!((movement.from, movement.to), (1, 2));
        assert!(ui.control_at(&scene, &action.path, action.action));

        let (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);
        assert!(input.is_focused(&[0, 2, 0, 1]));
        assert_eq!(scene.row_key_at(&[0, 2]), Some(key));
        assert_eq!(group_index(&scene.children[0]), Some(2));
        assert_eq!(
            scene.find("editor-title").unwrap().text("text"),
            Some("Draft · Edit 1 times")
        );

        let tab = input
            .accessibility_target(&scene, &layout, &[0, 2])
            .unwrap();
        input.focus_target(&scene, &layout, tab);
        assert!(input.is_focused(&[0, 2]));
        let action = input
            .tab_move_key(&scene, &layout, NavigationKey::Left)
            .unwrap()
            .unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
        let (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);
        assert!(input.is_focused(&[0, 1]));
        assert_eq!(scene.row_key_at(&[0, 1]), Some(key));
        assert_eq!(
            scene.find("editor-title").unwrap().text("text"),
            Some("Draft · Edit 1 times")
        );
    }

    let mut interpreted = interpret_navigation_fixture("ModelTabsDemo");
    let mut generated = ModelTabsDemo::new();
    exercise(&mut interpreted, ScrollGestureKind::Touch);
    exercise(&mut generated, ScrollGestureKind::MouseControl);
    assert_eq!(interpreted.get("tab-moves"), Ok(2_i64.into()));
    assert_eq!(generated.get_tab_moves(), 2);
    assert_eq!(interpreted.get("choices"), Ok(0_i64.into()));
    assert_eq!(generated.get_choices(), 0);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn navigation_value_keeps_the_same_document_across_insert_reorder_and_close() {
    use navigation_ui::ValueTabsDemo;
    use xrack_runtime::{ControlAction, group_index};

    fn exercise<C: Component>(ui: &mut C, read: impl Fn(&C) -> (String, i64, i64, i64)) {
        let check = |ui: &C, value: &str, bar, page| {
            assert_eq!(read(ui), (value.to_owned(), bar, page, page));
            let scene = ui.render();
            let index = |visible| usize::try_from(visible).ok();
            assert_eq!(group_index(&scene.children[0]), index(bar));
            assert_eq!(group_index(&scene.children[1]), index(page));
            assert_eq!(group_index(&scene.children[2]), index(page));
        };

        check(ui, "draft", 1, 1);
        let stale = ui.render();
        assert!(ui.dispatch("insert", "clicked"));
        check(ui, "draft", 2, 1);
        assert!(!ui.control_at(&stale, &[0], ControlAction::Select(0)));
        assert!(ui.dispatch("edit-draft", "clicked"));
        assert!(ui.dispatch("reorder", "clicked"));
        check(ui, "draft", 0, 1);

        let draft_scene = ui.render();
        assert!(ui.control_at(&draft_scene, &[0], ControlAction::Select(2)));
        check(ui, "notes", 2, 2);
        assert!(!ui.dispatch_at(&draft_scene, &[1, 1, 0], "clicked"));
        let scene = ui.render();
        assert!(ui.control_at(&scene, &[0], ControlAction::Select(0)));
        check(ui, "draft", 0, 1);

        assert!(ui.dispatch("close-draft", "clicked"));
        check(ui, "home", 0, 0);
    }

    let mut actual = interpret_navigation_fixture("ValueTabsDemo");
    let mut generated = ValueTabsDemo::new();
    let actual_state = |ui: &Instance| {
        let index = |name| match ui.get(name).unwrap() {
            Value::Int(index) => index,
            _ => panic!("expected a navigation index"),
        };
        let Value::String(selected) = ui.get("selected").unwrap() else {
            panic!("expected a navigation value")
        };
        (
            selected,
            index("bar-index"),
            index("page-index"),
            index("static-index"),
        )
    };
    exercise(&mut actual, actual_state);
    exercise(&mut generated, |ui| {
        (
            ui.get_selected(),
            ui.get_bar_index(),
            ui.get_page_index(),
            ui.get_static_index(),
        )
    });
    assert_eq!(actual.get("last-choice"), Ok("draft".to_owned().into()));
    assert_eq!(generated.get_last_choice(), "draft");
    assert_eq!(actual.get("tab-choices"), Ok(2_i64.into()));
    assert_eq!(generated.get_tab_choices(), 2);
    assert_eq!(actual.get("page-edits"), Ok(1_i64.into()));
    assert_eq!(generated.get_page_edits(), 1);

    actual.set("selected", "notes".to_owned().into()).unwrap();
    generated.set_selected("notes".into());
    assert_eq!(actual_state(&actual), ("notes".into(), 1, 2, 2));
    assert_eq!(generated.get_bar_index(), 1);
    let Value::RecordList(documents) = actual.get("documents").unwrap() else {
        panic!("expected the shared document model");
    };
    let id = |row: &xrack_runtime::RecordValue| match row.field("id") {
        Some(Value::String(id)) => id.clone(),
        _ => panic!("expected document id"),
    };
    assert!(
        documents
            .model()
            .sort_by(|left, right| id(right).cmp(&id(left)))
    );
    assert!(
        generated
            .model_documents()
            .sort_by(|left, right| right.id.cmp(&left.id))
    );
    assert_eq!(actual_state(&actual), ("notes".into(), 0, 2, 2));
    assert_eq!(
        (
            generated.get_bar_index(),
            generated.get_page_index(),
            generated.get_static_index()
        ),
        (0, 2, 2)
    );

    actual
        .set("selected", "unavailable".to_owned().into())
        .unwrap();
    generated.set_selected("unavailable".into());
    assert_eq!(actual_state(&actual), ("unavailable".into(), -1, -1, -1));
    assert_eq!(
        (
            generated.get_bar_index(),
            generated.get_page_index(),
            generated.get_static_index()
        ),
        (-1, -1, -1)
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tumbler_inertia_keeps_one_typed_commit_in_both_engines() {
    use controls_ui::TumblerDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Point, ScrollGestureKind, Size};

    #[derive(Debug, PartialEq, Eq)]
    struct State(i64, i64, bool, bool, bool, bool);

    fn exercise<C: Component>(ui: &mut C, state: impl Fn(&C) -> State) -> State {
        let mut input = Interaction::default();
        let size = Size::new(388.0, 324.0);
        let (scene, layout) = prepare_list(ui, &input, size);
        let path = [2];
        let center = layout
            .at_path(&path)
            .unwrap()
            .tumbler
            .as_ref()
            .unwrap()
            .center;
        let start = Point {
            x: center.x + 20.0,
            y: center.y + center.height * 0.5,
        };
        let first = Point {
            y: start.y - 17.0,
            ..start
        };
        let last = Point {
            y: start.y - 47.0,
            ..start
        };
        let now = Instant::now();
        let time = |ms| now + Duration::from_millis(ms);

        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(&scene, &layout, first, time(16)));
        assert_eq!(state(ui), State(58, 0, true, false, true, false));
        let (scene, layout) = prepare_list(ui, &input, size);
        assert!(input.move_scroll_gesture(&scene, &layout, last, time(32)));
        let release = input.end_scroll_gesture(&scene, &layout, last, time(36));
        assert!(release.scrolled && release.control.is_none() && !release.tap);
        assert_eq!(state(ui), State(58, 0, false, true, true, false));
        let release_offset = input.tumbler_preview().unwrap().1;
        assert_eq!(input.scroll_motion_deadline(), Some(time(52)));

        let (scene, layout) = prepare_list(ui, &input, size);
        let early = input.advance_tumbler_motion(&scene, &layout, time(48));
        assert!(!early.scrolled && early.control.is_none());
        let coast = input.advance_tumbler_motion(&scene, &layout, time(84));
        assert!(coast.scrolled && coast.control.is_none());
        assert!(input.tumbler_preview().unwrap().1 > release_offset);
        assert_eq!(state(ui), State(58, 0, false, true, true, false));

        let (scene, layout) = prepare_list(ui, &input, size);
        let settled = input.advance_tumbler_motion(&scene, &layout, time(700));
        let control = settled.control.unwrap();
        assert_eq!(control.path, path);
        assert!(ui.control_at(&scene, &control.path, control.action));
        assert!(input.tumbler_preview().is_none());
        assert!(input.scroll_motion_deadline().is_none());
        assert!(
            input
                .advance_tumbler_motion(&scene, &layout, time(740))
                .control
                .is_none()
        );
        state(ui)
    }

    let mut actual = interpret_controls_fixture("TumblerDemo");
    let mut generated = TumblerDemo::new();
    actual.set("minute", 58_i64.into()).unwrap();
    generated.set_minute(58);

    let actual_state = exercise(&mut actual, |ui| {
        let int = |name| match ui.get(name).unwrap() {
            Value::Int(value) => value,
            _ => panic!("expected int"),
        };
        let flag = |name| ui.get(name).unwrap() == Value::Bool(true);
        State(
            int("minute"),
            int("changes"),
            flag("dragging"),
            flag("flicking"),
            flag("moving"),
            flag("moving-on-commit"),
        )
    });
    let generated_state = exercise(&mut generated, |ui| {
        State(
            ui.get_minute(),
            ui.get_changes(),
            ui.get_dragging(),
            ui.get_flicking(),
            ui.get_moving(),
            ui.get_moving_on_commit(),
        )
    });
    assert_eq!(actual_state, generated_state);
    let State(index, count, dragging, flicking, moving, moving_on_commit) = actual_state;
    assert!(
        (0..12).contains(&index),
        "inertia should cross the wrap edge, got {index}"
    );
    assert_eq!(count, 1);
    assert!(!(dragging || flicking || moving || moving_on_commit));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tumbler_checks_live_count_and_availability_before_selecting() {
    use expressions_ui::TumblerSelectionParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::Tumbler;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TumblerSelectionParity")
        .unwrap();
    let mut expected = TumblerSelectionParity::new();
    let path = [0];
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let action = Tumbler::from_node(actual_scene.at_path(&path).unwrap())
        .select(4)
        .unwrap();

    actual.set("limit", 3_i64.into()).unwrap();
    expected.set_limit(3);
    assert!(!actual.control_at(&actual_scene, &path, action));
    assert!(!expected.control_at(&expected_scene, &path, action));
    actual.set("limit", 5_i64.into()).unwrap();
    expected.set_limit(5);

    actual
        .on("read-count", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.set("allowed", false.into()).unwrap();
                }
                Ok(Some(5_i64.into()))
            })
        })
        .unwrap();
    expected.on_read_count({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_allowed(false);
            5
        }
    });
    assert!(!actual.control_at(&actual_scene, &path, action));
    assert!(!expected.control_at(&expected_scene, &path, action));
    assert_eq!(actual.get("allowed"), Ok(false.into()));
    assert!(!expected.get_allowed());
    assert_eq!(actual.get("selected"), Ok(0_i64.into()));
    assert_eq!(expected.get_selected(), 0);
    assert_eq!(actual.get("changes"), Ok(0_i64.into()));
    assert_eq!(expected.get_changes(), 0);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn list_source_selection_cancels_if_cursor_read_removes_a_row() {
    use expressions_ui::ListSelectionParity;
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ListSelectionParity")
        .unwrap();
    let mut generated = ListSelectionParity::new();
    let model = actual.string_model("labels").unwrap();
    let generated_model = generated.model_labels();
    actual
        .on("read-selection", {
            let model = Cell::new(Some(model.clone()));
            Rc::new(move |_| {
                if let Some(model) = model.take() {
                    assert_eq!(model.remove(0), Some("A".into()));
                }
                Ok(Some((-1_i64).into()))
            })
        })
        .unwrap();
    generated.on_read_selection({
        let model = Cell::new(Some(generated_model.clone()));
        move || {
            if let Some(model) = model.take() {
                assert_eq!(model.remove(0), Some("A".into()));
            }
            -1
        }
    });

    actual.invoke("select-source", &[1_i64.into()]).unwrap();
    generated.invoke_select_source(1);
    assert_eq!(actual.get("selected"), Ok((-1_i64).into()));
    assert_eq!(generated.get_selected(), -1);
    assert_eq!(actual.get("changes"), Ok(0_i64.into()));
    assert_eq!(generated.get_changes(), 0);

    actual.invoke("select-source", &[0_i64.into()]).unwrap();
    generated.invoke_select_source(0);
    assert_eq!(model.row(0).as_deref(), Some("B"));
    assert_eq!(generated_model.row(0).as_deref(), Some("B"));
    assert_eq!(actual.get("selected"), Ok(0_i64.into()));
    assert_eq!(generated.get_selected(), 0);
    assert_eq!(actual.get("changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_changes(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn source_row_count_does_not_evaluate_view_filters() {
    use std::{cell::Cell, rc::Rc};

    let interpreter = interpret_list_fixture("ViewCountsDemo");
    let mut compiled = list_ui::ViewCountsDemo::new();
    let interpreted_calls = Rc::new(Cell::new(0));
    let compiled_calls = interpreted_calls.clone();
    interpreter
        .on(
            "table-query",
            Rc::new({
                let calls = interpreted_calls.clone();
                move |_| {
                    calls.set(calls.get() + 1);
                    Ok(Some("missing".to_owned().into()))
                }
            }),
        )
        .unwrap();
    compiled.on_table_query(move || {
        compiled_calls.set(compiled_calls.get() + 1);
        "missing".into()
    });

    assert_eq!(interpreter.get("search-source-count"), Ok(3_i64.into()));
    assert_eq!(compiled.get_search_source_count(), 3);
    assert_eq!(interpreted_calls.get(), 0);
    assert_eq!(interpreter.get("search-match-count"), Ok(0_i64.into()));
    assert_eq!(compiled.get_search_match_count(), 0);
    assert_eq!(interpreted_calls.get(), 2);
    assert_eq!(interpreter.take_error(), None);
}
