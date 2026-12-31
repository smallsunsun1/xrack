//! One fixture for text readback, IME ownership and link hover in both engines.
use control_states_ui::TextSurfaceDemo as Demo;
use parity_support::ParityHarness;
use xrack_layout::Point;
use xrack_runtime::{Bounds2D, Length, StyledText, Value};
use xrack_testing::Size;

type Pair = ParityHarness<Demo>;

fn make() -> Pair {
    ParityHarness::new(
        Demo::new(),
        include_str!("control_states.xr"),
        "control_states.xr",
        "TextSurfaceDemo",
        Size::new(460., 320.),
    )
}

fn select(pair: &mut Pair, anchor: i64, caret: i64) {
    pair.aot.update(|ui| ui.invoke_select_range(anchor, caret));
    pair.interpreter.update(|ui| {
        ui.invoke("select-range", &[Value::Int(anchor), Value::Int(caret)])
            .unwrap();
    });
}

fn probe(pair: &mut Pair, x: f64, y: f64) {
    pair.set("probe-x", Length(x), |ui| ui.set_probe_x(Length(x)));
    pair.set("probe-y", Length(y), |ui| ui.set_probe_y(Length(y)));
}

fn hover(pair: &mut Pair, point: Option<Point>) {
    pair.aot.hover_at(point);
    pair.interpreter.hover_at(point);
}

#[test]
fn display_and_commit_use_the_original_selection_and_never_publish_secret_text() {
    let mut p = make();
    p.assert_property("display", Demo::get_display, "North\nSouth".into());
    p.assert_property("bytes", Demo::get_bytes, 11);
    p.assert_property("slice", Demo::get_slice, "North".into());
    p.assert_property("safe-display", Demo::get_safe_display, "***".into());
    p.assert_property("safe-slice", Demo::get_safe_slice, String::new());
    p.assert_property(
        "safe-formatted",
        Demo::get_safe_formatted,
        StyledText::default(),
    );
    select(&mut p, 5, 0);
    assert!(p.aot.begin_composition(41) && p.interpreter.begin_composition(41));
    assert!(p.aot.update_composition(41, "bei") && p.interpreter.update_composition(41, "bei"));
    p.assert_property("marked", Demo::get_marked, "bei".into());
    p.assert_property("display", Demo::get_display, "bei\nSouth".into());
    p.assert_property("slice", Demo::get_slice, "North".into());
    p.assert_property("edits", Demo::get_edits, 0);
    assert!(p.aot.finish_composition(41, "北") && p.interpreter.finish_composition(41, "北"));
    p.assert_property("display", Demo::get_display, "北\nSouth".into());
    p.assert_property("marked", Demo::get_marked, String::new());
    p.assert_property("edits", Demo::get_edits, 1);
    p.assert_property("bytes", Demo::get_bytes, 9);
    assert!(p.aot.begin_composition(42) && p.interpreter.begin_composition(42));
    assert!(p.aot.update_composition(42, "n") && p.interpreter.update_composition(42, "n"));
    p.set("revision", 2_i64, |ui| ui.set_revision(2));
    assert!(!p.aot.finish_composition(42, "迟到") && !p.interpreter.finish_composition(42, "迟到"));
    p.assert_property("display", Demo::get_display, "北\nSouth".into());
    p.assert_property("marked", Demo::get_marked, String::new());
    p.click("secret");
    assert!(p.aot.begin_composition(55) && p.interpreter.begin_composition(55));
    assert!(p.aot.update_composition(55, "输入") && p.interpreter.update_composition(55, "输入"));
    p.assert_property("safe-marked", Demo::get_safe_marked, String::new());
    let masked = p.aot.component().get_safe_display();
    assert!(!masked.is_empty() && masked.chars().all(|c| c == '*'));
    p.assert_property("safe-display", Demo::get_safe_display, masked);
}

#[test]
fn hiding_the_default_cursor_preserves_the_ime_and_custom_caret_bounds() {
    let mut p = make();
    select(&mut p, 2, 2);
    assert!(p.aot.begin_composition(80) && p.interpreter.begin_composition(80));
    assert!(p.aot.update_composition(80, "zh") && p.interpreter.update_composition(80, "zh"));
    let caret = p.aot.component().get_caret_box();
    assert!(caret.valid());
    p.set("draw-caret", false, |ui| ui.set_draw_caret(false));
    let ink = xrack_runtime::Color(0x2299aaff);
    p.set("caret-ink", ink, |ui| ui.set_caret_ink(ink));
    for id in ["field", "secret"] {
        for node in [p.aot.node(id), p.interpreter.node(id)] {
            assert!(!node.boolean("cursor-visible", true));
            assert_eq!(node.color("cursor-color"), Some(ink));
        }
    }
    p.assert_property("caret-box", Demo::get_caret_box, caret);
    p.assert_property("marked", Demo::get_marked, "zh".into());
    assert!(p.aot.finish_composition(80, "中") && p.interpreter.finish_composition(80, "中"));
    p.assert_property("display", Demo::get_display, "No中rth\nSouth".into());
}

