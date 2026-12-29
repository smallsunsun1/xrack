//! Rich editor commands in a generated component and in the MLIR interpreter.
use control_states_ui::FormattedEditorDemo as Demo;
use parity_support::ParityHarness;
use xrack_runtime::{CheckState, Color, StyledText, Value};
use xrack_testing::{EditAction, Size};

type Pair = ParityHarness<Demo>;

fn make() -> Pair {
    ParityHarness::new(
        Demo::new(),
        include_str!("control_states.xr"),
        "control_states.xr",
        "FormattedEditorDemo",
        Size::new(420., 248.),
    )
}

fn select(p: &mut Pair, a: i64, b: i64) {
    p.aot.update(|ui| ui.invoke_select_range(a, b));
    p.interpreter.update(|ui| {
        ui.invoke("select-range", &[Value::Int(a), Value::Int(b)])
            .unwrap();
    });
}

fn insert(p: &mut Pair, html: &str) {
    let value = StyledText::from_html(html).unwrap();
    p.aot.update(|ui| ui.invoke_insert_fragment(value.clone()));
    p.interpreter.update(|ui| {
        ui.invoke("insert-fragment", &[Value::StyledText(value)])
            .unwrap();
    });
}

fn command(p: &mut Pair, name: &str, call: impl FnOnce(&mut Demo)) {
    p.aot.update(call);
    p.interpreter.update(|ui| {
        ui.invoke(name, &[]).unwrap();
    });
}

fn undo(p: &mut Pair) {
    command(p, "undo-edit", |ui| ui.invoke_undo_edit());
}

fn redo(p: &mut Pair) {
    command(p, "redo-edit", |ui| ui.invoke_redo_edit());
}

fn document(p: &Pair) -> StyledText {
    let value = p.aot.component().get_note();
    p.assert_property("note", Demo::get_note, value.clone());
    value
}

#[test]
fn formatted_toolbar_and_undo_preserve_links_reverse_selection_and_event_counts() {
    let mut p = make();
    let original = document(&p);
    select(&mut p, 9, 0);
    p.assert_property("weight", Demo::get_weight, CheckState::PartiallyChecked);
    p.click("strong");
    p.assert_property("weight", Demo::get_weight, CheckState::Checked);
    p.assert_property("caret", Demo::get_caret, 0);
    p.assert_property("selected", Demo::get_selected, "North and".into());
    p.assert_property("back", Demo::get_back, true);
    p.assert_property("edits", Demo::get_edits, 0);
    let marked = document(&p);
    assert_eq!(marked.links(), original.links());
    assert_eq!(marked.runs()[0].end, 9);
    assert_eq!(p.aot.component().get_slice().runs()[0].end, 9);
    undo(&mut p);
    p.assert_property("note", Demo::get_note, original);
    p.assert_property("caret", Demo::get_caret, 0);
    p.assert_property("forward", Demo::get_forward, true);
    redo(&mut p);
    p.assert_property("note", Demo::get_note, marked);
    command(&mut p, "decorate", |ui| ui.invoke_decorate());
    let style = document(&p).runs()[0].style.clone();
    assert!(style.bold && style.monospace && style.strikethrough && style.underline);
    assert_eq!(style.color, Some(Color(0xb53326ff)));
    command(&mut p, "highlight", |ui| ui.invoke_highlight());
    let highlighted = document(&p);
    let mark = &highlighted.runs()[0].style;
    assert_eq!(mark.background, Some(Color(0xffeb9dff)));
    assert_eq!(mark.color, style.color);
    command(&mut p, "reset-color", |ui| ui.invoke_reset_color());
    assert_eq!(document(&p).runs()[0].style.color, None);
    assert_eq!(document(&p).runs()[0].style.background, mark.background);
    command(&mut p, "reset-highlight", |ui| ui.invoke_reset_highlight());
    assert_eq!(document(&p).runs()[0].style.background, None);
    undo(&mut p);
    assert_eq!(document(&p).runs()[0].style.background, mark.background);
    command(&mut p, "plain", |ui| ui.invoke_plain());
    let cleared = document(&p);
    assert!(cleared.runs().is_empty());
    assert_eq!(cleared.links()[0].href, "#n");
    p.assert_property("edits", Demo::get_edits, 0);
}

