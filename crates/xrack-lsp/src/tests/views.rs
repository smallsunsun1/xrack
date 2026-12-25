use super::*;

#[test]
fn tree_completions_expose_queries_and_effectful_expansion_commands() {
    let properties = complete_at("component Demo inherits Window { TreeView { | } }");
    assert!(properties.iter().any(|item| item["label"] == "root-key"));
    let items = complete_at(
        "component Demo inherits Window { tree := TreeView {} Button { clicked => { tree.| } } }",
    );
    for method in [
        "expand",
        "collapse",
        "toggle-expanded",
        "expand-recursively",
        "collapse-recursively",
        "expand-to",
        "is-expanded",
        "depth",
        "row-for-key",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == method),
            "missing {method}"
        );
    }
}

#[test]
fn ordinary_list_repeater_completes_instance_table_roles() {
    let source = r#"
        component App inherits Window {
            property <instancetable3d> table;
            ListView {
                for row[index] in root.table: Text { text <- row.| }
            }
        }
    "#;
    let items = complete_at(source);
    for field in [
        "origin",
        "orientation",
        "scale",
        "color",
        "data-x",
        "instance-index",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == field),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn virtual_item_delegate_completes_its_action_binding() {
    let items = complete_at(
        "component App inherits Window { run := Action {} ListView { for label in [\"A\"]: ItemDelegate { | } } }",
    );
    assert!(items.iter().any(|item| item["label"] == "action"));
}

#[test]
fn standard_table_completes_model_columns_and_the_field_lookup() {
    let items =
        complete_at("component Report inherits Window { StandardTableView { columns-m| } }");
    assert!(items.iter().any(|item| item["label"] == "columns-model"));
    let items = complete_at(
        "component Report inherits Window { report := StandardTableView {} out property <int> column <- report.column-index-f|; }",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "column-index-for-field")
    );
}

#[test]
fn table_completions_include_read_only_selection_state_and_commands() {
    let items = complete_at(
        "component Demo inherits Window { table := TableView {} Button { clicked => { table.| } } }",
    );
    for name in [
        "current-column",
        "selection-count",
        "has-selection",
        "select-cell",
        "set-current-cell",
        "select-range",
        "select-all",
        "clear-selection",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "missing {name}"
        );
    }
    let bindings = complete_at("component Demo inherits Window { TableView { | } }");
    assert!(
        !bindings
            .iter()
            .any(|item| item["label"] == "current-column")
    );
}

#[test]
fn list_selection_api_completes_and_has_typed_signatures() {
    let items = complete_at(
        "component App inherits Window { list := GridView {} out property <int> count: list.selection-|",
    );
    assert!(items.iter().any(|item| item["label"] == "selection-count"));
    let items = complete_at(
        "component App inherits Window { list := GridView {} button := Button { clicked => { list.toggle-| } } }",
    );
    assert!(items.iter().any(|item| item["label"] == "toggle-row"));
    let line = "component App inherits Window { list := GridView {} out property <bool> found: list.is-row-selected(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "is-row-selected(row: int) -> bool"
    );
}

#[test]
fn tree_selection_api_completes_key_queries_and_commands() {
    let items = complete_at(
        "component App inherits Window { tree := TreeView {} out property <bool> can-clear: tree.|",
    );
    for expected in [
        "selection-count",
        "has-selection",
        "selected-keys",
        "is-key-selected",
        "is-row-selected",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "select-key"));

    let items = complete_at(
        "component App inherits Window { tree := TreeView {} Button { clicked => { tree.| } } }",
    );
    for expected in [
        "select-key",
        "select-keys",
        "select-row",
        "toggle-row",
        "select-all",
        "clear-selection",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "select-column"));

    let line = "component App inherits Window { tree := TreeView {} out property <bool> found: tree.is-key-selected(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "is-key-selected(key: int) -> bool"
    );
    let line = "component App inherits Window { tree := TreeView {} Button { clicked => { tree.select-keys(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "select-keys(keys: [int])"
    );
}

#[test]
fn keyed_list_selection_batch_completes_for_all_list_kinds() {
    for kind in ["ListView", "GridView", "StandardListView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ view := {kind} {{ row-key-field: \"id\"; }} out property <[int]> saved: view.selected-|"
        ));
        assert!(
            items.iter().any(|item| item["label"] == "selected-keys"),
            "{kind}"
        );
        let line = format!(
            "component App inherits Window {{ view := {kind} {{ row-key-field: \"id\"; }} Button {{ clicked => {{ view.select-keys("
        );
        let signature = completion::signature_help(&line, (0, line.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"], "select-keys(keys: [int])",
            "{kind}"
        );
    }
}

