#![cfg(test)]

mod batch_cells;
mod editor_links;
mod formatted_edits;
mod text_surface;

use control_states_ui::{EditingStates, InteractionStates};
use parity_support::ParityHarness;
use xrack_runtime::{Component, ComponentExt, ControlAction, Value};
use xrack_testing::{
    ActivationKey, EditAction, NavigationKey as Key, Size, TableEditCommit, UiDriver,
};

type Pair = ParityHarness<InteractionStates>;

fn pair() -> Pair {
    ParityHarness::new(
        InteractionStates::new(),
        include_str!("control_states.xr"),
        "control_states.xr",
        "InteractionStates",
        Size::new(760., 540.),
    )
}

#[test]
fn escape_closes_one_choice_before_its_dialog() {
    let mut pair = pair();
    pair.click("launch");
    pair.click("picker");
    choice(&pair, true);
    escape(&mut pair, true);
    choice(&pair, false);
    pair.assert_property("dialog-open", InteractionStates::get_dialog_open, true);
    pair.assert_property("rejected", InteractionStates::get_rejected, 0);
    escape(&mut pair, true);
    pair.assert_property("dialog-open", InteractionStates::get_dialog_open, false);
    pair.assert_event_count("rejected", InteractionStates::get_rejected, 1);
}

fn escape(p: &mut Pair, handled: bool) {
    assert_eq!(p.escape(), handled);
}

fn choice(p: &Pair, open: bool) {
    assert_eq!(p.aot.input().choice_open(), open);
    assert_eq!(p.interpreter.input().choice_open(), open);
}

fn enter(p: &mut Pair) {
    assert!(p.activate(ActivationKey::Enter));
}

#[test]
fn dialog_combo_navigates_without_committing_then_accepts_once() {
    let mut p = pair();
    p.click("launch");
    assert_eq!(p.aot.focused(), Some("picker"));
    p.click("picker");
    let picker = p.control_snapshot("picker");
    assert!(picker.focused && picker.choice_open);
    assert_eq!(picker.role, xrack_layout::semantics::Role::ComboBox);
    assert!(p.navigate(Key::End));
    choice(&p, true);
    p.assert_property("selected", InteractionStates::get_selected, 0);
    enter(&mut p);
    choice(&p, false);
    p.assert_property("selected", InteractionStates::get_selected, 2);
    p.assert_property("chosen", InteractionStates::get_chosen, "Third".to_owned());
    p.assert_event_count("selections", InteractionStates::get_selections, 1);
    p.assert_event_count("accepted", InteractionStates::get_accepted, 0);
    p.click("confirm");
    p.assert_event_count("accepted", InteractionStates::get_accepted, 1);
    assert_eq!(p.aot.focused(), Some("launch"));
}

#[test]
fn dialog_choice_reacts_to_disabled_hidden_and_replaced_content() {
    for hide in [false, true] {
        let mut p = pair();
        p.click("launch");
        p.click("picker");
        let captured = p.capture("picker");
        assert!(p.navigate(Key::Down));
        if hide {
            p.set("show-choice", false, |ui| ui.set_show_choice(false));
        } else {
            p.set("blocked", true, |ui| ui.set_blocked(true));
        }
        choice(&p, false);
        assert_ne!(p.aot.focused(), Some("picker"));
        assert!(!p.control(&captured, ControlAction::Select(1)));
        p.assert_event_count("selections", InteractionStates::get_selections, 0);
        escape(&mut p, true);
        assert_eq!(p.aot.focused(), Some("launch"));
    }
    let mut p = pair();
    p.click("launch");
    p.click("picker");
    let old = p.capture("picker");
    p.set("options", Value::StringList(vec!["New".into()]), |ui| {
        ui.set_options(vec!["New".into()])
    });
    assert!(!p.control(&old, ControlAction::Select(2)));
    p.assert_event_count("selections", InteractionStates::get_selections, 0);
    p.set("options", Value::StringList(vec![]), |ui| {
        ui.set_options(vec![])
    });
    choice(&p, false);
}

#[test]
fn nested_dialog_restores_focus_one_layer_at_a_time() {
    let mut p = pair();
    p.click("launch");
    p.click("next");
    assert_eq!(p.aot.focused(), Some("cancel"));
    assert!(!p.aot.can_hit("confirm"));
    assert!(!p.interpreter.can_hit("confirm"));
    escape(&mut p, true);
    p.assert_property("child-open", InteractionStates::get_child_open, false);
    p.assert_property("dialog-open", InteractionStates::get_dialog_open, true);
    assert_eq!(p.aot.focused(), Some("next"));
    p.set("dismiss", false, |ui| ui.set_dismiss(false));
    escape(&mut p, false);
    p.assert_event_count("rejected", InteractionStates::get_rejected, 0);
    p.set("dismiss", true, |ui| ui.set_dismiss(true));
    escape(&mut p, true);
    assert_eq!(p.aot.focused(), Some("launch"));
    p.assert_event_count("rejected", InteractionStates::get_rejected, 1);
}

#[test]
fn drawer_and_anchored_popups_restore_the_trigger_after_the_choice() {
    for (trigger, field) in [
        ("show-drawer", "drawer-choice"),
        ("show-panel", "panel-choice"),
    ] {
        let mut p = pair();
        p.click(trigger);
        p.click(field);
        choice(&p, true);
        p.navigate(Key::End);
        escape(&mut p, true);
        choice(&p, false);
        p.assert_property("selected", InteractionStates::get_selected, 0);
        p.assert_event_count("closed", InteractionStates::get_closed, 0);
        assert_eq!(p.aot.focused(), Some(field));
        escape(&mut p, true);
        p.assert_event_count("closed", InteractionStates::get_closed, 1);
        assert_eq!(p.aot.focused(), Some(trigger));
    }
}

