use crate::*;

#[test]
fn list_anchors_preserve_a_partial_row_and_fall_back_to_a_visible_neighbor() {
    use list_ui::AnchoredListDemo;
    use xrack_runtime::Length;

    let mut ui = AnchoredListDemo::new();
    ui.set_records(
        (0..400)
            .map(|rank| DirectoryItem {
                label: rank.to_string(),
                rank,
            })
            .collect(),
    );
    let model = ui.model_records();
    let mut driver = UiDriver::new(ui, FixedText, Size::new(560.0, 274.0));
    driver.update(|ui| ui.invoke_position(10));
    assert!(driver.scroll("anchored", Point { x: 0.0, y: 7.0 }));
    let row = model.row_key(10).unwrap();
    assert_eq!(driver.node("anchored").children[0].row_key, Some(row));
    assert_eq!(driver.component().get_anchored_y(), Length(-327.0));
    driver.update(|_| {
        assert!(model.insert(
            0,
            DirectoryItem {
                label: "new".into(),
                rank: -1
            }
        ))
    });
    assert_eq!(driver.node("anchored").children[0].row_key, Some(row));
    assert_eq!(driver.component().get_anchored_y(), Length(-359.0));
    assert_eq!(driver.component().get_plain_y(), Length(-320.0));

    driver.update(|_| assert!(model.sort_by(|a, b| b.rank.cmp(&a.rank))));
    let index = model.row_index(row).unwrap();
    let offset = index as f64 * 32.0 + 7.0;
    assert_eq!(driver.node("anchored").children[0].row_key, Some(row));
    assert_eq!(driver.component().get_anchored_y(), Length(-offset));
    let neighbor = model.row_key(index + 1).unwrap();
    driver.update(|_| assert!(model.remove(index).is_some()));
    assert_eq!(driver.node("anchored").children[1].row_key, Some(neighbor));
    assert_eq!(
        driver.component().get_anchored_y(),
        Length(-(offset - 32.0))
    );
    assert_eq!(driver.component().get_scroll_events(), 1);
    assert!(driver.node("anchored").children.len() <= 6);
    driver.update(|ui| ui.invoke_position(50));
    assert_eq!(
        driver
            .node("anchored")
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        50
    );
    assert_eq!(driver.component().get_anchored_y(), Length(-1600.0));
    assert!(driver.scroll("anchored", Point { x: 0.0, y: 25.0 }));
    let row = driver.node("anchored").children[0].row_key;
    driver.update(|ui| ui.set_anchor_row_height(Length(12.0)));
    assert_eq!(driver.node("anchored").children[0].row_key, row);
    assert_eq!(driver.component().get_anchored_y(), Length(-611.0));

    driver.update(|ui| ui.set_anchor_comparison(true));
    let plain_row = driver.node("plain").children[0].row_key;
    driver.update(|_| {
        assert!(model.insert(
            0,
            DirectoryItem {
                label: "again".into(),
                rank: -2
            }
        ))
    });
    assert_eq!(driver.node("plain").children[0].row_key, plain_row);
    assert_eq!(driver.component().get_plain_y(), Length(-1632.0));
}

#[test]
fn standard_list_reveals_programmatic_selection_and_keeps_manual_scroll_between_changes() {
    let mut ui = StandardListDemo::new();
    ui.set_records(
        (0..50_000)
            .map(|index| DirectoryItem {
                label: format!("Row {index}"),
                rank: index,
            })
            .collect(),
    );
    let mut input = Interaction::default();
    let prepare = |ui: &StandardListDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(584.0, 355.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, _) = prepare(&ui, &input);
    let view = scene
        .children
        .iter()
        .position(|node| node.element_id() == Some("records-view"))
        .unwrap();
    let path = [view];
    let model = scene.at_path(&path).unwrap();
    assert_eq!(model.list_view().metrics.unwrap().row_count, 50_000);
    assert!(model.children.len() <= 8);
    assert_eq!(
        scene.find("categories-view").unwrap().children[0].children[0].text("text"),
        Some("All")
    );

    ui.set_current(49_999);
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let model = scene.at_path(&path).unwrap();
    assert!(model.list_view().metrics.unwrap().first_row > 49_990);
    assert!(model.children.last().unwrap().boolean("selected", false));
    let bounds = layout.at_path(&path).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + 16.0,
            y: bounds.y + 16.0,
        },
    );
    assert!(input.scroll_y(&layout, -960.0));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(
        scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row
            < 49_980
    );

    ui.set_current(0);
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(
        scene
            .at_path(&path)
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .first_row,
        0
    );
    assert_eq!(ui.get_selections(), 0);
    input.accessibility_focus(input.accessibility_target(&scene, &layout, &path).unwrap());
    let select = input.list_key(&scene, &layout, NavigationKey::End).unwrap();
    assert!(ui.control_at(&scene, &select.path, select.action));
    assert_eq!(ui.get_current(), 49_999);
    assert_eq!(ui.get_selections(), 1);

    let (stale, _) = prepare(&ui, &input);
    assert!(ui.model_records().insert(
        0,
        DirectoryItem {
            label: "Inserted".into(),
            rank: -1
        }
    ));
    assert!(!ui.control_at(&stale, &path, ControlAction::Select(0)));
    assert_eq!(ui.get_current(), 49_999);
}

