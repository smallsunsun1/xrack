use crate::*;

#[test]
fn hiding_the_column_with_a_standard_table_draft_cancels_that_edit() {
    use xrack_runtime::{RowSelection, SelectionTarget, TableSelectionAction};

    let mut ui = StandardTableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_edit_columns(true);
    ui.set_inventory(vec![InventoryRow {
        name: "Device".into(),
        units: 7,
        ..Default::default()
    }]);
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::Cell {
            row: 0,
            column: 1,
            operation: RowSelection::Replace
        }
    ));
    let viewport = Size::new(620.0, 380.0);
    let mut input = Interaction::default();
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let path = [0, 1];
    let cell = [0, 1, 0, 0, 1];
    let (scene, layout) = prepare(&ui, &input);
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, target);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("91"),
        EditSource::Keyboard,
        Instant::now()
    ));
    ui.set_show_quantity(false);
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(scene.at_path(&cell).is_none());
    assert!(input.editor.is_none());
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert_eq!(ui.model_inventory().row(0).unwrap().units, 7);
    ui.set_show_quantity(true);
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&cell).unwrap().text("text"), Some("7"));
}

#[test]
fn check_state_row_edits_keep_the_latest_other_fields() {
    let mut ui = CheckStateDemo::new();
    let model = ui.model_reviews();
    let path = [5, 0, 0, 1];
    let prepare = |ui: &CheckStateDemo| {
        prepare_scene(
            ui,
            ui.render_shared(),
            Size::new(452.0, 350.0),
            &mut FixedText,
            &Default::default(),
        )
        .0
    };
    let scene = prepare(&ui);
    assert_eq!(
        scene.at_path(&path).unwrap().check_state(),
        CheckState::PartiallyChecked
    );
    assert!(model.set_row(
        0,
        ReviewRow {
            title: "新标题".into(),
            state: CheckState::PartiallyChecked
        }
    ));
    assert!(ui.dispatch_at(&scene, &path, "clicked"));
    assert_eq!(
        model.row(0),
        Some(ReviewRow {
            title: "新标题".into(),
            state: CheckState::Checked
        })
    );

    let stale = prepare(&ui);
    assert!(model.set_row(
        0,
        ReviewRow {
            title: "新标题".into(),
            state: CheckState::Unchecked
        }
    ));
    assert!(!ui.dispatch_at(&stale, &path, "clicked"));
    assert_eq!(model.row(0).unwrap().state, CheckState::Unchecked);
}

#[test]
fn calendar_browses_without_committing_and_rejects_stale_day_presses() {
    let mut ui = CalendarDemo::new();
    let mut input = Interaction::default();
    let day = |month, day| Date::new(2024, month, day).unwrap();
    let prepare = |ui: &CalendarDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(440.0, 460.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().id, Some("calendar"));
    let right = input
        .focused_item_key(&scene, &layout, NavigationKey::Right)
        .unwrap();
    assert!(ui.control_at(&scene, &right.path, right.action));
    assert_eq!(ui.get_selected(), day(2, 29));
    assert_eq!(ui.get_picked_day(), 29);

    let (scene, layout) = prepare(&ui, &input);
    let browse = input
        .focused_item_key(&scene, &layout, NavigationKey::PageDown)
        .unwrap();
    assert!(ui.control_at(&scene, &browse.path, browse.action));
    assert_eq!(ui.get_month(), day(3, 1));
    assert_eq!(ui.get_selected(), day(2, 29));
    assert_eq!((ui.get_date_changes(), ui.get_month_changes()), (1, 1));
    let (scene, layout) = prepare(&ui, &input);
    let geometry = CalendarGeometry::new(scene.at_path(&[1]).unwrap(), layout.children[1].bounds);
    let target = geometry
        .action_bounds(CalendarAction::Select(day(3, 18)))
        .unwrap();
    let point = Point {
        x: target.x + target.width * 0.5,
        y: target.y + target.height * 0.5,
    };
    input.pointer_move(&scene, &layout, point);
    input.pointer_press();
    let click = input.control_part_release(&scene, &layout).unwrap();
    assert!(ui.control_at(&scene, &click.path, click.action));
    assert_eq!(ui.get_selected(), day(3, 18));

    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, point);
    input.pointer_press();
    ui.set_month(day(4, 1));
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.control_part_release(&scene, &layout).is_none());
    let outside = ControlAction::Calendar(CalendarAction::Select(day(4, 16)));
    assert!(!ui.control_at(&scene, &[1], outside));
    assert_eq!(ui.get_selected(), day(3, 18));

    ui.set_selected(day(2, 1));
    let (scene, _) = prepare(&ui, &input);
    let first_allowed = ControlAction::Calendar(CalendarAction::Select(day(2, 5)));
    assert!(ui.control_at(&scene, &[1], first_allowed));
    assert_eq!(ui.get_selected(), day(2, 5));
}