#[test]
fn outside_press_consumes_only_the_choice_then_obeys_popup_policy() {
    let mut p = pair();
    p.set("modal", false, |ui| ui.set_modal(false));
    p.click("show-panel");
    p.click("panel-choice");
    p.click("other");
    choice(&p, false);
    p.assert_property("popup-open", InteractionStates::get_popup_open, true);
    p.assert_event_count(
        "background-clicks",
        InteractionStates::get_background_clicks,
        0,
    );
    p.click("other");
    p.assert_property("popup-open", InteractionStates::get_popup_open, false);
    p.assert_event_count("closed", InteractionStates::get_closed, 1);
    p.assert_event_count(
        "background-clicks",
        InteractionStates::get_background_clicks,
        1,
    );
}

#[test]
fn menu_keyboard_skips_disabled_entries_and_escape_cancels() {
    let mut p = pair();
    for accept in [false, true] {
        assert!(p.aot.context_menu("area"));
        assert!(p.interpreter.context_menu("area"));
        assert!(p.navigate(Key::Home));
        if accept {
            enter(&mut p);
        } else {
            escape(&mut p, true);
        }
        assert!(p.aot.menus().is_empty() && p.interpreter.menus().is_empty());
        p.assert_event_count(
            "menu-actions",
            InteractionStates::get_menu_actions,
            i64::from(accept),
        );
    }
}

fn cell<C: Component>(d: &UiDriver<C>, slot: usize, column: usize) -> Vec<usize> {
    let key = d.node("sheet").children[slot].row_key.unwrap();
    d.find_table_cell_path("sheet", key, column).unwrap()
}

fn start_edit(p: &mut Pair) {
    p.aot.update(|ui| ui.invoke_edit_first());
    p.interpreter.update(|ui| {
        ui.invoke("edit-first", &[]).unwrap();
    });
    assert!(p.aot.input().table_cell_editing(&cell(&p.aot, 0, 0)));
    assert!(
        p.interpreter
            .input()
            .table_cell_editing(&cell(&p.interpreter, 0, 0))
    );
}

fn check_name<C: Component>(d: &UiDriver<C>, wanted: &str) {
    assert_eq!(
        d.scene().at_path(&cell(d, 0, 0)).unwrap().text("text"),
        Some(wanted)
    );
    let tree = d.node("folders");
    assert_eq!(
        tree.children[0].children[0].children[0].text("text"),
        Some(wanted)
    );
}

#[test]
fn shared_table_and_tree_commit_once_cancel_and_recheck_read_only() {
    let mut p = pair();
    start_edit(&mut p);
    p.aot.fill_focused("Discard");
    p.interpreter.fill_focused("Discard");
    escape(&mut p, true);
    check_name(&p.aot, "Parent");
    check_name(&p.interpreter, "Parent");
    start_edit(&mut p);
    p.aot.fill_focused("Renamed");
    p.interpreter.fill_focused("Renamed");
    enter(&mut p);
    check_name(&p.aot, "Renamed");
    check_name(&p.interpreter, "Renamed");
    start_edit(&mut p);
    p.aot.fill_focused("Blocked");
    p.interpreter.fill_focused("Blocked");
    p.set("locked", true, |ui| ui.set_locked(true));
    assert_ne!(p.aot.finish_table_edit(), TableEditCommit::Changed);
    assert_ne!(p.interpreter.finish_table_edit(), TableEditCommit::Changed);
    check_name(&p.aot, "Renamed");
    check_name(&p.interpreter, "Renamed");
}

#[test]
fn table_combo_selection_stays_local_and_does_not_click_through() {
    let mut p = pair();
    p.aot.click_at_path(&cell(&p.aot, 1, 1));
    p.interpreter.click_at_path(&cell(&p.interpreter, 1, 1));
    choice(&p, true);
    p.navigate(Key::Down);
    enter(&mut p);
    p.assert_property("selected", InteractionStates::get_selected, 1);
    p.assert_event_count("selections", InteractionStates::get_selections, 1);
    choice(&p, false);
    p.assert_event_count(
        "background-clicks",
        InteractionStates::get_background_clicks,
        0,
    );
}

#[test]
fn interaction_contract_is_independent_of_paint() {
    for kind in control_matrix::controls() {
        control_matrix::exercise(
            kind,
            &mut xrack_testing::FixedText,
            |text, scene, _| xrack_layout::layout(scene, control_matrix::VIEWPORT, text),
            |_, _, _, _, snapshot| {
                use xrack_layout::semantics::Role;
                use xrack_runtime::ControlBehavior::*;
                match snapshot.behavior {
                    ComboBox => assert!(matches!(
                        snapshot.role,
                        Role::ComboBox | Role::EditableComboBox
                    )),
                    TreeView => assert_eq!(snapshot.role, Role::Tree),
                    TableSelection => assert_eq!(snapshot.role, Role::Table),
                    SearchField => assert_eq!(snapshot.role, Role::SearchInput),
                    TextEntry => assert!(matches!(
                        snapshot.role,
                        Role::TextInput | Role::SearchInput | Role::PasswordInput
                    )),
                    MultilineEntry => assert_eq!(snapshot.role, Role::MultilineTextInput),
                    _ => {}
                }
            },
        );
    }
}

