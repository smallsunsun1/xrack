use crate::*;

#[test]
fn source_list_scroll_resolves_the_live_projection_and_rejects_replaced_models() {
    use list_ui::{ListVisibilityDemo, ListVisibilityFlags, ListVisibilityRecord};
    use xrack_runtime::{Length, ScrollRequests, VecModel};

    let records: Vec<_> = (0..64)
        .map(|index| ListVisibilityRecord {
            label: format!("Record {index}"),
            height: Length(24.0),
            flags: ListVisibilityFlags {
                shown: index % 4 != 1,
            },
        })
        .collect();
    let mut ui = ListVisibilityDemo::new();
    ui.set_records(records.clone());
    let model = ui.model_records();
    let key = model.row_key(30).unwrap();
    let requests = ScrollRequests::default();
    let viewport = Size::new(660.0, 320.0);
    let mut input = Interaction::default();
    let prepare = |ui: &ListVisibilityDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    {
        let _active = requests.enter();
        ui.invoke_locate_source(30);
    }
    let mut first = model.row(0).unwrap();
    first.flags.shown = false;
    model.set_row(0, first);
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.apply_scroll_requests(&scene, &layout, requests.drain()));
    let (scene, _) = prepare(&ui, &input);
    for view in 1..=3 {
        let view = scene.at_path(&[view]).unwrap();
        assert!(view.children.iter().any(|row| row.row_key == Some(key)));
    }
    {
        let _active = requests.enter();
        ui.invoke_locate_source(30);
    }
    ui.bind_model_records(VecModel::from(records));
    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    assert!(!input.apply_scroll_requests(&scene, &layout, requests.drain()));
}

#[test]
fn filtered_lists_route_edits_and_grid_state_by_source_record() {
    use list_ui::ListVisibilityDemo;
    use xrack_runtime::{ControlAction, ListMetrics};

    let mut ui = ListVisibilityDemo::new();
    let model = ui.model_records();
    let viewport = Size::new(660.0, 320.0);
    let mut input = Interaction::default();
    let prepare = |ui: &ListVisibilityDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, _) = prepare(&ui, &input);
    for slot in 1..=3 {
        let view = scene.at_path(&[slot]).unwrap();
        assert_eq!(view.list_view().metrics.unwrap().row_count, 3);
        assert_eq!(view.children[1].row_key, model.row_key(2));
    }
    assert_eq!(
        ListMetrics::row_height_at(scene.at_path(&[1]).unwrap(), 1),
        52.0
    );
    assert_eq!(
        ListMetrics::row_height_at(scene.at_path(&[3]).unwrap(), 1),
        52.0
    );
    let tile = [2, 1, 0];
    assert!(ui.dispatch_at(&scene, &tile, "clicked"));
    assert_eq!(ui.get_last_source_index(), 2);
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(
        scene.at_path(&tile).unwrap().text("text"),
        Some("Image · 1")
    );

    assert!(ui.dispatch_at(&scene, &[1, 1, 0], "clicked"));
    assert!(!model.row(2).unwrap().flags.shown);
    assert!(!model.row(1).unwrap().flags.shown);
    assert_eq!(ui.get_last_source_index(), 2);
    assert!(!ui.dispatch_at(&scene, &tile, "clicked"));
    assert!(!ui.control_at(&scene, &[3], ControlAction::Select(1)));

    let (scene, layout) = prepare(&ui, &input);
    for slot in 1..=3 {
        let view = scene.at_path(&[slot]).unwrap();
        assert_eq!(view.list_view().metrics.unwrap().row_count, 2);
        assert_eq!(view.children[1].row_key, model.row_key(3));
    }
    let target = input.accessibility_target(&scene, &layout, &[3]).unwrap();
    input.focus_target(&scene, &layout, target);
    let next = input
        .list_key(&scene, &layout, NavigationKey::Down)
        .unwrap();
    assert_eq!(next.action, ControlAction::Select(1));
    assert!(ui.control_at(&scene, &next.path, next.action));
    assert_eq!(ui.get_standard_index(), 1);

    let mut record = model.row(2).unwrap();
    record.flags.shown = true;
    model.set_row(2, record);
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(
        scene.at_path(&tile).unwrap().text("text"),
        Some("Image · 1")
    );
    assert_eq!(model.len(), 4);
}

