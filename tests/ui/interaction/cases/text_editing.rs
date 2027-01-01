use crate::*;

#[test]
fn editor_context_menus_share_text_commands_and_keep_custom_menus() {
    let mut driver = UiDriver::new(EditorMenuDemo::new(), FixedText, Size::new(540.0, 420.0));
    let enabled = |driver: &UiDriver<_, _>, label| {
        driver.menus()[0]
            .rows
            .iter()
            .find(|row| row.label == label)
            .unwrap()
            .enabled
    };
    assert!(driver.context_menu("entry"));
    assert_eq!(driver.focused(), Some("entry"));
    assert!(!enabled(&driver, "Copy"));
    assert!(!enabled(&driver, "Undo"));
    assert!(driver.click_menu_row("Select All"));
    let original = driver.component().get_document();
    assert_eq!(
        driver.input().editor.as_ref().unwrap().selection(&original),
        0..original.len()
    );
    driver.fill_focused("Edited");
    assert!(driver.keyboard_context_menu());
    assert!(enabled(&driver, "Undo"));
    driver.menu_key(MenuKey::Accept);
    assert_eq!(driver.component().get_document(), original);
    assert!(driver.keyboard_context_menu());
    assert!(driver.click_menu_row("Redo"));
    assert_eq!(driver.component().get_document(), "Edited");

    for (editor, copy, paste) in [("read-only", true, false), ("secret", false, true)] {
        assert!(driver.context_menu(editor));
        assert!(driver.click_menu_row("Select All"));
        assert!(driver.keyboard_context_menu());
        assert_eq!(enabled(&driver, "Copy"), copy);
        assert_eq!(enabled(&driver, "Paste"), paste);
        assert!(!enabled(&driver, "Cut"));
        driver.menu_key(MenuKey::Escape);
    }
    assert!(driver.context_menu("custom"));
    assert_eq!(driver.menus()[0].rows[0].label, "Custom action");
    assert!(driver.click_menu_row("Custom action"));
    assert_eq!(driver.component().get_custom_actions(), 1);
    assert!(!driver.context_menu("quiet"));
    assert!(driver.context_menu("entry"));
    driver.update(|ui| ui.set_document("Updated from Rust".into()));
    assert!(!driver.input().menu_open());
}

#[test]
fn spin_box_context_menu_replays_the_draft_before_commit() {
    let mut ui = EditorMenuDemo::new();
    let (scene, layout) = prepare_scene(
        &ui,
        ui.render_shared(),
        Size::new(540.0, 420.0),
        &mut FixedText,
        &Default::default(),
    );
    let mut input = Interaction::default();
    let path = [0, 4];
    let spin = scene.at_path(&path).unwrap();
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, target);
    input.edit_spin(spin, EditAction::ReplaceAll("315"));
    assert_eq!(input.editor_value(spin), "315");
    for (command, redo, expected) in [
        (xrack_runtime::TextCommand::Undo, false, "42"),
        (xrack_runtime::TextCommand::Redo, true, "315"),
    ] {
        assert!(input.open_context_menu(&scene, &layout, true));
        assert_eq!(
            input
                .menu_key(&scene, &layout, MenuKey::Accept)
                .unwrap()
                .action,
            ControlAction::TextCommand(command)
        );
        assert!(input.replay_text_edit(&mut ui, &scene, redo));
        assert_eq!(input.editor_value(spin), expected);
        assert_eq!(ui.get_quantity(), 42);
    }
    let commit = input.commit_spin_draft().unwrap();
    assert!(ui.control_at(&scene, &commit.path, commit.action));
    assert_eq!(ui.get_quantity(), 315);
}