#[test]
fn interactive_controls_cancel_pending_input_and_recover_on_restore() {
    use xrack_layout::{Interaction, layout};
    use xrack_testing::FixedText;
    let size = Size::new(200., 100.);
    let mut missing = Vec::new();
    for kind in control_matrix::controls() {
        let scene = control_matrix::window(kind);
        let path = control_matrix::target_path(kind);
        let frame = layout(&scene, size, &mut FixedText);
        let mut input = Interaction::default();
        let Some(target) = input.accessibility_target(&scene, &frame, path) else {
            missing.push(kind);
            continue;
        };
        for property in ["enabled", "visible"] {
            let mut inactive = scene.clone();
            inactive.children_mut()[0].write_input(property, false);
            let other = layout(&inactive, size, &mut FixedText);
            input.focus_target(&scene, &frame, target.clone());
            if target.focusable {
                assert!(input.is_focused(path), "{kind} should accept focus");
            }
            input.key_press_with_scene(&scene, ActivationKey::Space);
            input.reconcile(&inactive, &other);
            assert!(!input.is_focused(path), "{kind} {property}");
            assert!(
                input
                    .key_release_with_scene(&inactive, ActivationKey::Space)
                    .is_none(),
                "{kind} {property}"
            );
            assert!(
                input
                    .accessibility_target(&inactive, &other, path)
                    .is_none(),
                "{kind} {property}"
            );
            input.reconcile(&scene, &frame);
            assert!(
                input.accessibility_target(&scene, &frame, path).is_some(),
                "{kind} {property}"
            );
        }
    }
    assert!(missing.is_empty(), "unreachable {missing:?}");
}

fn move_parent(p: &mut Pair) {
    p.aot.update(|ui| ui.invoke_move_parent());
    p.interpreter.update(|ui| {
        ui.invoke("move-parent", &[]).unwrap();
    });
    parity_support::assert_same_scene(p.interpreter.scene(), p.aot.scene());
}

#[test]
fn tree_expansion_keyboard_navigation_and_reorder_follow_keys() {
    let mut p = pair();
    for _ in 0..8 {
        if p.aot.focused() == Some("folders") {
            break;
        }
        p.aot.tab();
        p.interpreter.tab();
    }
    assert_eq!(p.aot.focused(), Some("folders"));
    assert_eq!(p.interpreter.focused(), Some("folders"));
    assert!(p.navigate(Key::Home));
    p.assert_property("current", InteractionStates::get_current, 1);
    assert!(p.navigate(Key::Right));
    p.assert_event_count("expansions", InteractionStates::get_expansions, 1);
    assert_eq!(p.aot.node("folders").children.len(), 3);
    assert!(p.navigate(Key::Right));
    p.assert_property("current", InteractionStates::get_current, 2);
    move_parent(&mut p);
    p.assert_property("current", InteractionStates::get_current, 2);
    assert!(p.navigate(Key::Left));
    p.assert_property("current", InteractionStates::get_current, 1);
    assert!(p.navigate(Key::Left));
    p.assert_event_count("collapses", InteractionStates::get_collapses, 1);
    assert_eq!(p.aot.node("folders").children.len(), 2);
    p.set("blocked", true, |ui| ui.set_blocked(true));
    assert_ne!(p.aot.focused(), Some("folders"));
    assert!(!p.navigate(Key::Right));
    p.assert_event_count("expansions", InteractionStates::get_expansions, 1);
}

#[test]
fn editing_tracks_a_moved_row_and_never_writes_to_a_replacement() {
    let mut p = pair();
    start_edit(&mut p);
    p.aot.fill_focused("Moved");
    p.interpreter.fill_focused("Moved");
    move_parent(&mut p);
    assert!(p.aot.input().table_cell_editing(&cell(&p.aot, 2, 0)));
    assert!(
        p.interpreter
            .input()
            .table_cell_editing(&cell(&p.interpreter, 2, 0))
    );
    enter(&mut p);
    assert_eq!(
        p.aot
            .scene()
            .at_path(&cell(&p.aot, 2, 0))
            .unwrap()
            .text("text"),
        Some("Moved")
    );
    start_edit(&mut p);
    p.aot.fill_focused("Discard");
    p.interpreter.fill_focused("Discard");
    p.aot.update(|ui| ui.invoke_remove_first());
    p.interpreter.update(|ui| {
        ui.invoke("remove-first", &[]).unwrap();
    });
    assert_eq!(p.aot.finish_table_edit(), TableEditCommit::Rejected);
    assert_eq!(p.interpreter.finish_table_edit(), TableEditCommit::Rejected);
    parity_support::assert_same_scene(p.interpreter.scene(), p.aot.scene());
    assert_eq!(
        p.aot
            .scene()
            .at_path(&cell(&p.aot, 0, 0))
            .unwrap()
            .text("text"),
        Some("Sibling")
    );
}

#[test]
fn table_edit_on_click_and_double_click_obey_the_live_edit_policy() {
    for single in [false, true] {
        let mut p = pair();
        p.set("click-edit", single, |ui| ui.set_click_edit(single));
        for &expected in if single {
            &[true][..]
        } else {
            &[false, true][..]
        } {
            p.aot.click_at_path(&cell(&p.aot, 0, 0));
            p.interpreter.click_at_path(&cell(&p.interpreter, 0, 0));
            assert_eq!(
                p.aot.input().table_cell_editing(&cell(&p.aot, 0, 0)),
                expected
            );
            assert_eq!(
                p.interpreter
                    .input()
                    .table_cell_editing(&cell(&p.interpreter, 0, 0)),
                expected
            );
        }
        escape(&mut p, true);
        p.set("locked", true, |ui| ui.set_locked(true));
        p.aot.click_at_path(&cell(&p.aot, 0, 0));
        p.interpreter.click_at_path(&cell(&p.interpreter, 0, 0));
        assert!(!p.aot.begin_table_edit() && !p.interpreter.begin_table_edit());
    }
}

#[test]
fn opening_a_modal_invalidates_an_existing_table_choice() {
    let mut p = pair();
    p.aot.click_at_path(&cell(&p.aot, 0, 1));
    p.interpreter.click_at_path(&cell(&p.interpreter, 0, 1));
    choice(&p, true);
    p.navigate(Key::End);
    p.set("dialog-open", true, |ui| ui.set_dialog_open(true));
    choice(&p, false);
    assert_eq!(p.aot.focused(), Some("picker"));
    assert!(
        p.aot
            .input()
            .accessibility_target(p.aot.scene(), p.aot.layout(), &cell(&p.aot, 0, 1))
            .is_none()
    );
    escape(&mut p, true);
    p.assert_event_count("selections", InteractionStates::get_selections, 0);
    p.assert_property("selected", InteractionStates::get_selected, 0);
}

