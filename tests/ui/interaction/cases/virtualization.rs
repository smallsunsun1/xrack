use crate::*;

#[test]
fn item_delegates_activate_rows_and_edit_the_original_record() {
    let viewport = Size::new(644.0, 398.0);
    let mut ui = UiDriver::new(ItemDelegatesDemo::new(), FixedText, viewport);
    let item = [0, 0, 0, 1, 1, 0];
    let radio = [0, 0, 1, 1, 2, 0];
    let check = [0, 1, 0, 1, 0, 0];
    let switch = [0, 1, 1, 1, 0, 0];
    ui.click_at_path(&item);
    assert_eq!(ui.component().get_current_action(), 1);
    assert_eq!(ui.component().get_last_action(), "Recent files · 2");
    assert!(
        ui.scene()
            .at_path(&item)
            .unwrap()
            .boolean("highlighted", false)
    );
    ui.click_at_path(&radio);
    assert_eq!(ui.component().get_current_mode(), 2);
    assert!(
        ui.scene()
            .at_path(&radio)
            .unwrap()
            .boolean("checked", false)
    );
    assert!(
        !ui.scene()
            .at_path(&[0, 0, 1, 1, 0, 0])
            .unwrap()
            .boolean("checked", false)
    );

    let model = ui.component().model_settings();
    let original = model.row_key(0);
    ui.click_at_path(&check);
    assert_eq!(model.row(0).unwrap().selected, CheckState::PartiallyChecked);
    ui.click_at_path(&switch);
    assert!(!model.row(0).unwrap().enabled);
    assert_eq!(model.row_key(0), original);
    assert_eq!(ui.component().get_edits(), 2);

    let stale = ui.scene().clone();
    ui.update(|component| {
        let mut row = model.row(0).unwrap();
        row.selected = CheckState::Checked;
        assert!(model.set_row(0, row));
        assert!(!component.dispatch_at(&stale, &check, "clicked"));
        model.sort_by(|left, right| right.label.cmp(&left.label));
        assert_ne!(model.row_key(0), original);
        assert!(!component.dispatch_at(&stale, &switch, "clicked"));
    });
    assert_eq!(ui.component().get_edits(), 2);
}

#[test]
fn list_keyboard_navigation_exposes_the_current_item_delegate_for_activation() {
    let mut ui = ItemDelegatesDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(644.0, 398.0);
    let prepare = |ui: &ItemDelegatesDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    let view = [0, 0, 0, 1];
    let target = input.accessibility_target(&scene, &layout, &view).unwrap();
    input.accessibility_focus(target.clone());
    let navigation = input
        .list_key(&scene, &layout, NavigationKey::Down)
        .unwrap();
    assert!(ui.control_at(&scene, &navigation.path, navigation.action));
    let (scene, layout) = prepare(&ui, &input);
    let delegate = input
        .current_item_delegate(&scene, &layout, &target)
        .unwrap();
    assert_eq!(delegate.path, [0, 0, 0, 1, 1, 0]);
    assert!(ui.dispatch_at(&scene, &delegate.path, "clicked"));
    assert_eq!(ui.get_last_action(), "Recent files · 2");
}

