use super::*;

#[test]
fn accessible_heading_level_completes_only_on_text_and_label() {
    for (kind, expected) in [("Text", true), ("Label", true), ("Button", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ accessible-h|"
        ));
        assert_eq!(
            items.iter().any(|item| {
                item["label"] == "accessible-heading-level" && item["detail"] == "int"
            }),
            expected
        );
    }
    let source = "component App inherits Window { Label { accessible-heading-level <- 2; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("2", "true");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn accessible_live_completion_is_scoped_to_plain_text() {
    for (kind, expected) in [("Text", true), ("Label", true), ("Button", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ accessible-l|"
        ));
        assert_eq!(
            items.iter().any(|item| item["label"] == "accessible-live"),
            expected
        );
    }
    for value in ["|", "AccessibleLive.|"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ Label {{ accessible-live: {value}"
        ));
        for priority in ["off", "polite", "assertive"] {
            assert!(items.iter().any(|item| item["label"] == priority));
        }
    }
    let source = "component App inherits Window { Label { accessible-live <- polite; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("polite", "urgent");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn drag_auto_scroll_completes_only_on_list_and_grid_views() {
    for (kind, expected) in [("ListView", true), ("GridView", true), ("DragArea", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ drag-auto-|"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "drag-auto-scroll" && item["detail"] == "bool"),
            expected
        );
    }
}

#[test]
fn swipe_priority_and_range_selection_use_the_declared_gesture_interfaces() {
    for (prefix, name) in [
        ("swipe-pr", "swipe-priority"),
        ("gesture-re", "gesture-revision"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SwipeGestureHandler {{ {prefix}|"
        ));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "int"),
            "{items:?}"
        );
        assert!(
            !complete_at(&format!(
                "component App inherits Window {{ Button {{ {prefix}|"
            ))
            .iter()
            .any(|item| item["label"] == name)
        );
    }
    let root = workspace_fixture("range-gesture");
    let file = root.join("range_gesture.xr");
    std::fs::write(&file, include_str!("../../../xrack/ui/range_gesture.xr")).unwrap();
    let uri = workspace_file_uri(&root.join("hand.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let header = r#"import { RangeGestureHandler as Strip } from "range_gesture.xr"; export component Hand inherits Window {"#;
    for (body, name) in [
        ("Strip { activation-d| }", "activation-distance"),
        ("Strip { appl| }", "applied"),
        ("Strip { is-sel| }", "is-selected"),
        ("s := Strip {} property <bool> show <- s.prev|;", "preview"),
        ("s := Strip {} Button { clicked => { s.can| } }", "cancel"),
    ] {
        let items = complete_in(&format!("{header} {body} }}"), Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{body}: {items:?}"
        );
    }
    let marked = format!(
        "{header} s := Strip {{ stride: 40px; item-count: 4; }} property <bool> show <- s.pre|view(2); }}"
    );
    let source = marked.replace('|', "");
    let report = analysis::analyze(&uri, &source, Some(&workspace));
    assert!(
        report.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        report.diagnostics
    );
    let site = request_at("textDocument/definition", &uri, &marked, Some(&workspace));
    assert_eq!(site["uri"], workspace_file_uri(&file));
    let invalid = source.replace("40px", "false");
    assert!(
        analysis::analyze(&uri, &invalid, Some(&workspace))
            .diagnostics
            .values()
            .flatten()
            .any(|d| d["message"].as_str().is_some_and(|s| s.contains("length")))
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn full_swipe_completes_on_swipe_delegates() {
    let source = "component App inherits Window { row := SwipeDelegate { full-swipe-right: true; \
        full-swiped(side) => { if side == SwipeSide.right {} } \
        SwipeContent {} SwipeRight { width: 80px; } } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let flags = complete_at(&source.replace("full-swipe-right: true;", "full-swipe-|"));
    for label in ["full-swipe-left", "full-swipe-right"] {
        assert!(
            flags
                .iter()
                .any(|item| item["label"] == label && item["detail"] == "bool"),
            "{flags:?}"
        );
    }
    let events = complete_at("component App inherits Window { SwipeDelegate { full-s| }");
    assert!(
        events.iter().any(|item| item["label"] == "full-swiped"),
        "{events:?}"
    );
    let other = complete_at("component App inherits Window { Button { full-s| }");
    assert!(
        !other.iter().any(|item| item["label"]
            .as_str()
            .is_some_and(|label| label.starts_with("full-swip"))),
        "{other:?}"
    );
}

#[test]
fn window_application_state_and_handler_complete() {
    let source = "component App inherits Window { out property <ApplicationState> state <- root.application-state; \
        application-state-changed(state) => { if state == ApplicationState.active {} } }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let state = complete_at(&source.replace("root.application-state", "root.application-s|"));
    assert!(
        state
            .iter()
            .any(|item| item["label"] == "application-state"),
        "{state:?}"
    );
    let values = complete_at(&source.replace("ApplicationState.active", "ApplicationState.|"));
    for name in ["active", "inactive", "background"] {
        assert!(
            values.iter().any(|item| item["label"] == name),
            "{values:?}"
        );
    }
    let events = complete_at("component App inherits Window { application-state-ch|");
    assert!(
        events
            .iter()
            .any(|item| item["label"] == "application-state-changed"),
        "{events:?}"
    );
}

#[test]
fn touch_drag_delay_completes_only_on_drag_sources() {
    for (kind, expected) in [("DragArea", true), ("DropArea", false), ("ListView", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ touch-drag-|"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| { item["label"] == "touch-drag-delay" && item["detail"] == "int" }),
            expected
        );
    }
    let source = "component App inherits Window { DragArea { touch-drag-delay <- 420; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("420", "true");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn keyboard_dismissal_on_drag_completes_only_on_viewports() {
    for (kind, expected) in [
        ("ScrollView", true),
        ("Flickable", true),
        ("ListView", true),
        ("LineEdit", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ dismiss-key|"
        ));
        assert_eq!(
            items.iter().any(|item| {
                item["label"] == "dismiss-keyboard-on-drag" && item["detail"] == "bool"
            }),
            expected
        );
    }
    let source =
        "component App inherits Window { ScrollView { dismiss-keyboard-on-drag <- true; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("true", "\"true\"");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn pull_to_refresh_completion_and_diagnostics_follow_scrollable_elements() {
    for kind in ["ScrollView", "ListView", "Flickable"] {
        let props = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ pull-to-r|"
        ));
        assert!(
            props
                .iter()
                .any(|item| item["label"] == "pull-to-refresh" && item["detail"] == "bool")
        );
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ refre|"
        ));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "refresh-requested")
        );
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "refreshing" && item["detail"] == "bool")
        );
    }
    let items = complete_at("component App inherits Window { Button { refre|");
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "refresh-requested")
    );
    let valid = r#"component App inherits Window {
        list := ListView {
            pull-to-refresh <- true;
            refresh-requested() => {}
            for row in ["item"] : Label { text <- row; }
        }
    }"#;
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
}