#[test]
fn tab_moves_within_the_dialog_and_dismisses_the_choice_without_a_commit() {
    let mut p = pair();
    p.click("launch");
    p.click("picker");
    p.navigate(Key::End);
    p.aot.tab();
    p.interpreter.tab();
    choice(&p, false);
    assert_eq!(p.aot.focused(), Some("next"));
    p.aot.tab_with_direction(true);
    p.interpreter.tab_with_direction(true);
    assert_eq!(p.aot.focused(), Some("picker"));
    p.assert_event_count("selections", InteractionStates::get_selections, 0);
    p.assert_property("dialog-open", InteractionStates::get_dialog_open, true);
}

#[test]
fn closing_parent_before_child_restores_surviving_focus() {
    let mut p = pair();
    p.click("launch");
    p.click("next");
    p.set("dialog-open", false, |ui| ui.set_dialog_open(false));
    p.set("child-open", false, |ui| ui.set_child_open(false));
    assert_eq!(p.aot.focused(), Some("launch"));
    assert!(!p.aot.input().choice_open());
    assert!(p.aot.can_hit("other") && p.interpreter.can_hit("other"));
}

#[test]
fn modal_backdrop_respects_dismissal_without_clicking_through() {
    for dismiss in [true, false] {
        let mut p = pair();
        p.set("dismiss", dismiss, |ui| ui.set_dismiss(dismiss));
        p.click("show-panel");
        p.click("panel-choice");
        p.click("other");
        choice(&p, false);
        p.assert_property("popup-open", InteractionStates::get_popup_open, true);
        assert_eq!(p.aot.try_click("other").is_ok(), dismiss);
        assert_eq!(p.interpreter.try_click("other").is_ok(), dismiss);
        p.assert_property("popup-open", InteractionStates::get_popup_open, !dismiss);
        p.assert_event_count(
            "background-clicks",
            InteractionStates::get_background_clicks,
            0,
        );
        p.assert_event_count("closed", InteractionStates::get_closed, i64::from(dismiss));
    }
}

#[test]
fn editors_recheck_writability_and_require_focus_again_after_disable() {
    for id in ["field0", "field1", "field2", "field3", "field4"] {
        let mut p = editors();
        p.click(id);
        p.aot.fill_focused("初稿");
        p.interpreter.fill_focused("初稿");
        p.assert_event_count("edits", EditingStates::get_edits, 1);
        p.set("locked", true, |ui| ui.set_locked(true));
        for stage in ["locked", "disabled", "restored"] {
            if stage == "disabled" {
                p.set("blocked", true, |ui| ui.set_blocked(true));
                p.set("locked", false, |ui| ui.set_locked(false));
            } else if stage == "restored" {
                p.set("blocked", false, |ui| ui.set_blocked(false));
            }
            assert!(
                !p.aot.edit_focused(EditAction::ReplaceAll("stale")),
                "{id} {stage}"
            );
            assert!(
                !p.interpreter.edit_focused(EditAction::ReplaceAll("stale")),
                "{id} {stage}"
            );
            p.assert_property("draft", EditingStates::get_draft, "初稿".into());
            p.assert_event_count("edits", EditingStates::get_edits, 1);
        }
        p.click(id);
        p.aot.fill_focused("最终");
        p.interpreter.fill_focused("最终");
        p.assert_property("draft", EditingStates::get_draft, "最终".into());
        p.assert_event_count("edits", EditingStates::get_edits, 2);
    }
}

#[test]
fn picker_popups_cancel_once_and_restore_focus_on_reopen() {
    use controls_ui::{CalendarDemo, ColorDemo, FontPickerDemo, TimeDemo};
    macro_rules! check_picker {
        ($demo:ident, $id:literal) => {{
            let mut p = ParityHarness::new(
                $demo::new(),
                include_str!("../../../examples/controls/controls.xr"),
                "controls.xr",
                stringify!($demo),
                Size::new(720., 540.),
            );
            let before = p.aot.component().get_selected();
            for count in 1..=2 {
                p.click($id);
                p.assert_property("picker-open", $demo::get_picker_open, true);
                assert!(p.aot.try_escape() && p.interpreter.try_escape());
                p.assert_property("picker-open", $demo::get_picker_open, false);
                p.assert_event_count("cancels", $demo::get_cancels, count);
                p.assert_event_count("accepts", $demo::get_accepts, 0);
                p.assert_property("selected", $demo::get_selected, before.clone());
                assert_eq!(p.aot.focused(), Some($id));
                assert_eq!(p.interpreter.focused(), Some($id));
            }
        }};
    }
    check_picker!(CalendarDemo, "open-picker");
    check_picker!(TimeDemo, "open-time");
    check_picker!(ColorDemo, "open-color");
    check_picker!(FontPickerDemo, "open-font");
}