#[test]
fn filtered_list_scroll_anchor_survives_a_hidden_preceding_record() {
    use list_ui::{ListVisibilityDemo, ListVisibilityFlags, ListVisibilityRecord};
    use xrack_runtime::{Length, Orientation};

    let mut ui = ListVisibilityDemo::new();
    ui.set_records(
        (0..64)
            .map(|index| ListVisibilityRecord {
                label: format!("Row {index}"),
                height: Length(24.0),
                flags: ListVisibilityFlags { shown: true },
            })
            .collect(),
    );
    let model = ui.model_records();
    let path = [1];
    let viewport = Size::new(660.0, 320.0);
    let mut input = Interaction::default();
    let prepare = |ui: &ListVisibilityDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (_, layout) = prepare(&ui, &input);
    assert!(input.accessibility_scroll_to(&layout, &path, Orientation::Vertical, 127.0));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let anchor = scene.at_path(&path).unwrap().children[0].row_key;
    assert_eq!(anchor, model.row_key(5));
    let mut first = model.row(0).unwrap();
    first.flags.shown = false;
    model.set_row(0, first);
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&path).unwrap().children[0].row_key, anchor);
    assert_eq!(layout.at_path(&path).unwrap().scroll.unwrap().offset, 103.0);
}

#[test]
fn recycled_drag_routes_cannot_dispatch_to_a_different_model_row() {
    use xrack_runtime::DragEvent;

    let mut ui = VirtualDragDemo::new();
    let mut input = Interaction::default();
    let prepare = |ui: &VirtualDragDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(360.0, 180.0),
            &mut FixedText,
            input,
        )
    };
    let point = Point { x: 194.0, y: 32.0 };
    let drag = |input: &mut Interaction,
                scene: &xrack_runtime::Node,
                layout: &xrack_layout::LayoutNode| {
        input.arm_drag(scene, layout, Point { x: 68.0, y: 34.0 });
        assert!(input.drag_motion(scene, layout, point, None).captured);
        input
            .finish_drag(scene, layout, point, None)
            .events
            .into_iter()
            .find(|event| matches!(event.event, DragEvent::Dropped { .. }))
            .unwrap()
    };

    let (scene, layout) = prepare(&ui, &input);
    let drop = drag(&mut input, &scene, &layout);
    assert!(drop.target.row_key.is_some());
    let target = drop.target.path.clone();
    assert!(drop.apply(&mut ui, &scene));
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(
        scene.at_path(&target).unwrap().children[0].text("text"),
        Some("old:ticket")
    );

    let stale = drag(&mut input, &scene, &layout);
    assert!(ui.model_items().sort_by(|a, b| a.cmp(b)));
    let (current, _) = prepare(&ui, &input);
    assert_ne!(scene.row_key_at(&target), current.row_key_at(&target));
    assert!(!stale.apply(&mut ui, &current));
    assert_eq!(
        current.at_path(&target).unwrap().children[0].text("text"),
        Some("new:")
    );
}

#[test]
fn record_tumbler_cancels_a_drag_if_the_projected_row_changes() {
    use controls_ui::RecordTumblerDemo;
    use xrack_layout::ScrollGestureKind;

    let mut ui = RecordTumblerDemo::new();
    let mut input = Interaction::default();
    let prepare = |ui: &RecordTumblerDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(410.0, 294.0),
            &mut FixedText,
            input,
        )
    };
    let path = [0];
    let (scene, layout) = prepare(&ui, &input);
    let wheel = layout.at_path(&path).unwrap().tumbler.as_ref().unwrap();
    let point = Point {
        x: wheel.center.x + 12.0,
        y: wheel.center.y + 12.0,
    };
    let moved = Point {
        y: point.y + 54.0,
        ..point
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&scene, &layout, moved, now + Duration::from_millis(30)));
    let stale = wheel
        .rows
        .iter()
        .find(|row| row.index == 1)
        .unwrap()
        .action();

    let model = ui.model_zones();
    let mut row = model.row(1).unwrap();
    row.label = "更名后的时区".into();
    row.offset = 60;
    assert!(model.set_row(1, row));

    let (updated, layout) = prepare(&ui, &input);
    let release =
        input.end_scroll_gesture(&updated, &layout, moved, now + Duration::from_millis(40));
    assert!(release.control.is_none());
    assert!(!ui.control_at(&scene, &path, stale));
    assert_eq!(ui.get_offset(), 480);
    assert_eq!(ui.get_commits(), 0);

    let row = layout
        .at_path(&path)
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .find(|row| row.index == 1)
        .unwrap();
    assert_eq!(row.label, "更名后的时区");
    assert!(ui.control_at(&updated, &path, row.action()));
    assert_eq!(ui.get_offset(), 60);
    assert_eq!(ui.get_reported_offset(), 60);
}