#[test]
fn cache_rendering_hint_completes_and_checks_visual_properties() {
    let props = complete_at("component App inherits Window { Rectangle { cache-r|");
    assert!(
        props
            .iter()
            .any(|item| item["label"] == "cache-rendering-hint" && item["detail"] == "bool")
    );
    let valid = r#"
        component Panel inherits Rectangle {}
        component App inherits Window {
            Panel { cache-rendering-hint <- true; }
        }
    "#;
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    for invalid in [
        "component App inherits Window { Rectangle { cache-rendering-hint <- 5; } }",
        "component App inherits Window { Timer { cache-rendering-hint <- true; } }",
    ] {
        let report = analysis::analyze(URI, invalid, None).diagnostics;
        assert!(report.get(URI).is_some_and(|items| !items.is_empty()));
    }
}

#[test]
fn repeated_styled_text_links_complete_and_validate_as_strings() {
    let completions = complete_at(
        "component App inherits Window { for title in [\"path\"] : StyledText { link-act|",
    );
    assert!(completions.iter().any(|item| {
        item["label"] == "link-activated" && item["detail"] == "event handler (string)"
    }));
    let valid = r#"component App inherits Window {
        out property <string> target;
        for title in ["file"] : StyledText {
            text <- @markdown("[file](src/main.rs)");
            link-activated(path) => { root.target = title + path; }
        }
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(
        diagnostics.get(URI).is_none_or(Vec::is_empty),
        "{diagnostics:?}"
    );
    let invalid = valid.replace("<string>", "<int>");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!diagnostics[URI].is_empty());
}

#[test]
fn file_drop_failure_handler_completes_with_a_string_argument() {
    let items = complete_at("component App inherits Window { DropArea { files-f|");
    assert!(items.iter().any(|item| {
        item["label"] == "files-failed" && item["detail"] == "event handler (string)"
    }));
    let items = complete_at("component App inherits Window { Button { files-f|");
    assert!(!items.iter().any(|item| item["label"] == "files-failed"));
    let valid = r#"component App inherits Window {
        out property <string> message;
        inbox := DropArea {
            accept-files <- true;
            files-failed(reason) => { root.message = reason; }
        }
    }"#;
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = valid.replace("<string>", "<[string]>");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn file_export_completes_the_source_property_and_result_handler() {
    let values = complete_at("component App inherits Window { picker := FileDialog { export-|");
    assert!(
        values
            .iter()
            .any(|item| item["label"] == "export-source" && item["detail"] == "string"),
        "{values:?}"
    );
    let values = complete_at("component App inherits Window { picker := FileDialog { exporte|");
    assert!(
        values.iter().any(|item| item["label"] == "exported"),
        "{values:?}"
    );
    let source = r#"component App inherits Window {
        picker := FileDialog { mode: save-file; export-source: "/tmp/note.txt"; exported => {} }
        button := Button { clicked => { picker.open(); } }
    }"#;
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("exported =>", "exported(path) =>");
    assert!(!analysis::analyze(URI, &invalid, None).diagnostics[URI].is_empty());
}