#[test]
fn date_picker_popup_browses_and_commits_against_live_bounds() {
    let mut ui = CalendarDemo::new();
    let mut input = Interaction::default();
    let day = |month, day| Date::new(2024, month, day).unwrap();
    let calendar = [3, 0];
    let prepare = |ui: &CalendarDemo| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(440.0, 460.0), &mut FixedText);
        (scene, layout)
    };
    let (scene, layout) = prepare(&ui);
    assert!(scene.at_path(&[3]).unwrap().children.is_empty());
    input.accessibility_focus(input.accessibility_target(&scene, &layout, &[2]).unwrap());
    assert!(ui.dispatch_at(&scene, &[2], "clicked"));
    let (first, layout) = prepare(&ui);
    input.reconcile(&first, &layout);
    assert!(input.is_focused(&calendar));
    let browse = input
        .focused_item_key(&first, &layout, NavigationKey::PageDown)
        .unwrap();
    assert!(ui.control_at(&first, &browse.path, browse.action));
    let (scene, layout) = prepare(&ui);
    let node = scene.at_path(&calendar).unwrap();
    assert_eq!(node.date("display-month"), Some(day(3, 1)));
    assert_eq!(node.date("date"), Some(day(2, 28)));
    assert_eq!(ui.get_month(), day(2, 1));
    let selection = CalendarAction::Select(day(3, 12));
    let rect = CalendarGeometry::new(node, layout.at_path(&calendar).unwrap().bounds)
        .action_bounds(selection)
        .unwrap();
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        },
    );
    input.pointer_press();
    let action = input.control_part_release(&scene, &layout).unwrap();
    assert_eq!(action.action, ControlAction::Calendar(selection));
    assert!(ui.control_at(&scene, &action.path, action.action));
    let (draft, layout) = prepare(&ui);
    assert_eq!(
        draft.at_path(&calendar).unwrap().date("date"),
        Some(day(3, 12))
    );
    assert_eq!(ui.get_selected(), day(2, 28));
    let escape = input.dialog_escape(&draft, &layout).unwrap();
    assert!(ui.control_at(&draft, &escape.path, escape.action));
    let (scene, layout) = prepare(&ui);
    input.reconcile(&scene, &layout);
    assert!(input.is_focused(&[2]));
    assert!(!ui.get_picker_open());
    assert_eq!(ui.get_cancels(), 1);
    assert_eq!(ui.get_selected(), day(2, 28));

    ui.set_selected(day(3, 8));
    ui.set_picker_open(true);
    let (scene, layout) = prepare(&ui);
    input.reconcile(&scene, &layout);
    assert_eq!(
        scene.at_path(&calendar).unwrap().date("date"),
        Some(day(3, 8))
    );
    let accept = input.dialog_accept(&scene, &layout).unwrap();
    assert!(!ui.control_at(&draft, &accept.path, accept.action));
    assert!(!ui.control_at(&first, &calendar, browse.action));
    assert!(ui.control_at(&scene, &calendar, ControlAction::Calendar(selection)));
    let (scene, _) = prepare(&ui);
    ui.set_latest(day(3, 5));
    assert!(!ui.control_at(
        &scene,
        &calendar,
        ControlAction::Calendar(CalendarAction::Select(day(3, 4)))
    ));
    assert!(ui.control_at(&scene, &accept.path, accept.action));
    assert_eq!(ui.get_selected(), day(3, 5));
    assert_eq!(ui.get_month(), day(3, 5));
    assert_eq!(ui.get_accepts(), 1);
    assert!(!ui.get_picker_open());
}

#[test]
fn custom_table_copies_project_values_but_do_not_override_text_editing() {
    let mut ui = TableDemo::new();
    ui.set_records(vec!["Edited record".into()]);
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let prepare = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(&scene, &path, ControlAction::Select(0)));
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    let (target, columns) = input.table_copy_target(&scene, &layout).unwrap();
    assert_eq!(
        ui.copy_table_at(&scene, &target, &columns).as_deref(),
        Some("Edited record\t#1")
    );
    ui.set_show_sequence(false);
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(
        ui.copy_table_at(&scene, &target, &columns).as_deref(),
        Some("Edited record\t")
    );
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.table_copy_target(&scene, &layout).is_none());
}

#[test]
fn table_tab_editing_continues_when_the_committed_record_leaves_the_filter() {
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(
        ["Server A", "Server B"]
            .into_iter()
            .map(|name| InventoryRow {
                name: name.into(),
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.set_filter_query("server".into());
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace,
        }
    ));
    let model = ui.model_inventory();
    let mut driver = UiDriver::new(ui, FixedText, Size::new(620.0, 380.0));
    driver.tab();
    assert!(driver.begin_table_edit());
    driver.fill_focused("Device A");
    driver.tab();
    assert_eq!(model.row(0).unwrap().name, "Device A");
    let target = driver.input().focused.as_ref().unwrap();
    assert_eq!(target.row_key, model.row_key(1));
    assert_eq!(target.path, [0, 1, 0, 0, 0]);
    assert!(driver.input().table_cell_editing(&target.path));
}

