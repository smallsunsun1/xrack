use crate::*;

#[test]
fn record_combo_checks_enabled_rows_on_hover_accept_and_commit() {
    let mut ui = RecordComboDemo::new();
    let model = ui.model_options();
    let path = [1];
    let render = |ui: &RecordComboDemo| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(472.0, 296.0), &mut FixedText);
        (scene, layout)
    };
    let (scene, layout) = render(&ui);
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, target.clone());
    ui.set_code(300);
    let (scene, layout) = render(&ui);
    let selection = input.choice_key(&scene, &layout, ChoiceKey::Down).unwrap();
    assert_eq!(selection.action, ControlAction::Select(4));
    assert!(ui.control_at(&scene, &path, selection.action));
    assert_eq!(ui.get_code(), 500);

    ui.set_code(400);
    let (scene, layout) = render(&ui);
    assert_eq!(
        xrack_runtime::combo_text(scene.at_path(&path).unwrap()),
        "Build archive"
    );
    assert!(input.open_choice(&scene, &layout, target));
    let menu = input.choice_menu(&scene, &layout).unwrap();
    assert_eq!(menu.selected, Some(3));
    assert_eq!(menu.highlighted, Some(4));
    assert!(!menu.row_enabled(3 - menu.first));
    let row_point = |row: usize| {
        let bounds = menu.row_bounds(row - menu.first);
        Point {
            x: bounds.x + 12.0,
            y: bounds.y + 8.0,
        }
    };
    input.pointer_move(&scene, &layout, row_point(3));
    assert!(input.choice_press(&scene, &layout));
    assert!(input.choice_release(&scene, &layout).is_none());
    assert!(input.choice_open());
    assert!(!ui.control_at(&scene, &path, ControlAction::Select(3)));

    input.pointer_move(&scene, &layout, row_point(4));
    assert!(input.choice_press(&scene, &layout));
    let mut row = model.row(4).unwrap();
    row.access.available = false;
    assert!(model.set_row(4, row));
    assert!(ui.scene_dirty());
    assert!(!ui.control_at(&scene, &path, ControlAction::Select(4)));
    let (updated, layout) = render(&ui);
    input.reconcile(&updated, &layout);
    assert!(input.choice_release(&updated, &layout).is_none());
    assert!(
        input
            .choice_key(&updated, &layout, ChoiceKey::Accept)
            .is_none()
    );
    assert_eq!(ui.get_code(), 400);
    let replacement = model.snapshot();
    ui.set_options(replacement);
    assert!(!ui.control_at(&updated, &path, ControlAction::Select(5)));
    let disabled = model
        .snapshot()
        .into_iter()
        .map(|mut row| {
            row.access.available = false;
            row
        })
        .collect();
    ui.set_options(disabled);
    let (scene, layout) = render(&ui);
    input.reconcile(&scene, &layout);
    assert!(input.choice_open());
    input.choice_key(&scene, &layout, ChoiceKey::End);
    assert_eq!(
        input.choice_menu(&scene, &layout).unwrap().highlighted,
        None
    );
    assert!(
        input
            .choice_key(&scene, &layout, ChoiceKey::Accept)
            .is_none()
    );
}

#[test]
fn combo_typeahead_wraps_enabled_rows_and_only_commits_a_closed_selection() {
    let mut ui = RecordComboDemo::new();
    let path = [1];
    let render = |ui: &RecordComboDemo| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, Size::new(472.0, 296.0), &mut FixedText);
        (scene, layout)
    };
    let (scene, layout) = render(&ui);
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, target.clone());
    let now = Instant::now();
    for (key, offset, expected) in [
        ("B", 0, 500),
        ("o", 100, 600),
        ("b", 1_000, 500),
        ("B", 1_100, 600),
    ] {
        let (scene, layout) = render(&ui);
        let action = input
            .choice_typeahead(&scene, &layout, key, now + Duration::from_millis(offset))
            .unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(ui.get_code(), expected);
    }
    let (scene, layout) = render(&ui);
    assert!(input.open_choice(&scene, &layout, target));
    assert!(
        input
            .choice_typeahead(&scene, &layout, "BU", now + Duration::from_secs(2))
            .is_none()
    );
    assert_eq!(
        input.choice_menu(&scene, &layout).unwrap().highlighted,
        Some(4)
    );
    assert_eq!(ui.get_code(), 600);
    assert!(
        input
            .choice_key(&scene, &layout, ChoiceKey::Escape)
            .is_none()
    );
    assert_eq!(ui.get_code(), 600);
}

