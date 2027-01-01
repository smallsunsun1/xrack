use crate::*;

#[test]
fn generated_tray_menu_reuses_action_bindings_and_callback_routes() {
    use std::{cell::Cell, rc::Rc};
    use tray_ui::TrayDemo;

    let mut tray = TrayDemo::new();
    let opened = Rc::new(Cell::new(false));
    let opened_by_menu = opened.clone();
    tray.on_open_window(move || opened_by_menu.set(true));
    let scene = tray.render_shared();
    assert_eq!(scene.kind, ItemKind::SystemTrayIcon);
    assert_eq!(scene.children[0].kind, ItemKind::Menu);
    assert!(!scene.children[0].children[0].boolean("checked", false));
    assert!(tray.control_at(&scene, &[0, 0], ControlAction::ActivateMenuItem));
    assert!(tray.get_paused());
    let scene = tray.render_shared();
    assert_eq!(scene.text("tooltip"), Some("XRack is paused"));
    assert!(scene.children[0].children[0].boolean("checked", false));
    assert!(tray.control_at(&scene, &[0, 1], ControlAction::ActivateMenuItem));
    assert!(opened.get());
    opened.set(false);
    assert!(tray.dispatch_at(&scene, &[], "clicked"));
    assert!(opened.get());
    assert!(!tray.control_at(&scene, &[0, 2, 0], ControlAction::ActivateMenuItem));
}

#[test]
fn focused_key_route_captures_outer_first_and_bubbles_inner_first() {
    use xrack_runtime::{EventResult, KeyEvent, KeyModifiers, KeyPhase};

    let mut ui = ScopedKeysDemo::new();
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, Size::new(512.0, 254.0), &mut FixedText);
    let mut input = Interaction::default();
    input.focus_next(&scene, &layout, false);
    assert_eq!(
        input.focused.as_ref().and_then(|target| target.id),
        Some("field")
    );
    let route = input.key_route(&scene, &layout).unwrap();
    let key = |key: &str, text: &str| KeyEvent {
        key: key.into(),
        text: text.into(),
        ..Default::default()
    };
    let dispatch = |ui: &mut ScopedKeysDemo, phase, event: &KeyEvent| {
        route.dispatch(ui, &scene, &layout, phase, event).unwrap()
    };

    let blocked = key("x", "x");
    assert_eq!(
        dispatch(&mut ui, KeyPhase::CapturePressed, &blocked),
        EventResult::Accept
    );
    assert_eq!(ui.get_trace(), "Outer capture Inner capture ");
    assert_eq!(
        dispatch(&mut ui, KeyPhase::CaptureReleased, &blocked),
        EventResult::Accept
    );
    assert_eq!(ui.get_accepted_releases(), 1);

    ui.set_trace("".into());
    let f2 = key("F2", "");
    assert_eq!(
        dispatch(&mut ui, KeyPhase::CapturePressed, &f2),
        EventResult::Reject
    );
    assert_eq!(
        dispatch(&mut ui, KeyPhase::Pressed, &f2),
        EventResult::Accept
    );
    assert_eq!(
        ui.get_trace(),
        "Outer capture Inner capture Inner bubble Outer bubble "
    );
    assert_eq!(
        dispatch(&mut ui, KeyPhase::Released, &f2),
        EventResult::Accept
    );
    assert!(ui.get_trace().ends_with("Outer release "));

    ui.set_trace("".into());
    let primary = KeyEvent {
        modifiers: KeyModifiers {
            primary: true,
            ..Default::default()
        },
        ..key("k", "")
    };
    assert_eq!(
        dispatch(&mut ui, KeyPhase::CapturePressed, &primary),
        EventResult::Accept
    );
    assert_eq!(ui.get_trace(), "Outer capture ");

    input.sync_editor(&scene);
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("ni".into(), Some((2, 2)));
    assert!(input.key_route(&scene, &layout).is_none());
}

#[test]
fn key_capture_stays_inside_the_active_modal_overlay() {
    use xrack_runtime::{EventResult, KeyEvent, KeyPhase, Length, Node};

    #[derive(Default)]
    struct Recorder(Vec<&'static str>);
    impl Component for Recorder {
        xrack_runtime::component_capabilities!(InputRouter);

        fn render(&self) -> Node {
            Node::new("Window", None)
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }
    impl xrack_runtime::capabilities::InputRouter for Recorder {
        fn key_event_at(
            &mut self,
            scene: &Node,
            path: &[usize],
            _: KeyPhase,
            _: &KeyEvent,
        ) -> EventResult {
            self.0
                .push(scene.at_path(path).unwrap().static_element_id().unwrap());
            EventResult::Reject
        }
    }
    let box_node = |kind, id, width, height| {
        let mut node = Node::new(kind, Some(id));
        node.write_input("width", Length(width));
        node.write_input("height", Length(height));
        node
    };
    let mut scene = Node::new("Window", None);
    let mut background = box_node("FocusScope", "background", 480.0, 280.0);
    background.set_key_handlers(KeyPhase::CapturePressed.mask());
    let mut modal = box_node("Dialog", "modal", 320.0, 180.0);
    modal.write_input("open", true);
    let mut inside = box_node("FocusScope", "inside", 200.0, 80.0);
    inside.set_key_handlers(KeyPhase::CapturePressed.mask());
    inside.push_child(box_node("Button", "action", 100.0, 42.0));
    modal.push_child(inside);
    background.push_child(modal);
    scene.push_child(background);
    let layout = xrack_layout::layout(&scene, Size::new(480.0, 280.0), &mut FixedText);
    let mut input = Interaction::default();
    input.reconcile(&scene, &layout);
    assert_eq!(
        input.focused.as_ref().and_then(|target| target.id),
        Some("action")
    );
    let route = input.key_route(&scene, &layout).unwrap();
    let mut recorder = Recorder::default();
    assert_eq!(
        route.dispatch(
            &mut recorder,
            &scene,
            &layout,
            KeyPhase::CapturePressed,
            &KeyEvent::default()
        ),
        Some(EventResult::Reject)
    );
    assert_eq!(recorder.0, ["inside"]);
}

#[test]
fn application_window_places_chrome_around_scrollable_content_and_keeps_modal_geometry() {
    use navigation_ui::ApplicationWindowDemo;
    use xrack_layout::LayoutObservers;
    use xrack_runtime::Length;

    let mut ui = ApplicationWindowDemo::new();
    let mut input = Interaction::default();
    let mut observers = LayoutObservers::default();
    let prepare = |ui: &ApplicationWindowDemo, input: &Interaction, height| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(500.0, height),
            &mut FixedText,
            input,
        )
    };
    let (scene, layout) = prepare(&ui, &input, 340.0);
    assert_eq!(scene.kind, ItemKind::Window);
    assert!(scene.application_window);
    observers.sync(&scene, &layout);
    assert_eq!(
        layout.children[0].bounds,
        Rect::new(0.0, 302.0, 500.0, 38.0)
    );
    assert_eq!(
        layout.children[1].bounds,
        Rect::new(20.0, 98.0, 468.0, 186.0)
    );
    assert_eq!(layout.children[2].bounds, Rect::new(0.0, 0.0, 500.0, 32.0));
    assert_eq!(layout.children[3].bounds, Rect::new(0.0, 32.0, 500.0, 48.0));
    assert_eq!(
        xrack_layout::child_reading_order(&scene).collect::<Vec<_>>(),
        [2, 3, 1, 4, 0]
    );
    assert_eq!(
        (ui.get_body_width(), ui.get_body_height()),
        (Length(468.0), Length(186.0))
    );
    input.pointer_move(&scene, &layout, Point { x: 60.0, y: 190.0 });
    assert!(input.scroll_wheel(&layout, Point { x: 0.0, y: 28.0 }, false));
    assert_eq!(input.scroll_offsets().get(&[1][..]), Some(&28.0));
    let (_, scrolled) = prepare(&ui, &input, 340.0);
    assert_eq!(scrolled.children[3].bounds, layout.children[3].bounds);
    assert_eq!(scrolled.children[0].bounds, layout.children[0].bounds);

    ui.set_show_menu(false);
    ui.set_show_footer(false);
    let (scene, resized) = prepare(&ui, &input, 340.0);
    observers.sync(&scene, &resized);
    assert_eq!(
        resized.children[1].bounds,
        Rect::new(20.0, 66.0, 468.0, 262.0)
    );
    assert_eq!(ui.get_body_height(), Length(262.0));

    ui.set_dialog_open(true);
    let (_, modal) = prepare(&ui, &input, 340.0);
    assert_eq!(
        modal.children[4].bounds,
        Rect::new(130.0, 110.0, 240.0, 120.0)
    );
    ui.set_dialog_open(false);
    ui.set_show_menu(true);
    ui.set_show_footer(true);
    let (scene, tiny) = prepare(&ui, &input, 50.0);
    observers.sync(&scene, &tiny);
    assert_eq!(tiny.children[2].bounds.height, 32.0);
    assert_eq!(tiny.children[3].bounds.height, 18.0);
    assert_eq!(tiny.children[0].bounds.height, 0.0);
    assert_eq!(ui.get_body_height(), Length(0.0));

    ui.set_allow_close(false);
    assert!(!ui.close_requested());
    assert_eq!(ui.get_close_attempts(), 1);
    ui.set_allow_close(true);
    assert!(ui.close_requested());
    assert_eq!(ui.get_close_attempts(), 2);
}