#[test]
fn table_history_toolbar_tracks_edits_conflicts_and_model_replacement() {
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_inventory(vec![InventoryRow {
        name: "Device".into(),
        units: 10,
        ..InventoryRow::default()
    }]);
    let mut driver = UiDriver::new(ui, FixedText, Size::new(620.0, 380.0));
    let model = driver.component().model_inventory();
    let buttons = |driver: &UiDriver<StandardTableDemo, FixedText>| {
        (
            driver.node("undo-edit").boolean("enabled", true),
            driver.node("redo-edit").boolean("enabled", true),
        )
    };
    assert_eq!(buttons(&driver), (false, false));
    let scene = driver.scene().clone();
    driver.update(|ui| assert!(ui.commit_table_cell(&scene, &[0, 1, 0, 0, 1], "10", "11".into())));
    assert_eq!(buttons(&driver), (true, false));
    driver.click("undo-edit");
    assert_eq!(model.row(0).unwrap().units, 10);
    assert_eq!(buttons(&driver), (false, true));
    driver.click("redo-edit");
    assert_eq!(model.row(0).unwrap().units, 11);
    assert_eq!(buttons(&driver), (true, false));

    driver.update(|_| {
        let mut row = model.row(0).unwrap();
        row.units = 25;
        assert!(model.set_row(0, row));
    });
    assert_eq!(buttons(&driver), (true, false));
    driver.click("undo-edit");
    assert_eq!(model.row(0).unwrap().units, 25);
    assert_eq!(buttons(&driver), (false, false));

    let scene = driver.scene().clone();
    driver.update(|ui| assert!(ui.commit_table_cell(&scene, &[0, 1, 0, 0, 1], "25", "30".into())));
    assert_eq!(buttons(&driver), (true, false));
    driver.update(|ui| ui.set_inventory(vec![InventoryRow::default()]));
    assert_eq!(buttons(&driver), (false, false));
}

#[test]
fn frozen_cells_keep_their_hit_targets_and_edit_the_original_field() {
    let mut ui = RecordTableDemo::new();
    ui.set_pinned(1);
    let viewport = Size::new(760.0, 330.0);
    let path = [0, 1];
    let prepare = |ui: &RecordTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::ResizeColumn {
            column: 0,
            width: 320
        }
    ));
    let (_, layout) = prepare(&ui, &input);
    assert!(input.accessibility_scroll_to(&layout, &path, Orientation::Horizontal, 70.0));
    let (scene, layout) = prepare(&ui, &input);
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let seam = geometry.frozen_boundary().unwrap();
    let cell_path = [0, 1, 0, 0, 0];
    let body = Point {
        x: seam - 20.0,
        y: geometry.body.y + 12.0,
    };
    assert!(geometry.columns[1].x < body.x);
    assert_eq!(layout.at_path(&[0, 1, 0, 0, 1]).unwrap().clip.x, seam);
    input.pointer_move(&scene, &layout, body);
    assert_eq!(input.hovered.as_ref().unwrap().path, cell_path);
    let model = ui.model_records();
    let old = model.row(0).unwrap();
    assert!(ui.commit_table_cell(&scene, &cell_path, &old.name, "Frozen name".into()));
    let edited = model.row(0).unwrap();
    assert_eq!(edited.name, "Frozen name");
    assert_eq!(edited.owner, old.owner);

    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: body.x,
            y: geometry.header.y + 12.0,
        },
    );
    input.pointer_press_in_scene(&scene, &layout);
    let sort = input
        .table_header_release(&scene, RowSelection::Replace, false)
        .unwrap();
    assert_eq!(sort.action, ControlAction::SortColumn(0));
    ui.invoke_move_visible_column(0, 1);
    let (_, layout) = prepare(&ui, &input);
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert!(geometry.is_frozen(1) && !geometry.is_frozen(0));
    assert_eq!(geometry.columns[1].x, geometry.body.x);
}

#[test]
fn moved_table_cells_still_edit_their_declared_record_fields() {
    let mut ui = RecordTableDemo::new();
    let viewport = Size::new(760.0, 330.0);
    let path = [0, 1];
    ui.invoke_move_visible_column(0, 4);
    let (scene, layout) = prepare_scene(
        &ui,
        ui.render_shared(),
        viewport,
        &mut FixedText,
        &Default::default(),
    );
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert_eq!(geometry.visual_index(0), Some(4));
    assert_eq!(
        layout.at_path(&[0, 1, 0, 0, 0]).unwrap().bounds.x,
        geometry.columns[0].x
    );
    let model = ui.model_records();
    let original = model.row(0).unwrap();
    assert!(ui.commit_table_cell(&scene, &[0, 1, 0, 0, 0], &original.name, "New name".into()));
    let edited = model.row(0).unwrap();
    assert_eq!(edited.name, "New name");
    assert_eq!(edited.owner, original.owner);
}

