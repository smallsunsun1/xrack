use crate::*;

#[test]
fn move_row_lowers_to_a_verified_table_command() {
    let source = r#"
        component App inherits Window {
            property <int> destination: -1;
            callback move-one();
            move-one() => { table.move-row(0, 1); }
            table := TableView {
                row-header-width <- 48px;
                movable-rows <- true;
                row-moved(model-row, from, to) => { root.destination = to; }
                TableColumn { title <- "Name"; }
                for item in ["A", "B"] : TableRow { TableCell { text <- item; } }
            }
        }
    "#;
    let output = compile(source, "move-row.xr").unwrap();
    assert!(output.mlir.contains("xr.move_row"));
    assert!(output.rust.to_string().contains("TableRowOrder"));
    let invalid = source.replace("table.move-row(0, 1)", "table.move-row(0, 1px)");
    assert!(compile(&invalid, "move-row.xr").is_err());
    let invalid = source.replace("row-moved(model-row, from, to)", "row-moved(from, to)");
    assert!(compile(&invalid, "move-row.xr").is_err());
}

#[test]
fn reorderable_tabs_require_a_writable_list_and_typed_move_event() {
    let source = r#"
        export component App inherits Window {
            in-out property <[string]> entries: ["a", "b"];
            out property <int> last-move: 0;
            tabs := TabBar {
                reorderable <- true;
                for entry in root.entries : TabButton { text <- entry; }
                tab-moved(from, to) => { root.last-move = from * 10 + to; }
            }
        }
    "#;
    let compiled = compile(source, "reorderable_tabs.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("ControlAction :: MoveTab")
    );
    for (old, new, message) in [
        ("in-out property", "in property", "read-only"),
        (
            "root.entries :",
            r#"["a", "b"] :"#,
            "writable list property",
        ),
        ("reorderable <- true;", "reorderable: 4;", "bool"),
        (
            "tab-moved(from, to)",
            "tab-moved(from)",
            "two int parameters",
        ),
    ] {
        let error = compile(&source.replace(old, new), "reorderable_tabs.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }

    let raw = lower(source, "reorderable_tabs.xr");
    let readonly = raw.replace(r#"visibility = "in-out""#, r#"visibility = "in""#);
    assert_ne!(readonly, raw);
    assert!(mlir::process(&readonly).unwrap_err().contains("read-only"));
}

#[test]
fn keyed_tables_validate_role_and_projection_lookups() {
    for (kind, rows) in [
        (
            "TableView",
            "TableColumn {} for entry in root.items : TableRow { TableCell { text: entry.label; } }",
        ),
        (
            "StandardTableView",
            "model: root.items; TableColumn { field: \"label\"; }",
        ),
    ] {
        let source = format!(
            r#"
            struct KeyedTableItem {{ id: int, label: string }}
            export component App inherits Window {{
                in property <[KeyedTableItem]> items;
                out property <[int]> keys: grid.selected-keys;
                out property <int> index: grid.view-index-for-key(123);
                callback go();
                go => {{
                    grid.select-key(123);
                    grid.select-keys([123, 42]);
                    grid.position-view-at-key(42, ScrollAlignment.end);
                }}
                grid := {kind} {{ row-key-field: "id"; {rows} }}
            }}
        "#
        );
        let compiled = compile(&source, "keyed-table.xr").unwrap();
        assert!(compiled.mlir.contains("\"xr.list_selection_keys\""));
        assert!(compiled.mlir.contains("value = \"view-index-for-key\""));
        assert!(compiled.mlir.contains("method = \"position-view-at-key\""));
        assert!(
            compile(
                &source.replace("row-key-field: \"id\";", ""),
                "keyed-table.xr"
            )
            .is_err()
        );
        assert!(
            compile(
                &source.replace("row-key-field: \"id\"", "row-key-field: \"label\""),
                "keyed-table.xr"
            )
            .is_err()
        );
        let raw = compiled
            .mlir
            .replace("\"xr.list_selection_keys\"", "\"xr.tree_selection_keys\"");
        assert_ne!(raw, compiled.mlir);
        assert!(mlir::Module::parse(&raw).is_err());
    }
}

#[test]
fn table_sort_state_and_commands_are_typed_and_require_a_table_owner() {
    let source = r#"
        component App inherits Window {
            in property <[string]> records;
            out property <int> column <- table.current-sort-column;
            out property <bool> descending <- table.current-sort-descending;
            callback sort();
            sort => { table.sort-by(0, true); table.clear-sort(); }
            table := TableView {
                TableColumn { title <- "Name"; }
                for row in root.records : TableRow { Text { text <- row; } }
            }
        }
    "#;
    let output = compile(source, "table-sort-state.xr").unwrap();
    assert!(output.mlir.contains("xr.table_sort_read"));
    assert!(output.mlir.contains("xr.table_sort_command"));
    for (from, to, expected) in [
        (
            "table.sort-by(0, true)",
            "table.sort-by(0, 1)",
            "type mismatch",
        ),
        (
            "callback sort();",
            "pure callback sort();",
            "not allowed in a pure callback",
        ),
        (
            "TableColumn {",
            "current-sort-column: 0; TableColumn {",
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(from, to), "table-sort-state.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "table-sort-state.xr");
    let invalid = raw.replace("owner = \"table\"", "owner = \"root\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a statically addressed table")
    );
}

#[test]
fn auto_sort_requires_a_boolean_on_a_standard_table() {
    let source = r#"
        struct Entry { units: float }
        component App inherits Window {
            in property <[Entry]> records;
            StandardTableView {
                model <- root.records;
                auto-sort <- true;
                TableColumn { field <- "units"; title <- "Units"; }
            }
        }
    "#;
    let output = compile(source, "view-sort.xr").unwrap();
    let rust = output.rust.to_string();
    assert!(rust.contains("sorted_rows"));
    assert!(rust.contains("TableField :: compare_cells (& left . units , & right . units)"));
    let bad = source.replace("auto-sort <- true", "auto-sort: 1");
    assert!(
        compile(&bad, "view-sort.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "view-sort.xr");
    let invalid = raw.replace("name = \"model\"", "name = \"auto-sort\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("auto-sort requires a bool")
    );
}

#[test]
fn standard_table_filters_check_nested_string_fields_in_source_and_mlir() {
    let source = r#"
        struct Details { label: string, units: int }
        struct FilteredRecord { detail: Details }
        component Demo inherits Window {
            in property <[FilteredRecord]> records;
            in property <string> query;
            StandardTableView {
                model <- root.records;
                filter-field <- "detail.label";
                filter-text <- root.query;
                TableColumn { field <- "detail.units"; }
            }
        }
    "#;
    let compiled = compile(source, "table-filter.xr").unwrap();
    assert!(compiled.rust.to_string().contains("projected_rows"));
    for (from, to, expected) in [
        (
            "filter-field <- \"detail.label\";",
            "",
            "filter-text requires filter-field",
        ),
        (
            "filter-field <- \"detail.label\"",
            "filter-field: \"detail.units\"",
            "requires a string field",
        ),
        (
            "filter-field <- \"detail.label\"",
            "filter-field: root.query",
            "constant string field name",
        ),
    ] {
        let error = compile(&source.replace(from, to), "table-filter.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "table-filter.xr");
    let invalid = raw.replace("detail.label", "detail.units");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("filter-field requires a string field")
    );
}