#[test]
fn focus_scopes_use_instance_identity_and_restore_only_eligible_children() {
    use xrack_runtime::FocusRequests;
    fn focused_name<'a>(input: &Interaction, scene: &'a xrack_runtime::Node) -> Option<&'a str> {
        scene
            .at_path(&input.focused.as_ref()?.path)?
            .text("accessible-name")
    }

    let mut ui = FocusScopesDemo::new();
    let mut input = Interaction::default();
    let queue = FocusRequests::default();
    let prepare = |ui: &FocusScopesDemo, input: &mut Interaction| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(492.0, 272.0), &mut FixedText);
        input.reconcile(&scene, &layout);
        (scene, layout)
    };
    let dispatch = |ui: &mut FocusScopesDemo, id| {
        let _scope = queue.enter();
        assert!(ui.dispatch(id, "clicked"));
    };

    let (scene, layout) = prepare(&ui, &mut input);
    input.focus_next(&scene, &layout, false);
    assert_eq!(focused_name(&input, &scene), Some("Left Query"));
    input.focus_next(&scene, &layout, false);
    assert_eq!(focused_name(&input, &scene), Some("Right Query"));
    input.focus_next(&scene, &layout, true);
    assert_eq!(focused_name(&input, &scene), Some("Right Note"));

    dispatch(&mut ui, "jump-left");
    input.apply_focus_requests(&scene, &layout, queue.drain());
    assert_eq!(focused_name(&input, &scene), Some("Left Query"));
    input.pointer_move(&scene, &layout, Point { x: 44.0, y: 75.0 });
    input.pointer_press_in_scene(&scene, &layout);
    assert_eq!(focused_name(&input, &scene), Some("Left Note"));
    dispatch(&mut ui, "jump-right");
    input.apply_focus_requests(&scene, &layout, queue.drain());
    assert_eq!(focused_name(&input, &scene), Some("Right Note"));
    dispatch(&mut ui, "jump-left");
    input.apply_focus_requests(&scene, &layout, queue.drain());
    assert_eq!(focused_name(&input, &scene), Some("Left Note"));

    {
        let _scope = queue.enter();
        ui.invoke_clear_left();
    }
    input.apply_focus_requests(&scene, &layout, queue.drain());
    assert!(input.focused.is_none());

    let mut fresh = Interaction::default();
    dispatch(&mut ui, "disable-left");
    let (scene, layout) = prepare(&ui, &mut fresh);
    fresh.apply_focus_requests(&scene, &layout, queue.drain());
    assert_eq!(focused_name(&fresh, &scene), Some("Left Note"));
    dispatch(&mut ui, "jump-right");
    fresh.apply_focus_requests(&scene, &layout, queue.drain());
    dispatch(&mut ui, "jump-left");
    ui.set_left_visible(false);
    let (scene, layout) = prepare(&ui, &mut fresh);
    fresh.apply_focus_requests(&scene, &layout, queue.drain());
    assert_eq!(focused_name(&fresh, &scene), Some("Right Query"));
    ui.set_left_visible(true);
    ui.set_left_query_enabled(true);
    let (scene, layout) = prepare(&ui, &mut fresh);
    fresh.apply_focus_requests(&scene, &layout, queue.drain());
    assert_eq!(focused_name(&fresh, &scene), Some("Right Query"));
    dispatch(&mut ui, "jump-left");
    fresh.apply_focus_requests(&scene, &layout, queue.drain());
    assert_eq!(focused_name(&fresh, &scene), Some("Left Note"));

    let mut modal_scene = scene.as_ref().clone();
    let mut dialog = xrack_runtime::Node::new("Dialog", Some("modal"));
    dialog.write_input("open", true);
    modal_scene.push_child(dialog);
    let modal_layout = xrack_layout::layout(&modal_scene, Size::new(492.0, 272.0), &mut FixedText);
    fresh.reconcile(&modal_scene, &modal_layout);
    assert_eq!(
        fresh.focused.as_ref().and_then(|target| target.id),
        Some("modal")
    );
    dispatch(&mut ui, "jump-left");
    fresh.apply_focus_requests(&modal_scene, &modal_layout, queue.drain());
    assert_eq!(
        fresh.focused.as_ref().and_then(|target| target.id),
        Some("modal")
    );
}

#[test]
fn native_dialogs_snapshot_options_serialize_panels_and_discard_abandoned_results() {
    use xrack_runtime::{
        FileDialogMode, NativeDialogOptions, NativeDialogQueue, NativeDialogResult,
    };

    let mut first = FileDialogDemo::new();
    let mut second = FileDialogDemo::new();
    assert!(first.render_shared().native_dialogs().is_empty());
    first.set_start_directory("/workspace".into());
    first.invoke_choose(FileDialogMode::OpenFiles);
    let initial = first.render_shared();
    first.set_start_directory("/changed".into());
    first.invoke_choose(FileDialogMode::SaveFile);
    let first_scene = first.render_shared();
    assert_eq!(first_scene.native_dialogs(), initial.native_dialogs());
    assert!(
        first_scene
            .children
            .iter()
            .all(|node| node.kind != ItemKind::FileDialog)
    );

    second.invoke_choose(FileDialogMode::SaveFile);
    let second_scene = second.render_shared();
    let mut queue = NativeDialogQueue::default();
    queue.sync(&[
        &first_scene.native_dialogs()[0],
        &second_scene.native_dialogs()[0],
    ]);
    let request = queue.begin_next().unwrap();
    let NativeDialogOptions::File(options) = request.options.as_ref() else {
        panic!("expected a file dialog")
    };
    assert_eq!(options.mode, FileDialogMode::OpenFiles);
    assert_eq!(options.directory, "/workspace");
    assert!(options.file_name.is_empty());
    assert!(queue.is_active_request_live(request.id));
    assert!(!queue.is_active_request_live(second_scene.native_dialogs()[0].id()));
    assert!(queue.begin_next().is_none());
    assert!(!queue.complete(
        second_scene.native_dialogs()[0].id(),
        NativeDialogResult::Canceled
    ));

    queue.sync(&[&second_scene.native_dialogs()[0]]);
    assert!(request.is_abandoned());
    assert!(!queue.is_active_request_live(request.id));
    assert!(queue.complete(
        request.id,
        NativeDialogResult::Files(vec!["/stale.txt".into()])
    ));
    assert!(first.get_paths().is_empty());
    assert!(first.render_shared().native_dialogs().is_empty());

    let saving = queue.begin_next().unwrap();
    let NativeDialogOptions::File(options) = saving.options.as_ref() else {
        panic!("expected a file dialog")
    };
    assert_eq!(options.mode, FileDialogMode::SaveFile);
    assert_eq!(options.file_name, "notes.txt");
    assert!(queue.is_active_request_live(saving.id));
    assert!(queue.complete(
        saving.id,
        NativeDialogResult::Files(vec!["/notes.txt".into()])
    ));
    assert!(!queue.is_active_request_live(saving.id));
    assert_eq!(second.get_paths(), ["/notes.txt"]);
    assert_eq!(second.get_status(), "Selected");

    second.invoke_choose(FileDialogMode::SelectFolder);
    let scene = second.render_shared();
    queue.sync(&[&scene.native_dialogs()[0]]);
    let folder = queue.begin_next().unwrap();
    assert_ne!(folder.id, saving.id);
    assert!(!queue.complete(saving.id, NativeDialogResult::Canceled));
    assert!(queue.complete(folder.id, NativeDialogResult::Canceled));
    assert_eq!(second.get_paths(), ["/notes.txt"]);
    assert_eq!(second.get_status(), "Canceled");
}