#[test]
fn editor_commands_select_utf8_ranges_and_share_edit_history() {
    use xrack_runtime::{FocusAction, FocusRequests, TextCommand};

    let mut ui = EditorCommandsDemo::new();
    let mut input = Interaction::default();
    let queue = FocusRequests::default();
    let _scope = queue.enter();
    let prepare = |ui: &EditorCommandsDemo, input: &mut Interaction| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(620.0, 240.0), &mut FixedText);
        input.reconcile(&scene, &layout);
        (scene, layout)
    };
    let (scene, layout) = prepare(&ui, &mut input);
    ui.invoke_paste_selected();
    assert!(
        input
            .apply_focus_request(&scene, &layout, queue.drain().remove(0))
            .is_none()
    );
    ui.invoke_select_prefix();
    input.apply_focus_requests(&scene, &layout, queue.drain());
    let editor_path = input.focused.as_ref().unwrap().path.clone();
    let node = scene.at_path(&editor_path).unwrap();
    let original = ui.get_document();
    let handle = node.focus_handle().unwrap();
    assert_eq!(input.editor.as_ref().unwrap().selection(&original), 0..9);

    let mut observations = xrack_layout::FocusObservers::default();
    observations.sync(&input, &scene, &layout, true);
    let (scene, layout) = prepare(&ui, &mut input);
    assert!(input.open_context_menu(&scene, &layout, true));
    for (command, tool) in [
        ("Undo", "undo-tool"),
        ("Redo", "redo-tool"),
        ("Cut", "cut-selection"),
        ("Copy", "copy-selection"),
    ] {
        let menu = &input.menu_panels(&scene, &layout)[0];
        let row = menu.rows.iter().find(|row| row.label == command).unwrap();
        assert_eq!(
            row.enabled,
            scene.find(tool).unwrap().boolean("enabled", true)
        );
    }
    input.close_menu(&scene, &layout);

    let copy_path = [0, 0, 4];
    let button = layout.at_path(&copy_path).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: button.x + button.width / 2.0,
            y: button.y + button.height / 2.0,
        },
    );
    input.pointer_press_in_scene(&scene, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, editor_path);
    assert_eq!(input.editor.as_ref().unwrap().selection(&original), 0..9);
    let pressed = input.pointer_release_target().unwrap();
    assert_eq!(pressed.id, Some("copy-selection"));
    assert!(ui.dispatch_at(&scene, &pressed.path, "clicked"));
    assert_eq!(
        input.apply_focus_request(&scene, &layout, queue.drain().remove(0)),
        Some(TextCommand::Copy)
    );

    handle.request(FocusAction::Text(TextCommand::SetSelection {
        anchor: 10,
        focus: -2,
    }));
    input.apply_focus_requests(&scene, &layout, queue.drain());
    let edit = input.editor.as_ref().unwrap();
    assert_eq!(edit.anchor(&original), 9);
    assert_eq!(edit.caret(&original), 0);

    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("新："),
        EditSource::Atomic,
        Instant::now()
    ));
    assert_eq!(ui.get_document(), "新：✎ Edit text here");
    let (scene, layout) = prepare(&ui, &mut input);
    ui.invoke_undo_edit();
    assert_eq!(
        input.apply_focus_request(&scene, &layout, queue.drain().remove(0)),
        Some(TextCommand::Undo)
    );
    assert!(input.replay_text_edit(&mut ui, &scene, false));
    assert_eq!(ui.get_document(), original);
    assert_eq!(input.editor.as_ref().unwrap().selection(&original), 0..9);
}

#[test]
fn custom_chrome_queues_window_commands_and_only_changes_labels_after_host_feedback() {
    use xrack_runtime::{WindowCommand, WindowStatus};

    let mut driver = UiDriver::new(FramelessDemo::new(), FixedText, Size::new(540.0, 320.0));
    assert_eq!(driver.node("maximize-window").text("text"), Some("□"));
    driver.click("maximize-window");
    driver.click("toggle-full-screen");
    assert_eq!(driver.node("maximize-window").text("text"), Some("□"));
    assert_eq!(
        driver.node("toggle-full-screen").text("text"),
        Some("Fullscreen")
    );
    driver.update(|ui| {
        assert_eq!(
            ui.take_window_commands(),
            [
                WindowCommand::ToggleMaximized,
                WindowCommand::ToggleFullScreen
            ]
        );
        assert!(ui.take_window_commands().is_empty());
        ui.publish_window_status(WindowStatus {
            active: true,
            minimized: Some(false),
            maximized: true,
            full_screen: false,
        });
    });
    assert_eq!(driver.node("maximize-window").text("text"), Some("❐"));
    assert_eq!(
        driver.node("window-status").text("text"),
        Some("Maximize · This window")
    );
    driver.update(|ui| {
        ui.publish_window_status(WindowStatus {
            full_screen: true,
            ..WindowStatus::default()
        })
    });
    assert_eq!(
        driver.node("toggle-full-screen").text("text"),
        Some("Exit fullscreen")
    );
    driver.click("restore-window");
    driver.click("minimize-window");
    driver.update(|ui| {
        assert_eq!(
            ui.take_window_commands(),
            [WindowCommand::Restore, WindowCommand::Minimize]
        )
    });
    let mut other = FramelessDemo::new();
    assert!(other.take_window_commands().is_empty());
    assert_eq!(
        other
            .render()
            .find("toggle-full-screen")
            .unwrap()
            .text("text"),
        Some("Fullscreen")
    );
}