#[test]
fn tumbler_accumulates_wheel_pixels_and_commits_once_when_the_drag_snaps() {
    use xrack_layout::{ScrollGestureKind, TumblerScroll};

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
    let path = [2];
    let (scene, layout) = prepare(&ui, &input);
    let center = layout
        .at_path(&path)
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap()
        .center;
    let point = Point {
        x: center.x + 16.0,
        y: center.y + center.height * 0.5,
    };
    input.pointer_move(&scene, &layout, point);
    for _ in 0..2 {
        assert!(matches!(
            input.tumbler_scroll(&scene, &layout, center.height * 0.4, false),
            TumblerScroll::Pending
        ));
    }
    let TumblerScroll::Select(action) =
        input.tumbler_scroll(&scene, &layout, center.height * 0.4, false)
    else {
        panic!("expected one wheel step")
    };
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_minute(), 31);

    ui.set_minute(59);
    let (scene, layout) = prepare(&ui, &input);
    let TumblerScroll::Select(action) = input.tumbler_scroll(&scene, &layout, 1.0, true) else {
        panic!("expected a wraparound step")
    };
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_minute(), 0);

    let (scene, layout) = prepare(&ui, &input);
    let now = Instant::now();
    let moved = Point {
        y: point.y - center.height * 2.4,
        ..point
    };
    assert!(input.begin_scroll_gesture(
        &scene,
        &layout,
        point,
        now,
        ScrollGestureKind::MouseTumbler
    ));
    assert!(input.move_scroll_gesture(&scene, &layout, moved, now + Duration::from_millis(40)));
    let (preview, preview_layout) = prepare(&ui, &input);
    let wheel = preview_layout
        .at_path(&path)
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap();
    assert_eq!(ui.get_minute(), 0);
    assert!(
        wheel
            .rows
            .iter()
            .any(|row| row.index == 2 && row.displacement.abs() < 0.5)
    );
    let release = input.end_scroll_gesture(
        &preview,
        &preview_layout,
        moved,
        now + Duration::from_millis(48),
    );
    let action = release.control.unwrap();
    assert!(release.scrolled);
    assert!(input.tumbler_preview().is_none());
    assert!(ui.control_at(&preview, &action.path, action.action));
    assert_eq!(ui.get_minute(), 2);
    assert_eq!(ui.get_changes(), 3);

    let (scene, layout) = prepare(&ui, &input);
    let page = input
        .tumbler_key(&scene, &layout, NavigationKey::PageDown)
        .unwrap();
    assert!(ui.control_at(&scene, &page.path, page.action));
    assert_eq!(ui.get_minute(), 7);
    ui.set_cycle(false);
    ui.set_minute(59);
    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, point);
    assert!(matches!(
        input.tumbler_scroll(&scene, &layout, 1.0, true),
        TumblerScroll::Unhandled
    ));
}

