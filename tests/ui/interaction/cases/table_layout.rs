use crate::*;

#[test]
fn nested_tables_and_trees_keep_scroll_and_expansion_when_outer_rows_move() {
    use list_ui::{NestedDataDemo, WorkspaceRecord};
    use xrack_runtime::Orientation;

    let mut ui = NestedDataDemo::new();
    ui.set_records(
        (1..=40)
            .map(|key| WorkspaceRecord {
                key,
                parent: if (2..=14).contains(&key) { 1 } else { -1 },
                title: format!("Record {key}"),
                quantity: key,
                note: String::new(),
            })
            .collect(),
    );
    let mut input = Interaction::default();
    let first_table = [1, 0, 0, 1];
    let second_table = [1, 1, 0, 1];
    let first_tree = [1, 0, 0, 2];
    let second_tree = [1, 1, 0, 2];
    let viewport = Size::new(720.0, 364.0);
    let prepare = |ui: &NestedDataDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    let mut first_row = first_tree.to_vec();
    first_row.push(0);
    let row = scene.at_path(&first_row).unwrap();
    let item = layout.at_path(&first_row).unwrap();
    let indicator = TreeRowGeometry::new(row, item.bounds).unwrap().indicator;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: indicator.x + indicator.width * 0.5,
            y: indicator.y + indicator.height * 0.5,
        },
    );
    let target = input.hovered.as_ref().unwrap();
    let expand = input.tree_pointer_action(&scene, &layout, target).unwrap();
    assert_eq!(expand.path, first_tree);
    assert!(ui.control_at(&scene, &expand.path, expand.action));
    let (scene, layout) = prepare(&ui, &input);
    assert!(
        scene
            .at_path(&first_tree)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .is_expanded(1)
    );
    assert!(
        !scene
            .at_path(&second_tree)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .is_expanded(1)
    );
    assert!(input.accessibility_scroll_to(&layout, &first_table, Orientation::Horizontal, 80.0));
    assert!(input.accessibility_scroll_to(&layout, &first_table, Orientation::Vertical, 48.0));
    assert!(input.accessibility_scroll_to(&layout, &first_tree, Orientation::Vertical, 72.0));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    ui.model_groups().insert(0, "New".into());
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let offset = |path: &[usize], axis| {
        layout
            .at_path(path)
            .unwrap()
            .scroll_on(axis)
            .unwrap()
            .offset
    };
    assert_eq!(offset(&first_table, Orientation::Horizontal), 0.0);
    assert_eq!(offset(&first_table, Orientation::Vertical), 0.0);
    assert_eq!(offset(&second_table, Orientation::Horizontal), 80.0);
    assert_eq!(offset(&second_table, Orientation::Vertical), 48.0);
    assert_eq!(offset(&second_tree, Orientation::Vertical), 72.0);
    assert!(
        scene
            .at_path(&second_tree)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .is_expanded(1)
    );
    ui.set_branch(1);
    let (scene, layout) = prepare(&ui, &input);
    let tree = scene.at_path(&second_tree).unwrap();
    assert_eq!(tree.list_view().metrics.unwrap().row_count, 13);
    let scroll = layout.at_path(&second_tree).unwrap().scroll.unwrap();
    assert!(scroll.max_offset > 0.0);
    assert_eq!(scroll.offset, 0.0);
}

