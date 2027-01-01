use super::complete;

#[test]
fn view_blocks_expose_loop_bindings_and_offer_view_members() {
    let source = "component App inherits Window { if true { for row[i] in 2 { Text { text <- ";
    let entries = complete(source, 0, source.len(), None);
    for label in ["row", "i"] {
        assert!(
            entries
                .iter()
                .any(|item| item["label"] == label && item["detail"] == "int"),
            "{entries:?}"
        );
    }
    let source = "component App inherits Window { if true { Text {} } else { ";
    let entries = complete(source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "Text"));
    assert!(!entries.iter().any(|item| item["label"] == "property"));
}

#[test]
fn inline_callbacks_complete_typed_parameters_and_local_annotations() {
    for (tail, label) in [
        ("let padding: len", "length"),
        ("let padding: length = 4px; pa", "padding"),
        ("event.modifiers.", "shift"),
    ] {
        let source = format!(
            "component App inherits Window {{ callback handle(event: KeyEvent) => {{ {tail}"
        );
        let entries = complete(&source, 0, source.len(), None);
        assert!(
            entries.iter().any(|item| item["label"] == label),
            "{tail}: {entries:?}"
        );
    }
}

#[test]
fn dynamic_container_methods_complete_in_handlers() {
    let source = "component App inherits Window { children := DynamicContainer {} button := Button { clicked => { children.mou";
    let entries = complete(source, 0, source.len(), None);
    for label in ["mount", "mount-async", "mount-url"] {
        assert!(entries.iter().any(|item| item["label"] == label), "{label}");
    }
}

#[test]
fn loader_completes_bindings_and_declared_components() {
    let source = "component Details inherits VerticalLayout {} component App inherits Window { Lo";
    let entries = complete(source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "Loader"));

    let source =
        "component Details inherits VerticalLayout {} component App inherits Window { Loader { ";
    let entries = complete(source, 0, source.len(), None);
    for label in [
        "active",
        "asynchronous",
        "source",
        "source-url",
        "loaded",
        "Details",
    ] {
        assert!(entries.iter().any(|item| item["label"] == label), "{label}");
    }
    for label in ["Button", "@children", "for", "status"] {
        assert!(
            !entries.iter().any(|item| item["label"] == label),
            "{label}"
        );
    }
}

#[test]
fn loader_status_is_available_in_bindings() {
    let source = "component App inherits Window { area := Loader {} Text { text: area.st";
    let entries = complete(source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "status"));
}

#[test]
fn table_command_completions_respect_the_receiver_and_effect_context() {
    for kind in [
        "TableView",
        "StandardTableView",
        "ListView",
        "GridView",
        "StandardListView",
        "TreeView",
        "ScrollView",
        "Flickable",
    ] {
        for effect in [true, false] {
            let suffix = if effect {
                "button := Button { clicked => { view."
            } else {
                "out property <length> x: view."
            };
            let source = format!("component App inherits Window {{ view := {kind} {{}} {suffix}");
            let entries = complete(&source, 0, source.len(), None);
            for name in [
                "position-view-at-row",
                "position-view-at-column",
                "position-view-at-cell",
                "position-view-at-source-cell",
                "select-source-cell",
            ] {
                assert_eq!(
                    entries.iter().any(|item| item["label"] == name),
                    effect && matches!(kind, "TableView" | "StandardTableView"),
                    "{source}: {name}"
                );
            }
            let virtual_view = !matches!(kind, "ScrollView" | "Flickable");
            for name in ["position-view-at-source-index", "select-source-index"] {
                assert_eq!(
                    entries.iter().any(|item| item["label"] == name),
                    effect && virtual_view,
                    "{source}: {name}"
                );
            }
            for name in ["view-index-for-source", "source-index-for-view"] {
                assert_eq!(
                    entries.iter().any(|item| item["label"] == name),
                    virtual_view,
                    "{source}: {name}"
                );
            }
            for name in ["edit-cell", "cancel-edit", "undo", "redo"] {
                assert_eq!(
                    entries.iter().any(|item| item["label"] == name),
                    effect && matches!(kind, "TableView" | "StandardTableView"),
                    "{source}: {name}"
                );
            }
            for name in ["can-undo", "can-redo"] {
                assert_eq!(
                    entries.iter().any(|item| item["label"] == name),
                    matches!(kind, "TableView" | "StandardTableView"),
                    "{source}: {name}"
                );
            }
        }
    }
}