#[test]
fn pointer_contacts_do_not_survive_an_inactive_ancestor() {
    use xrack_layout::{Interaction, Point, layout};
    use xrack_testing::FixedText;
    let size = Size::new(200., 100.);
    let mut missing = Vec::new();
    for kind in control_matrix::controls() {
        let scene = control_matrix::window(kind);
        let frame = layout(&scene, size, &mut FixedText);
        let path = control_matrix::target_path(kind);
        let mut input = Interaction::default();
        if kind == xrack_runtime::ItemKind::ScrollBar {
            let item = frame.at_path(path).unwrap();
            let bar = item
                .scroll_bars(scene.at_path(path).unwrap())
                .next()
                .unwrap();
            let thumb = item.window_bounds(bar.thumb);
            let point = Point {
                x: thumb.x + thumb.width / 2.,
                y: thumb.y + thumb.height / 2.,
            };
            for property in ["enabled", "visible"] {
                input.pointer_move(&scene, &frame, point);
                assert!(input.scroll_bar_press(&scene, &frame).is_some());
                assert!(input.scroll_bar_captured());
                let mut inactive = scene.clone();
                inactive.children_mut()[0].write_input(property, false);
                input.reconcile(&inactive, &layout(&inactive, size, &mut FixedText));
                // Capture swallows the eventual release, even if the bar returns.
                assert!(
                    !input.scroll_bar_highlighted(path, bar.orientation),
                    "{kind} {property}"
                );
                input.reconcile(&scene, &frame);
                input.pointer_move(&scene, &frame, Point { x: 160., y: 60. });
                assert!(
                    matches!(
                        input.release_scroll_bar(&scene, &frame),
                        Some(xrack_layout::ScrollBarUpdate::Unchanged)
                    ),
                    "{kind} {property}"
                );
                assert!(!input.scroll_bar_captured());
            }
            continue;
        }
        let Some(point) = control_matrix::hit_point(&scene, &frame, &input, path) else {
            missing.push(kind);
            continue;
        };
        for property in ["enabled", "visible"] {
            input.pointer_move(&scene, &frame, point);
            assert!(input.is_hovered(path), "{kind}");
            input.pointer_press_in_scene(&scene, &frame);
            assert!(input.is_pressed(path), "{kind}");
            let mut inactive = scene.clone();
            inactive.children_mut()[0].write_input(property, false);
            let other = layout(&inactive, size, &mut FixedText);
            input.reconcile(&inactive, &other);
            assert!(!input.is_pressed(path), "{kind} {property}");
            assert!(!input.is_hovered(path), "{kind} {property}");
            input.reconcile(&scene, &frame);
            assert!(
                input.pointer_release_target().is_none(),
                "{kind} {property}"
            );
            assert!(input.is_hovered(path), "{kind} {property}");
        }
    }
    assert!(missing.is_empty(), "no pointer target {missing:?}");
}

#[test]
fn submenu_escape_pops_one_level_and_reopening_dispatches_only_the_leaf() {
    let mut p = pair();
    assert!(p.aot.context_menu("area") && p.interpreter.context_menu("area"));
    for accept in [false, true] {
        assert!(p.navigate(Key::End));
        assert!(p.navigate(Key::Right));
        assert_eq!(p.aot.menus().len(), 2);
        assert_eq!(p.interpreter.menus().len(), 2);
        if accept {
            enter(&mut p);
        } else {
            escape(&mut p, true);
            assert_eq!(p.aot.menus().len(), 1);
            assert_eq!(p.interpreter.menus().len(), 1);
            p.assert_event_count("menu-actions", InteractionStates::get_menu_actions, 0);
        }
    }
    p.assert_event_count("menu-actions", InteractionStates::get_menu_actions, 10);
    assert!(p.aot.menus().is_empty() && p.interpreter.menus().is_empty());
}

#[test]
fn deleting_a_row_with_an_open_combo_cannot_select_for_the_next_row() {
    let mut p = pair();
    p.aot.click_at_path(&cell(&p.aot, 0, 1));
    p.interpreter.click_at_path(&cell(&p.interpreter, 0, 1));
    choice(&p, true);
    assert!(p.navigate(Key::End));
    p.aot.update(|ui| ui.invoke_remove_first());
    p.interpreter.update(|ui| {
        ui.invoke("remove-first", &[]).unwrap();
    });
    choice(&p, false);
    escape(&mut p, false);
    p.assert_property("selected", InteractionStates::get_selected, 0);
    p.assert_event_count("selections", InteractionStates::get_selections, 0);
}

#[test]
fn tree_cell_edits_propagate_back_to_the_table_but_cancellation_does_not() {
    let mut p = pair();
    for commit in [false, true] {
        let mut path = p.aot.path("folders");
        path.extend([0, 0, 0]);
        p.aot.click_at_path(&path);
        p.interpreter.click_at_path(&path);
        assert!(p.aot.begin_table_edit() && p.interpreter.begin_table_edit());
        p.aot.fill_focused("From tree");
        p.interpreter.fill_focused("From tree");
        if commit {
            enter(&mut p);
        } else {
            escape(&mut p, true);
        }
        let expected = if commit { "From tree" } else { "Parent" };
        check_name(&p.aot, expected);
        check_name(&p.interpreter, expected);
    }
}

#[test]
fn live_search_ignores_stale_results_and_commits_only_the_highlighted_suggestion() {
    use async_ui::AsyncDemo;
    let mut p = ParityHarness::new(
        AsyncDemo::new(),
        include_str!("../../../examples/async_demo/async.xr"),
        "async.xr",
        "AsyncDemo",
        Size::new(540., 350.),
    );
    p.click("query-field");
    p.aot.fill_focused("cloud");
    p.interpreter.fill_focused("cloud");
    let suggestions = vec!["cloud files".to_owned(), "cloud storage".to_owned()];
    p.set(
        "suggestions",
        Value::StringList(suggestions.clone()),
        |ui| ui.set_suggestions(suggestions),
    );
    assert!(!p.aot.input().choice_open() && !p.interpreter.input().choice_open());
    p.set("result-query", "cloud".to_owned(), |ui| {
        ui.set_result_query("cloud".into())
    });
    assert!(p.aot.input().choice_open() && p.interpreter.input().choice_open());
    assert!(p.navigate(Key::Down));
    p.assert_property("query", AsyncDemo::get_query, "cloud".into());
    assert!(p.aot.activate(ActivationKey::Enter) && p.interpreter.activate(ActivationKey::Enter));
    p.assert_property("query", AsyncDemo::get_query, "cloud files".into());
    assert!(!p.aot.input().choice_open() && !p.interpreter.input().choice_open());
}