#[test]
fn constrained_editors_validate_atomic_input_without_losing_selection_or_history() {
    let mut ui = ValidationDemo::new();
    ui.set_note_limit(1);
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let (_, layout) = prepare_scene_with_input(
        &ui,
        scene.clone(),
        Size::new(424.0, 338.0),
        &mut FixedText,
        &input,
    );
    let now = Instant::now();
    let edit = |input: &mut Interaction, ui: &mut ValidationDemo, action, source| {
        let scene = ui.render_shared();
        input.edit_text(ui, &scene, action, source, now)
    };
    let focus_next = |input: &mut Interaction, ui: &ValidationDemo, id| {
        let scene = ui.render_shared();
        input.focus_next(&scene, &layout, false);
        input.sync_editor(&scene);
        assert_eq!(
            input.focused.as_ref().and_then(|target| target.id),
            Some(id)
        );
    };
    let submit = |input: &Interaction, ui: &mut ValidationDemo| {
        let scene = ui.render_shared();
        ui.dispatch_at(&scene, &input.focused.as_ref().unwrap().path, "accepted")
    };

    focus_next(&mut input, &ui, "code-field");
    edit(
        &mut input,
        &mut ui,
        EditAction::SelectAll,
        EditSource::Keyboard,
    );
    for invalid in ["12A4", "12345", "１２３４", "-123"] {
        assert!(!edit(
            &mut input,
            &mut ui,
            EditAction::Insert(invalid),
            EditSource::Atomic
        ));
        assert_eq!(ui.get_code(), "12");
        assert_eq!(input.editor.as_ref().unwrap().selection("12"), 0..2);
    }
    assert!(edit(
        &mut input,
        &mut ui,
        EditAction::Insert("0123"),
        EditSource::Atomic
    ));
    assert_eq!(ui.get_code(), "0123");

    focus_next(&mut input, &ui, "amount-field");
    assert!(edit(
        &mut input,
        &mut ui,
        EditAction::Insert("-,"),
        EditSource::Keyboard
    ));
    assert!(!submit(&input, &mut ui));
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("二十五".into(), None);
    assert!(!edit(
        &mut input,
        &mut ui,
        EditAction::Insert("二十五"),
        EditSource::Atomic
    ));
    assert!(input.editor.as_ref().unwrap().preedit.is_empty());
    assert_eq!(ui.get_amount(), "-,");
    assert_eq!(ui.get_amount_edits(), 1);
    assert!(edit(
        &mut input,
        &mut ui,
        EditAction::Insert("25"),
        EditSource::Atomic
    ));
    assert!(submit(&input, &mut ui));
    assert_eq!(ui.get_submitted_amount(), "-,25");
    let scene = ui.render_shared();
    assert!(input.replay_text_edit(&mut ui, &scene, false));
    assert_eq!(ui.get_amount(), "-,");
    let scene = ui.render_shared();
    assert!(input.replay_text_edit(&mut ui, &scene, true));
    assert_eq!(ui.get_amount(), "-,25");

    focus_next(&mut input, &ui, "note-field");
    assert!(edit(
        &mut input,
        &mut ui,
        EditAction::Insert("e"),
        EditSource::Keyboard
    ));
    assert!(edit(
        &mut input,
        &mut ui,
        EditAction::Insert("\u{301}"),
        EditSource::Atomic
    ));
    assert!(!edit(
        &mut input,
        &mut ui,
        EditAction::Insert("\n"),
        EditSource::Keyboard
    ));
    assert_eq!(ui.get_note(), "e\u{301}");
    ui.set_note("👨‍👩‍👧‍👦甲乙".into());
    edit(
        &mut input,
        &mut ui,
        EditAction::End(false),
        EditSource::Keyboard,
    );
    assert!(edit(
        &mut input,
        &mut ui,
        EditAction::Backspace,
        EditSource::Keyboard
    ));
    assert_eq!(ui.get_note(), "👨‍👩‍👧‍👦甲");
    assert!(edit(
        &mut input,
        &mut ui,
        EditAction::Backspace,
        EditSource::Keyboard
    ));
    assert_eq!(ui.get_note(), "👨‍👩‍👧‍👦");
}