#[test]
fn grid_anchors_preserve_the_visible_record_when_the_column_count_changes() {
    let mut ui = GridDemo::new();
    ui.set_preserve_viewport(true);
    ui.set_records(
        (0..100)
            .map(|rank| DirectoryItem {
                label: rank.to_string(),
                rank,
            })
            .collect(),
    );
    let mut input = Interaction::default();
    let path = [0, 1];
    let wide = Size::new(620.0, 420.0);
    let narrow = Size::new(340.0, 420.0);
    let prepare = |input: &Interaction, viewport| {
        prepare_scene_with_input(&ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&input, wide);
    input.reconcile(&scene, &layout);
    assert!(input.accessibility_scroll_to(&layout, &path, Orientation::Vertical, 281.0));
    let (scene, layout) = prepare(&input, wide);
    input.reconcile(&scene, &layout);
    let first = scene.at_path(&path).unwrap().children[0].row_key;
    let (scene, layout) = prepare(&input, narrow);
    assert_eq!(scene.at_path(&path).unwrap().children[0].row_key, first);
    assert_eq!(layout.at_path(&path).unwrap().scroll.unwrap().offset, 557.0);
}

#[test]
fn focus_observers_publish_both_sides_before_callbacks_and_keep_within_stable() {
    use xrack_layout::FocusObservers;
    use xrack_runtime::{FocusEvent, FocusReason, Node};

    let mut ui = FocusScopesDemo::new();
    let mut input = Interaction::default();
    let mut observers = FocusObservers::default();
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, Size::new(492.0, 272.0), &mut FixedText);
    let locate = |scene: &Node, pane: &str, field: &str| {
        let index = scene
            .children
            .iter()
            .position(|node| node.element_id() == Some(pane))
            .unwrap();
        let child = scene.children[index]
            .children
            .iter()
            .position(|node| node.element_id() == Some(field))
            .unwrap();
        [index, child]
    };
    assert!(observers.sync(&input, &scene, &layout, true).is_empty());
    input.focus_next(&scene, &layout, false);
    let events = observers.sync(&input, &scene, &layout, true);
    assert!(ui.get_left_active());
    assert_eq!(ui.get_left_visits(), 0);
    for event in events {
        event.apply(&mut ui, &scene);
    }
    assert_eq!(ui.get_left_visits(), 1);
    let updated = ui.render_shared();
    assert_eq!(
        updated.find("left").unwrap().color("background"),
        Some(Color(0x355372ff))
    );
    let query = locate(&scene, "left", "query");
    assert_eq!(
        updated.at_path(&query).unwrap().color("background"),
        Some(Color(0x203a52ff))
    );

    let notes = locate(&scene, "left", "notes");
    let target = input.accessibility_target(&scene, &layout, &notes).unwrap();
    input.focus_target(&scene, &layout, target);
    let events = observers.sync(&input, &scene, &layout, true);
    assert_eq!(
        events.iter().map(|event| event.event).collect::<Vec<_>>(),
        [
            FocusEvent::Lost(FocusReason::Accessibility),
            FocusEvent::Within {
                focused: false,
                reason: FocusReason::Accessibility
            },
            FocusEvent::Within {
                focused: true,
                reason: FocusReason::Accessibility
            },
            FocusEvent::Gained(FocusReason::Accessibility),
        ]
    );
    for event in events {
        event.apply(&mut ui, &scene);
    }
    assert!(ui.get_left_active());
    assert_eq!(ui.get_left_visits(), 1);
    let updated = ui.render_shared();
    assert_eq!(
        updated.at_path(&notes).unwrap().color("background"),
        Some(Color(0x203a52ff))
    );
    assert_eq!(
        updated.at_path(&query).unwrap().color("background"),
        Some(Color(0x19293cff))
    );

    let right = locate(&scene, "right", "query");
    let target = input.accessibility_target(&scene, &layout, &right).unwrap();
    input.focus_target(&scene, &layout, target);
    let events = observers.sync(&input, &scene, &layout, true);
    assert!(!ui.get_left_active());
    assert!(ui.get_right_active());
    for event in events {
        event.apply(&mut ui, &scene);
    }
    assert_eq!(ui.get_right_focus_reason(), FocusReason::Accessibility);
    assert_eq!(ui.get_right_visits(), 1);

    for event in observers.sync(&input, &scene, &layout, false) {
        event.apply(&mut ui, &scene);
    }
    assert!(!ui.get_right_active());
    assert_eq!(ui.get_right_focus_reason(), FocusReason::WindowActivation);
    assert_eq!(input.focused.as_ref().unwrap().path, right);
    for event in observers.sync(&input, &scene, &layout, true) {
        event.apply(&mut ui, &scene);
    }
    assert!(ui.get_right_active());
    assert_eq!(ui.get_right_visits(), 2);
}

#[test]
fn application_window_reads_menu_header_content_and_footer_in_visual_order() {
    use navigation_ui::ApplicationWindowDemo;
    let mut ui = UiDriver::new(
        ApplicationWindowDemo::new(),
        FixedText,
        Size::new(500.0, 340.0),
    );
    for target in ["file", "head-action", "body-action", "foot-action"] {
        ui.tab();
        assert_eq!(ui.focused(), Some(target));
    }
    ui.click("file");
    assert!(ui.click_menu_row("Refresh"));
    assert_eq!(ui.component().get_menu_actions(), 1);
    ui.click("head-action");
    assert!(ui.component().get_dialog_open());
    assert!(!ui.can_hit("foot-action"));
}