#[test]
fn touch_appearance_and_cursor_width_follow_the_same_live_bindings() {
    let mut p = make();
    select(&mut p, 3, 3);
    let original = p.aot.component().get_caret_box();
    assert_eq!(original.width(), Length(1.));
    p.set("caret-stroke", Length(3.), |ui| {
        ui.set_caret_stroke(Length(3.))
    });
    p.set("knob-radius", Length(8.), |ui| {
        ui.set_knob_radius(Length(8.))
    });
    p.set("lens-zoom", 2.25_f64, |ui| ui.set_lens_zoom(2.25));
    let ink = xrack_runtime::Color(0x1dbea1ff);
    p.set("caret-ink", ink, |ui| ui.set_caret_ink(ink));
    for id in ["field", "secret"] {
        for node in [p.aot.node(id), p.interpreter.node(id)] {
            assert_eq!(node.text_cursor_width(), 3.);
            assert_eq!(node.length("selection-handle-radius"), Some(8.));
            assert_eq!(node.color("selection-handle-color"), Some(ink));
            assert_eq!(node.float("selection-magnification"), Some(2.25));
        }
    }
    let current = p.aot.component().get_caret_box();
    assert_eq!(original.min(), current.min());
    assert_eq!(current.width(), Length(3.));
    p.assert_property("caret-box", Demo::get_caret_box, current);
    let at = p.aot.component().get_located();
    assert_eq!(at.width(), Length(3.));
    p.assert_property("located", Demo::get_located, at);
    p.set("caret-stroke", Length(99.), |ui| {
        ui.set_caret_stroke(Length(99.))
    });
    assert_eq!(p.aot.component().get_caret_box().width(), Length(16.));
    p.assert_property("edits", Demo::get_edits, 0);
}

#[test]
fn local_geometry_roundtrips_across_wrapping_and_grapheme_boundaries() {
    let mut p = make();
    p.assert_property("lines", Demo::get_lines, 2);
    p.assert_property("elided", Demo::get_elided, true);
    p.assert_property("label-lines", Demo::get_label_lines, 1);
    assert!(p.aot.component().get_ink_height().0 > 32.);
    assert!(p.aot.component().get_ink_width().0 > 0.);
    let text = "北👩‍💻e\u{301}\nالعربية";
    p.set("draft", text.to_owned(), |ui| ui.set_draft(text.into()));
    let end = "北👩‍💻".len() as i64;
    p.set("first", end - 1, |ui| ui.set_first(end - 1));
    p.set("last", end, |ui| ui.set_last(end));
    p.assert_property("slice", Demo::get_slice, "👩‍💻".into());
    p.assert_property("rtl", Demo::get_rtl, false);
    select(&mut p, 3, 3);
    let caret = p.aot.component().get_caret_box();
    assert!(
        caret.valid() && caret.min().x.0 > 6. && caret.min().x.0 < 36. && caret.min().y.0 == 6.,
        "{caret:?}"
    );
    p.assert_property("caret-box", Demo::get_caret_box, caret);
    p.assert_property("located", Demo::get_located, caret);
    probe(&mut p, caret.min().x.0, caret.min().y.0 + 2.);
    p.assert_property("hit", Demo::get_hit, 3);
    p.set("first", text.len() as i64, |ui| {
        ui.set_first(text.len() as i64)
    });
    let arabic = text.find('ا').unwrap() as i64;
    p.set("last", arabic, |ui| ui.set_last(arabic));
    p.assert_property("slice", Demo::get_slice, "العربية".to_owned());
    p.assert_property("rtl", Demo::get_rtl, true);
    p.set("field-width", Length(40.), |ui| {
        ui.set_field_width(Length(40.))
    });
    let lines = p.aot.component().get_lines();
    assert!(lines > 2);
    p.assert_property("lines", Demo::get_lines, lines);
    p.set("shown", false, |ui| ui.set_shown(false));
    p.assert_property("located", Demo::get_located, Bounds2D::default());
    p.assert_property("hit", Demo::get_hit, -1);
    p.assert_property("lines", Demo::get_lines, 0);
    p.set("shown", true, |ui| ui.set_shown(true));
    p.assert_property("lines", Demo::get_lines, lines);
}