#[test]
fn nested_virtual_lists_keep_scroll_focus_and_actions_with_their_outer_row() {
    use list_ui::NestedListsDemo;
    use xrack_runtime::Orientation;

    let mut ui = NestedListsDemo::new();
    ui.set_albums((0..10_000).map(|index| format!("album {index}")).collect());
    ui.set_tracks((0..50_000).map(|index| format!("track {index}")).collect());
    let albums = ui.model_albums();
    let mut input = Interaction::default();
    let outer = [1];
    let first = [1, 0, 0, 1];
    let second = [1, 1, 0, 1];
    let button = [1, 0, 0, 1, 0, 0];
    let viewport = Size::new(580.0, 330.0);
    let prepare = |ui: &NestedListsDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };

    let (initial, layout) = prepare(&ui, &input);
    assert_eq!(initial.at_path(&outer).unwrap().children.len(), 2);
    let one = initial.at_path(&first).unwrap();
    let two = initial.at_path(&second).unwrap();
    assert_eq!(one.list_view().metrics.unwrap().row_count, 50_000);
    assert_eq!(one.children.len(), 4);
    assert_eq!(two.children.len(), 4);
    assert_eq!(one.children[0].row_key, two.children[0].row_key);
    assert_ne!(
        initial.row_key_at(&button),
        initial.row_key_at(&[1, 1, 0, 1, 0, 0])
    );
    assert!(ui.dispatch_at(&initial, &button, "clicked"));
    assert_eq!(ui.get_last_played(), "album 0 · track 0");

    let point = layout.at_path(&first).unwrap().bounds;
    input.pointer_move(
        &initial,
        &layout,
        Point {
            x: point.x + 12.0,
            y: point.y + 8.0,
        },
    );
    assert!(input.scroll_y(&layout, 72.0));
    assert!(!input.scroll_offsets().contains_key(outer.as_slice()));
    let (scrolled, layout) = prepare(&ui, &input);
    input.reconcile(&scrolled, &layout);
    assert_eq!(
        scrolled
            .at_path(&first)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        3
    );
    assert_eq!(
        scrolled
            .at_path(&second)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        0
    );

    assert!(input.accessibility_scroll_to(&layout, &outer, Orientation::Vertical, 140.0));
    let (next, layout) = prepare(&ui, &input);
    assert_eq!(
        next.at_path(&outer)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        1
    );
    assert_eq!(
        next.at_path(&first)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        0
    );
    assert!(input.accessibility_scroll_to(&layout, &outer, Orientation::Vertical, 0.0));
    let (restored, layout) = prepare(&ui, &input);
    assert_eq!(
        restored
            .at_path(&first)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        3
    );

    let target = input
        .accessibility_target(&restored, &layout, &button)
        .unwrap();
    input.focus_target(&restored, &layout, target.clone());
    albums.insert(0, "inserted".into());
    assert!(!ui.dispatch_at(&restored, &button, "clicked"));
    let (shifted, layout) = prepare(&ui, &input);
    input.reconcile(&shifted, &layout);
    let focus = input.focused.as_ref().unwrap();
    assert_eq!(focus.path, [1, 1, 0, 1, 0, 0]);
    assert_eq!(focus.row_key, target.row_key);
    assert_eq!(
        shifted
            .at_path(&first)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        0
    );
    assert_eq!(
        shifted
            .at_path(&second)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        3
    );
    assert!(ui.dispatch_at(&shifted, &focus.path, "clicked"));
    assert_eq!(ui.get_last_played(), "album 0 · track 3");

    assert!(input.accessibility_scroll_to(&layout, &second, Orientation::Vertical, 0.0));
    let (restored, _) = prepare(&ui, &input);
    assert_eq!(
        restored.at_path(&[1, 1, 0, 1, 0, 0]).unwrap().text("text"),
        Some("track 0 · 1")
    );
    let (_, layout) = prepare(&ui, &input);
    assert!(input.accessibility_scroll_to(&layout, &second, Orientation::Vertical, 72.0));
    let (anchored, layout) = prepare(&ui, &input);
    input.reconcile(&anchored, &layout);
    let before = anchored.at_path(&second).unwrap();
    let key = before.children[0].row_key;
    ui.model_tracks().insert(0, "new track".into());
    let (anchored, _) = prepare(&ui, &input);
    let after = anchored.at_path(&second).unwrap();
    assert_eq!(after.children[0].row_key, key);
    assert_eq!(after.list_view().metrics.unwrap().first_row, 4);
}

#[test]
fn programmatic_scroll_moves_virtual_content_and_publishes_clamped_geometry() {
    use xrack_runtime::{Length, ScrollAlignment};

    let mut driver = UiDriver::new(
        ScrollPositionDemo::new(),
        FixedText,
        Size::new(540.0, 300.0),
    );
    assert_eq!(driver.component().get_records_height(), Length(120.0));
    assert_eq!(
        driver
            .node("records")
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        0
    );
    let preview_x = Property::default();
    assert_eq!(
        preview_x.get(|| driver.component().get_preview_x()),
        Length(0.0)
    );
    driver.update(|ui| ui.invoke_scroll_preview(Length(0.0), Length(25.0)));
    assert!(!preview_x.is_dirty());
    assert_eq!(driver.component().get_preview_y(), Length(-25.0));

    driver.click("jump");
    assert_eq!(driver.component().get_preview_x(), Length(-96.0));
    assert_eq!(driver.component().get_preview_y(), Length(-60.0));
    assert_eq!(driver.component().get_records_y(), Length(-215_952.0));
    assert_eq!(driver.component().get_records_target(), Length(-215_952.0));
    assert_eq!(
        driver.node("list-offset").text("text"),
        Some("List Y -215952")
    );
    let list = driver.node("records");
    assert_eq!(list.list_view().metrics.unwrap().first_row, 8_998);
    assert!(list.children.len() < 10);
    assert_eq!(driver.component().get_current(), 0);

    driver.update(|ui| ui.invoke_position(9002, ScrollAlignment::Visible));
    assert_eq!(driver.component().get_records_y(), Length(-215_952.0));
    driver.update(|ui| ui.invoke_position(9003, ScrollAlignment::Contain));
    assert_eq!(driver.component().get_records_y(), Length(-215_976.0));
    driver.update(|ui| ui.invoke_position(-1, ScrollAlignment::Beginning));
    assert_eq!(driver.component().get_records_y(), Length(-215_976.0));

    driver.update(|ui| ui.invoke_resize_and_position(18, 17));
    assert_eq!(
        driver
            .node("records")
            .list_view()
            .metrics
            .unwrap()
            .row_count,
        18
    );
    assert_eq!(driver.component().get_records_y(), Length(-312.0));
    driver.update(|ui| ui.invoke_scroll_preview(Length(f64::MAX), Length(-30.0)));
    assert_eq!(driver.component().get_preview_x(), Length(-160.0));
    assert_eq!(driver.component().get_preview_y(), Length(0.0));
    driver.click("reset");
    assert_eq!(driver.component().get_records_y(), Length(0.0));
    assert_eq!(driver.component().get_preview_x(), Length(0.0));
}