#[test]
fn editable_record_combo_does_not_accept_a_disabled_label_as_custom_text() {
    let mut ui = RecordComboDemo::new();
    ui.set_editable(true);
    let path = [1];
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let layout = xrack_layout::layout(&scene, Size::new(472.0, 296.0), &mut FixedText);
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, target);
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::ReplaceAll("Bu"),
        EditSource::Atomic,
        Instant::now()
    ));
    let scene = ui.render_shared();
    let completion = input
        .combo_completion(scene.at_path(&path).unwrap(), &path)
        .unwrap();
    assert_eq!(completion.suffix(), "ild");
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::ReplaceAll("Build archive"),
        EditSource::Atomic,
        Instant::now()
    ));
    let scene = ui.render_shared();
    assert!(!ui.control_at(&scene, &path, ControlAction::AcceptComboText));
    assert_eq!(ui.get_code(), 200);
    assert_eq!(ui.get_accepted_text(), "");
    assert_eq!(ui.get_selected_code(), -1);

    let model = ui.model_options();
    let mut row = model.row(0).unwrap();
    row.access.available = false;
    assert!(model.set_row(0, row));
    let scene = ui.render_shared();
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::ReplaceAll("Shared workspace"),
        EditSource::Atomic,
        Instant::now()
    ));
    let scene = ui.render_shared();
    assert!(ui.control_at(&scene, &path, ControlAction::AcceptComboText));
    assert_eq!(ui.get_code(), 100);
}

#[test]
fn record_combo_tracks_keys_and_guards_pressed_rows_across_reorder() {
    use xrack_runtime::{combo_index, combo_text};

    let mut ui = RecordComboDemo::new();
    let model = ui.model_options();
    let path = [1];
    let viewport = Size::new(472.0, 296.0);
    let render = |ui: &RecordComboDemo| {
        let scene = ui.render_shared();
        let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
        (scene, layout)
    };
    let (scene, layout) = render(&ui);
    let node = scene.at_path(&path).unwrap();
    assert_eq!(combo_index(node), Some(0));
    assert_eq!(combo_text(node), "Shared workspace");
    let mut first = model.row(0).unwrap();
    first.notes = "unrelated field".into();
    assert!(model.set_row(0, first));
    assert!(!ui.scene_dirty());
    assert!(std::rc::Rc::ptr_eq(&scene, &ui.render_shared()));

    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &layout, &path).unwrap();
    assert!(input.open_choice(&scene, &layout, target));
    let first = input.choice_menu(&scene, &layout).unwrap().row_bounds(0);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: first.x + 14.0,
            y: first.y + 10.0,
        },
    );
    assert!(input.choice_press(&scene, &layout));
    assert!(model.sort_by(|a, b| a.code.cmp(&b.code)));
    let (scene, layout) = render(&ui);
    input.reconcile(&scene, &layout);
    let menu = input.choice_menu(&scene, &layout).unwrap();
    assert_eq!(menu.highlighted, Some(1));
    assert_eq!(menu.selected, Some(1));
    assert!(
        input.choice_release(&scene, &layout).is_none(),
        "the same label now belongs to a different record"
    );
    assert_eq!(ui.get_code(), 200);

    input.choice_key(&scene, &layout, ChoiceKey::Home);
    let selection = input
        .choice_key(&scene, &layout, ChoiceKey::Accept)
        .unwrap();
    assert!(ui.control_at(&scene, &selection.path, selection.action));
    assert_eq!(ui.get_code(), 100);
    assert_eq!(ui.get_selected_code(), 100);
    assert_eq!(ui.get_selected_label(), "Shared workspace");

    ui.set_editable(true);
    let edit_and_accept = |ui: &mut RecordComboDemo, input: &mut Interaction, text| {
        let (scene, layout) = render(ui);
        input.reconcile(&scene, &layout);
        input.sync_editor(&scene);
        assert!(input.edit_text(
            ui,
            &scene,
            EditAction::ReplaceAll(text),
            EditSource::Atomic,
            Instant::now()
        ));
        let (scene, layout) = render(ui);
        let accepted = input
            .choice_key(&scene, &layout, ChoiceKey::Accept)
            .unwrap();
        assert!(ui.control_at(&scene, &accepted.path, accepted.action));
    };
    edit_and_accept(&mut ui, &mut input, "custom");
    assert_eq!(ui.get_accepted_text(), "custom");
    assert_eq!(ui.get_code(), 100);
    edit_and_accept(&mut ui, &mut input, "Archive");
    assert_eq!(ui.get_code(), 300);
    assert_eq!(ui.get_selected_code(), 300);
}

