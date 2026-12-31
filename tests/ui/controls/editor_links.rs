//! Use the exact same .xr input, pointer coordinates and stale snapshots in
//! a compiled component and a real interpreter instance.
use control_states_ui::RichLinkDemo as Demo;
use parity_support::ParityHarness;
use xrack_layout::Point;
use xrack_runtime::{CheckState, ControlAction, Length, Value};
use xrack_testing::Size;

type Pair = ParityHarness<Demo>;

fn make() -> Pair {
    ParityHarness::new(
        Demo::new(),
        include_str!("control_states.xr"),
        "control_states.xr",
        "RichLinkDemo",
        Size::new(420., 248.),
    )
}

#[test]
fn compiled_markdown_keeps_named_destinations_in_both_runtimes() {
    let mut p = make();
    let doc = p.aot.component().get_named_target();
    assert_eq!(doc.text(), "Jump · 码头");
    assert_eq!(doc.links()[0].href, "#dock");
    assert_eq!(doc.anchor_position("dock"), doc.text().find("码头"));
    p.assert_property("named-target", Demo::get_named_target, doc);
}

fn hover(p: &mut Pair, point: Option<Point>) {
    p.aot.hover_at(point);
    p.interpreter.hover_at(point);
}

fn select(p: &mut Pair, a: i64, b: i64) {
    p.aot.update(|ui| ui.invoke_select_range(a, b));
    p.interpreter.update(|ui| {
        ui.invoke("select-range", &[Value::Int(a), Value::Int(b)])
            .unwrap();
    });
}

#[test]
fn formatting_tracks_each_mark_and_the_original_selection_during_composition() {
    use CheckState::{Checked, PartiallyChecked, Unchecked};
    let mut p = make();
    let source = "**North**\n\n**_South_**\n\n~~Old~~ `code` <u>新</u>";
    p.set("markup", source.to_owned(), |ui| {
        ui.set_markup(source.into())
    });
    let plain = p.aot.component().get_rich().text().to_string();
    assert!(plain.contains("North") && !plain.contains("**"), "{plain}");
    p.set("draft", plain.clone(), |ui| ui.set_draft(plain.clone()));
    let start = plain.find("South").unwrap() as i64;
    let end = start + 5;
    select(&mut p, end, 0);
    p.assert_property("weight", Demo::get_weight, Checked);
    p.assert_property("slant", Demo::get_slant, PartiallyChecked);
    p.assert_property("fixed-pitch", Demo::get_fixed_pitch, Unchecked);
    assert!(p.aot.begin_composition(82) && p.interpreter.begin_composition(82));
    assert!(p.aot.update_composition(82, "nan") && p.interpreter.update_composition(82, "nan"));
    p.assert_property("weight", Demo::get_weight, Checked);
    p.assert_property("slant", Demo::get_slant, PartiallyChecked);
    assert!(p.aot.finish_composition(82, "") && p.interpreter.finish_composition(82, ""));
    select(&mut p, start, start);
    p.assert_property("slant", Demo::get_slant, Checked);
    select(&mut p, 5, start);
    p.assert_property("weight", Demo::get_weight, Unchecked);
    let old = plain.find("Old").unwrap() as i64;
    select(&mut p, old, old + 3);
    p.assert_property("deletion", Demo::get_deletion, Checked);
    let code = plain.find("code").unwrap() as i64;
    select(&mut p, code, code + 4);
    p.assert_property("fixed-pitch", Demo::get_fixed_pitch, Checked);
    let u = plain.find('新').unwrap() as i64;
    select(&mut p, u, u + 3);
    p.assert_property("rule", Demo::get_rule, Checked);
    p.set("draft", "new".to_string(), |ui| ui.set_draft("new".into()));
    p.assert_property("rule", Demo::get_rule, Unchecked);
}

