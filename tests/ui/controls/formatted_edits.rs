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
fn styled_edits_publish_the_committed_binding_before_text_callbacks_in_both_backends() {
    let mut pair = make();
    let initial = document(&pair);
    let verify = |pair: &Pair, count: i64, expected: &StyledText| {
        pair.assert_property("styled-edits", Demo::get_styled_edits, count);
        pair.assert_property("last-styled", Demo::get_last_styled, expected.clone());
        pair.assert_property("bound-at-event", Demo::get_bound_at_event, expected.clone());
    };
    select(&mut pair, 5, 0);
    pair.assert_property("styled-edits", Demo::get_styled_edits, 0);
    insert(&mut pair, "<i>North</i>");
    let italics = document(&pair);
    assert_eq!(initial.text(), italics.text());
    assert_ne!(initial, italics);
    verify(&pair, 1, &italics);
    pair.assert_property("edits", Demo::get_edits, 0);
    undo(&mut pair);
    verify(&pair, 2, &initial);
    redo(&mut pair);
    verify(&pair, 3, &italics);
    insert(&mut pair, "<strong>北</strong>");
    let changed = document(&pair);
    assert!(changed.text().contains('北'));
    verify(&pair, 4, &changed);
    pair.assert_property("edits", Demo::get_edits, 1);
    pair.assert_property("styles-at-edit", Demo::get_styles_at_edit, 4);
    // External replacement does not impersonate a user edit.
    pair.set("note", initial.clone(), |ui| ui.set_note(initial.clone()));
    verify(&pair, 4, &changed);
    pair.assert_property("edits", Demo::get_edits, 1);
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

fn set_size(p: &mut Pair, pixels: f64) {
    let size = xrack_runtime::Length(pixels);
    p.aot.update(|ui| ui.invoke_set_size(size));
    p.interpreter.update(|ui| {
        ui.invoke("set-size", &[Value::Length(size)]).unwrap();
    });
}

fn set_family(p: &mut Pair, name: &str) {
    p.aot.update(|ui| ui.invoke_set_family(name.into()));
    p.interpreter.update(|ui| {
        ui.invoke("set-family", &[Value::String(name.into())])
            .unwrap();
    });
}

#[test]
fn typography_commands_update_layout_restore_links_and_ignore_invalid_sizes() {
    use xrack_runtime::TextBaseline;
    let mut p = make();
    let source = document(&p);
    let height = p.aot.component().get_measured_height();
    let width = p.aot.component().get_measured_width();
    select(&mut p, 5, 0);
    for invalid in [0., -12., 513.] {
        set_size(&mut p, invalid);
    }
    for invalid in ["", "url(font.otf)", "../remote", "a;b"] {
        set_family(&mut p, invalid);
    }
    p.assert_property("note", Demo::get_note, source.clone());
    p.assert_property("back", Demo::get_back, false);
    set_size(&mut p, 32.);
    let new_height = p.aot.component().get_measured_height();
    let new_width = p.aot.component().get_measured_width();
    p.assert_property("measured-height", Demo::get_measured_height, new_height);
    p.assert_property("measured-width", Demo::get_measured_width, new_width);
    assert!(new_height.0 > height.0 && new_width.0 > width.0);
    let cursor = p.aot.component().get_cursor_box();
    p.assert_property("cursor-box", Demo::get_cursor_box, cursor);
    p.assert_property(
        "last-box",
        Demo::get_last_box,
        p.aot.component().get_last_box(),
    );
    assert_eq!(
        (cursor.max().y.0 - cursor.min().y.0).round(),
        new_height.0.round()
    );
    set_family(&mut p, "Georgia");
    let formatted = document(&p);
    let style = &formatted.runs()[0].style;
    assert!(style.bold);
    assert_eq!(style.font_size.unwrap().pixels(), 32.);
    assert_eq!(style.font_family.as_ref().unwrap().as_str(), "Georgia");
    assert_eq!(formatted.links(), source.links());
    command(&mut p, "raise-text", |ui| ui.invoke_raise_text());
    p.assert_property("superscript", Demo::get_superscript, CheckState::Checked);
    p.assert_property("subscript", Demo::get_subscript, CheckState::Unchecked);
    select(&mut p, 9, 0);
    p.assert_property(
        "superscript",
        Demo::get_superscript,
        CheckState::PartiallyChecked,
    );
    command(&mut p, "lower-text", |ui| ui.invoke_lower_text());
    p.assert_property("superscript", Demo::get_superscript, CheckState::Unchecked);
    p.assert_property("subscript", Demo::get_subscript, CheckState::Checked);
    assert_eq!(
        document(&p).runs()[0].style.baseline,
        TextBaseline::Subscript
    );
    p.assert_property("selected", Demo::get_selected, "North and".into());
    p.assert_property("caret", Demo::get_caret, 0);
    p.assert_property("edits", Demo::get_edits, 0);
    undo(&mut p);
    p.assert_property(
        "superscript",
        Demo::get_superscript,
        CheckState::PartiallyChecked,
    );
    undo(&mut p);
    p.assert_property("note", Demo::get_note, formatted);
    command(&mut p, "reset-family", |ui| ui.invoke_reset_family());
    command(&mut p, "reset-size", |ui| ui.invoke_reset_size());
    p.assert_property("note", Demo::get_note, source);
    p.assert_property("measured-height", Demo::get_measured_height, height);
    p.assert_property("measured-width", Demo::get_measured_width, width);
}

#[test]
fn typography_preedit_inherits_caret_font_and_cancels_if_the_document_changes() {
    use xrack_runtime::TextBaseline;
    let mut p = make();
    select(&mut p, 15, 15);
    let original = document(&p);
    let base = p.aot.component().get_measured_height();
    set_size(&mut p, 36.);
    set_family(&mut p, "serif");
    command(&mut p, "lower-text", |ui| ui.invoke_lower_text());
    p.assert_property("subscript", Demo::get_subscript, CheckState::Checked);
    p.assert_property("back", Demo::get_back, false);
    assert!(p.aot.begin_composition(92) && p.interpreter.begin_composition(92));
    assert!(p.aot.update_composition(92, "拼音") && p.interpreter.update_composition(92, "拼音"));
    let marked = p.aot.component().get_measured_height();
    p.assert_property("measured-height", Demo::get_measured_height, marked);
    assert!(marked.0 > base.0);
    p.assert_property("note", Demo::get_note, original.clone());
    set_size(&mut p, 12.);
    assert!(p.aot.finish_composition(92, "北") && p.interpreter.finish_composition(92, "北"));
    let typed = document(&p);
    let style = &typed.runs().last().unwrap().style;
    assert_eq!(style.font_size.unwrap().pixels(), 36.);
    assert_eq!(style.baseline, TextBaseline::Subscript);
    assert_eq!(style.font_family.as_ref().unwrap().as_str(), "serif");
    p.assert_property("measured-height", Demo::get_measured_height, marked);
    undo(&mut p);
    p.assert_property("note", Demo::get_note, original.clone());
    assert!(p.aot.begin_composition(93) && p.interpreter.begin_composition(93));
    let host = StyledText::from_plain_text(original.text());
    p.set("note", host.clone(), |ui| ui.set_note(host.clone()));
    assert!(
        !p.aot.finish_composition(93, "stale") && !p.interpreter.finish_composition(93, "stale")
    );
    p.assert_property("note", Demo::get_note, host);
}

fn heading(p: &mut Pair, n: i64) {
    p.aot.update(|ui| ui.invoke_heading(n));
    p.interpreter.update(|ui| {
        ui.invoke("heading", &[Value::Int(n)]).unwrap();
    });
}

#[test]
fn paragraph_commands_share_undo_and_leave_the_next_paragraph_untouched() {
    use xrack_runtime::{HeadingLevel, TextHorizontalAlignment::*};
    let mut p = make();
    let original = StyledText::from_html(r##"<a href="#n">A</a><br>BB<br>C"##).unwrap();
    p.set("note", original.clone(), |ui| ui.set_note(original.clone()));
    let chapter = StyledText::from_markdown("# First\n\n### Third").unwrap();
    p.assert_property("chapter", Demo::get_chapter, chapter.clone());
    assert_eq!(
        chapter.paragraphs()[0].style.heading,
        Some(HeadingLevel::H1)
    );
    select(&mut p, 5, 0);
    p.assert_property("level", Demo::get_level, 0);
    let natural = p.aot.component().get_cursor_box();
    let height = p.aot.component().get_measured_height();
    command(&mut p, "align-right", |ui| ui.invoke_align_right());
    let right = document(&p);
    assert_eq!(right.text(), original.text());
    assert_eq!(right.links(), original.links());
    assert_eq!(right.paragraphs().len(), 2);
    p.assert_property("alignment", Demo::get_alignment, Right);
    assert_eq!(right.paragraph_style_at(5).alignment, None);
    let aligned = p.aot.component().get_cursor_box();
    p.assert_property("cursor-box", Demo::get_cursor_box, aligned);
    assert!(aligned.min().x.0 - natural.min().x.0 > 200.);
    p.assert_property("caret", Demo::get_caret, 0);
    heading(&mut p, 2);
    p.assert_property("level", Demo::get_level, 2);
    p.assert_property("mirror-level", Demo::get_mirror_level, 2);
    let h2 = document(&p);
    assert!(p.aot.component().get_measured_height().0 > height.0);
    assert_eq!(h2.paragraph_style_at(2).heading, Some(HeadingLevel::H2));
    assert_eq!(h2.paragraph_style_at(5).heading, None);
    assert_eq!(h2.runs(), original.runs());
    assert_eq!(h2.links(), original.links());
    p.assert_property("edits", Demo::get_edits, 0);
    undo(&mut p);
    p.assert_property("note", Demo::get_note, right.clone());
    p.assert_property("selected", Demo::get_selected, "A\nBB\n".into());
    p.assert_property("caret", Demo::get_caret, 0);
    undo(&mut p);
    p.assert_property("note", Demo::get_note, original.clone());
    p.assert_property("cursor-box", Demo::get_cursor_box, natural);
    redo(&mut p);
    redo(&mut p);
    p.assert_property("note", Demo::get_note, h2.clone());
    heading(&mut p, 7);
    p.assert_property("note", Demo::get_note, h2);
    heading(&mut p, 0);
    command(&mut p, "inherit-alignment", |ui| {
        ui.invoke_inherit_alignment()
    });
    p.assert_property("note", Demo::get_note, original);
}

#[test]
fn paragraph_empty_caret_enter_and_stale_composition_respect_the_same_style_owner() {
    use xrack_runtime::{HeadingLevel, TextHorizontalAlignment::Center};
    let mut p = make();
    p.set("note", StyledText::default(), |ui| {
        ui.set_note(StyledText::default())
    });
    select(&mut p, 0, 0);
    command(&mut p, "align-center", |ui| ui.invoke_align_center());
    heading(&mut p, 1);
    let blank = document(&p);
    assert_eq!(blank.paragraph_style_at(0).heading, Some(HeadingLevel::H1));
    p.assert_property("level", Demo::get_level, 1);
    for text in ["Heading", "\n", "Body"] {
        assert!(p.aot.edit_focused(EditAction::Insert(text)));
        assert!(p.interpreter.edit_focused(EditAction::Insert(text)));
    }
    let written = document(&p);
    assert_eq!(written.text(), "Heading\nBody");
    assert_eq!(
        written.paragraph_style_at(0).heading,
        Some(HeadingLevel::H1)
    );
    assert_eq!(written.paragraph_style_at(8).heading, None);
    p.assert_property("level", Demo::get_level, 0);
    p.assert_property("alignment", Demo::get_alignment, Center);
    assert!(p.aot.begin_composition(51) && p.interpreter.begin_composition(51));
    heading(&mut p, 3);
    p.assert_property("note", Demo::get_note, written.clone());
    let replacement = written.with_paragraphs(vec![]).unwrap();
    p.set("note", replacement.clone(), |ui| {
        ui.set_note(replacement.clone())
    });
    assert!(!p.aot.finish_composition(51, "late") && !p.interpreter.finish_composition(51, "late"));
    p.assert_property("back", Demo::get_back, false);
    p.assert_property("note", Demo::get_note, replacement);
}

fn numbers(p: &mut Pair, n: i64) {
    p.aot.update(|ui| ui.invoke_numbers(n));
    p.interpreter.update(|ui| {
        ui.invoke("numbers", &[Value::Int(n)]).unwrap();
    });
}

#[test]
fn structured_lists_are_typed_and_number_selected_paragraphs_without_changing_bytes() {
    use xrack_runtime::ListMarker;
    let mut p = make();
    let source = StyledText::from_html("<ol start='4'><li>Red</li><li>Blue</li></ol>").unwrap();
    p.assert_property("ordered", Demo::get_ordered, source.clone());
    p.set("note", source.clone(), |ui| ui.set_note(source.clone()));
    select(&mut p, 4, 8);
    p.assert_property("marker", Demo::get_marker, "5.".into());
    p.assert_property("depth", Demo::get_depth, 1);
    p.assert_property("selected", Demo::get_selected, "Blue".into());
    let part = p.aot.component().get_slice();
    p.assert_property("slice", Demo::get_slice, part.clone());
    assert_eq!(part.text(), "Blue");
    assert_eq!(part.list_marker_at(0), Some(ListMarker::Numbered(5)));
    let first = p.aot.component().get_cursor_box();
    command(&mut p, "indent", |ui| ui.invoke_indent());
    p.assert_property("marker", Demo::get_marker, "1.".into());
    p.assert_property("depth", Demo::get_depth, 2);
    let next = p.aot.component().get_cursor_box();
    p.assert_property("cursor-box", Demo::get_cursor_box, next);
    assert!(next.min().x.0 > first.min().x.0 + 10.);
    command(&mut p, "outdent", |ui| ui.invoke_outdent());
    assert_eq!(document(&p), source);
    select(&mut p, 8, 0);
    command(&mut p, "bullets", |ui| ui.invoke_bullets());
    p.assert_property("marker", Demo::get_marker, "•".into());
    let bullets = document(&p);
    assert_eq!(bullets.text(), source.text());
    for invalid in [-1, i64::from(u32::MAX) + 1] {
        numbers(&mut p, invalid);
        assert_eq!(document(&p), bullets);
    }
    numbers(&mut p, 23);
    let renumbered = document(&p);
    assert_eq!(renumbered.list_marker_at(4), Some(ListMarker::Numbered(24)));
    p.assert_property("marker", Demo::get_marker, "23.".into());
    p.assert_property("edits", Demo::get_edits, 0);
    undo(&mut p);
    assert_eq!(document(&p), bullets);
    redo(&mut p);
    p.assert_property("caret", Demo::get_caret, 0);
    command(&mut p, "unlist", |ui| ui.invoke_unlist());
    p.assert_property("depth", Demo::get_depth, 0);
    p.assert_property("marker", Demo::get_marker, String::new());
    let normal = document(&p);
    assert_eq!(normal.text(), source.text());
    for at in [0, 4] {
        assert_eq!(
            normal.paragraph_style_at(at),
            xrack_runtime::ParagraphStyle {
                list: None,
                ..source.paragraph_style_at(at)
            }
        );
    }
    assert!(normal.runs().is_empty() && normal.links().is_empty());
    assert_eq!(normal.paragraph_style_at(0).space_before.pixels(), 12.);
    assert_eq!(normal.paragraph_style_at(4).space_after.pixels(), 12.);
    undo(&mut p);
    assert_eq!(document(&p), renumbered);
}

#[test]
fn structured_lists_keep_checks_independent_and_reset_new_tasks_on_enter() {
    use xrack_runtime::ListMarker;
    let mut p = make();
    let source = StyledText::from_markdown("- [ ] todo\n- [x] done").unwrap();
    p.assert_property("tasks", Demo::get_tasks, source.clone());
    let plain = StyledText::from_plain_text(source.text());
    p.set("note", plain.clone(), |ui| ui.set_note(plain.clone()));
    select(&mut p, 0, 9);
    command(&mut p, "make-tasks", |ui| ui.invoke_make_tasks());
    p.assert_property("completed", Demo::get_completed, false);
    select(&mut p, 9, 9);
    command(&mut p, "check-task", |ui| ui.invoke_check_task());
    p.assert_property("completed", Demo::get_completed, true);
    p.assert_property("marker", Demo::get_marker, "☑".into());
    assert_eq!(document(&p), source);
    assert!(p.aot.edit_focused(EditAction::Insert("\n")));
    assert!(p.interpreter.edit_focused(EditAction::Insert("\n")));
    let next = document(&p);
    assert_eq!(next.text(), "todo\ndone\n");
    assert_eq!(next.list_marker_at(10), Some(ListMarker::Task(false)));
    p.assert_property("completed", Demo::get_completed, false);
    command(&mut p, "unlist", |ui| ui.invoke_unlist());
    p.assert_property("depth", Demo::get_depth, 0);
    undo(&mut p);
    p.assert_property("marker", Demo::get_marker, "☐".into());
    undo(&mut p);
    assert_eq!(document(&p), source);
    p.assert_property("completed", Demo::get_completed, true);
    p.assert_property("edits", Demo::get_edits, 2);
}

#[test]
fn paragraph_margins_are_typed_and_move_the_second_caret_by_the_collapsed_gap() {
    use xrack_runtime::Length;
    let mut p = make();
    let source = StyledText::from_plain_text("A\nB");
    p.set("note", source.clone(), |ui| ui.set_note(source.clone()));
    select(&mut p, 0, 0);
    let start = p.aot.component().get_last_box();
    let height = p.aot.component().get_measured_height();
    let set_gap = |p: &mut Pair, before: bool, n: f64| {
        let size = Length(n);
        p.aot.update(|ui| {
            if before {
                ui.invoke_space_before(size)
            } else {
                ui.invoke_space_after(size)
            }
        });
        p.interpreter.update(|ui| {
            ui.invoke(
                if before {
                    "space-before"
                } else {
                    "space-after"
                },
                &[Value::Length(size)],
            )
            .unwrap();
        });
    };
    set_gap(&mut p, false, 12.);
    p.assert_property("after-space", Demo::get_after_space, Length(12.));
    let gap = p.aot.component().get_last_box();
    p.assert_property("last-box", Demo::get_last_box, gap);
    assert!((gap.min().y.0 - start.min().y.0 - 12.).abs() < 0.01);
    // Compare both rectangles at the same edge, after B.
    select(&mut p, 3, 3);
    set_gap(&mut p, true, 8.);
    p.assert_property("before-space", Demo::get_before_space, Length(8.));
    p.assert_property("after-space", Demo::get_after_space, Length(0.));
    p.assert_property("cursor-box", Demo::get_cursor_box, gap);
    set_gap(&mut p, true, 23.);
    let current = p.aot.component().get_measured_height();
    p.assert_property("measured-height", Demo::get_measured_height, current);
    assert!((current.0 - height.0 - 23.).abs() < 0.01);
    for bad in [-12., 513.] {
        set_gap(&mut p, true, bad);
    }
    p.assert_property("before-space", Demo::get_before_space, Length(23.));
    for _ in 0..3 {
        undo(&mut p);
    }
    assert_eq!(document(&p), source);
    p.assert_property("last-box", Demo::get_last_box, start);
}

#[test]
fn inline_image_binding_command_selection_and_replacement_match_both_backends() {
    use xrack_runtime::{Image, Length, LoadedImage};
    let mut p = make();
    let make_asset =
        |red| Image::Loaded(LoadedImage::from_rgba8([1, 1], vec![red, 63, 100, 255]).unwrap());
    let first = make_asset(255);
    let second = make_asset(38);
    p.assert_property("icon", Demo::get_icon, StyledText::from_plain_text("Leaf"));
    p.set("picture", Value::Image(first.clone()), |ui| {
        ui.set_picture(first.clone())
    });
    let icon = p.aot.component().get_icon();
    p.assert_property("icon", Demo::get_icon, icon.clone());
    assert_eq!(icon.inline_image_at(0).unwrap().source(), &first);
    let source = StyledText::from_plain_text("北X南");
    p.set("note", source.clone(), |ui| ui.set_note(source.clone()));
    select(&mut p, 4, 3);
    let before = p.aot.component().get_measured_height();
    let left = p.aot.component().get_cursor_box().min().x.0;
    command(&mut p, "add-icon", |ui| ui.invoke_add_icon());
    let inserted = document(&p);
    assert_eq!(inserted.text(), "北\u{fffc}南");
    assert_eq!(inserted.inline_images()[0].start, 3);
    p.assert_property(
        "accessible-copy",
        Demo::get_accessible_copy,
        "北Leaf南".into(),
    );
    p.assert_property("caret", Demo::get_caret, 6);
    let after = p.aot.component().get_measured_height();
    p.assert_property("measured-height", Demo::get_measured_height, after);
    assert!(after.0 > before.0 + 24.);
    assert!((p.aot.component().get_cursor_box().min().x.0 - left - 42.).abs() < 0.1);
    select(&mut p, 3, 6);
    p.assert_property("slice", Demo::get_slice, icon.clone());
    p.assert_property(
        "selected",
        Demo::get_selected,
        xrack_runtime::INLINE_OBJECT.into(),
    );
    p.set("picture", Value::Image(second.clone()), |ui| {
        ui.set_picture(second.clone())
    });
    p.set("image-width", Length(26.), |ui| {
        ui.set_image_width(Length(26.))
    });
    assert_eq!(document(&p), inserted);
    command(&mut p, "add-icon", |ui| ui.invoke_add_icon());
    let replaced = document(&p);
    assert_eq!(replaced.text(), inserted.text());
    assert_eq!(replaced.inline_image_at(3).unwrap().source(), &second);
    assert_eq!(replaced.inline_image_at(3).unwrap().width(), 26.);
    undo(&mut p);
    assert_eq!(document(&p), inserted);
    undo(&mut p);
    assert_eq!(document(&p), source);
    p.assert_property("selected", Demo::get_selected, "X".into());
    redo(&mut p);
    redo(&mut p);
    assert_eq!(document(&p), replaced);
    p.set("image-width", Length(0.), |ui| {
        ui.set_image_width(Length(0.))
    });
    p.assert_property("icon", Demo::get_icon, StyledText::from_plain_text("Leaf"));
}

fn change_link(p: &mut Pair, href: &str) {
    p.aot.update(|ui| ui.invoke_change_link(href.into()));
    p.interpreter.update(|ui| {
        ui.invoke("change-link", &[Value::String(href.into())])
            .unwrap();
    });
}

#[test]
fn formatted_selection_reads_expose_uniform_mixed_and_inherited_typography() {
    use xrack_runtime::Length;
    let mut p = make();
    select(&mut p, 0, 5);
    p.assert_property("target-link", Demo::get_target_link, "#n".into());
    p.assert_property("face-state", Demo::get_face_state, CheckState::Unchecked);
    p.assert_property("selected-size", Demo::get_selected_size, Length(0.));
    set_family(&mut p, "Georgia");
    set_size(&mut p, 25.5);
    command(&mut p, "decorate", |ui| ui.invoke_decorate());
    command(&mut p, "highlight", |ui| ui.invoke_highlight());
    p.assert_property("selected-face", Demo::get_selected_face, "Georgia".into());
    p.assert_property("selected-size", Demo::get_selected_size, Length(25.5));
    p.assert_property("selected-fg", Demo::get_selected_fg, Color(0xb53326ff));
    p.assert_property("selected-bg", Demo::get_selected_bg, Color(0xffeb9dff));
    let check = |p: &Pair, state| {
        p.assert_property("fg-state", Demo::get_fg_state, state);
        p.assert_property("bg-state", Demo::get_bg_state, state);
        p.assert_property("face-state", Demo::get_face_state, state);
        p.assert_property("size-state", Demo::get_size_state, state);
    };
    check(&p, CheckState::Checked);
    select(&mut p, 7, 1);
    check(&p, CheckState::PartiallyChecked);
    p.assert_property("target-link", Demo::get_target_link, String::new());
    p.assert_property("selected-face", Demo::get_selected_face, String::new());
    p.assert_property("selected-size", Demo::get_selected_size, Length(0.));
    p.assert_property("selected-fg", Demo::get_selected_fg, Color(0));
    select(&mut p, 11, 11);
    check(&p, CheckState::Unchecked);
    let before = document(&p);
    set_family(&mut p, "Arial");
    set_size(&mut p, 36.);
    p.assert_property("selected-face", Demo::get_selected_face, "Arial".into());
    p.assert_property("selected-size", Demo::get_selected_size, Length(36.));
    assert_eq!(document(&p), before);
    select(&mut p, 2, 2);
    p.assert_property("selected-face", Demo::get_selected_face, "Georgia".into());
    p.assert_property("selected-size", Demo::get_selected_size, Length(25.5));
}

#[test]
fn formatted_duplicate_and_edit_partial_link_keep_one_undo_history() {
    let mut p = make();
    let original = document(&p);
    select(&mut p, 4, 1);
    change_link(&mut p, "#east");
    p.assert_property("target-link", Demo::get_target_link, "#east".into());
    let updated = document(&p);
    assert_eq!(updated.links().len(), 3);
    assert_eq!(updated.runs(), original.runs());
    p.assert_property("edits", Demo::get_edits, 0);
    command(&mut p, "duplicate", |ui| ui.invoke_duplicate());
    let copy = document(&p);
    assert_eq!(copy.text(), "Nortorth and South");
    p.assert_property("selected", Demo::get_selected, "ort".into());
    p.assert_property("caret", Demo::get_caret, 7);
    p.assert_property("target-link", Demo::get_target_link, "#east".into());
    p.assert_property("weight", Demo::get_weight, CheckState::Checked);
    p.assert_property("edits", Demo::get_edits, 1);
    command(&mut p, "unlink", |ui| ui.invoke_unlink());
    p.assert_property("target-link", Demo::get_target_link, String::new());
    assert_eq!(document(&p).text(), copy.text());
    undo(&mut p);
    assert_eq!(document(&p), copy);
    undo(&mut p);
    p.assert_property("selected", Demo::get_selected, "ort".into());
    p.assert_property("caret", Demo::get_caret, 1);
    assert_eq!(document(&p), updated);
    undo(&mut p);
    assert_eq!(document(&p), original);
    redo(&mut p);
    redo(&mut p);
    assert_eq!(document(&p), copy);
    p.assert_property("caret", Demo::get_caret, 7);
    change_link(&mut p, "javascript:alert(1)");
    assert_eq!(document(&p), copy);
    select(&mut p, 13, 13);
    command(&mut p, "duplicate", |ui| ui.invoke_duplicate());
    assert_eq!(document(&p), copy);
    change_link(&mut p, "https://example.test/south");
    let linked = document(&p);
    assert_eq!(
        &linked.text()[linked.links().last().unwrap().start..],
        "South"
    );
}

#[test]
fn formatted_duplicate_numbered_lines_and_images_respects_permissions_and_limits() {
    use xrack_runtime::{ImageAsset, ListMarker, LoadedImage};
    let mut p = make();
    let source = StyledText::from_html_with_inline_images(
        "<ol start='7'><li>Red<img src='p' width='20' alt='leaf'></li><li>Blue</li></ol>",
        |_| {
            Ok(ImageAsset::Loaded(
                LoadedImage::from_rgba8([1, 1], vec![255; 4]).unwrap(),
            ))
        },
    )
    .unwrap();
    p.set("note", source.clone(), |ui| ui.set_note(source.clone()));
    select(&mut p, 0, 7);
    for (name, on) in [("locked", true), ("locked", false)] {
        p.set(name, on, |ui| ui.set_locked(on));
        if on {
            command(&mut p, "duplicate", |ui| ui.invoke_duplicate());
            change_link(&mut p, "#blocked");
            assert_eq!(document(&p), source);
        }
    }
    select(&mut p, 0, 7);
    p.set("limit", 12_i64, |ui| ui.set_limit(12));
    command(&mut p, "duplicate", |ui| ui.invoke_duplicate());
    assert_eq!(document(&p), source);
    p.assert_property("selected", Demo::get_selected, "Red\u{fffc}\n".into());
    p.set("limit", 64_i64, |ui| ui.set_limit(64));
    command(&mut p, "duplicate", |ui| ui.invoke_duplicate());
    let after = document(&p);
    assert_eq!(
        after.plain_text_with_alternatives(),
        "Redleaf\nRedleaf\nBlue"
    );
    assert_eq!(after.inline_images().len(), 2);
    for (at, n) in [(0, 7), (7, 8), (14, 9)] {
        assert_eq!(after.list_marker_at(at), Some(ListMarker::Numbered(n)));
    }
    p.assert_property("caret", Demo::get_caret, 14);
    p.assert_property("selected", Demo::get_selected, "Red\u{fffc}\n".into());
    undo(&mut p);
    assert_eq!(document(&p), source);
    p.assert_property("caret", Demo::get_caret, 7);
}

#[test]
fn paragraph_direction_is_a_typed_per_block_choice_in_both_backends() {
    use xrack_runtime::LayoutDirection::*;
    let mut p = make();
    let source = StyledText::from_plain_text("West 12 شرق\nمرحبا");
    p.set("note", source.clone(), |ui| ui.set_note(source.clone()));
    select(&mut p, 0, 0);
    p.assert_property("reading", Demo::get_reading, LeftToRight);
    let natural = p.aot.component().get_cursor_box();
    command(&mut p, "read-right", |ui| ui.invoke_read_right());
    let forced = document(&p);
    p.assert_property("reading", Demo::get_reading, RightToLeft);
    let moved = p.aot.component().get_cursor_box();
    p.assert_property("cursor-box", Demo::get_cursor_box, moved);
    assert!(moved.min().x.0 - natural.min().x.0 > 140.);
    assert_eq!(forced.text(), source.text());
    assert_eq!(forced.paragraph_style_at(0).direction, Some(RightToLeft));
    assert_eq!(
        forced.paragraph_style_at(forced.text().len()).direction,
        None
    );
    let end = forced.text().len() as i64;
    select(&mut p, end, end);
    p.assert_property("reading", Demo::get_reading, RightToLeft);
    command(&mut p, "read-left", |ui| ui.invoke_read_left());
    p.assert_property("reading", Demo::get_reading, LeftToRight);
    command(&mut p, "natural-direction", |ui| {
        ui.invoke_natural_direction()
    });
    assert_eq!(document(&p), forced);
    p.assert_property("reading", Demo::get_reading, RightToLeft);
    for _ in 0..3 {
        undo(&mut p);
    }
    assert_eq!(document(&p), source);
    p.assert_property("reading", Demo::get_reading, LeftToRight);
    p.assert_property("cursor-box", Demo::get_cursor_box, natural);
}

fn table_at(p: &Pair, row: i64, column: i64, rows: i64, columns: i64) {
    p.assert_property("grid-row", Demo::get_grid_row, row);
    p.assert_property("grid-column", Demo::get_grid_column, column);
    p.assert_property("grid-rows", Demo::get_grid_rows, rows);
    p.assert_property("grid-columns", Demo::get_grid_columns, columns);
}
fn grid(p: &mut Pair, rows: i64, columns: i64) {
    p.aot.update(|ui| ui.invoke_make_grid(rows, columns));
    p.interpreter.update(|ui| {
        ui.invoke("make-grid", &[Value::Int(rows), Value::Int(columns)])
            .unwrap();
    });
}

#[test]
fn rich_table_creation_cell_selection_tab_and_structure_history_match_both_backends() {
    let mut p = make();
    let original = document(&p);
    select(&mut p, original.text().len() as i64, 0);
    for (rows, columns) in [(-1, 1), (1, 0), (1, 65), (256, 512)] {
        grid(&mut p, rows, columns);
        assert_eq!(document(&p), original);
    }
    grid(&mut p, 2, 2);
    let empty = StyledText::table(2, 2).unwrap();
    assert_eq!(document(&p), empty);
    table_at(&p, 0, 0, 2, 2);
    // The two outside caret positions do not add visible rows.
    p.assert_property("grid-lines", Demo::get_grid_lines, 2);
    let type_cell = |p: &mut Pair, text: &str| {
        assert!(p.aot.edit_focused(EditAction::Insert(text)));
        assert!(p.interpreter.edit_focused(EditAction::Insert(text)));
    };
    type_cell(&mut p, "North");
    let left = p.aot.component().get_cursor_box();
    p.aot.tab();
    p.interpreter.tab();
    table_at(&p, 0, 1, 2, 2);
    let right = p.aot.component().get_cursor_box();
    p.assert_property("cursor-box", Demo::get_cursor_box, right);
    assert!(right.min().x.0 > left.min().x.0 && (right.min().y.0 - left.min().y.0).abs() < 0.1);
    type_cell(&mut p, "首");
    command(&mut p, "next-cell", |ui| ui.invoke_next_cell());
    table_at(&p, 1, 0, 2, 2);
    type_cell(&mut p, "South");
    p.aot.tab_with_direction(true);
    p.interpreter.tab_with_direction(true);
    table_at(&p, 0, 1, 2, 2);
    p.assert_property("selected", Demo::get_selected, "首".into());
    command(&mut p, "prev-cell", |ui| ui.invoke_prev_cell());
    p.assert_property("selected", Demo::get_selected, "North".into());
    let filled = document(&p);
    assert_eq!(filled.text(), "\nNorth\n首\nSouth\n\n");
    command(&mut p, "row-header", |ui| ui.invoke_row_header());
    let header = document(&p);
    p.assert_property("grid-header", Demo::get_grid_header, true);
    assert_eq!(header.text(), filled.text());
    p.assert_property("edits", Demo::get_edits, 4);
    command(&mut p, "add-row", |ui| ui.invoke_add_row());
    let extra_row = document(&p);
    table_at(&p, 1, 0, 3, 2);
    p.assert_property("grid-lines", Demo::get_grid_lines, 3);
    command(&mut p, "add-column", |ui| ui.invoke_add_column());
    let expanded = document(&p);
    table_at(&p, 1, 1, 3, 3);
    p.assert_property("grid-lines", Demo::get_grid_lines, 3);
    command(&mut p, "drop-column", |ui| ui.invoke_drop_column());
    assert_eq!(document(&p), extra_row);
    command(&mut p, "drop-row", |ui| ui.invoke_drop_row());
    assert_eq!(document(&p), header);
    command(&mut p, "drop-grid", |ui| ui.invoke_drop_grid());
    assert_eq!(document(&p), StyledText::default());
    table_at(&p, -1, -1, 0, 0);
    for expected in [&header, &extra_row, &expanded, &extra_row, &header, &filled] {
        undo(&mut p);
        assert_eq!(&document(&p), expected);
    }
    p.assert_property("selected", Demo::get_selected, "North".into());
    for _ in 0..4 {
        undo(&mut p);
    }
    assert_eq!(document(&p), original);
    p.assert_property("caret", Demo::get_caret, 0);
    p.assert_property("selected", Demo::get_selected, original.text().into());
    redo(&mut p);
    assert_eq!(document(&p), empty);
    table_at(&p, 0, 0, 2, 2);
}

#[test]
fn markdown_literal_preserves_inner_table_and_independent_cell_styles() {
    let p = make();
    let source = StyledText::from_markdown("<table style='border-collapse:collapse;float:right;page-break-after:always'><tr><td style='border-left:5px double green'><p style='white-space:nowrap;page-break-before:always'>North</p><p><u>Mid</u></p><table><tr><td valign=bottom>East</td></tr></table></td></tr></table>").unwrap();
    let outer = source.tables().next().unwrap()[0];
    let table = outer.style.cell.unwrap().table;
    assert_eq!(table.float, Some(xrack_runtime::FloatSide::Right));
    assert!(table.page_breaks.after);
    let first = source.paragraph_style_at(outer.start);
    assert!(first.no_wrap && first.page_breaks.before);
    let inner = source.tables().nth(1).unwrap();
    let cell = inner[0].style.cell.unwrap();
    assert_eq!(cell.depth, 1);
    assert_eq!(
        cell.format.vertical,
        xrack_runtime::TextVerticalAlignment::Bottom
    );
    assert!(
        source
            .runs()
            .iter()
            .any(|run| run.style.underline && &source.text()[run.start..run.end] == "Mid")
    );
    p.assert_property("nested-grid", Demo::get_nested_grid, source);
}

#[test]
fn rich_table_markdown_literal_cell_edit_and_rejection_keep_markup_and_revision() {
    let mut p = make();
    let source = StyledText::from_markdown("| Item | Count |\n|---|---:|\n| Water | 7 |").unwrap();
    p.assert_property("markdown-grid", Demo::get_markdown_grid, source.clone());
    p.set("note", source.clone(), |ui| ui.set_note(source.clone()));
    select(&mut p, 1, 1);
    table_at(&p, 0, 0, 2, 2);
    p.assert_property("grid-header", Demo::get_grid_header, true);
    assert!(!p.aot.edit_focused(EditAction::Backspace));
    assert!(!p.interpreter.edit_focused(EditAction::Backspace));
    assert_eq!(document(&p), source);
    assert!(p.aot.edit_focused(EditAction::Insert("\n")));
    assert!(p.interpreter.edit_focused(EditAction::Insert("\n")));
    let split = document(&p);
    let mut expected = source.text().to_owned();
    expected.insert(1, '\u{2029}');
    assert_eq!(split.text(), expected);
    assert_eq!(
        split.paragraph_style_at(1).cell,
        split.paragraph_style_at(4).cell
    );
    table_at(&p, 0, 0, 2, 2);
    undo(&mut p);
    assert_eq!(document(&p), source);
    redo(&mut p);
    assert_eq!(document(&p), split);
    assert!(p.aot.edit_focused(EditAction::Backspace));
    assert!(p.interpreter.edit_focused(EditAction::Backspace));
    assert_eq!(document(&p), source);
    assert!(p.aot.begin_composition(91) && p.interpreter.begin_composition(91));
    command(&mut p, "add-row", |ui| ui.invoke_add_row());
    assert_eq!(document(&p), source);
    p.set("revision", 2_i64, |ui| ui.set_revision(2));
    select(&mut p, 1, 1);
    command(&mut p, "next-cell", |ui| ui.invoke_next_cell());
    p.assert_property("selected", Demo::get_selected, "Count".into());
    command(&mut p, "bold", |ui| ui.invoke_bold());
    let styled = document(&p);
    assert_eq!(styled.paragraphs(), source.paragraphs());
    undo(&mut p);
    assert_eq!(document(&p), source);
    p.set("locked", true, |ui| ui.set_locked(true));
    command(&mut p, "drop-grid", |ui| ui.invoke_drop_grid());
    assert_eq!(document(&p), source);
}

#[test]
fn paragraph_import_commands_and_rule_preserve_selection_and_history_in_both_engines() {
    use xrack_runtime::{Color, Length, TextHorizontalAlignment};
    let mut p = make();
    p.assert_property(
        "quoted",
        Demo::get_quoted,
        StyledText::from_markdown("> **River**\n\n---\n\n[map](#go)").unwrap(),
    );
    let original = StyledText::from_plain_text("North\nSouth");
    p.set("note", original.clone(), |ui| ui.set_note(original.clone()));
    select(&mut p, 6, 0);
    command(&mut p, "inset", |ui| ui.invoke_inset());
    p.assert_property("left-space", Demo::get_left_space, Length(26.));
    p.assert_property("right-space", Demo::get_right_space, Length(10.));
    p.assert_property("line-inset", Demo::get_line_inset, Length(-8.));
    p.assert_property(
        "alignment",
        Demo::get_alignment,
        TextHorizontalAlignment::Justify,
    );
    command(&mut p, "quote", |ui| ui.invoke_quote());
    p.assert_property("quotation", Demo::get_quotation, 2);
    command(&mut p, "shade", |ui| ui.invoke_shade());
    p.assert_property(
        "paragraph-tint",
        Demo::get_paragraph_tint,
        Color(0xbaddeaff),
    );
    command(&mut p, "unshade", |ui| ui.invoke_unshade());
    command(&mut p, "fixed", |ui| ui.invoke_fixed());
    p.assert_property("fixed-height", Demo::get_fixed_height, Length(33.));
    command(&mut p, "multiply-height", |ui| ui.invoke_multiply_height());
    p.assert_property("line-factor", Demo::get_line_factor, 1.5);
    p.assert_property("fixed-height", Demo::get_fixed_height, Length(0.));
    command(&mut p, "natural-height", |ui| ui.invoke_natural_height());
    p.assert_property("line-factor", Demo::get_line_factor, 1.);
    assert_eq!(document(&p).paragraph_style_at(6), Default::default());
    select(&mut p, 8, 8);
    let before = document(&p);
    command(&mut p, "separator", |ui| ui.invoke_separator());
    let separated = document(&p);
    assert_eq!(separated.text(), "North\nSo\n\nuth");
    assert!(separated.paragraph_style_at(9).rule);
    undo(&mut p);
    p.assert_property("note", Demo::get_note, before);
    redo(&mut p);
    select(&mut p, 9, 9);
    p.assert_property("on-rule", Demo::get_on_rule, true);
}

#[test]
fn rich_table_merge_split_resize_and_undo_have_identical_typed_results() {
    use xrack_runtime::Length;
    let mut p = make();
    let original=StyledText::from_html(r##"<table><tr><td><a href="#a">Left</a></td><td>东</td></tr><tr><td>South</td><td>B</td></tr></table>"##).unwrap();
    p.set("note", original.clone(), |ui| ui.set_note(original.clone()));
    select(&mut p, 1, 1);
    command(&mut p, "grid-sizing", |ui| ui.invoke_grid_sizing());
    p.assert_property("grid-gap", Demo::get_grid_gap, Length(2.));
    p.assert_property("grid-width", Demo::get_grid_width, Length(270.));
    p.assert_property("track-width", Demo::get_track_width, Length(140.));
    let meta = document(&p).paragraph_style_at(1).cell.unwrap();
    assert_eq!(meta.table.border.color, Some(Color(0x458871ff)));
    command(&mut p, "grid-fluid", |ui| ui.invoke_grid_fluid());
    p.assert_property("grid-percent", Demo::get_grid_percent, 85.);
    p.assert_property("track-percent", Demo::get_track_percent, 67.5);
    command(&mut p, "grid-auto", |ui| ui.invoke_grid_auto());
    p.assert_property("grid-percent", Demo::get_grid_percent, 0.);
    let before = document(&p);
    command(&mut p, "join-right", |ui| ui.invoke_join_right());
    let merged = document(&p);
    assert_eq!(merged.links(), original.links());
    assert_eq!(&merged.text()[1..11], "Left\u{2028}东");
    p.assert_property("span-columns", Demo::get_span_columns, 2);
    p.assert_property("span-rows", Demo::get_span_rows, 1);
    command(&mut p, "next-cell", |ui| ui.invoke_next_cell());
    table_at(&p, 1, 0, 2, 2);
    command(&mut p, "join-right", |ui| ui.invoke_join_right());
    select(&mut p, 1, 1);
    command(&mut p, "join-down", |ui| ui.invoke_join_down());
    let one = document(&p);
    p.assert_property("span-rows", Demo::get_span_rows, 2);
    assert_eq!(one.table_at(1).unwrap().len(), 1);
    command(&mut p, "separate-cell", |ui| ui.invoke_separate_cell());
    p.assert_property("span-rows", Demo::get_span_rows, 1);
    assert_eq!(document(&p).table_at(1).unwrap().len(), 4);
    undo(&mut p);
    assert_eq!(document(&p), one);
    undo(&mut p);
    undo(&mut p);
    assert_eq!(document(&p), merged);
    undo(&mut p);
    assert_eq!(document(&p), before);
}

#[test]
fn opentype_commands_select_and_restore_run_values_without_changing_text() {
    use xrack_runtime::Length;
    let mut p = make();
    let doc = StyledText::from_plain_text("Air AV 中文");
    p.set("note", doc.clone(), |ui| ui.set_note(doc.clone()));
    select(&mut p, 6, 0);
    let before = p.aot.component().get_measured_width();
    command(&mut p, "font-options", |ui| ui.invoke_font_options());
    p.assert_property("face-weight", Demo::get_face_weight, 600);
    p.assert_property("tracking", Demo::get_tracking, Length(0.5));
    p.assert_property("words-gap", Demo::get_words_gap, Length(5.));
    p.assert_property("features", Demo::get_features, "'liga' 0, 'tnum' 1".into());
    p.assert_property("axes", Demo::get_axes, "'wght' 630.5".into());
    p.assert_property(
        "face-weight-state",
        Demo::get_face_weight_state,
        CheckState::Checked,
    );
    p.assert_property("words-state", Demo::get_words_state, CheckState::Checked);
    assert!(p.aot.component().get_measured_width().0 > before.0);
    let styled = document(&p);
    assert_eq!(styled.text(), doc.text());
    command(&mut p, "invalid-font-options", |ui| {
        ui.invoke_invalid_font_options()
    });
    assert_eq!(document(&p), styled);
    undo(&mut p);
    p.assert_property("axis-state", Demo::get_axis_state, CheckState::Unchecked);
    redo(&mut p);
    assert_eq!(document(&p), styled);
    select(&mut p, 0, doc.text().len() as i64);
    p.assert_property(
        "feature-state",
        Demo::get_feature_state,
        CheckState::PartiallyChecked,
    );
    p.assert_property(
        "tracking-state",
        Demo::get_tracking_state,
        CheckState::PartiallyChecked,
    );
    command(&mut p, "reset-font-options", |ui| {
        ui.invoke_reset_font_options()
    });
    assert_eq!(document(&p), doc);
    select(&mut p, 0, 0);
    command(&mut p, "font-options", |ui| ui.invoke_font_options());
    p.assert_property("axis-state", Demo::get_axis_state, CheckState::Checked);
    assert!(p.aot.edit_focused(EditAction::Insert("F")));
    assert!(p.interpreter.edit_focused(EditAction::Insert("F")));
    let result = document(&p);
    assert_eq!(result.text(), "FAir AV 中文");
    assert_eq!(result.runs()[0].style, styled.runs()[0].style);
}