#[test]
fn file_dialog_commits_paths_before_callbacks_and_preserves_the_last_accepted_result() {
    use xrack_runtime::{
        FileDialogMode, NativeDialogOptions, NativeDialogQueue, NativeDialogResult,
    };
    let mut ui = FileDialogDemo::new();
    let mut queue = NativeDialogQueue::default();
    assert!(!ui.get_pending());
    assert!(ui.get_paths().is_empty());
    assert!(ui.get_first_path().is_empty());
    ui.invoke_choose(FileDialogMode::SelectFolders);
    assert!(ui.get_pending());
    let scene = ui.render_shared();
    let registration = scene.native_dialogs()[0].clone();
    queue.sync(&[&registration]);
    let request = queue.begin_next().unwrap();
    let NativeDialogOptions::File(options) = request.options.as_ref() else {
        panic!("expected FileDialog")
    };
    assert_eq!(options.mode, FileDialogMode::SelectFolders);
    let paths = ["/workspace/design", "/workspace/src"];
    assert!(queue.complete(
        request.id,
        NativeDialogResult::Files(paths.map(str::to_owned).into())
    ));
    assert!(!ui.get_pending());
    assert_eq!(ui.get_paths(), paths);
    assert_eq!(ui.get_first_path(), paths[0]);
    assert_eq!(ui.get_callback_path(), paths[0]);
    assert_eq!(ui.get_status(), "Selected");

    for result in [
        NativeDialogResult::Canceled,
        NativeDialogResult::Failed("Panel unavailable".into()),
    ] {
        ui.invoke_choose(FileDialogMode::OpenFile);
        assert!(ui.get_pending());
        assert!(
            !registration
                .clone()
                .deliver(NativeDialogResult::Files(vec!["/stale".into()]))
        );
        assert!(ui.get_pending());
        let scene = ui.render_shared();
        queue.sync(&[&scene.native_dialogs()[0]]);
        let request = queue.begin_next().unwrap();
        assert!(queue.complete(request.id, result));
        assert!(!ui.get_pending());
        assert_eq!(ui.get_paths(), paths);
    }
    ui.invoke_choose(FileDialogMode::SelectFolders);
    let scene = ui.render_shared();
    queue.sync(&[&scene.native_dialogs()[0]]);
    let request = queue.begin_next().unwrap();
    queue.sync(&[]);
    assert!(queue.complete(
        request.id,
        NativeDialogResult::Files(vec!["/abandoned".into()])
    ));
    assert!(!ui.get_pending());
    assert_eq!(ui.get_paths(), paths);
}

#[test]
fn modal_popup_blocks_background_controls_and_dismisses_with_escape() {
    let mut ui = PopupDemo::new();
    ui.set_modal(true);
    let mut driver = UiDriver::new(ui, FixedText, Size::new(480.0, 300.0));
    driver.click("filter-anchor");
    assert_eq!(driver.focused(), Some("query-field"));
    assert!(!driver.can_hit("background-action"));
    driver.escape();
    assert!(!driver.component().get_filters_open());
    assert_eq!(driver.component().get_background_clicks(), 0);
    assert_eq!(driver.focused(), Some("filter-anchor"));
}

#[test]
fn standard_dialog_buttons_apply_reset_help_discard_and_restore_focus() {
    let mut driver = UiDriver::new(
        StandardDialogDemo::new(),
        FixedText,
        Size::new(620.0, 380.0),
    );
    driver.click("open-standard");
    assert_eq!(driver.focused(), Some("setting-name"));
    assert_eq!(xrack_runtime::button_text(driver.node("save")), "Save");
    driver.fill_focused("Applied");
    driver.click("apply");
    assert!(driver.component().get_settings_open());
    assert_eq!(driver.component().get_applies(), 1);
    assert_eq!(driver.component().get_saved(), "Applied");
    driver.click("setting-name");
    driver.fill_focused("Uncommitted");
    driver.click("reset");
    assert_eq!(driver.component().get_resets(), 1);
    assert_eq!(driver.component().get_draft(), "Applied");
    driver.click("help");
    assert_eq!(driver.component().get_helps(), 1);
    assert!(driver.component().get_settings_open());
    driver.click("discard");
    assert!(!driver.component().get_settings_open());
    assert_eq!(driver.component().get_discards(), 1);
    assert_eq!(driver.component().get_saved(), "Applied");
    assert_eq!(driver.component().get_rejects(), 0);
    assert_eq!(driver.focused(), Some("open-standard"));
    driver.click("open-standard");
    driver.click("save");
    assert_eq!(driver.component().get_accepts(), 1);
    assert!(!driver.component().get_settings_open());
    driver.click("open-standard");
    driver.escape();
    assert_eq!(driver.component().get_rejects(), 1);
    assert_eq!(driver.component().get_discards(), 1);
}

#[test]
fn page_keeps_chrome_fixed_and_tabs_in_visual_order() {
    let component = PageDemo::new();
    let viewport = Size::new(360.0, 240.0);
    let scene = component.render_shared();
    let page = &scene.children[0];
    assert_eq!(page.element_id(), Some("settings"));
    let mut input = Interaction::default();
    let frame = xrack_layout::layout_with_input(&scene, viewport, &mut FixedText, &input);
    let [footer, content, header] = frame.children[0].children.as_slice() else {
        panic!("expected three page regions")
    };
    assert_eq!(header.bounds.x, 0.0);
    assert_eq!(header.bounds.width, viewport.width);
    assert!(
        header.bounds.height >= 40.0,
        "header uses toolbar's preferred height"
    );
    assert_eq!(footer.bounds, Rect::new(0.0, 196.0, 360.0, 44.0));
    assert_eq!(content.bounds.x, 12.0);
    assert_eq!(content.bounds.y, header.bounds.height + 18.0);
    assert_eq!(content.bounds.width, 336.0);
    assert!((content.bounds.y + content.bounds.height - (footer.bounds.y - 18.0)).abs() < 0.001);
    assert!((content.bounds.height - content.clip.height).abs() < 0.001);
    input.pointer_move(
        &scene,
        &frame,
        Point {
            x: 240.0,
            y: content.bounds.y + 50.0,
        },
    );
    assert!(input.scroll_y(&frame, 100.0));
    let scrolled = xrack_layout::layout_with_input(&scene, viewport, &mut FixedText, &input);
    assert_eq!(scrolled.children[0].children[0].bounds, footer.bounds);
    assert_eq!(scrolled.children[0].children[2].bounds, header.bounds);
    assert_eq!(
        scrolled.children[0].children[1].scroll.unwrap().offset,
        100.0
    );

    let mut driver = UiDriver::new(component, FixedText, viewport);
    for id in ["header-action", "option", "save"] {
        driver.tab();
        assert_eq!(driver.focused(), Some(id));
    }
    driver.click("save");
    assert_eq!(driver.component().get_saves(), 1);
    driver.click("header-action");
    assert!(!driver.component().get_show_header());
    driver.tab();
    assert_eq!(driver.focused(), Some("option"));
}