#[test]
fn both_multiline_editors_report_links_without_stealing_editor_focus() {
    let mut p = make();
    p.assert_property("ready", Demo::get_ready, true);
    p.assert_property("link", Demo::get_link, "#n".into());
    p.assert_property("other-link", Demo::get_other_link, "#n".into());
    let a = Point { x: 36., y: 26. };
    hover(&mut p, Some(a));
    p.assert_property("over", Demo::get_over, "#n".into());
    p.assert_property("last-hover", Demo::get_last_hover, "#n".into());
    hover(&mut p, Some(Point { x: a.x + 5., ..a }));
    p.assert_property("changes", Demo::get_changes, 1);
    p.assert_property("activated", Demo::get_activated, 0);
    hover(&mut p, Some(Point { x: 36., y: 85. }));
    p.assert_property("over", Demo::get_over, String::new());
    p.assert_property("other-over", Demo::get_other_over, "#n".into());
    p.assert_property("changes", Demo::get_changes, 3);
    p.click("other");
    p.assert_property("opened", Demo::get_opened, "#n".into());
    p.assert_property("activated", Demo::get_activated, 1);
    p.click("field");
    p.assert_property("activated", Demo::get_activated, 2);
    p.assert_property("edits", Demo::get_edits, 0);
    assert_eq!(p.aot.focused(), Some("field"));
    assert_eq!(p.interpreter.focused(), Some("field"));
    for input in [p.aot.input(), p.interpreter.input()] {
        assert_eq!(input.focused.as_ref().unwrap().text_link_index(), None);
    }
    select(&mut p, 5, 0);
    p.assert_property("selected", Demo::get_selected, "North".into());
    let html = p.aot.component().get_html_slice();
    p.assert_property("html-slice", Demo::get_html_slice, html.clone());
    p.assert_property("pasted-text", Demo::get_pasted_text, "North".into());
    let selected = xrack_runtime::StyledText::from_html(&html).unwrap();
    assert_eq!(selected.text(), "North");
    assert_eq!(selected.links()[0].href, "#n");
    p.set("locked", true, |c| c.set_locked(true));
    p.click("field");
    p.assert_property("activated", Demo::get_activated, 3);
    p.assert_property("edits", Demo::get_edits, 0);
}

#[test]
fn hover_follows_covering_content_and_transient_input() {
    let mut p = make();
    let cursor = Some(Point { x: 36., y: 26. });
    hover(&mut p, cursor);
    p.set("cover", true, |c| c.set_cover(true));
    p.assert_property("over", Demo::get_over, String::new());
    p.assert_property("link", Demo::get_link, "#n".into());
    p.set("cover", false, |c| c.set_cover(false));
    p.assert_property("over", Demo::get_over, "#n".into());
    p.set("blocked", true, |c| c.set_blocked(true));
    p.assert_property("over", Demo::get_over, String::new());
    p.set("blocked", false, |c| c.set_blocked(false));
    select(&mut p, 0, 5);
    assert!(p.aot.begin_composition(91) && p.interpreter.begin_composition(91));
    assert!(p.aot.update_composition(91, "bei") && p.interpreter.update_composition(91, "bei"));
    p.assert_property("marked", Demo::get_marked, "bei".into());
    p.assert_property("over", Demo::get_over, String::new());
    p.assert_property("link", Demo::get_link, String::new());
    p.assert_property("other-link", Demo::get_other_link, "#n".into());
    assert!(p.aot.finish_composition(91, "北") && p.interpreter.finish_composition(91, "北"));
    p.assert_property("edits", Demo::get_edits, 1);
    p.assert_property("link", Demo::get_link, String::new());
    p.assert_property("activated", Demo::get_activated, 0);
}

#[test]
fn delayed_actions_cannot_activate_changed_markup_text_or_an_identical_new_document() {
    let mut p = make();
    let hit = ControlAction::ActivateTextLink(0);
    let old = p.capture("field");
    p.set("revision", 2_i64, |c| c.set_revision(2));
    assert!(!p.control(&old, hit));
    let old = p.capture("field");
    let changed = "[Northbound](#changed) and [Southbound](#s)";
    p.set("markup", changed.to_string(), |c| {
        c.set_markup(changed.into())
    });
    assert!(!p.control(&old, hit));
    p.assert_property("link", Demo::get_link, "#changed".into());
    let old = p.capture("field");
    let value = "Replacement";
    p.set("draft", value.to_string(), |c| c.set_draft(value.into()));
    assert!(!p.control(&old, hit));
    p.assert_property("link", Demo::get_link, String::new());
    p.assert_property("activated", Demo::get_activated, 0);
    let now = p.capture("other");
    assert!(p.control(&now, hit));
    p.assert_property("opened", Demo::get_opened, "#changed".into());
    p.set("sample-x", Length(0.), |c| c.set_sample_x(Length(0.)));
    p.assert_property("other-link", Demo::get_other_link, String::new());
    p.set("sample-x", Length(12.), |c| c.set_sample_x(Length(12.)));
    p.set("sample-y", Length(45.), |c| c.set_sample_y(Length(45.)));
    p.assert_property("other-link", Demo::get_other_link, String::new());
}