#[test]
fn automatic_table_sort_preserves_source_order_and_selection_across_live_edits() {
    let mut view = TableSortViewsDemo::new();
    view.set_left_current(0);
    view.invoke_initialize();
    assert_eq!(view.get_left_current(), 3);
    let mut ui = UiDriver::new(view, FixedText, Size::new(680.0, 370.0));
    let model = ui.component().model_inventory();
    let source_keys = (0..4)
        .map(|index| model.row_key(index).unwrap())
        .collect::<Vec<_>>();
    let visual_keys = |node: &xrack_runtime::Node| {
        node.children
            .iter()
            .map(|row| row.row_key.unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        visual_keys(ui.node("quantity-table")),
        [
            source_keys[2],
            source_keys[1],
            source_keys[3],
            source_keys[0]
        ]
    );
    assert_eq!(
        visual_keys(ui.node("name-table")),
        [
            source_keys[1],
            source_keys[2],
            source_keys[3],
            source_keys[0]
        ]
    );
    assert!(!ui.node("quantity-table").boolean("movable-rows", false));

    let snapshot = ui.scene().clone();
    let path = [0, 1, 0, 1];
    ui.update(|view| {
        assert!(view.control_at(&snapshot, &path, ControlAction::Select(1)));
    });
    let stamp = ui.node("name-table").model_stamp();
    ui.update(|view| {
        let model = view.model_inventory();
        let mut alpha = model.row(1).unwrap();
        alpha.units = 40;
        assert!(model.set_row(1, alpha));
    });
    assert_eq!(
        visual_keys(ui.node("quantity-table")),
        [
            source_keys[2],
            source_keys[3],
            source_keys[0],
            source_keys[1]
        ]
    );
    assert_eq!(ui.node("name-table").model_stamp(), stamp);
    assert_eq!(model.row(1).unwrap().name, "Alpha");
    assert!(
        ui.node("quantity-table")
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .keys()
            .contains(&source_keys[1])
    );
    ui.update(|view| {
        assert!(!view.control_at(&snapshot, &path, ControlAction::SortColumn(1)));
        view.set_left_current(3);
    });
    ui.click("clear-quantity-sort");
    assert_eq!(visual_keys(ui.node("quantity-table")), source_keys);
    assert_eq!(ui.component().get_left_current(), 1);
    assert!(ui.node("quantity-table").boolean("movable-rows", false));
    assert!(
        ui.node("quantity-table")
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .keys()
            .contains(&source_keys[1])
    );
}

#[test]
fn table_cell_edit_tracks_row_identity_and_rejects_conflicting_commits() {
    let mut ui = TableDemo::new();
    ui.set_records(vec!["zulu".into(), "beta".into(), "alpha".into()]);
    let model = ui.model_records();
    let edited_key = model.row_key(0);
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = render(&ui, &input);
    let now = Instant::now();
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    let point = Point {
        x: table.body.x + 12.0,
        y: table.body.y + 10.0,
    };
    let click = |input: &mut Interaction, when| {
        input.pointer_move(&scene, &layout, point);
        input.pointer_press();
        let target = input.pointer_release_target().unwrap();
        let editing = input.table_cell_click(&scene, &layout, Some(&target), when);
        let action = input.select_group_option(&scene, &layout, &target).unwrap();
        assert_eq!(action.action, ControlAction::Select(0));
        editing
    };
    assert!(!click(&mut input, now));
    assert!(click(&mut input, now + Duration::from_millis(120)));
    let cell_path = input.focused.as_ref().unwrap().path.clone();
    assert!(input.table_cell_editing(&cell_path));
    assert_eq!(input.focused.as_ref().unwrap().row_key, edited_key);
    let cell = scene.at_path(&cell_path).unwrap();
    assert_eq!(input.editor.as_ref().unwrap().selection("zulu"), 0..4);
    // The preedit can be empty between composition start and its first mark.
    assert!(input.begin_text_composition(&scene, 51));
    assert!(input.key_route(&scene, &layout).is_none());
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert!(input.table_cell_editing(&cell_path));
    assert!(input.cancel_text_composition(Some(51)));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("改名"),
        EditSource::Atomic,
        now
    ));
    assert_eq!(input.editor_value(cell), "改名");
    // Replacing a column editor cannot reinterpret a draft in a different type.
    let mut changed = scene.as_ref().clone();
    let mut replaced = &mut changed;
    for &index in &cell_path {
        replaced = replaced.child_at_mut(index).unwrap();
    }
    replaced.cell_view_mut().editor = Some(xrack_runtime::TableCellEditor::Int);
    let mut stale = input.clone();
    assert!(!stale.commit_table_edit(&mut ui, &changed));
    assert!(!stale.table_cell_editing(&cell_path));
    assert_eq!(model.row(0).as_deref(), Some("zulu"));
    assert!(input.replay_text_edit(&mut ui, &scene, false));
    assert_eq!(input.editor_value(cell), "zulu");
    assert!(input.replay_text_edit(&mut ui, &scene, true));
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("预".into(), Some((0, 3)));
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert!(input.table_cell_editing(&cell_path));
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit(String::new(), None);

    assert!(model.sort_by(String::cmp));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let moved = input.focused.as_ref().unwrap();
    assert_ne!(moved.path, cell_path);
    assert_eq!(moved.row_key, edited_key);
    assert!(input.table_cell_editing(&moved.path));
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.snapshot(), ["alpha", "beta", "改名"]);

    let (scene, layout) = render(&ui, &input);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("放弃"),
        EditSource::Keyboard,
        now
    ));
    assert!(input.cancel_table_edit());
    assert_eq!(model.row(2).as_deref(), Some("改名"));
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("冲突"),
        EditSource::Keyboard,
        now
    ));
    assert!(model.set_row(2, "外部更新".into()));
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.row(2).as_deref(), Some("外部更新"));

    let (scene, layout) = render(&ui, &input);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("旧快照"),
        EditSource::Keyboard,
        now
    ));
    assert!(model.insert(0, "new".into()));
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.snapshot(), ["new", "alpha", "beta", "外部更新"]);

    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.begin_table_edit(&scene, &layout));
    assert_eq!(model.remove(3).as_deref(), Some("外部更新"));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, path);
    assert!(!input.cancel_table_edit());
}