#[test]
fn search_clear_click_passes_through_its_popup_and_is_one_edit() {
    let mut ui = AsyncDemo::new();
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
    ui.set_suggestions(vec!["XRack docs".into()]);
    ui.set_result_query("XRack".into());
    let (scene, layout) = prepare(&ui, &input);
    input.focus_next(&scene, &layout, false);
    input.choice_key(&scene, &layout, ChoiceKey::Open);
    let target = input.focused.as_ref().unwrap().path.clone();
    let clear = xrack_layout::SearchGeometry::new(layout.at_path(&target).unwrap().bounds).clear;
    let point = Point {
        x: clear.x + clear.width * 0.5,
        y: clear.y + clear.height * 0.5,
    };
    assert!(input.choice_open());
    input.pointer_move(&scene, &layout, point);
    assert!(!input.choice_press(&scene, &layout));
    input.pointer_press();
    let click = input.control_part_release(&scene, &layout).unwrap();
    assert_eq!(click.action, ControlAction::ClearSearch);
    assert_eq!(click.path, target);
    ui.set_query("new query".into());
    assert!(!input.clear_search(&mut ui, &scene, &click.path, Instant::now()));
    assert_eq!(ui.get_query(), "new query");
    ui.set_query("XRack".into());
    assert!(input.clear_search(&mut ui, &scene, &click.path, Instant::now()));
    assert_eq!(ui.get_query(), "");
    assert_eq!(input.focused.as_ref().unwrap().path, target);
    let (scene, _) = prepare(&ui, &input);
    assert!(input.replay_text_edit(&mut ui, &scene, false));
    assert_eq!(ui.get_query(), "XRack");
}

#[test]
fn time_picker_keeps_seconds_and_handles_midnight_noon_and_format_changes() {
    let mut ui = TimeDemo::new();
    let mut input = Interaction::default();
    let hour = [1, 0];
    let period = [1, 3];
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, Size::new(520.0, 372.0), &mut FixedText);
    input.accessibility_focus(input.accessibility_target(&scene, &layout, &hour).unwrap());
    let next = input
        .tumbler_key(&scene, &layout, NavigationKey::Down)
        .unwrap();
    assert!(ui.control_at(&scene, &next.path, next.action));
    assert_eq!(ui.get_selected(), Time::new(0, 58, 41).unwrap());
    assert!(!ui.control_at(&scene, &next.path, next.action));

    let old = ui.render_shared();
    let old_action = xrack_runtime::Tumbler::from_node(old.at_path(&hour).unwrap())
        .select(5)
        .unwrap();
    ui.set_use_24(false);
    assert!(!ui.control_at(&old, &hour, old_action));
    let scene = ui.render_shared();
    let wheel = xrack_runtime::Tumbler::from_node(scene.at_path(&hour).unwrap());
    assert_eq!(
        wheel.label(wheel.selected().unwrap()).as_deref(),
        Some("12")
    );
    let wheel = xrack_runtime::Tumbler::from_node(scene.at_path(&period).unwrap());
    assert!(ui.control_at(&scene, &period, wheel.select(1).unwrap()));
    assert_eq!(ui.get_selected(), Time::new(12, 58, 41).unwrap());
    assert_eq!(ui.get_changes(), 2);

    ui.set_seconds(true);
    ui.set_inline_enabled(false);
    let scene = ui.render_shared();
    let seconds = [1, 2];
    let wheel = xrack_runtime::Tumbler::from_node(scene.at_path(&seconds).unwrap());
    assert!(!ui.control_at(&scene, &seconds, wheel.select(23).unwrap()));
    ui.set_inline_enabled(true);
    let scene = ui.render_shared();
    let wheel = xrack_runtime::Tumbler::from_node(scene.at_path(&seconds).unwrap());
    assert!(ui.control_at(&scene, &seconds, wheel.select(23).unwrap()));
    assert_eq!(ui.get_selected(), Time::new(12, 58, 23).unwrap());
}