#[test]
fn time_picker_wheels_reject_a_stale_action_after_the_owner_is_disabled() {
    use controls_ui::TimeDemo;
    use xrack_runtime::{Time, Tumbler};
    let mut p = ParityHarness::new(
        TimeDemo::new(),
        include_str!("../../../examples/controls/controls.xr"),
        "controls.xr",
        "TimeDemo",
        Size::new(520., 372.),
    );
    let mut path = p.aot.path("inline-time");
    path.push(0);
    let scene = p.aot.scene().clone();
    let live = p.interpreter.scene().clone();
    let action = Tumbler::from_node(scene.at_path(&path).unwrap())
        .select(5)
        .unwrap();
    for enabled in [false, true] {
        p.set("inline-enabled", enabled, |ui| {
            ui.set_inline_enabled(enabled)
        });
        p.aot
            .update(|ui| assert_eq!(ui.control_at(&scene, &path, action), enabled));
        p.interpreter
            .update(|ui| assert_eq!(ui.control_at(&live, &path, action), enabled));
        p.assert_event_count("changes", TimeDemo::get_changes, i64::from(enabled));
        p.assert_property(
            "selected",
            TimeDemo::get_selected,
            Time::new(if enabled { 5 } else { 23 }, 58, 41).unwrap(),
        );
    }
}

#[test]
fn two_slow_clicks_do_not_start_a_table_edit() {
    let mut p = pair();
    for _ in 0..2 {
        p.aot.click_at_path(&cell(&p.aot, 0, 0));
        p.interpreter.click_at_path(&cell(&p.interpreter, 0, 0));
        assert!(!p.aot.input().table_cell_editing(&cell(&p.aot, 0, 0)));
        assert!(
            !p.interpreter
                .input()
                .table_cell_editing(&cell(&p.interpreter, 0, 0))
        );
        p.aot.advance_time(std::time::Duration::from_secs(1));
        p.interpreter
            .advance_time(std::time::Duration::from_secs(1));
    }
}

#[test]
fn tri_state_cycle_keeps_keyboard_and_pointer_edits_in_order() {
    use controls_ui::CheckStateDemo;
    use xrack_runtime::CheckState;
    let mut p = ParityHarness::new(
        CheckStateDemo::new(),
        include_str!("../../../examples/controls/controls.xr"),
        "controls.xr",
        "CheckStateDemo",
        Size::new(452., 350.),
    );
    for (index, state) in [
        CheckState::PartiallyChecked,
        CheckState::Checked,
        CheckState::Unchecked,
    ]
    .into_iter()
    .enumerate()
    {
        if index == 1 {
            assert!(p.aot.activate(ActivationKey::Space));
            assert!(p.interpreter.activate(ActivationKey::Space));
        } else {
            p.click("cycle");
        }
        p.assert_property("cycle-state", CheckStateDemo::get_cycle_state, state);
        assert_eq!(p.control_snapshot("cycle").checked, Some(state));
        p.assert_event_count(
            "cycle-edits",
            CheckStateDemo::get_cycle_edits,
            index as i64 + 1,
        );
    }
}

fn editors() -> ParityHarness<EditingStates> {
    ParityHarness::new(
        EditingStates::new(),
        include_str!("control_states.xr"),
        "control_states.xr",
        "EditingStates",
        Size::new(320., 360.),
    )
}

#[test]
fn tab_policy_preserves_pointer_access_and_updates_visual_focus_without_blur() {
    let mut p = editors();
    let tab = |p: &mut ParityHarness<EditingStates>, reverse, expected| {
        p.aot.tab_with_direction(reverse);
        p.interpreter.tab_with_direction(reverse);
        assert_eq!(p.aot.focused(), Some(expected));
        assert_eq!(p.interpreter.focused(), Some(expected));
        p.assert_property(
            "first-visual",
            EditingStates::get_first_visual,
            expected == "field0",
        );
    };
    tab(&mut p, false, "field0");
    p.click("field0");
    p.assert_property("first-focused", EditingStates::get_first_focused, true);
    p.assert_property("first-visual", EditingStates::get_first_visual, false);
    tab(&mut p, false, "field2");
    tab(&mut p, true, "field0");
    p.click("field1");
    tab(&mut p, false, "field2");
    p.set("include-middle", true, |ui| ui.set_include_middle(true));
    tab(&mut p, true, "field1");
    p.set("include-middle", false, |ui| ui.set_include_middle(false));
    assert_eq!(p.aot.focused(), Some("field1"));
    tab(&mut p, true, "field0");
    tab(&mut p, true, "field4");
    tab(&mut p, false, "field0");
}

#[test]
fn ime_exposes_only_live_composition_and_commits_one_edit() {
    for id in ["field0", "field1", "field2", "field3", "field4"] {
        let mut p = editors();
        p.click(id);
        p.aot.fill_focused("");
        p.interpreter.fill_focused("");
        assert!(
            p.aot.begin_composition(7) && p.interpreter.begin_composition(7),
            "{id}"
        );
        p.assert_property("composing", EditingStates::get_composing, true);
        for text in ["ni", "nihao", "你好"] {
            assert!(p.aot.update_composition(7, text) && p.interpreter.update_composition(7, text));
            p.assert_property("draft", EditingStates::get_draft, String::new());
            p.assert_event_count("edits", EditingStates::get_edits, 1);
        }
        assert!(!p.aot.finish_composition(6, "old") && !p.interpreter.finish_composition(6, "old"));
        p.assert_property("composing", EditingStates::get_composing, true);
        assert!(p.aot.finish_composition(7, "你好") && p.interpreter.finish_composition(7, "你好"));
        p.assert_property("composing", EditingStates::get_composing, false);
        p.assert_property("draft", EditingStates::get_draft, "你好".into());
        p.assert_event_count("edits", EditingStates::get_edits, 2);
    }
}