#[test]
fn reactive_markup_rebases_link_and_style_ranges_and_isolates_unresolved_images() {
    let mut p = make();
    let markdown = "**[North](#n)** and [South](#s)";
    let html = "<b><a href='#n'>North</a></b> and <a href='#s'>South</a>";
    let plain = "North and South";
    let set_markup = |p: &mut Pair, value: &str| {
        p.set("markup", value.to_owned(), |ui| ui.set_markup(value.into()));
    };
    set_markup(&mut p, markdown);
    p.assert_property("plain", Demo::get_plain, plain.to_owned());
    p.assert_property("guide-lines", Demo::get_guide_lines, 1);
    p.assert_property("guide-truncated", Demo::get_guide_truncated, false);
    p.set("first", 4_i64, |ui| ui.set_first(4));
    p.set("last", 1_i64, |ui| ui.set_last(1));
    let expected = StyledText::from_markdown("**[ort](#n)**").unwrap();
    p.assert_property("excerpt", Demo::get_excerpt, expected.clone());
    p.aot.update(|ui| ui.invoke_select_title(5, 0));
    p.interpreter.update(|ui| {
        ui.invoke("select-title", &[Value::Int(5), Value::Int(0)])
            .unwrap();
    });
    p.assert_property(
        "title-weight",
        Demo::get_title_weight,
        xrack_runtime::CheckState::Checked,
    );
    p.aot.update(|ui| ui.invoke_select_title(0, 8));
    p.interpreter.update(|ui| {
        ui.invoke("select-title", &[Value::Int(0), Value::Int(8)])
            .unwrap();
    });
    p.assert_property(
        "title-weight",
        Demo::get_title_weight,
        xrack_runtime::CheckState::PartiallyChecked,
    );
    // Highlighter text has not caught up with the committed document yet.
    p.assert_property(
        "styled-slice",
        Demo::get_styled_slice,
        StyledText::from_plain_text("ort"),
    );
    p.set("draft", plain.to_owned(), |ui| ui.set_draft(plain.into()));
    p.assert_property("styled-slice", Demo::get_styled_slice, expected.clone());
    select(&mut p, 1, 4);
    assert!(p.aot.begin_composition(47) && p.interpreter.begin_composition(47));
    assert!(p.aot.update_composition(47, "你") && p.interpreter.update_composition(47, "你"));
    p.assert_property("display", Demo::get_display, "N你h and South".into());
    p.assert_property("styled-slice", Demo::get_styled_slice, expected.clone());
    p.set("use-html", true, |ui| ui.set_use_html(true));
    set_markup(&mut p, html);
    p.assert_property("plain", Demo::get_plain, plain.to_owned());
    let html_link = StyledText::from_html("<b><a href='#n'>ort</a></b>").unwrap();
    assert_eq!(html_link.links(), expected.links());
    assert!(html_link.runs()[0].style.underline && !expected.runs()[0].style.underline);
    p.assert_property("excerpt", Demo::get_excerpt, html_link);
    let rect = p.aot.component().get_guide_box();
    assert!(rect.valid());
    p.assert_property("guide-box", Demo::get_guide_box, rect);
    probe(&mut p, rect.min().x.0, rect.min().y.0 + 2.);
    p.assert_property("guide-position", Demo::get_guide_position, 4);
    p.assert_property("link", Demo::get_link, "#n".into());
    for raw in [
        "<b>unfinished",
        "<img src='file:///secret'>",
        "<script>run()</script>",
        "<a href='javascript:run()'>bad</a>",
    ] {
        set_markup(&mut p, raw);
        p.assert_property(
            "formatted",
            Demo::get_formatted,
            StyledText::from_plain_text(raw),
        );
        p.assert_property("link", Demo::get_link, String::new());
    }
    p.set("use-html", false, |ui| ui.set_use_html(false));
    for raw in ["[link](javascript:run)", "![](file:///secret)"] {
        set_markup(&mut p, raw);
        p.assert_property(
            "formatted",
            Demo::get_formatted,
            StyledText::from_plain_text(raw),
        );
    }
    set_markup(&mut p, "**title** ![alt](https://example.test/x)");
    p.assert_property(
        "formatted",
        Demo::get_formatted,
        StyledText::from_markdown("**title** alt").unwrap(),
    );
}

#[test]
fn text_labels_use_the_mounted_identity_and_respect_explicit_names() {
    use xrack_layout::semantics::LabelRelations;
    use xrack_runtime::Node;
    let mut p = make();
    let links = |field: &Node, label: &Node| {
        let mut projected = LabelRelations::default();
        projected.record(field, 0);
        projected.record(label, 1);
        projected.pairs().collect::<Vec<_>>()
    };
    let check = |p: &Pair, expected: &[(usize, usize)]| {
        assert_eq!(links(p.aot.node("field"), p.aot.node("caption")), expected);
        assert_eq!(
            links(p.interpreter.node("field"), p.interpreter.node("caption")),
            expected
        );
        assert!(links(p.aot.node("field"), p.interpreter.node("caption")).is_empty());
    };
    check(&p, &[(0, 1)]);
    p.set("decorative", true, |ui| ui.set_decorative(true));
    check(&p, &[]);
    p.assert_property("elided", Demo::get_elided, true);
    p.set("decorative", false, |ui| ui.set_decorative(false));
    p.set("spoken", "Title".to_owned(), |ui| {
        ui.set_spoken("Title".into())
    });
    check(&p, &[]);
    p.set("spoken", String::new(), |ui| ui.set_spoken(String::new()));
    check(&p, &[(0, 1)]);
}