#[test]
fn checkable_group_box_keeps_content_and_skips_it_when_tabbing_or_triggering_shortcuts() {
    let mut driver = UiDriver::new(GroupBoxDemo::new(), FixedText, Size::new(470.0, 376.0));
    driver.tab();
    assert_eq!(driver.focused(), Some("delivery"));
    driver.tab();
    assert_eq!(driver.focused(), Some("address-field"));
    driver.click("delivery");
    assert!(!driver.component().get_active());
    assert!(!driver.component().get_last_active());
    assert_eq!(driver.component().get_group_changes(), 1);
    assert!(!driver.can_hit("address-field"));
    assert!(!driver.menu_shortcut("Primary+Shift+P".parse().unwrap()));
    driver.tab();
    assert_eq!(driver.focused(), Some("audit-toggle"));

    driver.click("delivery");
    assert!(driver.component().get_last_active());
    assert_eq!(
        driver.node("address-field").text("text"),
        Some("notify@example.invalid")
    );
    driver.tab();
    assert_eq!(driver.focused(), Some("address-field"));
    assert!(driver.menu_shortcut("Primary+Shift+P".parse().unwrap()));
    assert!(driver.component().get_preview_open());
}

#[test]
fn tab_bar_reveals_offscreen_tabs_and_shares_selection_with_swipe_view() {
    let mut driver = UiDriver::new(TabBarDemo::new(), FixedText, Size::new(536.0, 318.0));
    driver.tab();
    assert_eq!(driver.focused(), Some("overview-tab"));
    assert!(driver.navigate(NavigationKey::Right));
    assert_eq!(driver.component().get_page(), 3);
    assert_eq!(driver.focused(), Some("reports-tab"));
    assert!(driver.navigate(NavigationKey::End));
    assert_eq!(driver.component().get_page(), 5);
    assert_eq!(driver.focused(), Some("preferences-tab"));
    assert!(driver.can_hit("preferences-tab"));
    assert!(
        driver
            .input()
            .horizontal_scroll_offsets()
            .values()
            .any(|&offset| offset > 0.0)
    );
    let pages = &driver.node("workspace").children;
    assert!(pages[0].children.is_empty());
    assert!(!pages[5].children.is_empty());

    assert!(driver.navigate(NavigationKey::Home));
    assert_eq!(driver.component().get_page(), 0);
    driver.click("reports-tab");
    assert_eq!(driver.component().get_page(), 3);
    assert_eq!(driver.component().get_changes(), 4);

    driver.tab();
    assert_eq!(driver.focused(), Some("workspace"));
    driver.tab();
    assert!(driver.navigate(NavigationKey::End));
    assert_eq!(driver.component().get_filter(), 2);
    assert_eq!(driver.component().get_page(), 3);
    assert_eq!(
        driver.node("filters-bar").children[2].text("text"),
        Some("Favorites")
    );
}

#[test]
fn button_group_uses_one_tab_stop_and_keeps_values_and_slots_when_options_change() {
    let mut driver = UiDriver::new(GroupedRadiosDemo::new(), FixedText, Size::new(540.0, 280.0));
    assert!(driver.node("balanced").boolean("checked", false));
    driver.update(|ui| ui.set_balanced_label("Recommended".into()));
    assert_eq!(driver.node("balanced").text("text"), Some("Recommended"));
    assert!(driver.node("balanced").boolean("checked", false));
    driver.tab();
    assert_eq!(driver.focused(), Some("balanced"));
    assert!(driver.navigate(NavigationKey::Right));
    assert_eq!(driver.focused(), Some("fast"));
    assert_eq!(driver.component().get_mode(), "fast");
    assert!(driver.navigate(NavigationKey::Down));
    assert_eq!(driver.focused(), Some("audit"));
    assert_eq!(driver.component().get_last_mode(), "audit");
    driver.update(|ui| ui.set_show_audit(false));
    assert_eq!(driver.component().get_mode(), "audit");
    assert_eq!(driver.focused(), Some("fast"));
    driver.update(|ui| ui.set_show_audit(true));
    assert!(driver.node("audit").boolean("checked", false));
    driver.update(|ui| ui.set_can_audit(false));
    assert!(driver.navigate(NavigationKey::Right));
    assert_eq!(driver.focused(), Some("balanced"));
    assert_eq!(driver.component().get_mode(), "balanced");
    driver.tab();
    assert_eq!(driver.focused(), Some("high-quality"));
    driver.update(|ui| ui.set_show_high(false));
    assert_eq!(driver.component().get_quality(), 1);
    assert_eq!(driver.focused(), Some("low-quality"));
    driver.click("ultra-quality");
    assert_eq!(driver.component().get_quality(), 2);
    assert_eq!(driver.component().get_mode(), "balanced");
    driver.update(|ui| ui.set_mode_enabled(false));
    assert!(!driver.can_hit("fast"));
    assert!(driver.can_hit("ultra-quality"));
}

#[test]
fn tooltip_delay_timeout_and_edge_placement_use_the_same_layout() {
    let mut ui = TooltipDemo::new();
    let viewport = Size::new(510.0, 260.0);
    let render = |ui: &TooltipDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = render(&ui, &input);
    assert!(!layout.at_path(&[1, 0]).unwrap().visible);
    let now = Instant::now();
    let tick = |ms| now + Duration::from_millis(ms);
    input.pointer_move(&scene, &layout, Point { x: 35.0, y: 75.0 });
    assert!(!input.update_tooltip(&scene, &layout, now));
    assert_eq!(input.tooltip_deadline(), Some(tick(500)));
    input.pointer_move(&scene, &layout, Point { x: 40.0, y: 80.0 });
    assert!(!input.update_tooltip(&scene, &layout, tick(499)));
    assert_eq!(input.tooltip_deadline(), Some(tick(500)));
    assert!(input.update_tooltip(&scene, &layout, tick(500)));
    assert_eq!(input.tooltip_deadline(), Some(tick(2000)));
    assert_eq!(
        input
            .tooltip_popup(&scene, &layout)
            .unwrap()
            .node
            .text("text"),
        Some("Delayed tooltip")
    );

    ui.set_note("实时更新".into());
    let (scene, layout) = render(&ui, &input);
    assert!(!input.update_tooltip(&scene, &layout, tick(600)));
    assert_eq!(
        input
            .tooltip_popup(&scene, &layout)
            .unwrap()
            .node
            .text("text"),
        Some("实时更新")
    );
    assert!(input.update_tooltip(&scene, &layout, tick(2000)));
    assert!(input.tooltip_popup(&scene, &layout).is_none());
    assert!(!input.update_tooltip(&scene, &layout, tick(4000)));
    assert_eq!(input.tooltip_deadline(), None);

    let point = Point { x: 480.0, y: 225.0 };
    input.pointer_move(&scene, &layout, point);
    assert!(!input.update_tooltip(&scene, &layout, tick(4100)));
    assert!(input.update_tooltip(&scene, &layout, tick(4400)));
    let popup = input.tooltip_popup(&scene, &layout).unwrap();
    assert_eq!(popup.node.children[0].kind, ItemKind::VerticalLayout);
    let viewport = Rect::new(0.0, 0.0, viewport.width, viewport.height);
    let (surface, popup_layout) = layout_tooltip(popup, viewport, &mut FixedText);
    assert_eq!(
        surface.children[0].children[0].text("text"),
        Some("Preview info")
    );
    assert!(popup_layout.bounds.width > 0.0 && popup_layout.bounds.height > 0.0);
    assert_eq!(popup_layout.bounds.intersect(viewport), popup_layout.bounds);
    assert!(popup_layout.bounds.y + popup_layout.bounds.height < point.y);
    assert!(input.pointer_leave());
    assert!(input.tooltip_popup(&scene, &layout).is_none());
}