#[test]
fn keyed_tables_offer_stable_selection_and_navigation() {
    for kind in ["TableView", "StandardTableView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ table := {kind} {{ row-key-field: \"id\"; }} out property <int> row: table.|"
        ));
        for property in ["selected-keys", "view-index-for-key", "current-column"] {
            assert!(
                items.iter().any(|item| item["label"] == property),
                "{kind} {property}"
            );
        }
        assert!(!items.iter().any(|item| item["label"] == "select-key"));
        let line = format!(
            "component App inherits Window {{ table := {kind} {{ row-key-field: \"id\"; }} Button {{ clicked => {{ table.position-view-at-key("
        );
        let signature = completion::signature_help(&line, (0, line.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            "position-view-at-key(key: int, alignment: ScrollAlignment)"
        );
    }
}

#[test]
fn virtual_lists_offer_multi_select_and_the_selection_event() {
    for kind in ["ListView", "GridView", "StandardListView"] {
        let items = complete_at(&format!("component App inherits Window {{ {kind} {{ |"));
        for name in ["multi-select", "selection-changed"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind} {name}"
            );
        }
    }
}

#[test]
fn typeahead_properties_complete_on_lists_and_grids() {
    for kind in ["ListView", "StandardListView", "GridView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ typeahead-|"
        ));
        for property in ["typeahead-field", "typeahead-enabled"] {
            assert!(
                items.iter().any(|item| item["label"] == property),
                "{kind} {property}"
            );
        }
    }
    let items = complete_at("component App inherits Window { TreeView { typeahead-|");
    assert!(!items.iter().any(|item| item["label"] == "typeahead-field"));
}

#[test]
fn list_section_properties_complete_for_both_list_views() {
    for kind in ["ListView", "StandardListView"] {
        let items = complete_at(&format!("component App inherits Window {{ {kind} {{ |"));
        for property in ["section-field", "section-height", "sticky-section-headers"] {
            assert!(
                items.iter().any(|item| item["label"] == property),
                "{kind} {property}"
            );
        }
    }
    let grid = complete_at("component App inherits Window { GridView { |");
    assert!(!grid.iter().any(|item| item["label"] == "section-field"));
}

#[test]
fn section_header_parameters_complete_inside_the_visual_template() {
    for kind in ["ListView", "StandardListView"] {
        let items = complete_at(&format!("component App inherits Window {{ {kind} {{ Sect|"));
        assert!(items.iter().any(|item| item["label"] == "SectionHeader"));
    }
    let inside = complete_at(
        "component App inherits Window { ListView { SectionHeader { Text { text: section-|",
    );
    for name in [
        "section-label",
        "section-first-index",
        "section-count",
        "section-pinned",
    ] {
        assert!(inside.iter().any(|item| item["label"] == name), "{name}");
    }
    let outside = complete_at("component App inherits Window { ListView { Text { text: section-|");
    assert!(!outside.iter().any(|item| item["label"] == "section-label"));
}

#[test]
fn model_edits_complete_only_as_statements_with_writable_model_signatures() {
    let statement =
        complete_at("component App inherits Window { Button { clicked => { Model.| } } }");
    for method in ["append", "insert", "set", "remove", "move", "clear"] {
        assert!(
            statement.iter().any(|item| item["label"] == method),
            "{method}"
        );
    }
    let binding = complete_at("component App inherits Window { property <int> rows: Model.|; }");
    assert!(binding.iter().any(|item| item["label"] == "count"));
    assert!(!binding.iter().any(|item| item["label"] == "append"));
    let call = "component App inherits Window { Button { clicked => { Model.insert(root.rows, 1, ";
    let hint = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Model.insert(model: writable [Row], index: int, value: Row)"
    );
    assert_eq!(hint["activeParameter"], 2);
}

#[test]
fn selection_gesture_completion_offers_typed_modes_and_read_only_state() {
    let options =
        complete_at("component App inherits Window { TableView { selection-gesture: |; } }");
    for mode in ["auto", "drag", "press-and-hold"] {
        assert!(options.iter().any(|item| item["label"] == mode), "{mode}");
    }
    let items = complete_at(
        "component App inherits Window { table := TableView {} Text { text: table.selection-dr|; } }",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "selection-dragging")
    );
}

