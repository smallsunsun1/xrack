use super::*;

#[test]
fn navigation_items_complete_actual_selection_state() {
    for (source, property) in [
        (
            "component App inherits Window { TabBar { for label in labels: TabButton { text: self.che|",
            "checked",
        ),
        (
            "component App inherits Window { TabWidget { page := Tab {} } Label { text: page.ac|",
            "active",
        ),
        (
            "component App inherits Window { SwipeView { page := SwipePage {} } Label { text: page.ac|",
            "active",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{source}: {items:?}"
        );
    }
}

#[test]
fn stack_route_path_completes_as_a_read_only_string_list() {
    let source = concat!(
        "component Demo inherits Window { nav := StackView { home := StackPage {} } ",
        "out property <[string]> saved <- nav.route-path; }"
    );
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let items = complete_at(&source.replace("nav.route-path;", "nav.route-p|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "route-path" && item["detail"] == "read-only [string]"),
        "{items:?}"
    );
    let hover = request_at(
        "textDocument/hover",
        URI,
        &source.replace("nav.route-path", "nav.route-|path"),
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("route-path: [string]")),
        "{hover}"
    );
    let members = complete_at("component Demo inherits Window { nav := StackView { route-| } }");
    assert!(members.iter().all(|item| item["label"] != "route-path"));
    let write = source.replace("home :=", "route-path: [\"home\"]; home :=");
    assert!(!analysis::analyze(URI, &write, None).diagnostics.is_empty());
}

#[test]
fn stack_page_completions_offer_lifecycle_and_read_only_state() {
    let state = complete_at(concat!(
        "component Demo inherits Window { nav := StackView { home := StackPage {} } ",
        "Text { text: home.| } }",
    ));
    for property in ["active", "stack-index"] {
        assert!(
            state.iter().any(|item| item["label"] == property),
            "{state:?}"
        );
    }
    let members = complete_at(
        "component Demo inherits Window { nav := StackView { home := StackPage { | } } }",
    );
    for event in ["leave-requested", "activated", "deactivated", "removed"] {
        assert!(members.iter().any(|item| item["label"] == event));
    }
    for property in ["active", "stack-index"] {
        assert!(!members.iter().any(|item| item["label"] == property));
    }
}