#[test]
fn disabling_a_group_removes_nested_overlays_and_returns_focus_to_its_header() {
    let mut ui = GroupBoxDemo::new();
    let mut input = Interaction::default();
    let prepare = |ui: &GroupBoxDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(470.0, 376.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    let group = scene
        .children
        .iter()
        .position(|node| node.element_id() == Some("delivery"))
        .unwrap();
    let field = [group, 0];
    let field_rect = layout.at_path(&field).unwrap().bounds;
    let header = xrack_layout::group_header(
        scene.at_path(&[group]).unwrap(),
        layout.at_path(&[group]).unwrap().bounds,
    );
    assert!(header.y + header.height <= field_rect.y);
    input.focus_next(&scene, &layout, false);
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, field);
    ui.set_active(false);
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, [group]);
    let disabled = layout.at_path(&field).unwrap();
    assert_eq!(disabled.bounds, field_rect);
    assert!(disabled.visible && !disabled.enabled);
    assert!(!ui.edit_at(&scene, &field, "blocked".into()));

    input.key_press(ActivationKey::Space);
    let target = input.key_release_target(ActivationKey::Space).unwrap();
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert!(ui.get_active());
    ui.set_preview_open(true);
    let (_, layout) = prepare(&ui, &input);
    assert_eq!(layout.dialog_paths(), &[vec![group, 2]]);
    ui.set_active(false);
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(layout.dialog_paths().is_empty());
    assert!(ui.get_preview_open());
    assert!(!ui.dispatch_at(&scene, &[group, 1], "clicked"));
}

#[test]
fn month_grid_composes_headers_and_separates_selection_activation_and_browsing() {
    use xrack_layout::CalendarGeometry;
    use xrack_runtime::{CalendarAction, Date};
    let mut ui = MonthGridDemo::new();
    let mut input = Interaction::default();
    let path = [6];
    let date = |year, month, day| Date::new(year, month, day).unwrap();
    let january = date(2021, 1, 1);
    let prepare = |ui: &MonthGridDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(444.0, 372.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    let grid = CalendarGeometry::new(
        scene.at_path(&path).unwrap(),
        layout.at_path(&path).unwrap().bounds,
    );
    let weekdays = CalendarGeometry::new(
        scene.at_path(&[4]).unwrap(),
        layout.at_path(&[4]).unwrap().bounds,
    );
    let weeks = CalendarGeometry::new(
        scene.at_path(&[5]).unwrap(),
        layout.at_path(&[5]).unwrap().bounds,
    );
    assert!(!grid.has_header());
    assert_eq!(grid.days().count(), 42);
    let first = grid.days().next().unwrap();
    assert_eq!(first.date, date(2020, 12, 27));
    assert!(!first.enabled);
    for ((heading, _), day) in weekdays
        .weekdays(scene.at_path(&[4]).unwrap())
        .zip(grid.days().take(7))
    {
        assert_eq!((heading.x, heading.width), (day.bounds.x, day.bounds.width));
    }
    assert_eq!(
        weekdays
            .weekdays(scene.at_path(&[4]).unwrap())
            .next()
            .unwrap()
            .1,
        "Sun"
    );
    let weeks: Vec<_> = weeks.weeks().collect();
    assert_eq!((weeks[0].year, weeks[0].number), (2020, 53));
    assert_eq!((weeks[1].year, weeks[1].number), (2021, 1));
    assert_eq!(weeks.len(), 6);
    for (week, day) in weeks.iter().zip(grid.days().step_by(7)) {
        assert_eq!(
            (week.bounds.y, week.bounds.height),
            (day.bounds.y, day.bounds.height)
        );
    }

    let adjacent = date(2020, 12, 31);
    let rect = grid
        .action_bounds(CalendarAction::Activate(adjacent))
        .unwrap();
    let point = Point {
        x: rect.x + 14.0,
        y: rect.y + 14.0,
    };
    input.pointer_move(&scene, &layout, point);
    input.pointer_press_in_scene(&scene, &layout);
    let action = input.control_part_release(&scene, &layout).unwrap();
    assert_eq!(
        action.action,
        ControlAction::Calendar(CalendarAction::Activate(adjacent))
    );
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_selected(), adjacent);
    assert_eq!(ui.get_month(), january);
    assert_eq!(
        (ui.get_changes(), ui.get_browses(), ui.get_activations()),
        (1, 0, 1)
    );

    let (scene, layout) = prepare(&ui, &input);
    let activation = input
        .calendar_activate(&scene, &layout, input.focused.as_ref().unwrap())
        .unwrap();
    assert!(ui.control_at(&scene, &path, activation.action));
    assert_eq!((ui.get_changes(), ui.get_activations()), (1, 2));
    let browse = input
        .focused_item_key(&scene, &layout, NavigationKey::PageDown)
        .unwrap();
    assert!(ui.control_at(&scene, &path, browse.action));
    assert_eq!(ui.get_selected(), adjacent);
    assert_eq!(ui.get_month(), date(2021, 2, 1));
    assert!(!ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_browses(), 1);
    let (scene, layout) = prepare(&ui, &input);
    let home = input
        .focused_item_key(&scene, &layout, NavigationKey::Home)
        .unwrap();
    assert!(ui.control_at(&scene, &path, home.action));
    assert_eq!(ui.get_selected(), date(2021, 2, 1));
    assert_eq!((ui.get_changes(), ui.get_activations()), (2, 2));

    ui.set_latest(date(2021, 1, 20));
    let (scene, layout) = prepare(&ui, &input);
    let grid = CalendarGeometry::new(
        scene.at_path(&path).unwrap(),
        layout.at_path(&path).unwrap().bounds,
    );
    assert_eq!(grid.state.month, date(2021, 2, 1));
    assert!(grid.days().all(|day| !day.enabled));
    assert!(
        input
            .focused_item_key(&scene, &layout, NavigationKey::Right)
            .is_none()
    );
    assert!(
        input
            .focused_item_key(&scene, &layout, NavigationKey::PageUp)
            .is_some()
    );
}

