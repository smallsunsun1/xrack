use crate::*;

#[test]
fn changing_locale_refreshes_the_tray_and_nested_window_bindings_without_resetting_state() {
    use tray_ui::{TrayDemo, TrayWindow};
    use xrack_runtime::LocaleContext;

    let locale = LocaleContext::default();
    let tray = TrayDemo::new_with_locale(locale.clone());
    let mut window = TrayWindow::new();
    let label = |window: &TrayWindow| {
        window
            .render()
            .find("counter")
            .unwrap()
            .text("text")
            .unwrap()
            .to_owned()
    };
    // Resolve the scene before mounting, so the child must move its existing
    // language subscription to the context supplied by the desktop.
    window.set_count(1);
    assert!(label(&window).ends_with(" click"));
    assert_eq!(window.get_locale(), "en-US");
    assert_eq!(window.get_formatted_number(), "1,234.50");
    window.set_locale_context(locale.clone());
    window.set_count(3);
    assert!(label(&window).ends_with(" clicks"));
    assert_eq!(
        tray.render_shared().text("tooltip"),
        Some("XRack is running")
    );

    locale.set_locale("zh-CN").unwrap();
    assert_eq!(window.get_locale(), "zh-CN");
    let scene = window.render_shared();
    assert_eq!(scene.text("title"), Some("XRack · 系统托盘"));
    assert_eq!(
        scene.find("hint").unwrap().text("text"),
        Some("The tray icon stays open when this window closes.")
    );
    assert!(label(&window).contains('3') && label(&window).ends_with("次"));
    assert_eq!(window.get_count(), 3);
    let tray = tray.render_shared();
    assert_eq!(tray.text("tooltip"), Some("XRack 正在运行"));
    assert_eq!(
        tray.children[0].children[1].text("text"),
        Some("打开 XRack 窗口")
    );

    locale.set_locale("fr-CA").unwrap();
    assert_eq!(window.get_locale(), "en-US");
    assert_eq!(window.get_formatted_number(), "1\u{a0}234,50");
    assert!(label(&window).ends_with(" clicks"));
}

#[test]
fn standalone_scroll_controls_update_bindings_and_clamp_the_live_range() {
    use list_ui::StandaloneScrollDemo;

    let mut ui = UiDriver::new(
        StandaloneScrollDemo::new(),
        FixedText,
        Size::new(352.0, 272.0),
    );
    let bar = ui.scroll_bar("bar").unwrap();
    assert!((bar.thumb.height - bar.track.height * 0.4).abs() < 0.001);
    assert!(!ui.drag_scroll_bar("indicator", 1.0, true));
    assert!(ui.drag_scroll_bar("bar", 1.0, false));
    assert_eq!(ui.component().get_offset(), 0.75);
    assert_eq!(ui.component().get_last_change(), 0.75);
    assert_eq!(ui.component().get_changes(), 1);
    assert_eq!(ui.scroll_bar("indicator").unwrap().scroll.offset, 0.75);
    assert_eq!(ui.scroll_bar_key(NavigationKey::End), Some(false));
    assert_eq!(ui.scroll_bar_key(NavigationKey::Up), Some(true));
    assert!((ui.component().get_position() - 0.625).abs() < 0.000001);
    assert!(ui.drag_scroll_bar("bar", 0.0, true));
    assert_eq!(ui.component().get_position(), 0.0);
    ui.click("bar");
    assert!((ui.component().get_position() - 0.25).abs() < 0.000001);

    ui.update(|component| component.invoke_jump());
    assert!((ui.component().get_before_jump() - 0.25).abs() < 0.000001);
    assert_eq!(ui.component().get_after_jump(), 0.5);
    assert_eq!(ui.component().get_changes(), 4);
    ui.update(|component| component.set_thumb_size(0.75));
    assert_eq!(ui.component().get_size(), 0.75);
    assert_eq!(ui.component().get_position(), 0.25);
    assert_eq!(ui.component().get_offset(), 0.5);
    ui.update(|component| component.set_interactive(false));
    assert!(!ui.drag_scroll_bar("bar", 0.0, false));
    assert_eq!(ui.component().get_position(), 0.25);
    ui.update(|component| component.set_thumb_size(1.5));
    assert_eq!(ui.component().get_size(), 1.0);
    assert_eq!(ui.component().get_position(), 0.0);
    assert!(ui.scroll_bar("bar").is_none());
    assert!(ui.drag_scroll_bar("horizontal-bar", 1.0, false));
    assert_eq!(ui.component().get_horizontal_position(), 0.5);
    assert_eq!(ui.component().get_offset(), 0.5);
}