#[test]
fn link_hover_rechecks_a_stationary_pointer_when_the_document_changes() {
    let mut p = make();
    let guide = p.aot.path("guide");
    let (_, rect) = p
        .aot
        .layout_at(&guide)
        .unwrap()
        .text_link_regions()
        .next()
        .unwrap();
    let point = Point {
        x: rect.x + rect.width * 0.5,
        y: rect.y + rect.height * 0.5,
    };
    hover(&mut p, Some(point));
    p.assert_property("over", Demo::get_over, "#n".to_owned());
    let change = |p: &mut Pair, source: &str, expected: &str, count: i64| {
        p.set("markup", source.to_owned(), |ui| {
            ui.set_markup(source.into())
        });
        p.assert_property("over", Demo::get_over, expected.to_owned());
        p.assert_property("last-hover", Demo::get_last_hover, expected.to_owned());
        p.assert_property("changes", Demo::get_changes, count);
    };
    change(&mut p, "[North](#changed)", "#changed", 2);
    change(&mut p, "[North coast](#changed)", "#changed", 2);
    change(&mut p, "North", "", 3);
    change(&mut p, "[North](#n)", "#n", 4);
    p.set("guide-active", false, |ui| ui.set_guide_active(false));
    p.assert_property("over", Demo::get_over, String::new());
    p.set("guide-active", true, |ui| ui.set_guide_active(true));
    p.assert_property("over", Demo::get_over, "#n".to_owned());
    p.assert_property("opened", Demo::get_opened, String::new());
}

#[test]
fn a_pending_ime_event_cannot_follow_focus_to_the_password_or_back() {
    let mut p = make();
    select(&mut p, 0, 5);
    assert!(p.aot.begin_composition(95) && p.interpreter.begin_composition(95));
    assert!(p.aot.update_composition(95, "zhong") && p.interpreter.update_composition(95, "zhong"));
    p.click("secret");
    p.assert_property("marked", Demo::get_marked, String::new());
    p.assert_property("display", Demo::get_display, "North\nSouth".to_owned());
    assert!(!p.aot.finish_composition(95, "中") && !p.interpreter.finish_composition(95, "中"));
    p.assert_property("safe-display", Demo::get_safe_display, "***".to_owned());
    select(&mut p, 5, 5);
    assert!(!p.aot.finish_composition(95, "中") && !p.interpreter.finish_composition(95, "中"));
    p.assert_property("edits", Demo::get_edits, 0);
    p.assert_property("bytes", Demo::get_bytes, 11);
}

#[test]
fn link_hover_tracks_visible_regions_and_delivers_only_changes() {
    let mut p = make();
    let path = p.aot.path("guide");
    let mut points = p
        .aot
        .layout_at(&path)
        .unwrap()
        .text_link_regions()
        .map(|(_, rect)| Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        });
    let first = points.next().unwrap();
    let second = points.last().unwrap();
    let area = p.aot.bounds("guide");
    probe(&mut p, (first.x - area.x).into(), (first.y - area.y).into());
    p.assert_property("link", Demo::get_link, "#n".into());
    hover(&mut p, Some(first));
    p.assert_property("over", Demo::get_over, "#n".into());
    p.assert_property("last-hover", Demo::get_last_hover, "#n".into());
    hover(
        &mut p,
        Some(Point {
            x: first.x + 1.,
            ..first
        }),
    );
    p.assert_property("changes", Demo::get_changes, 1);
    hover(&mut p, Some(second));
    p.assert_property("over", Demo::get_over, "#s".into());
    p.assert_property("changes", Demo::get_changes, 2);
    p.set("covering", true, |ui| ui.set_covering(true));
    p.assert_property("over", Demo::get_over, String::new());
    p.assert_property("changes", Demo::get_changes, 3);
    p.set("covering", false, |ui| ui.set_covering(false));
    p.assert_property("over", Demo::get_over, "#s".into());
    hover(&mut p, None);
    p.assert_property("last-hover", Demo::get_last_hover, String::new());
    p.assert_property("changes", Demo::get_changes, 5);
    p.assert_property("opened", Demo::get_opened, String::new());
}