#[test]
fn time_popup_commits_once_cancels_and_ignores_actions_from_a_previous_session() {
    let mut ui = TimeDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(520.0, 372.0);
    let dialog = [5];
    let minute = [5, 0, 1];
    let original = ui.get_selected();
    let scene = ui.render_shared();
    assert!(scene.at_path(&dialog).unwrap().children.is_empty());
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    input.accessibility_focus(input.accessibility_target(&scene, &layout, &[2]).unwrap());
    assert!(ui.dispatch_at(&scene, &[2], "clicked"));
    let old = ui.render_shared();
    let layout = xrack_layout::layout(&old, viewport, &mut FixedText);
    input.reconcile(&old, &layout);
    assert!(input.is_focused(&[5, 0, 0]));
    let choose = |scene: &xrack_runtime::Node, index| {
        xrack_runtime::Tumbler::from_node(scene.at_path(&minute).unwrap())
            .select(index)
            .unwrap()
    };
    assert!(ui.control_at(&old, &minute, choose(&old, 5)));
    assert_eq!(ui.get_selected(), original);
    let draft = ui.render_shared();
    let layout = xrack_layout::layout(&draft, viewport, &mut FixedText);
    let escape = input.dialog_escape(&draft, &layout).unwrap();
    assert!(ui.control_at(&draft, &escape.path, escape.action));
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    input.reconcile(&scene, &layout);
    assert!(input.is_focused(&[2]));
    assert_eq!(ui.get_cancels(), 1);
    assert_eq!(ui.get_selected(), original);

    let initial = Time::new(7, 10, 29).unwrap();
    ui.set_selected(initial);
    ui.set_picker_open(true);
    let scene = ui.render_shared();
    assert_eq!(
        scene.at_path(&minute).unwrap().int("current-index"),
        Some(10)
    );
    assert!(!ui.control_at(&old, &minute, choose(&old, 15)));
    assert!(!ui.control_at(&old, &dialog, ControlAction::Dialog(DialogRole::Accept)));
    assert!(ui.control_at(&scene, &minute, choose(&scene, 42)));
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    let bounds = layout.at_path(&[5, 1, 1]).unwrap().bounds;
    input.reconcile(&scene, &layout);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    let action = input.dialog_button(&scene, &layout, &target).unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_selected(), Time::new(7, 42, 29).unwrap());
    assert_eq!(ui.get_accepted_minute(), 42);
    assert_eq!(ui.get_accepts(), 1);
    assert!(!ui.get_picker_open());
    assert!(!ui.control_at(&scene, &action.path, action.action));
}

#[test]
fn color_popup_edits_a_session_draft_and_preserves_hidden_alpha() {
    let mut ui = ColorDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(478.0, 384.0);
    let launcher = [2];
    let dialog = [5];
    let red = [5, 0, 0, 1, 1];
    let green = [5, 0, 0, 2, 2];
    let alpha = [5, 0, 0, 4, 1];
    let preview = [5, 0, 0, 0, 0];
    let original = ui.get_selected();

    let closed = ui.render_shared();
    assert!(closed.at_path(&dialog).unwrap().children.is_empty());
    let layout = xrack_layout::layout(&closed, viewport, &mut FixedText);
    input.accessibility_focus(
        input
            .accessibility_target(&closed, &layout, &launcher)
            .unwrap(),
    );
    assert!(ui.dispatch_at(&closed, &launcher, "clicked"));

    let old = ui.render_shared();
    let layout = xrack_layout::layout(&old, viewport, &mut FixedText);
    input.reconcile(&old, &layout);
    assert!(input.is_focused(&[5, 0, 0, 0, 1]));
    input.focus_next(&old, &layout, false);
    assert!(input.is_focused(&red));
    let action = input
        .slider_key(&old, &layout, SliderKey::End, true)
        .unwrap();
    assert!(ui.adjust_range_at(&old, &action.path, action.action));
    assert!(!ui.adjust_range_at(&old, &red, RangeAction::Decrease));
    let draft = ui.render_shared();
    assert!(ui.control_at(&draft, &green, ControlAction::Spin(SpinAction::Commit(23))));
    assert_eq!(ui.get_selected(), original);
    let draft = ui.render_shared();
    assert_eq!(
        draft.at_path(&preview).unwrap().color("color"),
        Some(Color(0xff17c080))
    );
    let layout = xrack_layout::layout(&draft, viewport, &mut FixedText);
    let escape = input.dialog_escape(&draft, &layout).unwrap();
    assert!(ui.control_at(&draft, &escape.path, escape.action));
    assert_eq!(ui.get_cancels(), 1);
    assert_eq!(ui.get_selected(), original);
    let closed = ui.render_shared();
    let layout = xrack_layout::layout(&closed, viewport, &mut FixedText);
    input.reconcile(&closed, &layout);
    assert!(input.is_focused(&launcher));

    ui.set_picker_open(true);
    let shown = ui.render_shared();
    assert!(!ui.adjust_range_at(&old, &alpha, RangeAction::Maximum));
    assert!(!ui.control_at(&old, &dialog, ControlAction::Dialog(DialogRole::Accept)));
    assert!(ui.adjust_range_at(&shown, &alpha, RangeAction::SetFraction(0.25)));
    let shown = ui.render_shared();
    ui.set_alpha_visible(false);
    assert!(!ui.adjust_range_at(&shown, &alpha, RangeAction::Maximum));
    let draft = ui.render_shared();
    assert!(draft.at_path(&alpha).is_none());
    assert!(ui.control_at(&draft, &green, ControlAction::Spin(SpinAction::Commit(0))));
    let draft = ui.render_shared();
    assert!(ui.control_at(&draft, &dialog, ControlAction::Dialog(DialogRole::Accept)));
    assert_eq!(ui.get_selected(), Color(0x4000c040));
    assert_eq!(ui.get_accepted_color(), ui.get_selected());
    assert_eq!(ui.get_accepts(), 1);
    assert!(!ui.get_picker_open());
}