#[test]
fn stale_ime_commit_cannot_follow_focus_or_survive_read_only() {
    for change in ["focus", "locked", "blocked", "escape"] {
        let mut p = editors();
        p.click("field0");
        assert!(p.aot.begin_composition(9) && p.interpreter.begin_composition(9));
        assert!(p.aot.update_composition(9, "pin") && p.interpreter.update_composition(9, "pin"));
        p.assert_property("composing", EditingStates::get_composing, true);
        match change {
            "focus" => p.click("field2"),
            "locked" => p.set("locked", true, |ui| ui.set_locked(true)),
            "blocked" => p.set("blocked", true, |ui| ui.set_blocked(true)),
            _ => {
                p.aot.escape();
                p.interpreter.escape();
            }
        }
        p.assert_property("composing", EditingStates::get_composing, false);
        assert!(
            !p.aot.finish_composition(9, "拼") && !p.interpreter.finish_composition(9, "拼"),
            "{change}"
        );
        p.assert_property("draft", EditingStates::get_draft, "Base".into());
        p.assert_event_count("edits", EditingStates::get_edits, 0);
    }
}

#[test]
fn explicit_tree_expansion_does_not_toggle_or_change_the_current_key() {
    let mut p = pair();
    for _ in 0..8 {
        if p.aot.focused() == Some("folders") {
            break;
        }
        p.aot.tab();
        p.interpreter.tab();
    }
    assert!(p.navigate(Key::Home));
    for (key, changed, expansions, collapses) in [
        ("+", true, 1, 0),
        ("+", false, 1, 0),
        ("-", true, 1, 1),
        ("-", false, 1, 1),
    ] {
        let mods = xrack_runtime::KeyModifiers {
            shift: key == "+",
            ..Default::default()
        };
        assert_eq!(p.aot.selection_key(key, mods), changed);
        assert_eq!(p.interpreter.selection_key(key, mods), changed);
        p.assert_property("current", InteractionStates::get_current, 1);
        p.assert_event_count("expansions", InteractionStates::get_expansions, expansions);
        p.assert_event_count("collapses", InteractionStates::get_collapses, collapses);
    }
    assert!(p.navigate(Key::End));
    assert!(!p.aot.selection_key("+", Default::default()));
    assert!(!p.interpreter.selection_key("+", Default::default()));
    p.assert_event_count("expansions", InteractionStates::get_expansions, 1);
}

#[test]
fn candidate_navigation_does_not_submit_change_focus_or_cancel_the_ime() {
    let mut p = editors();
    p.click("field1");
    assert!(p.aot.begin_composition(15) && p.interpreter.begin_composition(15));
    assert!(p.aot.update_composition(15, "shi") && p.interpreter.update_composition(15, "shi"));
    assert!(p.navigate(Key::Down));
    assert!(p.aot.activate(ActivationKey::Enter));
    assert!(p.interpreter.activate(ActivationKey::Enter));
    p.aot.tab();
    p.interpreter.tab();
    p.assert_property("composing", EditingStates::get_composing, true);
    assert_eq!(p.aot.focused(), Some("field1"));
    p.assert_property("draft", EditingStates::get_draft, "Base".into());
    assert!(p.aot.finish_composition(15, "试") && p.interpreter.finish_composition(15, "试"));
    p.assert_event_count("edits", EditingStates::get_edits, 1);
    p.aot.tab();
    p.interpreter.tab();
    assert_eq!(p.aot.focused(), Some("field2"));
    assert_eq!(p.interpreter.focused(), Some("field2"));
}

fn nested_folders() -> Pair {
    let mut p = pair();
    p.aot.update(|ui| ui.invoke_add_branches());
    p.interpreter.update(|ui| {
        ui.invoke("add-branches", &[]).unwrap();
    });
    for _ in 0..8 {
        if p.aot.focused() == Some("folders") {
            break;
        }
        p.aot.tab();
        p.interpreter.tab();
    }
    assert!(p.navigate(Key::Home));
    p.assert_property("current", InteractionStates::get_current, 1);
    p
}

#[test]
fn recursive_keys_affect_one_branch_and_only_notify_once() {
    let mut p = nested_folders();
    for (key, changed, rows, opened, closed) in [
        ("+", true, 3, 1, 0),
        ("*", true, 5, 2, 0),
        ("*", false, 5, 2, 0),
        ("-", true, 2, 2, 1),
        ("/", true, 2, 2, 2),
        ("/", false, 2, 2, 2),
        ("+", true, 3, 3, 2),
        ("*", true, 5, 4, 2),
        ("/", true, 2, 4, 3),
    ] {
        let modifiers = xrack_runtime::KeyModifiers {
            shift: key == "*",
            ..Default::default()
        };
        assert_eq!(p.aot.selection_key(key, modifiers), changed, "{key}");
        assert_eq!(
            p.interpreter.selection_key(key, modifiers),
            changed,
            "{key}"
        );
        p.assert_property("current", InteractionStates::get_current, 1);
        p.assert_event_count("expansions", InteractionStates::get_expansions, opened);
        p.assert_event_count("collapses", InteractionStates::get_collapses, closed);
        assert_eq!(p.aot.node("folders").children.len(), rows);
    }
}

#[test]
fn pending_recursive_action_rechecks_the_current_key_and_permission() {
    let mut p = nested_folders();
    let target = p.capture("folders");
    let action = p
        .aot
        .input()
        .selection_key_action(p.aot.scene(), p.aot.layout(), "*", Default::default())
        .unwrap()
        .action;
    assert!(p.navigate(Key::End));
    assert!(!p.control(&target, action));
    assert!(p.navigate(Key::Home));
    p.set("blocked", true, |ui| ui.set_blocked(true));
    assert!(!p.control(&target, action));
    p.assert_event_count("expansions", InteractionStates::get_expansions, 0);
}