#[test]
fn table_edit_triggers_distinguish_first_click_selected_click_and_typing() {
    let mut ui = RecordTableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_selected_click_edit(true);
    ui.set_double_click_edit(false);
    ui.set_key_edit(false);
    let mut input = Interaction::default();
    let render = |ui: &RecordTableDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(760.0, 330.0),
            &mut FixedText,
            input,
        )
    };
    let click = |ui: &mut RecordTableDemo, input: &mut Interaction, path: &[usize]| {
        let (scene, layout) = render(ui, input);
        input.reconcile(&scene, &layout);
        let cell = layout.at_path(path).unwrap().bounds;
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: cell.x + 20.0,
                y: cell.y + 12.0,
            },
        );
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert_eq!(target.path, path);
        let started = input.table_cell_click(&scene, &layout, Some(&target), Instant::now());
        let select = input
            .select_group_option_with_selection(&scene, &layout, &target, RowSelection::Replace)
            .unwrap();
        ui.control_at(&scene, &select.path, select.action);
        started
    };
    let name = [0, 1, 0, 0, 0];
    let owner = [0, 1, 0, 0, 1];
    assert!(!click(&mut ui, &mut input, &name));
    assert!(click(&mut ui, &mut input, &name));
    assert!(input.cancel_table_edit());
    // Selecting one cell does not make a different cell in the same row editable by tapping.
    assert!(!click(&mut ui, &mut input, &owner));
    let (scene, layout) = render(&ui, &input);
    assert!(!input.begin_table_edit(&scene, &layout));
    assert!(!input.begin_table_typing(&scene, &layout));
    ui.set_typing_edit(true);
    let (scene, layout) = render(&ui, &input);
    assert!(input.begin_table_typing(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("研发组"),
        EditSource::Keyboard,
        Instant::now()
    ));
    assert_eq!(input.editor_value(scene.at_path(&owner).unwrap()), "研发组");
    assert_eq!(ui.model_records().row(0).unwrap().owner, "Network team");
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(ui.model_records().row(0).unwrap().owner, "研发组");

    ui.set_click_edit(true);
    ui.set_lock_owner(true);
    assert!(!click(&mut ui, &mut input, &owner));
    assert!(click(&mut ui, &mut input, &[0, 1, 1, 0, 0]));
}

#[test]
fn table_edit_request_targets_a_virtual_row_after_positioning() {
    use xrack_runtime::{FocusRequests, ScrollRequests};
    let mut ui = RecordTableDemo::new();
    ui.set_records(
        (0..200)
            .map(|row| StockRow {
                name: format!("Device {row}"),
                owner: format!("Owner {row}"),
                ..StockRow::default()
            })
            .collect(),
    );
    ui.set_key_edit(false);
    ui.set_double_click_edit(false);
    let model = ui.model_records();
    let mut input = Interaction::default();
    let focus = FocusRequests::default();
    let scroll = ScrollRequests::default();
    let _focus_context = focus.enter();
    let _scroll_context = scroll.enter();
    let flush = |ui: &RecordTableDemo, input: &mut Interaction| {
        let prepare = |input: &Interaction| {
            prepare_scene_with_input(
                ui,
                ui.render_shared(),
                Size::new(760.0, 330.0),
                &mut FixedText,
                input,
            )
        };
        let (mut scene, mut layout) = prepare(input);
        if input.apply_scroll_requests(&scene, &layout, scroll.drain()) {
            (scene, layout) = prepare(input);
        }
        input.reconcile(&scene, &layout);
        input.apply_focus_requests(&scene, &layout, focus.drain());
        scene
    };

    ui.invoke_start_edit(199, 1);
    flush(&ui, &mut input);
    assert!(input.focused.is_none());
    ui.invoke_move_visible_column(1, 0);
    ui.invoke_reveal_and_edit(199, 1);
    let scene = flush(&ui, &mut input);
    let target = input.focused.clone().unwrap();
    assert_eq!(target.row_key, model.row_key(199));
    assert_eq!(target.path.last(), Some(&1));
    assert!(input.table_cell_editing(&target.path));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("draft"),
        EditSource::Atomic,
        Instant::now()
    ));
    ui.invoke_start_edit(-1, 0);
    ui.invoke_start_edit(199, 2);
    let scene = flush(&ui, &mut input);
    assert_eq!(input.focused.as_ref(), Some(&target));
    assert_eq!(
        input.editor_value(scene.at_path(&target.path).unwrap()),
        "draft"
    );
    ui.invoke_cancel_edit();
    flush(&ui, &mut input);
    assert!(!input.table_cell_editing(&target.path));
    assert_eq!(model.row(199).unwrap().owner, "Owner 199");

    ui.set_lock_owner(true);
    ui.invoke_start_edit(199, 1);
    flush(&ui, &mut input);
    assert!(!input.table_cell_editing(&target.path));
}