#[test]
fn repeated_component_states_use_each_rows_live_inputs() {
    let mut driver = UiDriver::new(
        ComponentStatesDemo::new(),
        FixedText,
        Size::new(520.0, 306.0),
    );
    let labels = |driver: &UiDriver<_, _>| {
        driver
            .node("queue")
            .children
            .iter()
            .map(|row| {
                row.find("badge-text")
                    .unwrap()
                    .text("text")
                    .unwrap()
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(&driver), ["Monitor", "Storage", "Network"]);
    driver.click("toggle");
    assert_eq!(
        labels(&driver),
        ["Monitor", "Storage · Needs review", "Network"]
    );
    driver.click("toggle");
    assert_eq!(labels(&driver), ["Monitor", "Storage", "Network"]);
}

#[test]
fn swipe_delegate_routes_horizontal_and_vertical_gestures_and_hides_uncommitted_actions() {
    let mut ui = SwipeDemo::new();
    ui.set_messages((0..10_000).map(|index| format!("Mail {index}")).collect());
    let prepare = |ui: &SwipeDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(560.0, 370.0),
            &mut FixedText,
            input,
        )
    };
    let now = Instant::now();
    let row = [0, 2, 0, 0];
    let right = [0, 2, 0, 0, 2];
    let archive = [0, 2, 0, 0, 2, 0];
    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    let bounds = layout.at_path(&row).unwrap().bounds;
    let start = Point {
        x: bounds.x + 180.0,
        y: bounds.y + 22.0,
    };
    assert!(!layout.at_path(&right).unwrap().visible);
    assert!(!ui.dispatch_at(&scene, &archive, "clicked"));
    assert!(input.begin_scroll_gesture(
        &scene,
        &layout,
        start,
        now,
        ScrollGestureKind::MouseControl
    ));
    let short = Point {
        x: start.x - 28.0,
        ..start
    };
    assert!(input.move_scroll_gesture(&scene, &layout, short, now + Duration::from_millis(20)));
    let (scene, preview) = prepare(&ui, &input);
    let panel = preview.at_path(&right).unwrap();
    assert!(panel.visible);
    assert!(!panel.enabled);
    assert_eq!(panel.clip.width, 28.0);
    assert!(!ui.dispatch_at(&scene, &archive, "clicked"));
    let release =
        input.end_scroll_gesture(&scene, &preview, short, now + Duration::from_millis(30));
    assert!(!release.tap && release.control.is_none());
    let (scene, layout) = prepare(&ui, &input);
    assert!(!layout.at_path(&right).unwrap().visible);

    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
    let vertical = Point {
        x: start.x - 12.0,
        y: start.y - 48.0,
    };
    let end = input.end_scroll_gesture(&scene, &layout, vertical, now + Duration::from_millis(40));
    assert!(end.scrolled && end.control.is_none() && !end.tap);
    assert!(input.scroll_offsets()[&[0, 2][..]] > 30.0);

    let mut input = Interaction::default();
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.begin_scroll_gesture(
        &scene,
        &layout,
        start,
        now,
        ScrollGestureKind::MouseControl
    ));
    let far = Point {
        x: start.x - 65.0,
        ..start
    };
    let end = input.end_scroll_gesture(&scene, &layout, far, now + Duration::from_millis(40));
    assert!(!end.tap);
    let action = end.control.unwrap();
    assert_eq!(
        action.action,
        ControlAction::SwipeDelegate(SwipeSide::Right)
    );
    assert!(ui.control_at(&scene, &action.path, action.action));
    let (scene, layout) = prepare(&ui, &input);
    assert!(layout.at_path(&right).unwrap().enabled);
    assert!(input.is_focused(&row));
    let close = input
        .swipe_delegate_key(&scene, &layout, NavigationKey::Right)
        .unwrap();
    assert!(ui.control_at(&scene, &close.path, close.action));
    let (scene, layout) = prepare(&ui, &input);
    let open = input
        .swipe_delegate_key(&scene, &layout, NavigationKey::Left)
        .unwrap();
    assert!(ui.control_at(&scene, &open.path, open.action));
    let (scene, layout) = prepare(&ui, &input);
    let bounds = layout.at_path(&archive).unwrap().bounds;
    let point = Point {
        x: bounds.x + bounds.width * 0.5,
        y: bounds.y + bounds.height * 0.5,
    };
    input.pointer_move(&scene, &layout, point);
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.path, archive);
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.is_focused(&row));
    assert!(!layout.at_path(&right).unwrap().visible);
    assert_eq!(
        scene.at_path(&[0, 2, 0, 0, 1, 0]).unwrap().text("text"),
        Some("Mail 0 · Archived · Click 0")
    );
}