#[test]
fn tumbler_discards_a_drag_and_row_click_from_an_old_model_order() {
    use xrack_layout::ScrollGestureKind;

    let mut ui = TumblerDemo::new();
    let mut input = Interaction::default();
    let prepare = |ui: &TumblerDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(388.0, 324.0),
            &mut FixedText,
            input,
        )
    };
    let path = [1];
    let (scene, layout) = prepare(&ui, &input);
    let wheel = layout.at_path(&path).unwrap().tumbler.as_ref().unwrap();
    let old_click = wheel
        .rows
        .iter()
        .find(|row| row.index == 9)
        .unwrap()
        .action();
    let point = Point {
        x: wheel.center.x + 12.0,
        y: wheel.center.y + 12.0,
    };
    let moved = Point {
        y: point.y - 42.0,
        ..point
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&scene, &layout, moved, now + Duration::from_millis(30)));
    assert!(ui.model_hours().insert(0, "inserted".into()));
    let (next, layout) = prepare(&ui, &input);
    let release = input.end_scroll_gesture(&next, &layout, moved, now + Duration::from_millis(40));
    assert!(release.control.is_none());
    assert!(input.tumbler_preview().is_none());
    assert!(!ui.control_at(&scene, &path, old_click));
    assert_eq!(ui.get_hour(), 8);
    assert_eq!(ui.get_changes(), 0);

    let current_click = layout
        .at_path(&path)
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .find(|row| row.index == 9)
        .unwrap()
        .action();
    ui.set_hours(
        (0..24)
            .map(|index| format!("replacement {index}"))
            .collect(),
    );
    assert!(!ui.control_at(&next, &path, current_click));
    assert_eq!(ui.get_hour(), 8);
}

#[test]
fn search_field_only_opens_matching_results_and_undoes_candidate_selection() {
    use std::{cell::RefCell, rc::Rc};

    let mut ui = AsyncDemo::new();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let capture = requests.clone();
    ui.on_search(move |query| capture.borrow_mut().push(query));
    let mut input = Interaction::default();
    let prepare = |ui: &AsyncDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(540.0, 350.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().id, Some("query-field"));
    let now = Instant::now();
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::ReplaceAll("cloud"),
        EditSource::Atomic,
        now
    ));
    assert_eq!(*requests.borrow(), ["cloud"]);
    ui.set_suggestions(vec!["old answer".into()]);
    ui.set_result_query("XRack".into());
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.choice_menu(&scene, &layout).is_none());

    ui.set_suggestions(vec!["cloud files".into(), "cloud storage".into()]);
    ui.set_result_query("cloud".into());
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let menu = input.choice_menu(&scene, &layout).unwrap();
    assert_eq!(menu.highlighted, None);
    assert_eq!(menu.rows.as_ref(), ["cloud files", "cloud storage"]);
    let submit = input
        .choice_key(&scene, &layout, ChoiceKey::Accept)
        .unwrap();
    assert_eq!(submit.action, ControlAction::SubmitSearch);
    assert!(ui.control_at(&scene, &submit.path, submit.action));
    assert_eq!(ui.get_query(), "cloud");

    input.choice_key(&scene, &layout, ChoiceKey::Down);
    assert_eq!(
        input.choice_menu(&scene, &layout).unwrap().highlighted,
        Some(0)
    );
    let row = input.choice_menu(&scene, &layout).unwrap().row_bounds(0);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: row.x + 8.0,
            y: row.y + 8.0,
        },
    );
    assert!(input.choice_press(&scene, &layout));
    ui.set_suggestions(vec![String::new(), "cloud services".into()]);
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(
        input.choice_menu(&scene, &layout).unwrap().highlighted,
        None
    );
    assert!(input.choice_release(&scene, &layout).is_none());
    input.choice_key(&scene, &layout, ChoiceKey::Down);
    let select = input
        .choice_key(&scene, &layout, ChoiceKey::Accept)
        .unwrap();
    assert_eq!(select.action, ControlAction::Select(1));
    assert!(input.select_search_suggestion(&mut ui, &scene, 1, now));
    assert_eq!(ui.get_query(), "cloud services");
    assert_eq!(*requests.borrow(), ["cloud", "cloud", "cloud services"]);

    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.choice_menu(&scene, &layout).is_none());
    assert!(input.replay_text_edit(&mut ui, &scene, false));
    assert_eq!(ui.get_query(), "cloud");
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.choice_open());
    input.choice_key(&scene, &layout, ChoiceKey::Escape);
    input.reconcile(&scene, &layout);
    assert!(!input.choice_open());
}