#[test]
fn font_picker_selects_a_catalog_family_and_commits_the_draft_as_one_value() {
    use xrack_runtime::{Font, Length, SpinDecimal};

    struct CatalogText([String; 2]);
    impl TextMeasurer for CatalogText {
        fn measure(&mut self, text: &str, size: f32, width: f32) -> Size {
            FixedText.measure(text, size, width)
        }

        fn font_families(&self) -> &[String] {
            &self.0
        }
    }

    let text = CatalogText(["Catalog Sans".into(), "Catalog Serif".into()]);
    let mut driver = UiDriver::new(FontPickerDemo::new(), text, Size::new(510.0, 430.0));
    let original = driver.component().get_selected();
    let popup = [3];
    let family = [3, 0, 0, 0, 1];
    let size = [3, 0, 0, 1, 1];
    let weight = [3, 0, 0, 2, 1];
    let style = [3, 0, 0, 3, 1];
    let preview = [3, 0, 0, 4];

    driver.click("open-font");
    let old = driver.scene().clone();
    assert_eq!(
        old.at_path(&family).unwrap().strings("model"),
        ["sans-serif", "Catalog Sans", "Catalog Serif",]
    );
    driver.click_at_path(&family);
    driver.choice_key(ChoiceKey::End);
    driver.choice_key(ChoiceKey::Accept);
    assert_eq!(
        driver
            .scene()
            .at_path(&preview)
            .unwrap()
            .font("font")
            .unwrap()
            .family,
        "Catalog Serif"
    );
    assert_eq!(driver.component().get_selected(), original);
    driver.escape();
    assert_eq!(driver.component().get_cancels(), 1);
    assert_eq!(driver.component().get_selected(), original);
    assert_eq!(driver.focused(), Some("open-font"));

    driver.click("open-font");
    let fresh = driver.scene().clone();
    driver.update(|ui| {
        assert!(!ui.control_at(&old, &family, ControlAction::Select(1)));
        assert!(!ui.control_at(&old, &popup, ControlAction::Dialog(DialogRole::Accept)));
        assert!(ui.control_at(&fresh, &family, ControlAction::Select(1)));
        assert!(!ui.control_at(&fresh, &family, ControlAction::Select(2)));
        let value = SpinDecimal::new(31.5).unwrap();
        assert!(ui.control_at(
            &fresh,
            &size,
            ControlAction::Spin(SpinAction::CommitDecimal(value))
        ));
        assert!(ui.control_at(
            &fresh,
            &weight,
            ControlAction::Spin(SpinAction::Commit(650))
        ));
    });
    driver.click_at_path(&style);
    driver.choice_key(ChoiceKey::End);
    driver.choice_key(ChoiceKey::Accept);
    let expected = Font {
        family: "Catalog Sans".into(),
        size: Length(31.5),
        weight: 650,
        italic: true,
    };
    assert_eq!(
        driver.scene().at_path(&preview).unwrap().font("font"),
        Some(&expected)
    );
    assert_eq!(driver.component().get_selected(), original);

    driver.click_at_path(&[3, 1, 1]);
    assert_eq!(driver.component().get_selected(), expected);
    assert_eq!(driver.scene().children[0].font("font"), Some(&expected));
    assert_eq!(driver.component().get_accepted_font(), expected);
    assert_eq!(driver.component().get_accepts(), 1);
    assert!(!driver.component().get_picker_open());
}