#[test]
fn formatted_same_text_replacement_and_cross_line_insert_share_one_timeline() {
    let mut p = make();
    let original = document(&p);
    select(&mut p, 5, 0);
    insert(&mut p, r##"<a href="#new"><i>North</i></a>"##);
    let restyled = document(&p);
    assert_eq!(restyled.text(), original.text());
    assert_eq!(restyled.links()[0].href, "#new");
    assert!(restyled.runs()[0].style.italic);
    p.assert_property("edits", Demo::get_edits, 0);
    p.assert_property("caret", Demo::get_caret, 5);
    insert(&mut p, "<b>北</b><br><u>👩‍💻</u>");
    let multiline = document(&p);
    assert_eq!(multiline.text(), "North北\n👩‍💻 and South");
    assert_eq!(multiline.links()[0].end, 5);
    p.assert_property("last", Demo::get_last, multiline.text().into());
    p.assert_property("edits", Demo::get_edits, 1);
    undo(&mut p);
    p.assert_property("note", Demo::get_note, restyled.clone());
    undo(&mut p);
    p.assert_property("note", Demo::get_note, original);
    p.assert_property("selected", Demo::get_selected, "North".into());
    p.assert_property("caret", Demo::get_caret, 0);
    p.assert_property("back", Demo::get_back, false);
    p.assert_property("edits", Demo::get_edits, 2);
    redo(&mut p);
    p.assert_property("note", Demo::get_note, restyled);
    redo(&mut p);
    p.assert_property("note", Demo::get_note, multiline);
    p.assert_property("edits", Demo::get_edits, 3);
    command(&mut p, "append-word", |ui| ui.invoke_append_word());
    assert!(document(&p).text().ends_with("South!"));
    undo(&mut p);
    assert!(document(&p).text().ends_with("South"));
}

#[test]
fn formatted_typing_and_ime_overlay_are_scoped_to_the_original_caret() {
    let mut p = make();
    let original = document(&p);
    select(&mut p, 15, 15);
    command(&mut p, "italic", |ui| ui.invoke_italic());
    p.assert_property("slant", Demo::get_slant, CheckState::Checked);
    p.assert_property("back", Demo::get_back, false);
    assert!(p.aot.begin_composition(1) && p.interpreter.begin_composition(1));
    assert!(p.aot.update_composition(1, "bei") && p.interpreter.update_composition(1, "bei"));
    p.assert_property("note", Demo::get_note, original.clone());
    p.assert_property(
        "displayed",
        Demo::get_displayed,
        "North and Southbei".into(),
    );
    command(&mut p, "bold", |ui| ui.invoke_bold());
    assert!(p.aot.finish_composition(1, "北") && p.interpreter.finish_composition(1, "北"));
    let typed = document(&p);
    let last = typed.runs().last().unwrap();
    assert!(last.style.italic && !last.style.bold);
    assert_eq!(&typed.text()[last.start..last.end], "北");
    undo(&mut p);
    p.assert_property("note", Demo::get_note, original);
    p.assert_property("slant", Demo::get_slant, CheckState::Checked);
    select(&mut p, 6, 6);
    p.assert_property("slant", Demo::get_slant, CheckState::Unchecked);
    assert!(
        p.aot.edit_focused(EditAction::Insert("!"))
            && p.interpreter.edit_focused(EditAction::Insert("!"))
    );
    assert_eq!(document(&p).runs().len(), 1);
    p.assert_property("forward", Demo::get_forward, false);
}

#[test]
fn formatted_edits_respect_focus_permissions_limits_and_external_style_changes() {
    let mut p = make();
    let original = document(&p);
    select(&mut p, 5, 0);
    p.set("locked", true, |ui| ui.set_locked(true));
    command(&mut p, "italic", |ui| ui.invoke_italic());
    insert(&mut p, "<b>Q</b>");
    p.assert_property("note", Demo::get_note, original.clone());
    p.set("locked", false, |ui| ui.set_locked(false));
    p.set("limit", 15_i64, |ui| ui.set_limit(15));
    insert(&mut p, "<i>longer</i>");
    p.assert_property("selected", Demo::get_selected, "North".into());
    p.assert_property("note", Demo::get_note, original.clone());
    command(&mut p, "italic", |ui| ui.invoke_italic());
    p.assert_property("back", Demo::get_back, true);
    let host = StyledText::from_plain_text(original.text());
    p.set("note", host.clone(), |ui| ui.set_note(host.clone()));
    p.assert_property("back", Demo::get_back, false);
    undo(&mut p);
    command(&mut p, "other-edit", |ui| ui.invoke_other_edit());
    let second = StyledText::from_html("<i>Other</i>").unwrap();
    p.assert_property("second", Demo::get_second, second);
    command(&mut p, "bold", |ui| ui.invoke_bold());
    p.assert_property("note", Demo::get_note, host);
    select(&mut p, 0, 3);
    p.set("blocked", true, |ui| ui.set_blocked(true));
    command(&mut p, "bold", |ui| ui.invoke_bold());
    assert!(document(&p).runs().is_empty());
}

#[test]
fn formatted_persistent_history_survives_keyboard_toolbar_focus_but_not_a_new_owner() {
    let mut p = make();
    p.set("persistent", true, |ui| ui.set_persistent(true));
    let source = document(&p);
    select(&mut p, 5, 0);
    insert(&mut p, "<u>北</u>");
    p.assert_property("caret", Demo::get_caret, 3);
    command(&mut p, "focus-toolbar", |ui| ui.invoke_focus_toolbar());
    assert_eq!(p.aot.focused(), Some("strong"));
    assert_eq!(p.interpreter.focused(), Some("strong"));
    p.assert_property("back", Demo::get_back, true);
    p.assert_property("caret", Demo::get_caret, 3);
    command(&mut p, "resume-undo", |ui| ui.invoke_resume_undo());
    p.assert_property("note", Demo::get_note, source.clone());
    p.assert_property("caret", Demo::get_caret, 0);
    p.assert_property("selected", Demo::get_selected, "North".into());
    command(&mut p, "focus-toolbar", |ui| ui.invoke_focus_toolbar());
    p.assert_property("forward", Demo::get_forward, true);
    p.set("locked", true, |ui| ui.set_locked(true));
    p.assert_property("forward", Demo::get_forward, false);
    p.set("locked", false, |ui| ui.set_locked(false));
    p.assert_property("forward", Demo::get_forward, true);
    let plain = StyledText::from_plain_text(source.text());
    p.set("note", plain.clone(), |ui| ui.set_note(plain.clone()));
    p.assert_property("forward", Demo::get_forward, false);
    p.assert_property("selected", Demo::get_selected, String::new());
    command(&mut p, "resume", |ui| ui.invoke_resume());
    redo(&mut p);
    p.assert_property("note", Demo::get_note, plain);
}