#[test]
fn tooltip_focus_and_modal_scope_keep_background_hints_hidden() {
    let mut ui = TooltipDemo::new();
    let viewport = Size::new(510.0, 260.0);
    let render = |ui: &TooltipDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, layout) = render(&ui, &input);
    let now = Instant::now();
    let tick = |ms| now + Duration::from_millis(ms);
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().id, Some("action"));
    input.update_tooltip(&scene, &layout, now);
    assert!(input.update_tooltip(&scene, &layout, tick(500)));
    assert!(input.tooltip_popup(&scene, &layout).is_some());
    assert!(input.dismiss_tooltip());
    assert!(!input.update_tooltip(&scene, &layout, tick(501)));
    assert!(input.tooltip_popup(&scene, &layout).is_none());

    input.pointer_move(&scene, &layout, Point { x: 35.0, y: 75.0 });
    input.update_tooltip(&scene, &layout, tick(600));
    assert!(input.update_tooltip(&scene, &layout, tick(1100)));
    ui.set_dialog_open(true);
    let (scene, layout) = render(&ui, &input);
    assert!(input.tooltip_popup(&scene, &layout).is_none());
    input.reconcile(&scene, &layout);
    assert!(input.update_tooltip(&scene, &layout, tick(1101)));
    assert_eq!(input.tooltip_deadline(), None);
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().id, Some("done"));
    input.update_tooltip(&scene, &layout, tick(1200));
    assert!(input.update_tooltip(&scene, &layout, tick(1300)));
    assert_eq!(
        input
            .tooltip_popup(&scene, &layout)
            .unwrap()
            .node
            .text("text"),
        Some("Close dialog")
    );
}

#[test]
fn fill_split_keeps_resized_side_lengths_and_restores_them_by_pane_id() {
    use split_ui::FillSplitDemo;

    let mut ui = FillSplitDemo::new();
    let mut input = Interaction::default();
    let layout_for = |ui: &FillSplitDemo, width, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(width, 320.0),
            &mut FixedText,
            input,
        )
    };
    let widths = |layout: &xrack_layout::LayoutNode| {
        let view = layout.at_path(&[0, 2]).unwrap();
        std::array::from_fn::<_, 3, _>(|slot| view.children[slot].bounds.width)
    };
    let (scene, layout) = layout_for(&ui, 680.0, &input);
    assert_eq!(widths(&layout), [120.0, 356.0, 160.0]);
    let (_, wide) = layout_for(&ui, 880.0, &input);
    assert_eq!(widths(&wide), [120.0, 556.0, 160.0]);

    let handle = input
        .accessibility_target(&scene, &layout, &[0, 2, 3])
        .unwrap();
    input.focus_target(&scene, &layout, handle);
    let resize = input
        .split_key(&scene, &layout, NavigationKey::Right)
        .unwrap();
    let sizes = resize.sizes.as_ref().unwrap();
    assert_eq!(sizes.as_slice(), &[(0, 128.0), (1, 348.0)]);
    assert!(!ui.resize_split_at(&scene, &resize.path, &resize.weights));
    assert!(ui.resize_split_sizes_at(&scene, &resize.path, sizes));
    assert!(!ui.resize_split_sizes_at(&scene, &resize.path, sizes));
    assert_eq!(ui.get_edits(), 1);
    let (_, resized) = layout_for(&ui, 880.0, &input);
    assert_eq!(widths(&resized), [128.0, 548.0, 160.0]);
    let (_, narrow) = layout_for(&ui, 390.0, &input);
    let [left, center, right] = widths(&narrow);
    assert!(left >= 80.0 && right >= 100.0);
    assert_eq!(center, 130.0);
    assert!((left + center + right - 346.0).abs() < 0.01);
    let saved = ui.save_split_state("work").unwrap();
    assert!(saved.starts_with("xrack-split/2;"));
    assert!(saved.contains(";sidebar=128"));
    assert!(saved.contains(";inspector=-"));
    let mut restored = FillSplitDemo::new();
    assert!(
        !restored.restore_split_state("work", &saved.replacen("xrack-split/2", "xrack-split/1", 1))
    );
    assert!(restored.restore_split_state("work", &saved));
    let (_, restored_layout) = layout_for(&restored, 680.0, &input);
    assert_eq!(widths(&restored_layout), [128.0, 348.0, 160.0]);
    restored.set_show_editor(false);
    let (_, fallback) = layout_for(&restored, 680.0, &input);
    assert_eq!(widths(&fallback), [128.0, 0.0, 516.0]);

    restored.set_show_editor(true);
    let (scene, narrow) = layout_for(&restored, 390.0, &input);
    let before = widths(&narrow);
    let handle = input
        .accessibility_target(&scene, &narrow, &[0, 2, 3])
        .unwrap();
    input.focus_target(&scene, &narrow, handle);
    let resize = input
        .split_key(&scene, &narrow, NavigationKey::Left)
        .unwrap();
    let sizes = resize.sizes.as_deref().unwrap();
    assert_eq!(sizes.len(), 3);
    assert!(restored.resize_split_sizes_at(&scene, &resize.path, sizes));
    let (_, narrow) = layout_for(&restored, 390.0, &input);
    assert_eq!(
        widths(&narrow),
        [before[0] - 8.0, before[1] + 8.0, before[2]]
    );
}

#[test]
fn split_demo_can_save_and_restore_its_layout_from_dsl_callbacks() {
    let mut ui = UiDriver::new(SplitDemo::new(), FixedText, Size::new(760.0, 420.0));
    ui.click("save-layout");
    let saved = ui.component().get_saved_layout();
    assert_eq!(saved, ui.component().save_split_state("work").unwrap());
    ui.update(|view| {
        assert!(view.restore_split_state(
            "work",
            "xrack-split/1;navigation=0.4;preview-pane=0.2;detail=0.4",
        ));
    });
    assert_ne!(ui.component().save_split_state("work").unwrap(), saved);
    ui.click("restore-layout");
    assert_eq!(ui.component().save_split_state("work").unwrap(), saved);
}

#[test]
fn drawer_and_dialog_restore_focus_in_open_order() {
    let mut ui = UiDriver::new(DialogDemo::new(), FixedText, Size::new(640.0, 390.0));
    assert!(ui.node("drawer").children.is_empty());
    ui.click("drawer-opener");
    assert_eq!(ui.focused(), Some("drawer-rename"));
    assert!(!ui.can_hit("background-action"));
    ui.tab();
    assert_eq!(ui.focused(), Some("drawer-close"));
    ui.tab();
    assert_eq!(ui.focused(), Some("drawer-rename"));
    ui.click("drawer-rename");
    assert_eq!(ui.focused(), Some("name-field"));
    assert!(ui.node("drawer").is_visible());
    assert!(!ui.can_hit("drawer-close"));
    ui.escape();
    assert_eq!(ui.focused(), Some("drawer-rename"));
    assert!(ui.can_hit("drawer-close"));
    ui.escape();
    assert_eq!(ui.focused(), Some("drawer-opener"));
    assert!(ui.can_hit("background-action"));
    assert!(ui.node("drawer").children.is_empty());
}