#[test]
fn tumbler_flick_can_be_tuned_disabled_or_interrupted() {
    use xrack_layout::ScrollGestureKind;

    let prepare = |ui: &TumblerDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(388.0, 324.0),
            &mut FixedText,
            input,
        )
    };
    let begin = |ui: &TumblerDemo, input: &mut Interaction, now: Instant| {
        let (scene, layout) = prepare(ui, input);
        let center = layout
            .at_path(&[2])
            .unwrap()
            .tumbler
            .as_ref()
            .unwrap()
            .center;
        let point = Point {
            x: center.x + 16.0,
            y: center.y + 14.0,
        };
        let moved = |distance| Point {
            y: point.y - distance,
            ..point
        };
        assert!(input.begin_scroll_gesture(&scene, &layout, point, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(
            &scene,
            &layout,
            moved(17.0),
            now + Duration::from_millis(16)
        ));
        assert!(input.move_scroll_gesture(
            &scene,
            &layout,
            moved(47.0),
            now + Duration::from_millis(32)
        ));
        let end = input.end_scroll_gesture(
            &scene,
            &layout,
            moved(47.0),
            now + Duration::from_millis(36),
        );
        (scene, end.control, moved(47.0))
    };

    let mut landed = Vec::new();
    for deceleration in [0.0, 8000.0, 1600.0] {
        let mut ui = TumblerDemo::new();
        ui.set_deceleration(deceleration);
        ui.set_cycle(false);
        let now = Instant::now();
        let mut input = Interaction::default();
        let (scene, immediate, _) = begin(&ui, &mut input, now);
        let control = if deceleration == 0.0 {
            assert!(!ui.get_moving());
            immediate.unwrap()
        } else {
            assert!(immediate.is_none() && ui.get_flicking());
            let (scene, layout) = prepare(&ui, &input);
            input
                .advance_tumbler_motion(&scene, &layout, now + Duration::from_millis(700))
                .control
                .unwrap()
        };
        assert!(ui.control_at(&scene, &control.path, control.action));
        assert_eq!(ui.get_changes(), 1);
        landed.push(ui.get_minute());
    }
    assert!(landed[0] < landed[1] && landed[1] < landed[2], "{landed:?}");

    for interrupt_with_touch in [false, true] {
        let mut ui = TumblerDemo::new();
        let now = Instant::now();
        let mut input = Interaction::default();
        let (_, immediate, point) = begin(&ui, &mut input, now);
        assert!(immediate.is_none() && ui.get_moving());
        if interrupt_with_touch {
            let (scene, layout) = prepare(&ui, &input);
            assert!(input.begin_scroll_gesture(
                &scene,
                &layout,
                point,
                now + Duration::from_millis(60),
                ScrollGestureKind::Touch
            ));
        } else {
            ui.set_minute_enabled(false);
        }
        let (scene, layout) = prepare(&ui, &input);
        input.reconcile(&scene, &layout);
        let settled =
            input.advance_tumbler_motion(&scene, &layout, now + Duration::from_millis(700));
        assert!(settled.control.is_none());
        assert!(!ui.get_moving());
        assert_eq!(ui.get_minute(), 30);
        assert_eq!(ui.get_changes(), 0);
    }
}

#[test]
fn keyboard_reorders_the_current_row_even_when_it_is_offscreen() {
    let mut ui = StandardTableDemo::new();
    ui.set_move_rows(true);
    ui.set_inventory(
        (0..1000)
            .map(|units| InventoryRow {
                units,
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.set_current(800);
    let path = [0, 1];
    let mut input = Interaction::default();
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        let mut scene = ui.render_shared();
        std::rc::Rc::make_mut(&mut scene).children_mut()[0].children_mut()[1]
            .write_input("follow-current", false);
        prepare_scene_with_input(ui, scene, Size::new(510.0, 330.0), &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    assert!(input.is_focused(&path));
    let node = scene.at_path(&path).unwrap();
    assert_eq!(node.list_view().metrics.unwrap().first_row, 0);
    assert!(node.children.len() < 12);
    let row = ui.model_inventory().row_key(800).unwrap();
    let action = input
        .table_row_move_key(&scene, &layout, NavigationKey::Down)
        .unwrap();
    assert_eq!(
        action.action,
        ControlAction::MoveRow {
            from: 800,
            to: 801,
            row,
            stamp: node.model_stamp().unwrap(),
        }
    );
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_current(), 801);
    assert_eq!(ui.list_rows(&path, 801..802)[0].row_key, Some(row));
    let (scene, layout) = prepare(&ui, &input);
    assert!(!ui.control_at(&scene, &path, action.action));
    let action = input
        .table_row_move_key(&scene, &layout, NavigationKey::Up)
        .unwrap();
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_current(), 800);
    ui.set_current(0);
    let (scene, layout) = prepare(&ui, &input);
    assert!(
        input
            .table_row_move_key(&scene, &layout, NavigationKey::Up)
            .is_none()
    );
    ui.set_move_rows(false);
    let (scene, layout) = prepare(&ui, &input);
    assert!(
        input
            .table_row_move_key(&scene, &layout, NavigationKey::Down)
            .is_none()
    );
}