#[test]
fn copied_table_cells_keep_holes_and_quote_embedded_delimiters() {
    let mut ui = StandardTableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_inventory(vec![
        InventoryRow {
            name: "Alpha\tBeta\n\"quoted\"".into(),
            ..InventoryRow::default()
        },
        InventoryRow::default(),
        InventoryRow {
            available: true,
            ..InventoryRow::default()
        },
    ]);
    ui.invoke_move_visible_column(2, 0);
    ui.invoke_move_visible_column(2, 1);
    let path = [0, 1];
    let viewport = Size::new(620.0, 380.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    for (row, column, operation) in [(0, 0, RowSelection::Replace), (2, 2, RowSelection::Toggle)] {
        let (scene, _) = prepare(&ui, &input);
        assert!(ui.control_at(
            &scene,
            &path,
            ControlAction::TableSelection(TableSelectionAction::Cell {
                row,
                column,
                operation
            },)
        ));
    }
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    let (target, columns) = input.table_copy_target(&scene, &layout).unwrap();
    assert_eq!(columns, [2, 1, 0, 3]);
    assert_eq!(
        ui.copy_table_at(&scene, &target, &columns).as_deref(),
        Some("\t\t\"Alpha\tBeta\n\"\"quoted\"\"\"\n\t\t\ntrue\t\t")
    );
}

#[test]
fn dragging_near_the_header_edge_scrolls_to_offscreen_columns() {
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(vec![InventoryRow::default(); 10]);
    let path = [0, 1];
    let viewport = Size::new(380.0, 380.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (mut scene, mut layout) = prepare(&ui, &input);
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let y = geometry.header.y + 12.0;
    let edge = Point {
        x: geometry.header.x + geometry.header.width - 2.0,
        y,
    };
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: geometry.columns[0].x + 36.0,
            y,
        },
    );
    input.pointer_press_in_scene(&scene, &layout);
    input.pointer_move(&scene, &layout, edge);
    let now = Instant::now();
    assert!(input.table_column_move_drag(&layout, now));
    let wake = input.table_column_move_deadline(&scene, &layout).unwrap();
    assert!(wake > now);
    assert!(!input.advance_table_column_move(&scene, &layout, now));
    for _ in 0..32 {
        let Some(wake) = input.table_column_move_deadline(&scene, &layout) else {
            break;
        };
        assert!(input.advance_table_column_move(&scene, &layout, wake));
        (scene, layout) = prepare(&ui, &input);
        input.reconcile(&scene, &layout);
    }
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    assert!(geometry.horizontal.offset > 0.0);
    assert_eq!(geometry.horizontal.offset, geometry.horizontal.max_offset);
    assert_eq!(geometry.visual_columns().collect::<Vec<_>>(), [0, 1, 2, 3]);
    let moved = input.finish_table_column_move(&scene, &layout).unwrap();
    assert_eq!(moved.action, ControlAction::MoveColumn { from: 0, to: 3 });
    assert!(ui.control_at(&scene, &moved.path, moved.action));
    assert_eq!(ui.get_moved_position(), 3);
}