#[test]
fn navigation_stack_restores_focus_and_page_state_through_replace_and_pop() {
    let mut ui = UiDriver::new(StackDemo::new(), FixedText, Size::new(590.0, 324.0));
    let routes = |ui: &UiDriver<StackDemo, FixedText>| {
        ui.node("navigation")
            .stack_view()
            .snapshot
            .as_ref()
            .unwrap()
            .routes()
            .to_vec()
    };
    assert_eq!(routes(&ui), ["overview"]);
    assert!(ui.node("details").children.is_empty());
    ui.click("overview-next");
    assert_eq!(routes(&ui), ["overview", "details"]);
    assert_eq!(ui.focused(), Some("add"));
    ui.click("add");
    ui.click("detail-next");
    assert_eq!(routes(&ui), ["overview", "details", "review"]);
    assert!(ui.node("details").children.is_empty());
    assert_eq!(ui.focused(), Some("review-replace"));
    ui.click("review-replace");
    assert_eq!(routes(&ui), ["overview", "details", "summary"]);
    assert_eq!(ui.focused(), Some("summary-back"));
    assert!(ui.back());
    assert_eq!(routes(&ui), ["overview", "details"]);
    assert_eq!(ui.focused(), Some("detail-next"));
    assert_eq!(
        ui.node("detail-counter").children[0].text("text"),
        Some("Page count:1")
    );
    assert!(ui.back());
    assert_eq!(ui.focused(), Some("overview-next"));
    assert!(!ui.back());

    ui.click("overview-next");
    ui.click("detail-next");
    ui.click("review-home");
    assert_eq!(routes(&ui), ["overview"]);
    assert_eq!(ui.focused(), Some("overview-next"));
}

#[test]
fn stack_page_guards_keep_an_inactive_draft_and_deliver_lifecycle_after_commit() {
    let mut ui = UiDriver::new(StackGuardDemo::new(), FixedText, Size::new(560.0, 360.0));
    assert_eq!(ui.component().get_lifecycle(), "");
    assert_eq!(ui.component().get_editor_index(), -1);
    assert!(!ui.component().get_editor_active());

    ui.click("edit-note");
    assert_eq!(ui.component().get_editor_index(), 1);
    assert!(ui.component().get_editor_active());
    assert_eq!(
        ui.component().get_lifecycle(),
        " home deactivated editor activated changed editor 2"
    );
    assert_eq!(ui.focused(), Some("note-field"));
    ui.fill_focused("未保存的笔记");
    let editing = ui.component().stack_snapshot("navigation").unwrap();
    assert!(!ui.back());
    assert!(ui.node("confirm-leave").is_visible());
    assert_eq!(ui.component().get_last_destination(), "home");
    assert!(ui.component().get_last_removing());
    assert!(std::sync::Arc::ptr_eq(
        &editing,
        &ui.component().stack_snapshot("navigation").unwrap()
    ));
    assert_eq!(ui.component().get_changes(), 1);
    ui.click("keep-editing");
    assert_eq!(ui.focused(), Some("note-field"));

    ui.click("note-preview");
    assert_eq!(ui.component().get_last_destination(), "preview");
    assert!(!ui.component().get_last_removing());
    assert!(!ui.component().get_editor_active());
    assert_eq!(ui.component().get_editor_index(), 1);
    assert_eq!(ui.component().get_draft(), "未保存的笔记");
    assert!(ui.node("editor").children.is_empty());

    let previewing = ui.component().stack_snapshot("navigation").unwrap();
    ui.click("preview-home");
    assert!(ui.node("confirm-leave").is_visible());
    assert!(std::sync::Arc::ptr_eq(
        &previewing,
        &ui.component().stack_snapshot("navigation").unwrap()
    ));
    assert_eq!(ui.component().get_changes(), 2);
    assert_eq!(
        ui.component().get_lifecycle(),
        " home deactivated editor activated changed editor 2 editor deactivated preview activated changed preview 3"
    );

    ui.click("discard-note");
    assert_eq!(ui.component().get_editor_index(), -1);
    assert_eq!(ui.component().get_draft(), ui.component().get_saved());
    assert_eq!(ui.component().get_changes(), 3);
    assert_eq!(
        ui.component().get_lifecycle(),
        " home deactivated editor activated changed editor 2 editor deactivated preview activated changed preview 3 preview deactivated preview removed editor removed home activated changed home 1"
    );
    assert_eq!(
        ui.node("route-status").text("text"),
        Some("Current page home · Edit page index -1")
    );
    assert!(ui.node("preview").children.is_empty());
    assert!(!ui.node("confirm-leave").is_visible());
}

#[test]
fn rust_can_veto_a_navigation_through_a_page_guard_alias() {
    use xrack_runtime::StackNavigation;

    let mut ui = StackGuardDemo::new();
    assert!(ui.navigate_stack("navigation", StackNavigation::Push("editor")));
    assert!(ui.navigate_stack("navigation", StackNavigation::Push("preview")));
    let current = ui.stack_snapshot("navigation").unwrap();
    ui.on_can_leave_preview(|destination, removing| {
        assert_eq!(destination, "editor");
        assert!(removing);
        false
    });
    assert!(!ui.navigate_stack("navigation", StackNavigation::Pop));
    assert!(std::sync::Arc::ptr_eq(
        &current,
        &ui.stack_snapshot("navigation").unwrap()
    ));
    ui.on_can_leave_preview(|_, _| true);
    assert!(ui.navigate_stack("navigation", StackNavigation::Pop));
    assert!(ui.get_editor_active());
}

#[test]
fn stack_status_and_back_button_bind_to_live_routes() {
    let viewport = Size::new(590.0, 324.0);
    let mut linked = StackDemo::new();
    linked.set_start_route("summary".into());
    let mut ui = UiDriver::new(linked, FixedText, viewport);
    assert_eq!(
        ui.node("stack-status").text("text"),
        Some("Top of stack summary · Depth 1 · Navigation 0 times")
    );
    assert!(!ui.can_hit("summary-back"));

    let mut invalid_path = StackDemo::new();
    invalid_path.set_preview_path(vec!["overview".into(), "details".into(), "missing".into()]);
    let mut ui = UiDriver::new(invalid_path, FixedText, viewport);
    ui.click("overview-deep-link");
    assert_eq!(
        ui.node("stack-status").text("text"),
        Some("Top of stack overview · Depth 1 · Navigation 0 times")
    );

    let mut ui = UiDriver::new(StackDemo::new(), FixedText, viewport);
    ui.click("overview-deep-link");
    assert_eq!(
        ui.node("navigation")
            .stack_view()
            .snapshot
            .as_ref()
            .unwrap()
            .routes(),
        ["overview", "details", "review"]
    );
    assert_eq!(
        ui.node("stack-status").text("text"),
        Some("Top of stack review · Depth 3 · Navigation 1 times")
    );
    assert!(ui.node("details").children.is_empty());
    ui.click("review-home");
    assert_eq!(
        ui.node("stack-status").text("text"),
        Some("Top of stack overview · Depth 1 · Navigation 2 times")
    );
    assert_eq!(ui.focused(), Some("overview-deep-link"));
}