#[test]
fn combo_completion_accepts_only_a_current_painted_candidate_and_undoes_atomically() {
    let mut ui = EditableChoiceDemo::new();
    ui.set_draft("Re".into());
    let mut input = Interaction::default();
    let viewport = Size::new(470.0, 278.0);
    let (scene, layout) =
        prepare_scene_with_input(&ui, ui.render_shared(), viewport, &mut FixedText, &input);
    input.focus_next(&scene, &layout, false);
    input.sync_editor(&scene);
    let path = [0, 1];
    let candidate = |scene: &xrack_runtime::Node, input: &Interaction| {
        input.combo_completion(scene.at_path(&path).unwrap(), &path)
    };
    let first = candidate(&scene, &input).unwrap();
    assert_eq!(first.suffix(), "search");
    let now = Instant::now();
    assert!(!input.accept_combo_completion(&mut ui, &scene, now));
    input.set_painted_combo_completion(Some(first));
    ui.bind_model_workspaces(xrack_runtime::VecModel::from(vec![
        "Research Preview".into(),
        "HQ".into(),
    ]));
    let scene = ui.render_shared();
    assert!(!input.accept_combo_completion(&mut ui, &scene, now));
    assert_eq!(ui.get_draft(), "Re");
    assert_eq!(ui.get_edits(), 0);

    let next = candidate(&scene, &input).unwrap();
    assert_eq!(next.suffix(), "search Preview");
    input.set_painted_combo_completion(Some(next.clone()));
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("search".into(), None);
    assert!(candidate(&scene, &input).is_none());
    assert!(!input.accept_combo_completion(&mut ui, &scene, now));
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit(String::new(), None);

    input.set_painted_combo_completion(Some(next.clone()));
    assert!(input.accept_combo_completion(&mut ui, &scene, now));
    assert_eq!(ui.get_draft(), "Research Preview");
    assert_eq!(ui.get_active(), 0);
    assert_eq!(ui.get_edits(), 1);
    assert_eq!(ui.get_accepts(), 0);
    let scene = ui.render_shared();
    assert!(candidate(&scene, &input).is_none());
    assert!(input.replay_text_edit(&mut ui, &scene, false));
    assert_eq!(ui.get_draft(), "Re");

    let scene = ui.render_shared();
    input.set_painted_combo_completion(Some(next));
    assert!(input.dismiss_combo_completion(&scene));
    assert!(candidate(&scene, &input).is_none());
    assert_eq!(ui.get_draft(), "Re");
}