#[test]
fn custom_calendar_cells_share_date_geometry_and_keep_grid_activation() {
    use xrack_layout::CalendarGeometry;
    use xrack_runtime::{CalendarAction, Date};
    let mut ui = CalendarAgendaDemo::new();
    let mut input = Interaction::default();
    let path = [6];
    let prepare = |ui: &CalendarAgendaDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(576.0, 478.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input);
    let node = scene.at_path(&path).unwrap();
    let bounds = layout.at_path(&path).unwrap().bounds;
    let geometry = CalendarGeometry::new(node, bounds);
    let review = ui.get_review_date();
    let day = geometry.days().find(|day| day.date == review).unwrap();
    let cells = node.calendar_cells().unwrap();
    assert_eq!(cells.len(), 42);
    assert_eq!(
        cells[day.slot].text("accessible-description"),
        Some("Review")
    );
    assert_eq!(cells[day.slot].children[0].text("text"), Some("12"));
    let item = layout.at_path(&[6, 0, day.slot]).unwrap();
    assert_eq!(item.bounds, day.bounds);
    assert_eq!(item.clip, day.bounds);
    let before = cells[day.slot]
        .properties
        .get("background")
        .and_then(xrack_runtime::PropertyRef::to_value);
    let point = Point {
        x: day.bounds.x + 18.0,
        y: day.bounds.y + 34.0,
    };
    input.pointer_move(&scene, &layout, point);
    input.pointer_press_in_scene(&scene, &layout);
    let action = input.control_part_release(&scene, &layout).unwrap();
    assert_eq!(action.path, path);
    assert_eq!(
        action.action,
        ControlAction::Calendar(CalendarAction::Activate(review))
    );
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.get_activations(), 1);
    assert_eq!(ui.get_selected(), review);

    ui.set_review_label("复盘".into());
    let (scene, _) = prepare(&ui, &input);
    let cell = &scene.at_path(&path).unwrap().calendar_cells().unwrap()[day.slot];
    assert_eq!(cell.text("accessible-description"), Some("复盘"));
    assert_ne!(
        cell.properties
            .get("background")
            .and_then(xrack_runtime::PropertyRef::to_value),
        before
    );
    ui.set_month(Date::MAX.first_of_month());
    let (scene, layout) = prepare(&ui, &input);
    let node = scene.at_path(&path).unwrap();
    let cells = node.calendar_cells().unwrap();
    let geometry = CalendarGeometry::new(node, layout.at_path(&path).unwrap().bounds);
    assert_eq!(cells.len(), 42);
    assert_eq!(
        cells.iter().filter(|cell| cell.is_visible()).count(),
        geometry.days().count()
    );
    assert!(!cells.last().unwrap().is_visible());
}

#[test]
fn check_group_master_summarizes_and_updates_the_bound_members_across_layouts() {
    let mut driver = UiDriver::new(CheckGroupDemo::new(), FixedText, Size::new(520.0, 266.0));
    assert_eq!(
        driver.node("select-all").check_state(),
        CheckState::PartiallyChecked
    );
    driver.update(|ui| ui.set_show_validation(false));
    assert_eq!(
        driver.component().get_summary(),
        CheckState::PartiallyChecked
    );
    assert!(!driver.can_hit("include-metadata"));
    driver.click("select-all");
    assert!(
        driver.component().get_assets()
            && driver.component().get_metadata()
            && driver.component().get_background_work()
    );
    assert_eq!(driver.component().get_validation(), CheckState::Checked);
    assert_eq!(driver.component().get_master_result(), CheckState::Checked);
    assert_eq!(driver.node("select-all").check_state(), CheckState::Checked);
    assert_eq!(driver.component().get_child_edits(), 0);
    driver.click("select-all");
    assert_eq!(driver.component().get_summary(), CheckState::Unchecked);
    assert_eq!(driver.component().get_validation(), CheckState::Unchecked);
    assert!(!driver.component().get_background_work());

    driver.update(|ui| ui.set_allow_metadata(true));
    driver.tab();
    assert_eq!(driver.focused(), Some("include-assets"));
    driver.tab();
    assert_eq!(driver.focused(), Some("include-metadata"));
    driver.click("include-assets");
    assert_eq!(driver.component().get_child_edits(), 1);
    assert_eq!(
        driver.component().get_summary(),
        CheckState::PartiallyChecked
    );
    assert!(!driver.component().get_metadata());
    driver.update(|ui| ui.invoke_apply_all(CheckState::PartiallyChecked));
    assert_eq!(
        driver.component().get_master_result(),
        CheckState::PartiallyChecked
    );
    driver.update(|ui| ui.invoke_apply_all(CheckState::Checked));
    assert_eq!(
        driver.component().get_before_bulk(),
        CheckState::PartiallyChecked
    );
    assert_eq!(driver.component().get_master_result(), CheckState::Checked);
    assert_eq!(driver.component().get_child_edits(), 1);
    driver.update(|ui| ui.set_validation(CheckState::PartiallyChecked));
    assert_eq!(
        driver.node("select-all").check_state(),
        CheckState::PartiallyChecked
    );
    driver.update(|ui| ui.set_group_enabled(false));
    assert!(!driver.can_hit("include-assets"));
    assert!(!driver.can_hit("use-background"));
}