#[test]
fn absolute_split_resize_updates_the_same_proportions_as_keyboard_steps() {
    use split_ui::CustomSplitDemo;

    let mut ui = CustomSplitDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(640.0, 240.0);
    let prepare = |ui: &CustomSplitDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    let handle = [0, 3];
    let target = input
        .accessibility_target(&scene, &layout, &handle)
        .unwrap();
    let range = layout.split_handle_range(&handle).unwrap();
    input.focus_target(&scene, &layout, target.clone());
    let key = input
        .split_key(&scene, &layout, NavigationKey::Right)
        .unwrap();
    let absolute = input
        .split_set_value(&scene, &layout, &target, range.value + 8.0)
        .unwrap();
    assert_eq!(absolute.weights, key.weights);
    assert!(absolute.sizes.is_none());
    assert!(ui.resize_split_at(&scene, &absolute.path, &absolute.weights));
    assert!(!ui.get_dragging());
    assert!(
        ui.save_split_state("work")
            .unwrap()
            .starts_with("xrack-split/1;")
    );
    let (_, layout) = prepare(&ui, &input);
    let after = layout.split_handle_range(&handle).unwrap();
    assert!((after.value - range.value - 8.0).abs() < 0.01);
}

#[test]
fn split_handles_are_keyboard_focusable_in_pane_order_and_respect_limits() {
    let mut ui = SplitDemo::new();
    let viewport = Size::new(760.0, 420.0);
    let mut input = Interaction::default();
    let render = |ui: &SplitDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, layout) = render(&ui, &input);
    for path in [
        &[0, 1, 0][..],
        &[0, 1, 1][..],
        &[0, 2, 3][..],
        &[0, 2, 4][..],
        &[0, 2, 2, 2][..],
    ] {
        input.focus_next(&scene, &layout, false);
        assert_eq!(input.focused.as_ref().unwrap().path, path);
    }
    assert!(
        input
            .split_key(&scene, &layout, NavigationKey::Right)
            .is_none()
    );
    let home = input
        .split_key(&scene, &layout, NavigationKey::Home)
        .unwrap();
    assert_eq!(home.path, [0, 2, 2]);
    assert!(ui.resize_split_at(&scene, &home.path, &home.weights));
    let (scene, layout) = render(&ui, &input);
    let detail = layout.at_path(&[0, 2, 2]).unwrap();
    assert!((detail.children[0].bounds.height - 70.0).abs() < 0.05);
    let end = input
        .split_key(&scene, &layout, NavigationKey::End)
        .unwrap();
    assert!(ui.resize_split_at(&scene, &end.path, &end.weights));
    let (_, layout) = render(&ui, &input);
    let detail = layout.at_path(&[0, 2, 2]).unwrap();
    assert!((detail.children[1].bounds.height - 56.0).abs() < 0.05);
    assert_eq!(ui.get_edits(), 2);
    ui.set_split_enabled(false);
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(
        input
            .split_key(&scene, &layout, NavigationKey::Up)
            .is_none()
    );
    assert!(!ui.resize_split_at(&scene, &end.path, &end.weights));
}

#[test]
fn counter_click_updates_dependent_labels() {
    let mut ui = UiDriver::new(Counter::new(), FixedText, Size::new(320.0, 180.0));
    assert_eq!(ui.node("label").text("text"), Some("Count: 0"));
    ui.click("add");
    ui.click("add");
    assert_eq!(ui.node("label").text("text"), Some("Count: 2"));
    assert_eq!(ui.node("status").text("text"), Some("Double: 4"));
    assert_eq!(ui.focused(), Some("add"));
}