#[test]
fn table_tab_editing_skips_unwritable_rows_and_scrolls_both_directions() {
    let mut ui = RecordTableDemo::new();
    ui.set_editing_tools(true);
    ui.set_lock_owner(true);
    ui.set_lock_inactive_names(true);
    ui.set_target(SelectionTarget::Cells);
    ui.set_records(
        (0..40)
            .map(|index| StockRow {
                name: format!("Device {index}"),
                available: index == 0 || index == 20,
                ..StockRow::default()
            })
            .collect(),
    );
    assert!(ui.select_table(
        "stock",
        TableSelectionAction::Cell {
            row: 0,
            column: 0,
            operation: RowSelection::Replace,
        }
    ));
    let model = ui.model_records();
    let mut driver = UiDriver::new(ui, FixedText, Size::new(760.0, 330.0));
    driver.tab();
    assert!(driver.begin_table_edit());
    driver.fill_focused("Renamed");
    driver.tab();
    assert_eq!(model.row(0).unwrap().name, "Renamed");
    let target = driver.input().focused.as_ref().unwrap();
    assert!(driver.input().table_cell_editing(&target.path));
    assert_eq!(target.row_key, model.row_key(20));
    assert_eq!(target.path.last(), Some(&0));
    assert!(driver.node("stock").list_view().metrics.unwrap().first_row > 0);
    assert!(driver.node("stock").children.len() < 20);

    driver.tab_with_direction(true);
    let target = driver.input().focused.as_ref().unwrap();
    assert!(driver.input().table_cell_editing(&target.path));
    assert_eq!(target.row_key, model.row_key(0));
    assert_eq!(
        driver.node("stock").list_view().metrics.unwrap().first_row,
        0
    );
    assert_eq!(model.row(20).unwrap().name, "Device 20");
    driver.tab_with_direction(true);
    assert!(driver.input().editor.is_none());
}