#[test]
fn swipe_delegate_preview_and_commit_reject_a_reused_virtual_slot() {
    let mut ui = SwipeDemo::new();
    ui.set_messages((0..30).map(|index| format!("Mail {index}")).collect());
    let prepare = |ui: &SwipeDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(560.0, 370.0),
            &mut FixedText,
            input,
        )
    };
    let mut input = Interaction::default();
    let now = Instant::now();
    let row = [0, 2, 0, 0];
    let (old, frame) = prepare(&ui, &input);
    let key = old.row_key_at(&row);
    let bounds = frame.at_path(&row).unwrap().bounds;
    let start = Point {
        x: bounds.x + 180.0,
        y: bounds.y + 22.0,
    };
    let moved = Point {
        x: start.x + 68.0,
        ..start
    };
    assert!(input.begin_scroll_gesture(&old, &frame, start, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&old, &frame, moved, now + Duration::from_millis(20)));
    assert!(ui.model_messages().insert(0, "New message".into()));
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(scene.row_key_at(&[0, 2, 1, 0]), key);
    assert!(!layout.at_path(&[0, 2, 0, 0, 0]).unwrap().visible);
    let mut fresh = input.clone();
    let action = input
        .end_scroll_gesture(&old, &frame, moved, now + Duration::from_millis(40))
        .control
        .unwrap();
    assert!(!ui.control_at(&old, &action.path, action.action));
    assert!(
        fresh
            .end_scroll_gesture(&scene, &layout, moved, now + Duration::from_millis(40))
            .control
            .is_none()
    );

    let original = [0, 2, 1, 0];
    assert!(ui.control_at(
        &scene,
        &original,
        ControlAction::SwipeDelegate(SwipeSide::Left)
    ));
    assert!(ui.model_messages().remove(0).is_some());
    let (scene, layout) = prepare(&ui, &fresh);
    assert_eq!(scene.row_key_at(&row), key);
    assert_eq!(scene.at_path(&row).unwrap().swipe_side(), SwipeSide::Left);
    assert!(layout.at_path(&[0, 2, 0, 0, 0]).unwrap().enabled);
}