#[test]
fn rename_workflow_routes_pointer_text_and_keyboard_by_named_targets() {
    let mut ui = UiDriver::new(DialogDemo::new(), FixedText, Size::new(640.0, 390.0));
    ui.click("opener");
    assert_eq!(ui.focused(), Some("name-field"));
    assert!(!ui.can_hit("background-action"));
    ui.fill_focused("新工作区");
    assert_eq!(ui.node("name-field").text("text"), Some("新工作区"));
    ui.tab();
    assert_eq!(ui.focused(), Some("help-opener"));
    ui.click("help-opener");
    assert!(ui.node("help").is_visible());
    ui.escape();
    assert_eq!(ui.focused(), Some("help-opener"));
    ui.click("save");
    assert_eq!(ui.focused(), Some("opener"));
    assert!(ui.can_hit("background-action"));
    assert!(!ui.node("rename").is_visible());
    ui.click("opener");
    assert_eq!(ui.node("name-field").text("text"), Some("新工作区"));
}

#[test]
fn context_menu_respects_modal_scope_and_restores_focus() {
    let mut ui = UiDriver::new(MenuDemo::new(), FixedText, Size::new(620.0, 366.0));
    assert!(ui.context_menu("workspace"));
    assert!(ui.click_menu_row("Refresh"));
    assert_eq!(ui.node("status").text("text"), Some("Workspace refreshed"));

    ui.click("dialog-button");
    assert_eq!(ui.focused(), Some("inspector-area"));
    assert!(ui.keyboard_context_menu());
    assert_eq!(ui.menus()[0].rows[0].label, "Inspect properties");
    assert!(ui.click_menu_row("Inspect properties"));
    assert_eq!(ui.node("status").text("text"), Some("Properties checked"));
    assert!(ui.node("inspector").is_visible());
    assert_eq!(ui.focused(), Some("inspector-area"));
    ui.escape();
    assert_eq!(ui.focused(), Some("dialog-button"));
}

#[test]
fn styled_text_links_share_pointer_keyboard_and_stale_document_guards() {
    use layout_ui::StyledTextDemo;
    use xrack_runtime::StyledText;

    let mut ui = StyledTextDemo::new();
    // The compact view shows two lines. Put the second link on the third.
    let document = "Before [first link](#first) after\n\nBetween\n\n[second link](#second)";
    ui.set_body(StyledText::from_markdown(document).unwrap());
    let mut input = Interaction::default();
    let frame = |ui: &StyledTextDemo| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(460.0, 268.0), &mut FixedText);
        (scene, layout)
    };
    let path = [1];
    let (scene, layout) = frame(&ui);
    let first = layout
        .at_path(&path)
        .unwrap()
        .text_link_regions()
        .next()
        .unwrap()
        .1;
    let point = Point {
        x: first.x + first.width * 0.5,
        y: first.y + first.height * 0.5,
    };
    input.pointer_move(&scene, &layout, point);
    input.pointer_press_in_scene(&scene, &layout);
    let action = input.control_part_release(&scene, &layout).unwrap();
    assert_eq!(action.action, ControlAction::ActivateTextLink(0));
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_last_link(), "#first");

    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().text_link_index(), Some(1));
    input.key_press_with_scene(&scene, ActivationKey::Enter);
    let target = input
        .key_release_with_scene(&scene, ActivationKey::Enter)
        .unwrap();
    let action = input
        .text_link_activation(&scene, &layout, &target)
        .unwrap();
    assert!(ui.control_at(&scene, &action.path, action.action));
    assert_eq!(ui.get_last_link(), "#second");

    ui.set_compact(true);
    let (scene, layout) = frame(&ui);
    input.reconcile(&scene, &layout);
    assert!(input.text_link_target(&scene, &layout, &path, 1).is_none());
    assert!(
        input
            .text_link_activation(&scene, &layout, &target)
            .is_none()
    );

    input.pointer_move(&scene, &layout, point);
    input.pointer_press_in_scene(&scene, &layout);
    ui.set_body(StyledText::from_markdown(&document.replace("#first", "#different")).unwrap());
    let (scene, layout) = frame(&ui);
    input.reconcile(&scene, &layout);
    input.pointer_move(&scene, &layout, point);
    assert!(input.control_part_release(&scene, &layout).is_none());
    assert_eq!(ui.get_last_link(), "#second");

    ui.set_links_enabled(false);
    let (scene, layout) = frame(&ui);
    input.reconcile(&scene, &layout);
    input.pointer_move(&scene, &layout, point);
    assert!(input.hovered.is_none());
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().text_link_index(), None);
}