#[test]
fn decimal_record_editor_preserves_other_fields_and_rejects_a_replaced_value() {
    let mut ui = DecimalSpinDemo::new();
    let model = ui.model_prices();
    let key = model.row_key(0).unwrap();
    let path = [5, 0, 0, 1];
    let mut input = Interaction::default();
    let prepare = |ui: &DecimalSpinDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(480.0, 306.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.accessibility_focus(target);
    let spin = scene.at_path(&path).unwrap();
    input.edit_spin(spin, EditAction::SelectAll);
    input.edit_spin(spin, EditAction::Insert("12,75"));
    assert!(model.set_row(
        0,
        DecimalPrice {
            label: "已改名".into(),
            price: 12.5
        }
    ));
    let action = input.commit_spin_draft().unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(model.row_key(0), Some(key));
    assert_eq!(
        model.row(0),
        Some(DecimalPrice {
            label: "已改名".into(),
            price: 12.75
        })
    );

    let (scene, _) = prepare(&ui, &input);
    let spin = scene.at_path(&path).unwrap();
    input.edit_spin(spin, EditAction::SelectAll);
    input.edit_spin(spin, EditAction::Insert("12,99"));
    assert!(model.set_row(
        0,
        DecimalPrice {
            label: "已改名".into(),
            price: 13.0
        }
    ));
    let stale = input.commit_spin_draft().unwrap();
    assert!(!ui.control_at(&scene, &stale.path, stale.action));
    assert_eq!(model.row(0).unwrap().price, 13.0);
}

#[test]
fn custom_clipboard_paste_honors_live_policy_visibility_and_model_revision() {
    let mut ui = DelegateTableDemo::new();
    ui.on_decode_quantity(|_, _, _| QuantityPaste {
        accepted: true,
        value: 55,
    });
    let model = ui.model_records();
    let path = [0, 1];
    let prepare = |ui: &DelegateTableDemo, columns| {
        ui.prepare_table_paste(&ui.render_shared(), &path, 0, columns)
            .unwrap()
    };
    let original = model.snapshot();
    let pending = prepare(&ui, vec![0]);
    ui.set_lock_names(true);
    assert!(!pending("Locked"));
    ui.set_lock_names(false);
    assert!(!prepare(&ui, vec![0])("\"\""));
    ui.set_show_quantity(false);
    assert!(!prepare(&ui, vec![0, 1])("Valid name\t55 units"));
    assert_eq!(model.snapshot(), original);
    let pending = prepare(&ui, vec![0]);
    let mut changed = model.row(1).unwrap();
    changed.owner = "External update".into();
    assert!(model.set_row(1, changed));
    assert!(!pending("Stale clipboard result"));
    assert_eq!(model.row(0).unwrap(), original[0]);
}

#[test]
fn row_resize_keeps_record_identity_through_an_insert_during_the_drag() {
    let mut ui = StandardTableDemo::new();
    ui.set_resize_rows(true);
    ui.set_pinned(1);
    ui.set_inventory(
        (0..80)
            .map(|units| InventoryRow {
                units,
                ..InventoryRow::default()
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
    let key = scene.at_path(&path).unwrap().children[0].row_key.unwrap();
    let row = layout.at_path(&[0, 1, 0]).unwrap().bounds;
    let start = Point {
        x: row.x + 55.0,
        y: row.y + row.height - 1.0,
    };
    input.pointer_move(&scene, &layout, start);
    assert!(input.table_row_resize_cursor());
    input.pointer_press_in_scene(&scene, &layout);
    let end = Point {
        x: start.x,
        y: start.y + 40.0,
    };
    input.pointer_move(&scene, &layout, end);
    let stale = input.table_row_resize_drag(&scene, &layout).unwrap();
    assert_eq!(
        stale.action,
        ControlAction::ResizeRow {
            row: 0,
            key,
            height: 72
        }
    );
    let model = ui.model_inventory();
    assert!(model.insert(0, InventoryRow::default()));
    assert!(!ui.control_at(&scene, &stale.path, stale.action));
    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, end);
    let resized = input.table_row_resize_drag(&scene, &layout).unwrap();
    assert_eq!(
        resized.action,
        ControlAction::ResizeRow {
            row: 1,
            key,
            height: 72
        }
    );
    assert!(ui.control_at(&scene, &resized.path, resized.action));
    assert!(input.finish_table_resize());
    assert!(input.pointer_release_target().is_none());
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&path).unwrap().children[1].row_key, Some(key));
    assert_eq!(layout.at_path(&[0, 1, 0]).unwrap().bounds.height, 32.0);
    assert_eq!(layout.at_path(&[0, 1, 1]).unwrap().bounds.height, 72.0);
    assert_eq!(ui.get_current(), -1);
}

#[test]
fn record_spin_and_toggle_edit_their_own_fields_and_guard_stale_edits() {
    let mut ui = RecordTableDemo::new();
    let model = ui.model_records();
    let key = model.row_key(0).unwrap();
    let viewport = Size::new(650.0, 330.0);
    let render = |ui: &RecordTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let units = [0, 1, 0, 0, 2];
    let available = [0, 1, 0, 0, 3];
    let (scene, layout) = render(&ui, &input);
    let up = SpinGeometry::new(layout.at_path(&units).unwrap().bounds).up;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: up.x + 6.0,
            y: up.y + 6.0,
        },
    );
    input.pointer_press();
    input.spin_press(&scene, &layout);
    let step = input.spin_release(&scene, &layout).unwrap();
    assert_eq!(step.action, ControlAction::Spin(SpinAction::Increase));
    assert!(ui.control_at(&scene, &step.path, step.action));
    assert_eq!(model.row(0).unwrap().units, 13);

    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let node = scene.at_path(&units).unwrap();
    input.edit_spin(node, EditAction::SelectAll);
    input.edit_spin(node, EditAction::Insert("27"));
    assert!(model.set_row(
        0,
        StockRow {
            owner: "平台组".into(),
            ..model.row(0).unwrap()
        }
    ));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(input.editor_value(scene.at_path(&units).unwrap()), "27");
    let commit = input.commit_spin_draft().unwrap();
    assert_eq!(
        commit.action,
        ControlAction::Spin(SpinAction::CommitIfCurrent {
            original: 13,
            value: 27
        })
    );
    assert!(ui.control_at(&scene, &commit.path, commit.action));
    assert_eq!(model.row(0).unwrap().units, 27);
    assert_eq!(model.row(0).unwrap().owner, "平台组");

    let (scene, _) = render(&ui, &input);
    let node = scene.at_path(&units).unwrap();
    input.edit_spin(node, EditAction::SelectAll);
    input.edit_spin(node, EditAction::Insert("32"));
    assert!(model.set_row(
        0,
        StockRow {
            units: 41,
            ..model.row(0).unwrap()
        }
    ));
    let stale = input.commit_spin_draft().unwrap();
    assert!(!ui.control_at(&scene, &stale.path, stale.action));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let node = scene.at_path(&units).unwrap();
    input.edit_spin(node, EditAction::SelectAll);
    input.edit_spin(node, EditAction::Insert("42"));
    assert!(model.set_row(
        0,
        StockRow {
            units: 43,
            ..model.row(0).unwrap()
        }
    ));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.commit_spin_draft().is_none());
    assert_eq!(input.editor_value(scene.at_path(&units).unwrap()), "43");

    let cell = layout.at_path(&available).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: cell.x + 12.0,
            y: cell.y + 10.0,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.path, available);
    assert!(
        input
            .select_group_option(&scene, &layout, &target)
            .is_none()
    );
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert!(!ui.dispatch_at(&scene, &target.path, "clicked"));
    assert!(!model.row(0).unwrap().available);
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    input.key_press(ActivationKey::Space);
    let target = input.key_release_target(ActivationKey::Space).unwrap();
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert_eq!(model.row_key(0), Some(key));
    let row = model.row(0).unwrap();
    assert!(row.available);
    assert_eq!(row.units, 43);
    assert_eq!(row.owner, "平台组");
}