#[test]
fn grid_view_virtualizes_reflows_and_preserves_delegate_state_by_model_key() {
    let mut demo = GridDemo::new();
    demo.set_records(
        (0..50_000)
            .map(|rank| DirectoryItem {
                label: format!("Tile {rank}"),
                rank,
            })
            .collect(),
    );
    let wide = Size::new(620.0, 420.0);
    let narrow = Size::new(340.0, 420.0);
    let path = [0, 1];
    let prepare = |demo: &GridDemo, input: &Interaction, size| {
        prepare_scene_with_input(demo, demo.render_shared(), size, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, frame) = prepare(&demo, &input, wide);
    let grid = scene.at_path(&path).unwrap();
    assert!(grid.children.len() <= 20);
    let first_key = grid.children[0].row_key;
    let cells = &frame.at_path(&path).unwrap().children;
    assert_eq!(cells[3].bounds.y, cells[0].bounds.y);
    assert_eq!(cells[3].bounds.x, cells[0].bounds.x + 3.0 * 136.0);
    assert_eq!(cells[4].bounds.y, cells[0].bounds.y + 92.0);

    let point = Point {
        x: cells[1].bounds.x + 8.0,
        y: cells[1].bounds.y + 8.0,
    };
    input.pointer_move(&scene, &frame, point);
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    let action = input.select_group_option(&scene, &frame, &target).unwrap();
    assert_eq!(action.action, ControlAction::Select(1));
    assert!(demo.control_at(&scene, &action.path, action.action));
    let (scene, frame) = prepare(&demo, &input, wide);
    let action = input.list_key(&scene, &frame, NavigationKey::Down).unwrap();
    assert_eq!(action.action, ControlAction::Select(5));
    assert!(demo.control_at(&scene, &action.path, action.action));
    assert!(demo.dispatch_at(&scene, &[0, 1, 0, 0, 1], "clicked"));

    demo.set_current(49_999);
    let (scene, frame) = prepare(&demo, &input, wide);
    let grid = scene.at_path(&path).unwrap();
    assert!(grid.list_view().metrics.unwrap().first_row >= 49_980);
    assert!(grid.children.last().unwrap().boolean("selected", false));
    assert_eq!(demo.get_selections(), 2);
    let item = frame.at_path(&path).unwrap();
    input.pointer_move(
        &scene,
        &frame,
        Point {
            x: item.bounds.x + 14.0,
            y: item.bounds.y + 20.0,
        },
    );
    input.reconcile(&scene, &frame);
    assert!(input.scroll_y(&frame, -460.0));
    let (scrolled, frame) = prepare(&demo, &input, wide);
    input.reconcile(&scrolled, &frame);
    assert!(
        !scrolled
            .at_path(&path)
            .unwrap()
            .children
            .iter()
            .any(|item| item.boolean("selected", false))
    );
    let (resized, _) = prepare(&demo, &input, narrow);
    let grid = resized.at_path(&path).unwrap();
    assert!(grid.children.len() <= 10);
    assert!(grid.children.last().unwrap().boolean("selected", false));

    let model = demo.model_records();
    assert!(model.insert(
        0,
        DirectoryItem {
            label: "New tile".into(),
            rank: -1
        }
    ));
    assert!(!demo.control_at(&resized, &path, ControlAction::Select(49_998)));
    demo.set_current(0);
    let (scene, frame) = prepare(&demo, &input, narrow);
    let grid = scene.at_path(&path).unwrap();
    assert_eq!(grid.list_view().metrics.unwrap().first_row, 0);
    assert_eq!(grid.children[1].row_key, first_key);
    assert!(grid.children[1].children[0].children[1].boolean("checked", false));
    let cells = &frame.at_path(&path).unwrap().children;
    assert_eq!(cells[2].bounds.x, cells[0].bounds.x);
    assert_eq!(cells[2].bounds.y, cells[0].bounds.y + 92.0);
}

#[test]
fn tooltip_timer_restarts_when_a_virtual_row_slot_changes_identity() {
    use xrack_runtime::{Node, VecModel};
    let model = VecModel::from(vec!["first", "second"]);
    let mut scene = Node::new("Window", None);
    let mut row = Node::new("ListRow", None);
    row.set_row_key(model.row_key(0));
    let mut tip = Node::new("Tooltip", None);
    tip.write_input("text", "first".to_owned());
    row.push_child(tip);
    scene.push_child(row);
    let layout = xrack_layout::layout(&scene, Size::new(220.0, 160.0), &mut FixedText);
    let mut input = Interaction::default();
    input.pointer_move(&scene, &layout, Point { x: 24.0, y: 24.0 });
    let now = Instant::now();
    input.update_tooltip(&scene, &layout, now);
    assert!(input.update_tooltip(&scene, &layout, now + Duration::from_millis(600)));
    scene.children_mut()[0].set_row_key(model.row_key(1));
    scene.children_mut()[0].children_mut()[0].write_input("text", "second".to_owned());
    assert!(input.tooltip_popup(&scene, &layout).is_none());
    assert!(input.update_tooltip(&scene, &layout, now + Duration::from_millis(601)));
    assert!(input.tooltip_popup(&scene, &layout).is_none());
    assert!(input.update_tooltip(&scene, &layout, now + Duration::from_millis(1201)));
    assert_eq!(
        input
            .tooltip_popup(&scene, &layout)
            .unwrap()
            .node
            .text("text"),
        Some("second")
    );
}

#[test]
fn dragging_a_row_header_reorders_the_view_across_virtual_rows() {
    move_table_row_across_virtual_rows(false);
}

#[test]
fn touching_a_row_header_reorders_the_view_across_virtual_rows() {
    move_table_row_across_virtual_rows(true);
}