#[test]
fn flickable_completes_motion_metrics_and_scoped_cancellation() {
    let source = "component App inherits Window { canvas := Flickable {} button := Button { clicked() => { canvas.";
    let entries = complete(source, 0, source.len(), None);
    for label in [
        "dragging",
        "flicking",
        "moving",
        "rebounding",
        "vertical-overshoot",
        "cancel-flick",
        "return-to-bounds",
        "scroll-to",
        "content-x",
    ] {
        assert!(entries.iter().any(|item| item["label"] == label));
    }
    assert!(
        !entries
            .iter()
            .any(|item| item["label"] == "position-view-at-index")
    );
}

#[test]
fn qualified_viewport_completion_separates_metrics_and_commands() {
    let source = "component App inherits Window { view := ScrollView {} jump := Button { clicked() => { view.";
    let entries = complete(source, 0, source.len(), None);
    let has = |label| entries.iter().any(|item| item["label"] == label);
    assert!(has("content-y"));
    assert!(has("visible-height"));
    assert!(has("scroll-to"));
    assert!(!has("position-view-at-index"));
}

#[test]
fn qualified_swipe_completion_includes_metrics_and_cancellation() {
    let source =
        "component App inherits Window { swipe := SwipeGestureHandler { moved() => { swipe.";
    let entries = complete(source, 0, source.len(), None);
    for label in [
        "swiping",
        "pressed-x",
        "pressed-y",
        "current-x",
        "current-y",
        "cancel",
    ] {
        assert!(entries.iter().any(|item| item["label"] == label));
    }
}

#[test]
fn qualified_scale_rotate_completion_includes_live_metrics() {
    let source = "component App inherits Window { area := ScaleRotateGestureHandler {} out property <float> zoom: area.";
    let entries = complete(source, 0, source.len(), None);
    for label in ["scale", "rotation", "center-x", "center-y", "active"] {
        assert!(entries.iter().any(|item| item["label"] == label));
    }
}

#[test]
fn scroll_snap_mode_completion_uses_the_typed_enum() {
    let source = "component App inherits Window { ScrollBar { snap-mode: ";
    let entries = complete(source, 0, source.len(), None);
    for label in ["none", "always", "on-release"] {
        assert!(entries.iter().any(|item| item["label"] == label));
    }
}

#[test]
fn qualified_scroll_control_completion_includes_effective_range() {
    for declaration in [
        "ScrollBar { target: view; }",
        "ScrollIndicator { size: 0.25; }",
    ] {
        let source = format!(
            "component App inherits Window {{ view := ScrollView {{}} bar := {declaration} out property <float> progress: bar."
        );
        let entries = complete(&source, 0, source.len(), None);
        for label in ["position", "size"] {
            assert!(entries.iter().any(|item| item["label"] == label));
        }
    }
}

#[test]
fn key_handler_completes_nested_modifier_fields() {
    let source = "component App inherits Window { focus := FocusScope { key-pressed(event) => { event.modifiers.";
    let labels = complete(source, 0, source.len(), None)
        .into_iter()
        .map(|item| item["label"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(labels.iter().any(|label| label == "primary"));
    assert!(labels.iter().any(|label| label == "shift"));
    assert!(!labels.iter().any(|label| label == "text"));
}

#[test]
fn split_fill_completion_lists_only_direct_panes() {
    let source = "component App inherits Window { SplitView { fill-pane: ; sidebar := Rectangle { nested := Text {} } editor := Rectangle {} } }";
    let cursor = source.find(": ;").unwrap() + 2;
    let entries = complete(source, 0, cursor, None);
    for pane in ["sidebar", "editor"] {
        assert!(entries.iter().any(|item| item["label"] == pane), "{pane}");
    }
    assert!(!entries.iter().any(|item| item["label"] == "nested"));
}

#[test]
fn split_resize_properties_complete_in_their_supported_contexts() {
    let member = "component App inherits Window { SplitView { ";
    let entries = complete(member, 0, member.len(), None);
    assert!(
        entries
            .iter()
            .any(|item| item["label"] == "handle-hit-size")
    );
    assert!(!entries.iter().any(|item| item["label"] == "resizing"));

    let expression =
        "component App inherits Window { view := SplitView {} property <bool> active: view.";
    let entries = complete(expression, 0, expression.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "resizing"));
}

#[test]
fn split_handle_template_inputs_complete_only_inside_the_template() {
    let source = "component App inherits Window { SplitView { ";
    let entries = complete(source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "SplitHandle"));

    let source = "component App inherits Window { SplitView { SplitHandle { Rectangle { visible: ";
    let entries = complete(source, 0, source.len(), None);
    for label in [
        "handle-pressed",
        "handle-hovered",
        "handle-index",
        "handle-orientation",
    ] {
        assert!(entries.iter().any(|item| item["label"] == label), "{label}");
    }
    let source = "component App inherits Window { SplitView { Rectangle { visible: ";
    let entries = complete(source, 0, source.len(), None);
    assert!(!entries.iter().any(|item| item["label"] == "handle-pressed"));
}