#[test]
fn table_cells_extend_rectangles_and_reveal_the_keyboard_column() {
    let mut ui = TableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_records(["a", "b", "c", "d"].map(str::to_owned).to_vec());
    let model = ui.model_records();
    let first = model.row_key(0).unwrap();
    let third = model.row_key(2).unwrap();
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    for (row, column, operation) in [
        (0, 0, RowSelection::Replace),
        (2, 1, RowSelection::Extend),
        (2, 0, RowSelection::Toggle),
    ] {
        let (scene, layout) = render(&ui, &input);
        let item = layout.at_path(&path).unwrap();
        let table = item.table.as_ref().unwrap();
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: table.columns[column].x + 12.0,
                y: item.children[row].bounds.y + 12.0,
            },
        );
        input.pointer_press();
        let target = input.pointer_release_target().unwrap();
        let action = input
            .select_group_option_with_selection(&scene, &layout, &target, operation)
            .unwrap();
        assert_eq!(
            action.action,
            ControlAction::TableSelection(TableSelectionAction::Cell {
                row,
                column,
                operation
            })
        );
        assert!(ui.control_at(&scene, &action.path, action.action));
    }
    assert_eq!(ui.get_selected_count(), 5);
    assert!(model.sort_by(|a, b| b.cmp(a)));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let table = scene.at_path(&path).unwrap();
    let view = table.list_view().selection.as_ref().unwrap();
    assert!(view.contains_cell(first, 0));
    assert!(!view.contains_cell(third, 0));
    assert!(view.contains_cell(third, 1));
    assert!(!table.children[1].children[0].children[0].boolean("table-selected", false));
    assert!(table.children[1].children[0].children[1].boolean("table-selected", false));
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::ResizeColumn {
            column: 0,
            width: 640
        }
    ));

    let (scene, layout) = render(&ui, &input);
    let item = layout.at_path(&path).unwrap();
    assert!(item.table.as_ref().unwrap().columns[1].x >= item.bounds.x + item.bounds.width);
    let right = input
        .list_key_with_selection(&scene, &layout, NavigationKey::Right, RowSelection::Replace)
        .unwrap();
    assert!(ui.control_at(&scene, &right.path, right.action));
    let (scene, layout) = render(&ui, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    assert!(table.horizontal.offset > 0.0);
    assert_eq!(
        table.columns[1].intersect(item.bounds).width,
        table.columns[1].width
    );
    assert_eq!(
        scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .current_column(),
        Some(1)
    );
    assert!(!input.begin_table_edit(&scene, &layout));

    let left = input
        .list_key_with_selection(&scene, &layout, NavigationKey::Left, RowSelection::Replace)
        .unwrap();
    assert!(ui.control_at(&scene, &left.path, left.action));
    let (scene, layout) = render(&ui, &input);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(
        input
            .table_selection_key(&scene, TableSelectionKey::All)
            .is_none()
    );
}