#[test]
fn menu_bar_skips_disabled_items_and_navigates_submenus() {
    let mut ui = UiDriver::new(MenuDemo::new(), FixedText, Size::new(620.0, 366.0));
    ui.tab();
    assert_eq!(ui.focused(), Some("file-menu"));
    ui.menu_key(MenuKey::Down);
    assert_eq!(ui.menus().len(), 1);
    assert!(!ui.click_menu_row("Import"));
    assert_eq!(ui.node("status").text("text"), Some("Choose a command"));
    ui.menu_key(MenuKey::Down);
    ui.menu_key(MenuKey::Right);
    assert_eq!(ui.menus().len(), 2);
    ui.menu_key(MenuKey::Escape);
    assert_eq!(ui.menus().len(), 1);
    ui.menu_key(MenuKey::Right);
    ui.menu_key(MenuKey::End);
    ui.menu_key(MenuKey::Accept);
    assert_eq!(ui.node("status").text("text"), Some("Image exported"));
    assert!(ui.menus().is_empty());
    assert_eq!(ui.focused(), Some("file-menu"));

    ui.click("view-menu");
    assert!(ui.click_menu_row("Show grid"));
    assert!(ui.node("grid-item").boolean("checked", false));
    assert_eq!(ui.node("status").text("text"), Some("Grid shown"));
    ui.click("file-menu");
    ui.click("background-button");
    assert!(ui.menus().is_empty());
    assert_eq!(
        ui.node("background-button").text("text"),
        Some("Background count · 0")
    );
    ui.click("background-button");
    assert_eq!(
        ui.node("background-button").text("text"),
        Some("Background count · 1")
    );
}

#[test]
fn shortcuts_share_actions_and_respect_sequence_focus_and_modal_scope() {
    let mut ui = ShortcutDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(532.0, 344.0);
    let now = Instant::now();
    let press = |ui: &mut ShortcutDemo, input: &mut Interaction, key: &str, repeat, when| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
        input.reconcile(&scene, &layout);
        let result = input.shortcut_press(&scene, &layout, key.parse().unwrap(), repeat, when);
        let events: &[_] = match &result {
            ShortcutOutcome::Activate(event) => std::slice::from_ref(event),
            ShortcutOutcome::Ambiguous(events) => events,
            _ => &[],
        };
        for event in events {
            assert!(ui.control_at(&scene, &event.path, event.action));
        }
        result
    };
    assert_eq!(
        press(&mut ui, &mut input, "Primary+K", false, now),
        ShortcutOutcome::Consumed
    );
    assert_eq!(
        press(&mut ui, &mut input, "Primary+K", true, now),
        ShortcutOutcome::Consumed
    );
    assert!(matches!(
        press(&mut ui, &mut input, "Primary+P", false, now),
        ShortcutOutcome::Activate(_)
    ));
    assert_eq!(ui.get_commands(), 1);
    assert!(matches!(
        press(&mut ui, &mut input, "F9", false, now),
        ShortcutOutcome::Activate(_)
    ));
    assert_eq!(
        ui.get_commands(),
        2,
        "the linked menu and shortcut invoke one Action"
    );
    assert_eq!(
        press(&mut ui, &mut input, "F9", true, now),
        ShortcutOutcome::Consumed
    );
    press(&mut ui, &mut input, "Primary+K", false, now);
    assert_eq!(
        press(
            &mut ui,
            &mut input,
            "Primary+P",
            false,
            now + Duration::from_secs(2)
        ),
        ShortcutOutcome::Unmatched
    );
    press(&mut ui, &mut input, "Primary+K", false, now);
    ui.set_command_enabled(false);
    assert_eq!(
        press(&mut ui, &mut input, "Primary+P", false, now),
        ShortcutOutcome::Unmatched
    );
    assert_eq!(ui.get_commands(), 2);
    assert!(matches!(
        press(&mut ui, &mut input, "F7", true, now),
        ShortcutOutcome::Activate(_)
    ));
    assert_eq!(ui.get_repeats(), 1);

    assert_eq!(
        press(&mut ui, &mut input, "F8", false, now),
        ShortcutOutcome::Unmatched
    );
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    let entry = [4, 3, 0];
    assert_eq!(scene.at_path(&entry).unwrap().element_id(), Some("entry"));
    input.accessibility_focus(input.accessibility_target(&scene, &layout, &entry).unwrap());
    assert!(matches!(
        press(&mut ui, &mut input, "F8", false, now),
        ShortcutOutcome::Activate(_)
    ));
    assert_eq!(ui.get_focused_hits(), 1);

    ui.set_conflict(true);
    let conflict = press(&mut ui, &mut input, "F6", false, now);
    assert!(matches!(conflict, ShortcutOutcome::Ambiguous(events) if events.len() == 2));
    assert_eq!(ui.get_conflicts(), 2);
    assert_eq!(ui.get_window_hits(), 0);

    ui.set_dialog_open(true);
    assert!(matches!(
        press(&mut ui, &mut input, "F6", false, now),
        ShortcutOutcome::Activate(_)
    ));
    assert_eq!(ui.get_dialog_hits(), 1);
    assert_eq!(ui.get_window_hits(), 0);
    assert_eq!(
        press(&mut ui, &mut input, "F8", false, now),
        ShortcutOutcome::Unmatched
    );
}

#[test]
fn menu_shortcuts_dispatch_in_the_active_scope_and_ignore_conflicts() {
    let viewport = Size::new(620.0, 366.0);
    let mut ui = UiDriver::new(MenuDemo::new(), FixedText, viewport);
    let new = "Primary+N".parse().unwrap();
    let grid = "Primary+G".parse().unwrap();
    let context = "Primary+R".parse().unwrap();

    assert!(ui.menu_shortcut(new));
    assert_eq!(ui.node("status").text("text"), Some("Created"));
    assert!(!ui.menu_shortcut("Primary+I".parse().unwrap()));
    assert!(!ui.menu_shortcut("Primary+E".parse().unwrap()));
    assert!(ui.menu_shortcut("shift+primary+e".parse().unwrap()));
    assert_eq!(ui.node("status").text("text"), Some("Image exported"));
    assert!(ui.menu_shortcut(grid));
    assert!(ui.node("grid-item").boolean("checked", false));
    assert_eq!(ui.node("status").text("text"), Some("Grid shown"));

    assert!(!ui.menu_shortcut(context));
    assert!(ui.context_menu("workspace"));
    assert!(!ui.menu_shortcut(new));
    assert!(ui.menu_shortcut(context));
    assert!(ui.menus().is_empty());
    assert_eq!(ui.node("status").text("text"), Some("Workspace refreshed"));

    ui.click("dialog-button");
    assert!(!ui.menu_shortcut(new));
    assert!(!ui.menu_shortcut(context));
    assert!(ui.keyboard_context_menu());
    assert!(ui.menu_shortcut(context));
    assert_eq!(ui.node("status").text("text"), Some("Properties checked"));
    assert_eq!(ui.focused(), Some("inspector-area"));
    ui.escape();
    assert!(ui.menu_shortcut(new));

    let mut demo = MenuDemo::new();
    demo.set_new_shortcut("Primary+G".into());
    let mut conflict = UiDriver::new(demo, FixedText, viewport);
    assert!(!conflict.menu_shortcut(grid));
    assert!(!conflict.menu_shortcut(new));
    assert!(!conflict.node("grid-item").boolean("checked", false));
    assert_eq!(
        conflict.node("status").text("text"),
        Some("Choose a command")
    );
}