#[test]
fn table_selection_handle_parts_complete_only_in_table_contexts() {
    for view in ["TableView", "StandardTableView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {view} {{ Selection| }} }}"
        ));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "SelectionStartHandle")
        );
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "SelectionEndHandle")
        );
    }
    let items = complete_at("component App inherits Window { Rectangle { Selection| } }");
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "SelectionStartHandle")
    );
}

#[test]
fn model_navigation_commands_offer_typed_signatures_and_moved_events() {
    for (kind, event) in [
        ("TabBar", "tab-moved"),
        ("TabWidget", "tab-moved"),
        ("SwipeView", "page-moved"),
    ] {
        let start = format!(
            "component App inherits Window {{ nav := {kind} {{}} tap := Button {{ clicked => {{ nav."
        );
        let call = complete_at(&format!("{start}move-i| }} }} }}"));
        assert!(call.iter().any(|item| item["label"] == "move-item"));
        let signature = format!("{start}move-item(0, ");
        let hint = completion::signature_help(&signature, (0, signature.len()), None);
        assert_eq!(
            hint["signatures"][0]["label"],
            "move-item(from: int, to: int)"
        );
        assert_eq!(hint["activeParameter"], 1);
        let members = complete_at(&format!(
            "component App inherits Window {{ nav := {kind} {{ {event}| }} }}"
        ));
        assert!(members.iter().any(|item| item["label"] == event));
    }
}

#[test]
fn path_view_completes_the_row_template_and_typed_progress() {
    let source = r#"
        struct Entry { title: string, number: int }
        component App inherits Window {
            in property <[Entry]> entries;
            PathView {
                path <- "M 0 0.5 L 1 0.5";
                model <- root.entries;
                text-role <- "title";
                item-width <- 90px;
                PathViewOption {
                    opacity <- option-progress;
                    Text { text <- option-data.title; }
                }
            }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let parts = complete_at("component App inherits Window { PathView { PathViewO| } }");
    assert!(parts.iter().any(|item| item["label"] == "PathViewOption"));
    let progress = complete_at(&source.replace("option-progress", "option-pro|"));
    assert!(
        progress
            .iter()
            .any(|item| item["label"] == "option-progress"
                && item["detail"].as_str().is_some_and(|s| s.contains("float")))
    );
    let typed = complete_at(&source.replace("option-data.title", "option-data.|"));
    assert!(typed.iter().any(|item| item["label"] == "number"));
}

#[test]
fn virtual_views_complete_source_and_projected_row_counts_as_read_only() {
    let items = complete_at(
        "component App inherits Window { rows := ListView { for item in 1 : Text {} } Label { text: rows.| } }",
    );
    for property in ["row-count", "source-row-count"] {
        let item = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(item["detail"], "read-only int");
    }
    let items = complete_at("component App inherits Window { ListView { | } }");
    assert!(!items.iter().any(|item| item["label"] == "row-count"));
}

#[test]
fn empty_state_is_suggested_inside_data_views() {
    for kind in [
        "ListView",
        "GridView",
        "StandardListView",
        "TableView",
        "StandardTableView",
        "TreeView",
    ] {
        let source = format!("component App inherits Window {{ {kind} {{ | }} }}");
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == "EmptyState"),
            "{kind}: {items:?}"
        );
    }
    let items = complete_at("component App inherits Window { Rectangle { | } }");
    assert!(!items.iter().any(|item| item["label"] == "EmptyState"));
}

#[test]
fn list_selection_key_bindings_are_available_on_the_three_list_controls() {
    for kind in ["ListView", "GridView", "StandardListView"] {
        let completion = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        for (name, ty) in [("row-key-field", "string"), ("current-key", "int")] {
            let item = completion
                .iter()
                .find(|item| item["label"] == name)
                .unwrap();
            assert_eq!(item["detail"], ty);
        }
    }
}

#[test]
fn freeze_properties_complete_in_both_table_bodies() {
    for kind in ["TableView", "StandardTableView"] {
        let items = complete_at(&format!(
            "component Demo inherits Window {{ {kind} {{ frozen-| }} }}"
        ));
        for name in ["frozen-columns", "frozen-rows"] {
            assert!(items.iter().any(|i| i["label"] == name), "{kind}.{name}");
        }
    }
    assert!(
        !complete_at("component Demo inherits Window { ScrollView { | } }")
            .iter()
            .any(|i| i["label"] == "frozen-rows")
    );
}