#[test]
fn record_slider_keeps_field_updates_independent_and_rejects_old_values() {
    let mut ui = RecordTableDemo::new();
    let model = ui.model_records();
    let viewport = Size::new(760.0, 330.0);
    let render = |ui: &RecordTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let path = [0, 1, 0, 0, 4];
    let (scene, layout) = render(&ui, &input);
    let bounds = layout.at_path(&path).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        },
    );
    input.pointer_press();
    let drag = input.slider_press(&scene, &layout).unwrap();
    assert_eq!(drag.path, path);
    assert!(model.set_row(
        0,
        StockRow {
            units: 23,
            ..model.row(0).unwrap()
        }
    ));
    assert!(ui.adjust_range_at(&scene, &drag.path, drag.action));
    assert_eq!(model.row(0).unwrap().load, 0.5);
    assert_eq!(model.row(0).unwrap().units, 23);
    assert!(!ui.adjust_range_at(&scene, &path, RangeAction::Maximum));

    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    input.slider_release(&scene, &layout).unwrap();
    let key = input
        .slider_key(&scene, &layout, NavigationKey::End, true)
        .unwrap();
    assert!(ui.adjust_range_at(&scene, &key.path, key.action));
    assert_eq!(model.row(0).unwrap().load, 1.0);
    assert_eq!(model.row(0).unwrap().units, 23);
}