#[test]
fn table_resize_captures_pointer_and_scrolls_headers_with_cells() {
    let mut ui = TableDemo::new();
    ui.set_records((0..100).map(|row| format!("Row {row}")).collect());
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let render = |ui: &TableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = render(&ui, &input);
    let geometry = layout.at_path(&path).unwrap().table.as_ref().unwrap();
    let grip = |table: &TableGeometry| Point {
        x: table.columns[0].x + table.columns[0].width - 1.0,
        y: table.header.y + 10.0,
    };
    let start = grip(geometry);
    input.pointer_move(&scene, &layout, start);
    assert!(input.table_resize_cursor());
    assert_eq!(input.table_resize_column(&path), Some(0));
    assert!(!input.table_column_hovered(&path, 0));
    input.pointer_press();
    assert!(input.table_resize_drag(&scene, &layout).is_none());
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: start.x + 1_000.0,
            y: 0.0,
        },
    );
    assert!(input.hovered.is_none());
    let resize = input.table_resize_drag(&scene, &layout).unwrap();
    assert_eq!(
        resize.action,
        ControlAction::ResizeColumn {
            column: 0,
            width: 640
        }
    );
    assert!(ui.control_at(&scene, &resize.path, resize.action));
    assert!(input.finish_table_resize());
    assert!(!input.table_resize_cursor());
    assert!(input.table_sort_release().is_none());
    assert!(!ui.control_at(
        &scene,
        &path,
        ControlAction::ResizeColumn {
            column: 1,
            width: 50
        }
    ));

    ui.set_records((0..200).map(|row| format!("New {row}")).collect());
    let (scene, layout) = render(&ui, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    assert_eq!(
        (table.columns[0].width, table.columns[1].width),
        (640.0, 148.0)
    );
    assert!(
        scene
            .at_path(&path)
            .unwrap()
            .table_view()
            .header
            .as_ref()
            .unwrap()
            .sort
            .is_none()
    );
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: item.bounds.x + 10.0,
            y: table.body.y + 10.0,
        },
    );
    assert!(input.scroll_wheel(&layout, Point { x: 0.0, y: 1_000.0 }, true));
    assert!(input.scroll_y(&layout, 64.0));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    assert_eq!(table.horizontal.offset, table.horizontal.max_offset);
    assert_eq!(item.scroll.unwrap().offset, 64.0);
    assert!(!input.scroll_wheel(&layout, Point { x: 0.0, y: 32.0 }, true));
    assert_eq!(input.scroll_offsets().get(path.as_slice()), Some(&64.0));
    for (cell, column) in item.children[0].children[0]
        .children
        .iter()
        .zip(&table.columns)
    {
        assert_eq!((cell.bounds.x, cell.bounds.width), (column.x, column.width));
    }
    assert_eq!(item.children[0].clip.y, table.body.y);
    assert_eq!(
        scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        2
    );

    let start = grip(table);
    input.pointer_move(&scene, &layout, start);
    input.pointer_press();
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: start.x - 10.0,
            y: start.y,
        },
    );
    let resize = input.table_resize_drag(&scene, &layout).unwrap();
    assert_eq!(
        resize.action,
        ControlAction::ResizeColumn {
            column: 0,
            width: 630
        }
    );
    assert!(ui.control_at(&scene, &resize.path, resize.action));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: start.x - 20.0,
            y: start.y,
        },
    );
    let resize = input.table_resize_drag(&scene, &layout).unwrap();
    assert_eq!(
        resize.action,
        ControlAction::ResizeColumn {
            column: 0,
            width: 620
        }
    );
    assert!(ui.control_at(&scene, &resize.path, resize.action));
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: start.x - 1_000.0,
            y: start.y,
        },
    );
    let resize = input.table_resize_drag(&scene, &layout).unwrap();
    assert_eq!(
        resize.action,
        ControlAction::ResizeColumn {
            column: 0,
            width: 140
        }
    );
    assert!(ui.control_at(&scene, &resize.path, resize.action));
    assert!(input.finish_table_resize());
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let item = layout.at_path(&path).unwrap();
    assert_eq!(item.table.as_ref().unwrap().horizontal.offset, 0.0);
    assert!(input.horizontal_scroll_offsets().is_empty());
    assert_eq!(item.scroll.unwrap().offset, 64.0);
    let body = item.table.as_ref().unwrap().body;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: body.x + 10.0,
            y: body.y + 10.0,
        },
    );
    assert!(input.scroll_wheel(&layout, Point { x: 0.0, y: 32.0 }, true));
    assert_eq!(input.scroll_offsets().get(path.as_slice()), Some(&96.0));
}