#[test]
fn application_window_completes_window_and_content_properties() {
    let source = "component App inherits ApplicationWindow { ";
    let entries = complete(source, 0, source.len(), None);
    for label in [
        "padding-left",
        "color-scheme",
        "close-requested",
        "MenuBar",
        "PageHeader",
        "PageFooter",
    ] {
        assert!(entries.iter().any(|item| item["label"] == label), "{label}");
    }
    let source = "component App inherits ApplicationWindow { out property <length> size: root.";
    let entries = complete(source, 0, source.len(), None);
    for label in ["available-width", "available-height", "window-active"] {
        assert!(entries.iter().any(|item| item["label"] == label), "{label}");
    }
}

#[test]
fn round_button_and_tool_separator_complete_their_controls() {
    let source = "component App inherits Window { RoundButton { ";
    let entries = complete(source, 0, source.len(), None);
    for label in ["radius", "action", "clicked", "icon-only"] {
        assert!(entries.iter().any(|item| item["label"] == label), "{label}");
    }
    let source = "component App inherits Window { ToolSeparator { ";
    let entries = complete(source, 0, source.len(), None);
    for label in ["orientation", "stroke-width", "padding"] {
        assert!(entries.iter().any(|item| item["label"] == label), "{label}");
    }
    assert!(!entries.iter().any(|item| item["label"] == "clicked"));
}

#[test]
fn pane_completes_content_bindings_and_read_only_available_size() {
    let source = "component App inherits Window { panel := Pane { ";
    let entries = complete(source, 0, source.len(), None);
    for name in ["content-width", "padding-left", "background", "clip"] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
    assert!(
        !entries
            .iter()
            .any(|item| item["label"] == "available-width")
    );
    let source = "component App inherits Window { panel := ControlFrame {} out property <length> size: panel.";
    let entries = complete(source, 0, source.len(), None);
    assert!(
        entries
            .iter()
            .any(|item| item["label"] == "available-width")
    );
}

#[test]
fn wheel_enabled_completes_on_numeric_controls() {
    for (kind, expected) in [("Slider", true), ("SpinBox", true), ("Button", false)] {
        let source = format!("component App inherits Window {{ {kind} {{ ");
        let entries = complete(&source, 0, source.len(), None);
        assert_eq!(
            entries.iter().any(|item| item["label"] == "wheel-enabled"),
            expected
        );
    }
}

#[test]
fn wheel_handler_completes_delta_and_modifier_fields() {
    let source = "component App inherits Window { area := WheelHandler { wheel(event) => { event.";
    let entries = complete(source, 0, source.len(), None);
    for name in ["x", "delta-y", "lines-x", "is-line", "modifiers"] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
    let source = format!("{source}modifiers.");
    let entries = complete(&source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "control"));
}

#[test]
fn touch_points_infer_the_repeater_item_type() {
    let source = "component App inherits Window { area := TouchArea { for point in area.touch-points : Rectangle { x: point.";
    let entries = complete(source, 0, source.len(), None);
    for field in ["id", "x", "y", "start-x", "start-y", "inside"] {
        assert!(entries.iter().any(|item| item["label"] == field), "{field}");
    }
}

#[test]
fn touch_area_completes_scroll_event_and_its_payload() {
    let source = "component App inherits Window { area := TouchArea { ";
    let entries = complete(source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "scroll-event"));
    let source = format!("{source}scroll-event(event) => {{ event.");
    let entries = complete(&source, 0, source.len(), None);
    for name in ["x", "delta-y", "lines-x", "is-line", "modifiers"] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
}

#[test]
fn touch_area_completes_state_reads_and_double_click() {
    let source =
        "component App inherits Window { area := TouchArea {} out property <bool> down: area.";
    let entries = complete(source, 0, source.len(), None);
    for name in [
        "pressed",
        "contains-press",
        "has-hover",
        "active-touch-count",
        "mouse-x",
        "pressed-y",
    ] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
    let source = "component App inherits Window { TouchArea { ";
    let entries = complete(source, 0, source.len(), None);
    for name in [
        "double-clicked",
        "moved",
        "press-and-hold",
        "press-and-hold-interval",
        "accepted-buttons",
        "multi-touch",
    ] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
    assert!(!entries.iter().any(|item| item["label"] == "pressed"));
}