#[test]
fn touch_area_model_preserves_contact_rows_and_invalidates_only_the_moved_row() {
    use layout_ui::PointerDemo;
    use std::cell::Cell;
    use xrack_runtime::{Length, ListModel, PointerEvent, PointerEventKind};

    let mut ui = PointerDemo::new();
    let model = ui.model_touches();
    assert_eq!(model.row_count(), 0);
    let input = Interaction::default();
    let (scene, layout) = prepare_scene_with_input(
        &ui,
        ui.render_shared(),
        Size::new(420.0, 270.0),
        &mut FixedText,
        &input,
    );
    let area = layout.at_path(&[1, 0, 0]).unwrap().bounds;
    let point = Point {
        x: area.x + 70.0,
        y: area.y + 40.0,
    };
    let now = Instant::now();
    let begin = |touch_finger_id| {
        input
            .begin_pointer_sequence(
                &scene,
                &layout,
                point,
                PointerEvent {
                    is_touch: true,
                    touch_finger_id,
                    ..Default::default()
                },
                now,
            )
            .unwrap()
    };
    let (mut first, down) = begin(41);
    assert!(down.apply(&mut ui, &scene));
    let (mut second, down) = begin(42);
    assert!(down.apply(&mut ui, &scene));
    assert_eq!(ui.get_active_touches(), 2);
    assert_eq!(ui.get_last_finger_id(), 42);
    assert!(model == ui.model_touches());
    let keys = [model.row_key(0), model.row_key(1)];
    assert_ne!(keys[0], keys[1]);
    assert_eq!(model.item(0).id, 41);
    assert_eq!(model.item(1).id, 42);
    let reads = Cell::new(0);
    let cached_x = Property::default();
    let first_x = || {
        reads.set(reads.get() + 1);
        model.item(0).x
    };
    assert_eq!(cached_x.get(first_x), Length(70.0));
    let outside = Point {
        x: area.x + area.width + 4.0,
        y: point.y,
    };
    let motion = second
        .sample(
            &input,
            &scene,
            &layout,
            outside,
            PointerEventKind::Move,
            Default::default(),
        )
        .unwrap();
    assert!(motion.apply(&mut ui, &scene));
    assert_eq!(ui.get_last_finger_id(), 42);
    assert!(!ui.get_inside() && ui.get_contains_press());
    assert_eq!(model.row_key(1), keys[1]);
    let moved = model.item(1);
    assert_eq!(moved.x, Length(f64::from(area.width + 4.0)));
    assert_eq!((moved.start_x, moved.start_y), (Length(70.0), Length(40.0)));
    assert!(!moved.inside);
    assert_eq!(cached_x.get(first_x), Length(70.0));
    assert_eq!(reads.get(), 1);
    let up = first
        .sample(
            &input,
            &scene,
            &layout,
            point,
            PointerEventKind::Up,
            Default::default(),
        )
        .unwrap();
    assert!(up.apply(&mut ui, &scene));
    assert_eq!(ui.get_active_touches(), 1);
    assert!(ui.get_pressed() && !ui.get_contains_press());
    assert_eq!(model.row_key(0), keys[1]);
    assert_eq!(model.index_of_key(keys[0]), None);
    assert!(second.cancel(Default::default()).apply(&mut ui, &scene));
    assert_eq!(ui.get_active_touches(), 0);
    assert_eq!(ui.get_last_finger_id(), 42);
    assert!(model.snapshot().is_empty());
    assert!(!ui.get_pressed());
}