#[test]
fn repeated_tabs_offer_model_fields_and_a_read_only_count() {
    let source = r#"
        struct Document { id: string, label: string }
        component App inherits Window {
            in property <[Document]> docs;
            tabs := TabWidget {
                current-value <- "one";
                for doc in root.docs : Tab { value <- doc.id; title <- doc.label; }
            }
            PageIndicator { count <- tabs.count; }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let entries = complete_at(&source.replace("doc.label", "doc.|"));
    assert!(entries.iter().any(|item| item["label"] == "label"));
    let count = complete_at(&source.replace("tabs.count", "tabs.cou|"));
    assert!(count.iter().any(|item| {
        item["label"] == "count"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("read-only int"))
    }));
    let bindings = complete_at("component App inherits Window { TabWidget { co| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "count"));
}

#[test]
fn swipe_page_inherits_typed_record_completion_from_its_model() {
    let source = r#"
        struct Document { id: string, title: string }
        component App inherits Window {
            in property <[Document]> documents;
            SwipeView {
                current-value <- "initial";
                for document in root.documents : SwipePage {
                    value <- document.id;
                    Label { text <- document.title; }
                }
            }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let entries = complete_at(&source.replace("document.title", "document.|"));
    assert!(entries.iter().any(|item| item["label"] == "id"));
    assert!(entries.iter().any(|item| item["label"] == "title"));
}

#[test]
fn stack_layout_completes_index_and_read_only_selection_properties() {
    let bindings = complete_at("component App inherits Window { StackLayout { current-i| } }");
    assert!(
        bindings
            .iter()
            .any(|item| item["label"] == "current-index" && item["detail"] == "int")
    );
    let fields = complete_at(
        "component App inherits Window { layers := StackLayout {} Label { text: layers.active-i|; } }",
    );
    assert!(fields.iter().any(|item| item["label"] == "active-index"));
    let bindings = complete_at("component App inherits Window { StackLayout { active-i| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "active-index"));
    let fields = complete_at(
        "component App inherits Window { StackLayout { page := StackItem {} Rectangle { visible: page.ac|; } } }",
    );
    assert!(fields.iter().any(|item| item["label"] == "active"));
}

#[test]
fn swipe_view_completes_an_integer_transition_duration() {
    for (control, available) in [
        ("SwipeView", true),
        ("StackView", true),
        ("TabWidget", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {control} {{ transition-d| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "transition-duration" && item["detail"] == "int"),
            available,
            "{control}"
        );
    }
}

#[test]
fn tab_close_properties_and_handler_complete_in_both_tab_containers() {
    for (group, tab) in [("TabBar", "TabButton"), ("TabWidget", "Tab")] {
        let binding = complete_at(&format!(
            "component App inherits Window {{ tabs := {group} {{ tabs-clos| }} }}"
        ));
        assert!(
            binding
                .iter()
                .any(|item| item["label"] == "tabs-closable" && item["detail"] == "bool")
        );
        let binding = complete_at(&format!(
            "component App inherits Window {{ {group} {{ {tab} {{ clos| }} }} }}"
        ));
        assert!(
            binding
                .iter()
                .any(|item| item["label"] == "closable" && item["detail"] == "bool")
        );
        let event = complete_at(&format!(
            "component App inherits Window {{ tabs := {group} {{ tab-close-r| }} }}"
        ));
        assert!(
            event
                .iter()
                .any(|item| item["label"] == "tab-close-requested")
        );
    }
}

#[test]
fn tab_reordering_completion_and_diagnostics_use_compiler_types() {
    let widget_property = complete_at("component App inherits Window { TabWidget { reorder| } }");
    assert!(
        widget_property
            .iter()
            .any(|item| item["label"] == "reorderable" && item["detail"] == "bool")
    );
    let property = complete_at("component App inherits Window { TabBar { reorder| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "reorderable" && item["detail"] == "bool")
    );
    let event = complete_at("component App inherits Window { TabBar { tab-mov| } }");
    assert!(event.iter().any(|item| item["label"] == "tab-moved"));
    let valid = r#"component App inherits Window {
        in-out property <[string]> entries: ["a", "b"];
        out property <int> last-move: 0;
        tabs := TabBar {
            reorderable <- true;
            for label in root.entries: TabButton { text <- label; }
            tab-moved(from, to) => { root.last-move = from * 10 + to; }
        }
    }"#;
    assert!(
        analysis::analyze(URI, valid, None)
            .diagnostics
            .get(URI)
            .is_none_or(Vec::is_empty)
    );
    let literal = valid.replace("root.entries:", r#"["a", "b"]:"#);
    assert!(
        analysis::analyze(URI, &literal, None).diagnostics[URI]
            .iter()
            .any(|item| {
                item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("writable list property"))
            })
    );
}

#[test]
fn navigation_value_completion_shows_the_derived_index() {
    for group in ["TabBar", "TabWidget", "SwipeView"] {
        let values = complete_at(&format!(
            "component App inherits Window {{ {group} {{ current-v| }} }}"
        ));
        assert!(
            values
                .iter()
                .any(|item| item["label"] == "current-value" && item["detail"] == "string"),
            "{group}"
        );
        let bindings = complete_at(&format!(
            "component App inherits Window {{ {group} {{ current-value: \"a\"; current-i| }} }}"
        ));
        assert!(
            !bindings.iter().any(|item| item["label"] == "current-index"),
            "{group}"
        );
        let read = complete_at(&format!(
            "component App inherits Window {{ nav := {group} {{ current-value: \"a\"; }} Text {{ text: nav.current-i| }} }}"
        ));
        assert!(
            read.iter().any(|item| item["label"] == "current-index"
                && item["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("read-only"))),
            "{group}"
        );
    }
}

#[test]
fn keyed_navigation_completes_and_shows_scroll_signature() {
    let members = complete_at(
        "component App inherits Window { rows := GridView {} Button { clicked => { rows.| } } }",
    );
    for name in ["selected-view-index", "select-key", "position-view-at-key"] {
        assert!(
            members.iter().any(|item| item["label"] == name),
            "{name}: {members:?}"
        );
    }
    let source = "component App inherits Window { rows := GridView {} Button { clicked => { rows.position-view-at-key(";
    let info = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        info["signatures"][0]["label"],
        "position-view-at-key(key: int, alignment: ScrollAlignment)"
    );
}
