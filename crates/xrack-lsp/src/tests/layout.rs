use super::*;

#[test]
fn layout_direction_completes_direction_names_for_nested_bindings() {
    let items = complete_at("component App inherits Window { HorizontalLayout { | } }");
    let item = items
        .iter()
        .find(|item| item["label"] == "layout-direction")
        .unwrap();
    assert_eq!(item["detail"], "layoutdirection");
    let items = complete_at("component App inherits Window { layout-direction: | }");
    for name in ["left-to-right", "right-to-left"] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn editors_offer_logical_and_physical_horizontal_alignment() {
    let items =
        complete_at("component App inherits Window { LineEdit { horizontal-alignment: | } }");
    for alignment in ["start", "end", "left", "center", "right", "justify"] {
        assert!(
            items.iter().any(|item| item["label"] == alignment),
            "{alignment}: {items:?}"
        );
    }
}

#[test]
fn scroll_visual_metrics_complete_as_read_only_values() {
    let items = complete_at(
        "component App inherits Window { bar := ScrollIndicator {} Label { text: bar.| } }",
    );
    for name in ["visual-position", "visual-size"] {
        assert!(items.iter().any(|item| {
            item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("read-only float"))
        }));
    }
    let bindings = complete_at("component App inherits Window { ScrollBar { | } }");
    assert!(!bindings.iter().any(|item| matches!(
        item["label"].as_str(),
        Some("visual-size" | "visual-position")
    )));
}

#[test]
fn scroll_artwork_completes_only_inside_scroll_controls() {
    for kind in ["ScrollBar", "ScrollIndicator"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ Scroll| }} }}"
        ));
        for element in ["ScrollTrack", "ScrollThumb"] {
            assert!(items.iter().any(|item| item["label"] == element));
        }
    }
    let unrelated = complete_at("component App inherits Window { Rectangle { Scroll| } }");
    assert!(
        !unrelated
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("ScrollTrack" | "ScrollThumb")))
    );
}

#[test]
fn scroll_interaction_completion_matches_the_scroll_control_kind() {
    for (kind, expected) in [
        ("ScrollBar", &["active", "pressed", "hovered"][..]),
        ("ScrollIndicator", &["active"][..]),
    ] {
        let values = complete_at(&format!(
            "component App inherits Window {{ bar := {kind} {{}} property <bool> state: bar.| }}"
        ));
        let bindings = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        for name in ["active", "pressed", "hovered"] {
            assert_eq!(
                values.iter().any(|item| item["label"] == name
                    && item["detail"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("read-only bool")),
                expected.contains(&name),
                "{kind}.{name}: {values:?}"
            );
            assert!(!bindings.iter().any(|item| item["label"] == name));
        }
    }
}

#[test]
fn scroll_commands_offer_targeted_completion_and_parameters() {
    for (kind, method, signature) in [
        ("ScrollBar", "increase", "increase()"),
        ("ScrollBar", "decrease", "decrease()"),
        (
            "ScrollView",
            "scroll-by",
            "scroll-by(dx: length, dy: length)",
        ),
    ] {
        let prefix = format!(
            "component App inherits Window {{ target := {kind} {{}} button := Button {{ clicked => {{ target."
        );
        assert!(
            complete_at(&format!("{prefix}| }} }} }}"))
                .iter()
                .any(|item| item["label"] == method),
            "{kind}.{method}"
        );
        let source = format!("{prefix}{method}(");
        let help = completion::signature_help(&source, (0, source.len()), None);
        assert_eq!(help["signatures"][0]["label"], signature);
    }
    let items = complete_at(
        "component App inherits Window { target := ScrollIndicator {} button := Button { clicked => { target.| } } }",
    );
    assert!(!items.iter().any(|item| matches!(
        item["label"].as_str(),
        Some("increase" | "decrease" | "scroll-by")
    )));
}

#[test]
fn scroll_view_reservation_and_read_only_bar_extent_complete_in_context() {
    let bindings = complete_at("component App inherits Window { ScrollView { | } }");
    assert!(
        bindings
            .iter()
            .any(|item| item["label"] == "reserve-scroll-bar-space" && item["detail"] == "bool")
    );
    let values = complete_at(
        "component App inherits Window { view := ScrollView {} property <length> inset: view.| }",
    );
    for metric in ["effective-scroll-bar-width", "effective-scroll-bar-height"] {
        assert!(
            values
                .iter()
                .any(|item| item["label"] == metric && item["detail"] == "read-only length")
        );
        assert!(!bindings.iter().any(|item| item["label"] == metric));
    }
    let other = complete_at("component App inherits Window { Flickable { | } }");
    assert!(
        !other
            .iter()
            .any(|item| item["label"] == "reserve-scroll-bar-space")
    );
}

#[test]
fn scroll_focus_reveal_completes_on_content_viewports() {
    for kind in ["ScrollView", "Flickable", "Rectangle"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "auto-reveal-focus" && item["detail"] == "bool"),
            kind != "Rectangle"
        );
    }
}