#[test]
fn seeded_unicode_editor_trace_preserves_focus_selection_and_ime_invariants() {
    use xrack_testing::EditAction::*;
    let mut p = editors();
    p.click("field3");
    let mut seed = 0xd1b5_4a32_u32;
    let mut session = 0;
    for step in 0..768 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let select = seed & 0x80 != 0;
        let before = p.aot.component().get_draft();
        let locked = p.aot.component().get_locked();
        let blocked = p.aot.component().get_blocked();
        let old_edits = p.aot.component().get_edits();
        match seed % 20 {
            0 => p.set("locked", !locked, |ui| ui.set_locked(!locked)),
            1 => p.set("blocked", !blocked, |ui| ui.set_blocked(!blocked)),
            2 if !blocked => p.click(
                ["field0", "field1", "field2", "field3", "field4"][(seed >> 12) as usize % 5],
            ),
            3 => {
                p.aot.tab_with_direction(select);
                p.interpreter.tab_with_direction(select);
            }
            4 => {
                session += 1;
                assert_eq!(
                    p.aot.begin_composition(session),
                    p.interpreter.begin_composition(session)
                );
            }
            5 => assert_eq!(
                p.aot.update_composition(session, "pīn"),
                p.interpreter.update_composition(session, "pīn")
            ),
            6 | 7 => {
                let id = if seed % 20 == 6 {
                    session
                } else {
                    session.saturating_sub(1)
                };
                assert_eq!(
                    p.aot.finish_composition(id, "拼"),
                    p.interpreter.finish_composition(id, "拼")
                );
                if id != session {
                    assert_eq!(
                        before,
                        p.aot.component().get_draft(),
                        "stale session at {step}"
                    );
                }
            }
            8 => assert_eq!(p.aot.try_escape(), p.interpreter.try_escape()),
            _ => {
                let edit = match seed % 20 {
                    9 => Backspace,
                    10 => Delete,
                    11 => Left(select),
                    12 => Right(select),
                    13 => Home(select),
                    14 => End(select),
                    15 => SelectAll,
                    16 => WordLeft(select),
                    17 => WordRight(select),
                    _ => Insert(["界", "é", "👩‍🚀", "אב", "\n", "🇨🇳"][(seed >> 8) as usize % 6]),
                };
                assert_eq!(
                    p.aot.edit_focused(edit),
                    p.interpreter.edit_focused(edit),
                    "edit at {step}"
                );
            }
        }
        let draft = p.aot.component().get_draft();
        let count = p.aot.component().get_edits();
        if blocked || locked {
            assert_eq!(draft, before, "write during locked step {step}");
        }
        assert!(
            (old_edits..=old_edits + 1).contains(&count),
            "duplicate edits at {step}"
        );
        p.assert_property("draft", EditingStates::get_draft, draft.clone());
        p.assert_event_count("edits", EditingStates::get_edits, count);
        p.assert_property(
            "composing",
            EditingStates::get_composing,
            p.aot.input().text_composition_active(),
        );
        let state = |input: &xrack_layout::Interaction| {
            input
                .editor
                .as_ref()
                .map(|e| (e.anchor(&draft), e.caret(&draft), e.preedit.clone()))
        };
        assert_eq!(
            state(p.aot.input()),
            state(p.interpreter.input()),
            "editor at {step}"
        );
    }
}

#[test]
fn editor_clipboard_contract_tracks_selection_lock_and_availability() {
    use xrack_runtime::TextCommand::{Copy, Cut, Paste};
    use xrack_testing::ClipboardAccess;
    for id in ["field0", "field1", "field2", "field3", "field4"] {
        let mut p = editors();
        p.click(id);
        assert!(p.control_snapshot(id).focused, "{id}");
        let select_all = |p: &mut ParityHarness<EditingStates>| {
            p.aot.edit_focused(EditAction::SelectAll);
            p.interpreter.edit_focused(EditAction::SelectAll);
        };
        select_all(&mut p);
        assert_eq!(
            p.control_snapshot(id).clipboard,
            ClipboardAccess {
                copy: true,
                cut: true,
                paste: true
            },
            "{id}"
        );
        let mut contents = String::new();
        assert!(p.clipboard(Copy, &mut contents));
        assert_eq!(contents, "Base");
        p.assert_event_count("edits", EditingStates::get_edits, 0);
        assert!(p.clipboard(Cut, &mut contents));
        p.assert_property("draft", EditingStates::get_draft, String::new());
        p.assert_event_count("edits", EditingStates::get_edits, 1);
        contents = "中文 👋".into();
        assert!(p.clipboard(Paste, &mut contents));
        p.assert_property("draft", EditingStates::get_draft, contents.clone());
        p.assert_event_count("edits", EditingStates::get_edits, 2);
        p.set("locked", true, |ui| ui.set_locked(true));
        select_all(&mut p);
        assert_eq!(
            p.control_snapshot(id).clipboard,
            ClipboardAccess {
                copy: true,
                cut: false,
                paste: false
            },
            "{id}"
        );
        assert!(!p.clipboard(Cut, &mut contents));
        assert!(!p.clipboard(Paste, &mut contents));
        assert!(p.clipboard(Copy, &mut contents));
        p.set("blocked", true, |ui| ui.set_blocked(true));
        let blocked = p.control_snapshot(id);
        assert!(!blocked.focused && !blocked.reachable);
        assert_eq!(blocked.clipboard, ClipboardAccess::default());
        assert!(!p.clipboard(Paste, &mut contents));
        p.assert_event_count("edits", EditingStates::get_edits, 2);
    }
}