#[test]
fn editable_combo_box_separates_draft_selection_and_acceptance() {
    use xrack_layout::ComboGeometry;
    use xrack_runtime::{combo_index, text_input_value};

    let mut ui = EditableChoiceDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(470.0, 278.0);
    let render = |ui: &EditableChoiceDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let linked = [0, 1];
    let automatic = [0, 3];
    let (scene, layout) = render(&ui, &input);
    let geometry = ComboGeometry::new(layout.at_path(&linked).unwrap().bounds);
    let center = |rect: Rect| Point {
        x: rect.x + rect.width * 0.5,
        y: rect.y + rect.height * 0.5,
    };

    input.pointer_move(&scene, &layout, center(geometry.entry));
    input.pointer_press();
    input.pointer_move(&scene, &layout, center(geometry.trigger));
    let target = input.pointer_release_target().unwrap();
    assert!(!input.open_choice_at_pointer(&scene, &layout, target));
    assert_eq!(input.focused.as_ref().unwrap().path, linked);
    let now = Instant::now();
    input.edit_text(
        &mut ui,
        &scene,
        EditAction::SelectAll,
        EditSource::Keyboard,
        now,
    );
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("Research"),
        EditSource::Keyboard,
        now
    ));
    assert_eq!(ui.get_active(), 0);
    assert_eq!(ui.get_draft(), "Research");
    let (scene, _) = render(&ui, &input);
    assert!(input.replay_text_edit(&mut ui, &scene, false));
    assert_eq!(ui.get_draft(), "HQ");
    let (scene, layout) = render(&ui, &input);
    assert!(input.replay_text_edit(&mut ui, &scene, true));
    let (scene, _) = render(&ui, &input);
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("Preview".into(), None);
    assert!(
        input
            .choice_key(&scene, &layout, ChoiceKey::Accept)
            .is_none()
    );
    assert_eq!(ui.get_accepts(), 0);
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert(" Preview"),
        EditSource::Atomic,
        now
    ));
    let (scene, layout) = render(&ui, &input);
    let accept = input
        .choice_key(&scene, &layout, ChoiceKey::Accept)
        .unwrap();
    assert_eq!(accept.action, ControlAction::AcceptComboText);
    assert!(ui.control_at(&scene, &accept.path, accept.action));
    assert_eq!(ui.get_active(), 3);
    assert_eq!(ui.get_last_accepted(), "Research Preview");
    assert_eq!(ui.get_accepts(), 1);
    assert_eq!(ui.get_selections(), 0);

    ui.set_draft("Re".into());
    let (scene, layout) = render(&ui, &input);
    input.pointer_move(
        &scene,
        &layout,
        center(ComboGeometry::new(layout.at_path(&linked).unwrap().bounds).trigger),
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert!(input.open_choice_at_pointer(&scene, &layout, target));
    assert_eq!(
        input.choice_menu(&scene, &layout).unwrap().highlighted,
        Some(2)
    );
    let choose = input
        .choice_key(&scene, &layout, ChoiceKey::Accept)
        .unwrap();
    assert!(ui.control_at(&scene, &choose.path, choose.action));
    assert_eq!(ui.get_draft(), "Research");
    assert_eq!(ui.get_active(), 2);
    assert_eq!(ui.get_selections(), 1);

    ui.set_active_value("Design".into());
    let (scene, layout) = render(&ui, &input);
    assert_eq!(
        text_input_value(scene.at_path(&automatic).unwrap()),
        "Design"
    );
    input.pointer_move(
        &scene,
        &layout,
        center(ComboGeometry::new(layout.at_path(&automatic).unwrap().bounds).entry),
    );
    input.pointer_press();
    input.pointer_release_target();
    input.edit_text(
        &mut ui,
        &scene,
        EditAction::SelectAll,
        EditSource::Keyboard,
        now,
    );
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("临时 工作区"),
        EditSource::Atomic,
        now
    ));
    ui.set_active_value("Research".into());
    ui.bind_model_workspaces(xrack_runtime::VecModel::from(vec![
        "Research".into(),
        "Design".into(),
    ]));
    let (scene, layout) = render(&ui, &input);
    assert_eq!(
        text_input_value(scene.at_path(&automatic).unwrap()),
        "临时 工作区"
    );
    let accept = input
        .choice_key(&scene, &layout, ChoiceKey::Accept)
        .unwrap();
    assert!(ui.control_at(&scene, &accept.path, accept.action));
    assert_eq!(ui.get_active_value(), "临时 工作区");
    let scene = ui.render_shared();
    assert_eq!(combo_index(scene.at_path(&automatic).unwrap()), None);
    assert_eq!(
        text_input_value(scene.at_path(&automatic).unwrap()),
        "临时 工作区"
    );
    assert!(ui.control_at(&scene, &automatic, ControlAction::Select(0)));
    ui.set_active_value("Design".into());
    let scene = ui.render_shared();
    assert_eq!(
        text_input_value(scene.at_path(&automatic).unwrap()),
        "Design"
    );
}

#[test]
fn combo_keyboard_cancel_and_accept_have_different_commit_behavior() {
    let mut ui = UiDriver::new(SelectionDemo::new(), FixedText, Size::new(560.0, 350.0));
    ui.click("workspace-box");
    ui.choice_key(ChoiceKey::End);
    ui.choice_key(ChoiceKey::Escape);
    assert_eq!(ui.node("workspace-box").int("current-index"), Some(1));
    ui.click("workspace-box");
    ui.choice_key(ChoiceKey::End);
    ui.choice_key(ChoiceKey::Accept);
    assert_eq!(ui.node("workspace-box").int("current-index"), Some(11));
    assert_eq!(ui.focused(), Some("workspace-box"));
    ui.click("lock-toggle");
    assert!(!ui.can_hit("workspace-box"));
}