#[test]
fn position_child_completes_and_resolves_only_viewport_descendants() {
    let source = r#"
        export component App inherits Window {
            view := ScrollView { Rectangle { item := Rectangle {} } }
            elsewhere := Rectangle {}
            go := Button {
                clicked => { view.position-view-at-child(item, center, contain); }
            }
        }
    "#;
    let items = complete_at(&source.replace("item, center", "|, center"));
    assert!(items.iter().any(|item| item["label"] == "item"));
    assert!(
        !items
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("view" | "elsewhere")))
    );
    let definition = request_at(
        "textDocument/definition",
        URI,
        &source.replace("child(item", "child(|item"),
        None,
    );
    assert_eq!(
        definition,
        location_at(URI, &source.replace("item :=", "|item :="), "item")
    );
    let hint = "component App inherits Window { view := ScrollView {} go := Button { clicked => { view.position-view-at-child(";
    let help = completion::signature_help(hint, (0, hint.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "position-view-at-child(child: element, horizontal: ScrollAlignment, vertical: ScrollAlignment)"
    );
}

#[test]
fn proxy_target_completion_and_definition_stay_in_component() {
    let source = "component App inherits Window { editor := LineEdit {} bar := HorizontalLayout { LayoutItemProxy { target: editor; } } }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let items = complete_at(&source.replace("target: editor", "target: |"));
    assert!(
        items
            .iter()
            .any(|i| i["label"] == "editor" && i["detail"] == "layout target"),
        "{items:?}"
    );
    assert!(!items.iter().any(|i| i["label"] == "bar"));
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("target: editor", "target: |editor"),
            None
        ),
        location_at(URI, &source.replace("editor :=", "|editor :="), "editor")
    );
    let invalid = source.replace("target: editor", "target: bar");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn layout_anchors_complete_and_diagnose_invalid_references() {
    for (marker, label, detail) in [
        ("anch|", "anchor-left", "string"),
        ("anch|", "anchor-margin", "length"),
        ("anchor-left-m|", "anchor-left-margin", "length"),
        ("anchor-right-m|", "anchor-right-margin", "length"),
        ("anchor-top-m|", "anchor-top-margin", "length"),
        ("anchor-bottom-m|", "anchor-bottom-margin", "length"),
        ("anchor-left: pane.|", "right", "anchor line"),
        ("anchor-top: |", "parent", "layout parent"),
        ("anchor-center-in: |", "pane", "anchor target"),
    ] {
        let source = format!(
            "component App inherits Window {{ pane := Rectangle {{}} Rectangle {{ {marker} }} }}"
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{source}"
        );
    }
    let source = "component App inherits Window { pane := Rectangle {} Rectangle { anchor-left: pane.right; anchor-bottom: parent.bottom; } }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let margins = "component App inherits Window { Rectangle { anchor-fill: parent; anchor-left-margin: 0px; anchor-right-margin: -2px; } }";
    assert!(analysis::analyze(URI, margins, None).diagnostics.is_empty());
    let invalid_margin = margins.replace("0px", "\"wide\"");
    assert!(
        !analysis::analyze(URI, &invalid_margin, None)
            .diagnostics
            .is_empty()
    );
    let invalid = source.replace("pane.right", "pane.bottom");
    assert!(
        analysis::analyze(URI, &invalid, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("same axis")
    );
    let managed =
        "component App inherits Window { VerticalLayout { Button { anchor-fill: parent; } } }";
    assert!(
        analysis::analyze(URI, managed, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("absolute placement slot")
    );
    assert!(
        !complete_at("component App inherits Window { VerticalLayout { Button { anch| } } }")
            .iter()
            .any(|item| item["label"] == "anchor-fill")
    );
}