#[test]
fn standard_table_tab_editing_keeps_invalid_drafts_and_follows_sorted_identity() {
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_auto_sort_fields(true);
    ui.set_lock_refresh_time(true);
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(
        (0..80)
            .map(|index| InventoryRow {
                name: format!("Device {index}"),
                units: index + 10,
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.invoke_sort_rows(1, false);
    ui.invoke_move_visible_column(0, 3);
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::Cell {
            row: 0,
            column: 1,
            operation: RowSelection::Replace,
        }
    ));
    let model = ui.model_inventory();
    let key = model.row_key(0);
    let mut driver = UiDriver::new(ui, FixedText, Size::new(620.0, 380.0));
    driver.tab();
    assert!(driver.begin_table_edit());
    driver.fill_focused("invalid");
    let original = driver.input().focused.clone().unwrap();
    assert!(
        driver
            .input()
            .table_validation_popup(driver.scene(), driver.layout())
            .is_none()
    );
    driver.tab();
    assert_eq!(driver.input().focused.as_ref(), Some(&original));
    let popup = driver
        .input()
        .table_validation_popup(driver.scene(), driver.layout())
        .unwrap();
    assert_eq!(popup.node.text("text"), Some("Enter a whole number."));
    assert!(driver.input().table_cell_editing(&original.path));
    assert_eq!(model.row(0).unwrap().units, 10);

    driver.fill_focused("500");
    assert!(
        driver
            .input()
            .table_validation_popup(driver.scene(), driver.layout())
            .is_none()
    );
    driver.tab();
    assert_eq!(model.row(0).unwrap().units, 500);
    let target = driver.input().focused.as_ref().unwrap();
    assert_eq!(target.row_key, key);
    assert_eq!(target.path.last(), Some(&2));
    assert!(driver.input().table_cell_editing(&target.path));
    assert!(
        driver
            .node("inventory-table")
            .list_view()
            .metrics
            .unwrap()
            .first_row
            > 60
    );

    driver.tab();
    let target = driver.input().focused.as_ref().unwrap();
    assert_eq!(target.row_key, key);
    assert_eq!(target.path.last(), Some(&0));
    assert!(driver.input().table_cell_editing(&target.path));
    driver.tab_with_direction(true);
    let target = driver.input().focused.as_ref().unwrap();
    assert_eq!(target.row_key, key);
    assert_eq!(target.path.last(), Some(&2));
    assert!(driver.input().table_cell_editing(&target.path));
}

#[test]
fn editable_standard_columns_validate_drafts_and_write_the_sorted_source_record() {
    use xrack_runtime::{FocusRequests, ScrollRequests, editable_table_cell};
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_auto_sort_fields(true);
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(
        (0..200)
            .map(|row| InventoryRow {
                name: format!("Device {row}"),
                units: 200 - row,
                ..InventoryRow::default()
            })
            .collect(),
    );
    let model = ui.model_inventory();
    let key = model.row_key(0).unwrap();
    ui.invoke_sort_rows(1, false);
    ui.invoke_move_visible_column(1, 0);
    let mut input = Interaction::default();
    let focus = FocusRequests::default();
    let scroll = ScrollRequests::default();
    let _focus_context = focus.enter();
    let _scroll_context = scroll.enter();
    let render = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(620.0, 380.0),
            &mut FixedText,
            input,
        )
    };
    let flush = |ui: &StandardTableDemo, input: &mut Interaction| {
        let (mut scene, mut layout) = render(ui, input);
        if input.apply_scroll_requests(&scene, &layout, scroll.drain()) {
            (scene, layout) = render(ui, input);
        }
        input.reconcile(&scene, &layout);
        input.apply_focus_requests(&scene, &layout, focus.drain());
        scene
    };
    ui.invoke_edit_inventory_cell(199, 1);
    let scene = flush(&ui, &mut input);
    let target = input.focused.clone().unwrap();
    assert_eq!(target.row_key, Some(key));
    assert_eq!(target.path.last(), Some(&1));
    let cell = scene.at_path(&target.path).unwrap();
    assert_eq!(cell.text("text"), Some("200"));
    assert!(editable_table_cell(cell));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("not an integer"),
        EditSource::Atomic,
        Instant::now()
    ));
    assert!(input.table_cell_edit_invalid(cell, &target.path));
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert!(input.table_cell_editing(&target.path));
    assert_eq!(model.row(0).unwrap().units, 200);

    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::ReplaceAll("17"),
        EditSource::Atomic,
        Instant::now()
    ));
    let mut updated = model.row(0).unwrap();
    updated.name = "External name".into();
    assert!(model.set_row(0, updated));
    let scene = flush(&ui, &mut input);
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.row(0).unwrap().name, "External name");
    assert_eq!(model.row(0).unwrap().units, 17);
    assert_eq!(model.row_key(0), Some(key));

    // The same record is now at the first occurrence of quantity 17 in the sorted view.
    ui.invoke_edit_inventory_cell(16, 1);
    let scene = flush(&ui, &mut input);
    let target = input.focused.clone().unwrap();
    assert_eq!(target.row_key, Some(key));
    assert!(input.table_cell_editing(&target.path));
    let mut changed = model.row(0).unwrap();
    changed.units = 18;
    assert!(model.set_row(0, changed));
    assert!(!ui.commit_table_cell(&scene, &target.path, "17", "19".into()));
    assert_eq!(model.row(0).unwrap().units, 18);

    ui.invoke_edit_inventory_cell(17, 1);
    let scene = flush(&ui, &mut input);
    let target = input.focused.clone().unwrap();
    assert_eq!(target.row_key, Some(key));
    ui.set_edit_columns(false);
    assert!(!ui.commit_table_cell(&scene, &target.path, "18", "21".into()));
    assert_eq!(model.row(0).unwrap().units, 18);
    let scene = flush(&ui, &mut input);
    assert!(!input.table_cell_editing(&target.path));
    assert!(
        scene
            .find("inventory-table")
            .unwrap()
            .children
            .iter()
            .flat_map(|row| row.children[0].children.iter())
            .all(|cell| !editable_table_cell(cell))
    );
}

#[test]
fn record_cell_edit_preserves_other_fields_and_detects_field_conflicts() {
    let mut ui = RecordTableDemo::new();
    let model = ui.model_records();
    let key = model.row_key(0).unwrap();
    let viewport = Size::new(650.0, 330.0);
    let render = |ui: &RecordTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let name = [0, 1, 0, 0, 0];
    let owner = [0, 1, 0, 0, 1];
    let units = [0, 1, 0, 0, 2];
    let click = |input: &mut Interaction,
                 scene: &xrack_runtime::Node,
                 layout: &xrack_layout::LayoutNode,
                 path: &[usize]| {
        let cell = layout.at_path(path).unwrap().bounds;
        input.pointer_move(
            scene,
            layout,
            Point {
                x: cell.x + 12.0,
                y: cell.y + 10.0,
            },
        );
        input.pointer_press();
        assert_eq!(input.pointer_release_target().unwrap().path, path);
    };
    let (scene, layout) = render(&ui, &input);
    assert_eq!(scene.at_path(&units).unwrap().int("value"), Some(12));
    click(&mut input, &scene, &layout, &name);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("核心交换机"),
        EditSource::Atomic,
        Instant::now()
    ));
    assert!(model.set_row(
        0,
        StockRow {
            units: 17,
            ..model.row(0).unwrap()
        }
    ));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.table_cell_editing(&name));
    assert_eq!(scene.at_path(&units).unwrap().int("value"), Some(17));
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.row_key(0), Some(key));
    assert_eq!(
        model.row(0).unwrap(),
        StockRow {
            name: "核心交换机".into(),
            owner: "Network team".into(),
            units: 17,
            available: true,
            load: 0.25,
        }
    );

    let (scene, layout) = render(&ui, &input);
    click(&mut input, &scene, &layout, &owner);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("数据中心"),
        EditSource::Atomic,
        Instant::now()
    ));
    assert!(model.set_row(
        0,
        StockRow {
            owner: "平台组".into(),
            ..model.row(0).unwrap()
        }
    ));
    assert!(!input.commit_table_edit(&mut ui, &scene));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("基础设施组"),
        EditSource::Atomic,
        Instant::now()
    ));
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(
        model.row(0).unwrap(),
        StockRow {
            name: "核心交换机".into(),
            owner: "基础设施组".into(),
            units: 17,
            available: true,
            load: 0.25,
        }
    );

    let (scene, layout) = render(&ui, &input);
    click(&mut input, &scene, &layout, &units);
    assert!(!input.begin_table_edit(&scene, &layout));
    assert!(!ui.commit_table_cell(&scene, &units, "17", "99".into()));
}