#[test]
fn touch_area_completes_pointer_event_fields() {
    let source = "component App inherits Window { TouchArea { pointer-event(event) => { event.";
    let entries = complete(source, 0, source.len(), None);
    for name in [
        "kind",
        "button",
        "x",
        "y",
        "inside",
        "is-touch",
        "touch-finger-id",
        "modifiers",
    ] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
    let source = format!("{source}modifiers.");
    let entries = complete(&source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "shift"));
}

#[test]
fn hover_handler_completes_read_only_state_and_blocking() {
    let source =
        "component App inherits Window { area := HoverHandler {} out property <bool> inside: area.";
    let entries = complete(source, 0, source.len(), None);
    for name in ["hovered", "hover-x", "hover-y"] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
    let source = "component App inherits Window { area := HoverHandler { ";
    let entries = complete(source, 0, source.len(), None);
    assert!(entries.iter().any(|item| item["label"] == "blocking"));
    assert!(entries.iter().any(|item| item["label"] == "cursor-shape"));
    assert!(!entries.iter().any(|item| item["label"] == "hovered"));
}

#[test]
fn cursor_shape_completes_typed_values() {
    let source = "component App inherits Window { HoverHandler { cursor-shape: CursorShape.";
    let entries = complete(source, 0, source.len(), None);
    for name in ["auto", "crosshair", "zoom-in"] {
        assert!(entries.iter().any(|item| item["label"] == name), "{name}");
    }
}

#[test]
fn navigation_shortcuts_complete_inside_their_string_bindings() {
    let source = "component App inherits Window { Shortcut { sequences: [\"Primary+[\", \"MouseB";
    let entries = complete(source, 0, source.len(), None);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["label"], "MouseBack");
    assert_eq!(entries[0]["textEdit"]["newText"], "MouseBack");

    let source = "component App inherits Window { Shortcut { sequence <- \"Primary+\"; } }";
    let offset = source.find("Primary+").unwrap() + "Primary+".len();
    let labels: Vec<_> = complete(source, 0, offset, None)
        .into_iter()
        .map(|item| item["label"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(labels, ["Primary+[", "Primary+]"]);
    let source = "component App inherits Window { Label { text: \"MouseB";
    assert!(complete(source, 0, source.len(), None).is_empty());
}

#[test]
fn modified_tab_shortcuts_complete_within_the_binding() {
    let source = "component App inherits Window { Shortcut { sequence: \"Ctrl+T";
    let entries = complete(source, 0, source.len(), None);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["textEdit"]["newText"], "Ctrl+Tab");

    let source = "component App inherits Window { Shortcut { sequence <- \"Ctrl+Shift+T\"; } }";
    let cursor = source.find("Ctrl+Shift+T").unwrap() + "Ctrl+Shift+T".len();
    let entries = complete(source, 0, cursor, None);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["textEdit"]["newText"], "Ctrl+Shift+Tab");
}

#[test]
fn state_targets_offer_visual_properties_and_filter_transition_types() {
    let source =
        "component App inherits Window { tile := Rectangle {} states [ expanded when true: { ";
    let labels = |suffix| {
        let text = format!("{source}{suffix}");
        complete(&text, 0, text.len(), None)
            .into_iter()
            .map(|item| item["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let properties = labels("tile.");
    assert!(properties.iter().any(|label| label == "width"));
    assert!(properties.iter().any(|label| label == "visible"));
    let transitions = labels("in { animate tile.");
    assert!(transitions.iter().any(|label| label == "width"));
    assert!(!transitions.iter().any(|label| label == "visible"));
}

#[test]
fn instance_states_complete_public_inputs_and_layout_without_read_only_members() {
    let source = "component Badge inherits Rectangle { in property <string> caption; out property <string> current; property <int> secret; } component App inherits Window { badge := Badge {} states [ attention when true: { ";
    let labels = |suffix| {
        let text = format!("{source}{suffix}");
        complete(&text, 0, text.len(), None)
            .into_iter()
            .map(|item| item["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let properties = labels("badge.");
    for name in ["caption", "width"] {
        assert!(properties.iter().any(|label| label == name));
    }
    for name in ["secret", "current", "layout-width"] {
        assert!(!properties.iter().any(|label| label == name));
    }
    assert!(
        !labels("in { animate badge.")
            .iter()
            .any(|label| label == "caption")
    );
}