#[test]
fn action_shares_state_across_presentations_and_rejects_stale_activation() {
    let viewport = Size::new(620.0, 366.0);
    let shortcut = "Primary+G".parse().unwrap();
    let mut ui = UiDriver::new(MenuDemo::new(), FixedText, viewport);
    assert_eq!(
        ui.scene().children.len(),
        1,
        "Action does not occupy a scene slot"
    );
    assert_eq!(ui.node("grid-button").kind, ItemKind::ToolButton);
    assert!(ui.node("grid-button").image("icon").is_some());
    let identity = ui.node("grid-button").button_view().action.unwrap();
    assert_eq!(ui.node("grid-item").button_view().action, Some(identity));
    ui.click("grid-button");
    assert!(ui.node("grid-item").boolean("checked", false));
    assert_eq!(ui.component().get_grid_activations(), 1);
    assert!(ui.menu_shortcut(shortcut));
    assert!(!ui.node("grid-button").boolean("checked", true));
    assert_eq!(ui.component().get_grid_activations(), 2);
    ui.click("view-menu");
    assert!(ui.click_menu_row("Show grid"));
    assert!(ui.node("grid-button").boolean("checked", false));
    assert_eq!(ui.component().get_grid_activations(), 3);

    let mut second = MenuDemo::new();
    let mut scene = (*second.render_shared()).clone();
    let button_path = [0, 2, 0];
    let button = scene.at_path(&button_path).unwrap();
    assert_eq!(button.element_id(), Some("grid-button"));
    assert_ne!(button.button_view().action, Some(identity));
    assert!(!button.boolean("checked", true));
    let view_menu = &mut scene.children_mut()[0].children_mut()[0].children_mut()[1];
    assert_eq!(view_menu.element_id(), Some("view-menu"));
    view_menu.write_input("visible", false);
    let input = Interaction::default();
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    let from_button = input.menu_shortcut(&scene, &layout, shortcut).unwrap();
    assert_eq!(from_button.path, button_path);
    assert_eq!(from_button.action, ControlAction::ActivateAction);
    assert!(second.control_at(&scene, &from_button.path, from_button.action));
    assert!(second.get_show_grid());
    assert_eq!(second.get_grid_activations(), 1);

    second.set_grid_enabled(false);
    assert!(!second.dispatch_at(&scene, &button_path, "clicked"));
    assert!(!second.control_at(&scene, &from_button.path, from_button.action));
    assert_eq!(second.get_grid_activations(), 1);
    let disabled = second.render_shared();
    assert!(
        !disabled
            .at_path(&button_path)
            .unwrap()
            .boolean("enabled", true)
    );
    let layout = xrack_layout::layout(&disabled, viewport, &mut FixedText);
    assert!(input.menu_shortcut(&disabled, &layout, shortcut).is_none());
}

#[test]
fn round_buttons_use_their_painted_shape_and_share_action_activation() {
    use menu_ui::RoundToolbarDemo;
    use xrack_runtime::Length;

    let mut ui = RoundToolbarDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(480.0, 280.0);
    let prepare = |ui: &RoundToolbarDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input)
    };
    for (point, id) in [
        (Point { x: 25.0, y: 57.0 }, "underlying"),
        (Point { x: 56.0, y: 88.0 }, "circle"),
    ] {
        let (scene, layout) = prepare(&ui, &input);
        input.pointer_move(&scene, &layout, point);
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert_eq!(target.id, Some(id));
        assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    }
    assert_eq!(ui.get_underlying_clicks(), 1);
    assert_eq!(ui.get_activations(), 1);
    assert!(ui.get_show_grid());

    let (scene, layout) = prepare(&ui, &input);
    let circle = scene
        .children
        .iter()
        .position(|node| node.element_id() == Some("circle"))
        .unwrap();
    let target = input
        .accessibility_target(&scene, &layout, &[circle])
        .unwrap();
    input.focus_target(&scene, &layout, target);
    input.key_press_with_scene(&scene, ActivationKey::Space);
    let target = input
        .key_release_with_scene(&scene, ActivationKey::Space)
        .unwrap();
    assert_eq!(target.id, Some("circle"));
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert!(!ui.get_show_grid());
    assert_eq!(ui.get_activations(), 2);

    let (scene, layout) = prepare(&ui, &input);
    let ShortcutOutcome::Activate(event) = input.shortcut_press(
        &scene,
        &layout,
        "Primary+G".parse().unwrap(),
        false,
        Instant::now(),
    ) else {
        panic!("round button must expose the linked shortcut");
    };
    assert!(ui.control_at(&scene, &event.path, event.action));
    assert_eq!(ui.get_activations(), 3);

    let corner = Point { x: 25.0, y: 144.0 };
    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, corner);
    assert!(input.hovered.is_none());
    ui.set_corner_radius(Length(0.0));
    let (scene, layout) = prepare(&ui, &input);
    input.pointer_move(&scene, &layout, corner);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("custom"));

    let mut driver = UiDriver::new(RoundToolbarDemo::new(), FixedText, size);
    assert!(!driver.can_hit("vertical-line"));
    driver.click("command");
    assert_eq!(driver.focused(), Some("command"));
    driver.tab();
    assert_eq!(driver.focused(), Some("tools"));
}

#[test]
fn action_groups_share_exclusive_state_across_menu_toolbar_and_shortcuts() {
    let mut ui = UiDriver::new(ActionGroupDemo::new(), FixedText, Size::new(620.0, 300.0));
    assert_eq!(ui.scene().children.len(), 1);
    assert_eq!(
        ui.node("detail-item").button_view().action,
        ui.node("detail-button").button_view().action
    );
    let check = |ui: &UiDriver<ActionGroupDemo, FixedText>, compact: bool| {
        for id in ["detail-item", "detail-button"] {
            assert_eq!(ui.node(id).boolean("checked", false), !compact);
        }
        for id in ["compact-item", "compact-button"] {
            assert_eq!(ui.node(id).boolean("checked", false), compact);
        }
    };
    check(&ui, false);
    ui.click("compact-button");
    check(&ui, true);
    assert_eq!(ui.component().get_mode(), "compact");
    assert_eq!(ui.component().get_mode_at_action(), "compact");
    assert_eq!(ui.component().get_last_command(), "compact");
    assert_eq!(ui.component().get_mode_activations(), 1);
    assert!(ui.menu_shortcut("Primary+2".parse().unwrap()));
    check(&ui, true);
    assert_eq!(ui.component().get_mode_activations(), 2);

    ui.click("modes-menu");
    assert!(ui.click_menu_row("Detailed"));
    check(&ui, false);
    assert_eq!(ui.component().get_mode_at_action(), "detail");
    assert_eq!(ui.component().get_mode_activations(), 3);
    ui.click("refresh-button");
    check(&ui, false);
    assert_eq!(ui.component().get_last_command(), "refresh-command");
    assert_eq!(ui.component().get_mode_activations(), 4);

    ui.update(|component| component.set_mode("compact".into()));
    check(&ui, true);
    assert_eq!(ui.component().get_mode_activations(), 4);
    let stale = ui.scene().clone();
    let compact_path = [0, 2, 1];
    assert_eq!(
        stale.at_path(&compact_path).unwrap().element_id(),
        Some("compact-button")
    );
    ui.update(|component| {
        component.set_modes_enabled(false);
        assert!(!component.control_at(&stale, &compact_path, ControlAction::ActivateAction));
    });
    assert!(!ui.can_hit("compact-button"));
    assert!(!ui.menu_shortcut("Primary+1".parse().unwrap()));
    check(&ui, true);
    ui.update(|component| {
        component.set_modes_enabled(true);
        component.set_compact_enabled(false);
    });
    assert!(!ui.can_hit("compact-button"));
    assert!(ui.menu_shortcut("Primary+1".parse().unwrap()));
    check(&ui, false);
    assert_eq!(ui.component().get_mode_activations(), 5);

    ui.click("grid-button");
    ui.click("guides-button");
    assert!(ui.component().get_show_grid() && ui.component().get_show_guides());
    ui.click("grid-button");
    assert!(!ui.component().get_show_grid() && ui.component().get_show_guides());
    assert_eq!(ui.component().get_overlay_activations(), 3);
    assert_eq!(ui.component().get_last_command(), "grid");
    check(&ui, false);
}