#[test]
fn table_edit_starts_on_the_keyboard_selected_row_and_cancels_offscreen() {
    let mut ui = TableDemo::new();
    ui.set_records((0..100).map(|index| format!("Row {index}")).collect());
    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = render(&ui, &input);
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().id, Some("records-table"));
    let select = input.list_key(&scene, &layout, NavigationKey::End).unwrap();
    assert!(ui.control_at(&scene, &select.path, select.action));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.begin_table_edit(&scene, &layout));
    assert_eq!(
        input.focused.as_ref().unwrap().row_key,
        ui.model_records().row_key(99)
    );
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("draft"),
        EditSource::Keyboard,
        Instant::now()
    ));
    let cell = layout
        .at_path(&input.focused.as_ref().unwrap().path)
        .unwrap();
    let visible = cell.bounds.intersect(cell.clip);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: visible.x + 5.0,
            y: visible.y + 5.0,
        },
    );
    assert!(input.scroll_y(&layout, -10_000.0));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(input.focused.as_ref().unwrap().id, Some("records-table"));
    assert!(!input.cancel_table_edit());
    assert_eq!(ui.model_records().row(99).as_deref(), Some("Row 99"));
}

#[test]
fn deep_standard_table_retains_only_pinned_and_visible_rows_and_routes_edits() {
    use xrack_runtime::{Length, ScrollAlignment};
    let mut ui = StandardTableDemo::new();
    ui.set_edit_columns(true);
    ui.set_pinned(1);
    ui.set_pinned_rows(2);
    ui.set_resize_rows(true);
    ui.set_row_header_size(Length(54.));
    ui.set_inventory(
        (0..50_000)
            .map(|index| InventoryRow {
                name: format!("Row {index}"),
                units: index,
                ..Default::default()
            })
            .collect(),
    );
    let model = ui.model_inventory();
    ui.invoke_set_height(0, Length(48.));
    let mut driver = UiDriver::new(ui, FixedText, Size::new(620., 380.));
    let table = driver.path("inventory-table");
    let pinned_rect = driver.layout_at(&table).unwrap().children[1].bounds;
    driver.update(|app| app.invoke_center_row(40_000));
    let grid = driver.node("inventory-table");
    assert_eq!(grid.list_view().frozen_row_count, 2);
    assert!(
        grid.children.len() < 20,
        "a jump must not build the intermediate delegates"
    );
    assert_eq!(grid.children[0].row_key, model.row_key(0));
    assert_eq!(grid.children[1].row_key, model.row_key(1));
    let slot = grid.slot_for_row(40_000).unwrap();
    assert_eq!(grid.children[slot].row_key, model.row_key(40_000));
    assert_eq!(grid.row_for_slot(slot), Some(40_000));
    assert!(grid.slot_for_row(999).is_none());
    assert_eq!(
        driver.layout_at(&table).unwrap().children[1].bounds,
        pinned_rect
    );
    let scroll = driver.component().get_table_y();
    assert!(scroll.0 < -1_000_000., "content-y was {scroll:?}");
    driver.update(|ui| ui.invoke_position_row(0, ScrollAlignment::Beginning));
    assert_eq!(driver.component().get_table_y(), scroll);
    for (index, name) in [(0, "Pinned"), (40_000, "Deep")] {
        driver.update(|app| app.invoke_edit_inventory_cell(index, 0));
        driver.fill_focused(name);
        assert_eq!(
            driver.finish_table_edit(),
            xrack_testing::TableEditCommit::Changed
        );
        assert_eq!(model.row(index as usize).unwrap().name, name);
    }
    assert_eq!(model.row(39_999).unwrap().name, "Row 39999");
    driver.update(|ui| ui.set_pinned_rows(i64::MAX));
    let grid = driver.node("inventory-table");
    assert!(grid.list_view().frozen_row_count > 0 && grid.list_view().frozen_row_count < 20);
    assert!(grid.children.len() < 20);
}
