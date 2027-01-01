use crate::*;

#[test]
fn row_component_delegates_share_typed_repeat_context_and_validate_clipboard_text() {
    let source = r#"component Demo inherits Window {
        in-out property <[string]> names: ["one"];
        out property <int> committed: -1;
        TableView {
            copyable <- true;
            TableColumn { title <- "Name"; }
            for row[index] in root.names : TableRow {
                Editor {
                    value <-> row;
                    clipboard-text <- row;
                    submitted => { root.committed = index; }
                }
            }
        }
    }
    component Editor inherits Rectangle {
        in-out property <string> value;
        callback submitted;
    }"#;
    let compiled = compile(source, "row-delegate.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.instance_link\""));
    assert!(compiled.mlir.contains("name = \"clipboard-text\""));
    assert!(compiled.rust.to_string().contains("ComponentRepeater"));
    assert!(
        analyze(&source.replace("clipboard-text <- row", "clipboard-text: index"))
            .unwrap_err()
            .contains("type mismatch")
    );
    assert!(
        analyze(&source.replace(
            "Editor {\n                    value",
            "named := Editor {\n                    value"
        ))
        .unwrap_err()
        .contains("anonymous instance")
    );
    let raw = lower(source, "row-delegate.xr");
    let invalid = raw.replace(
        "name = \"names\", visibility = \"in-out\"",
        "name = \"names\", visibility = \"in\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("cannot write read-only property")
    );
}

#[test]
fn table_copy_projections_are_typed_and_scoped_to_direct_cells() {
    let source = r#"component Demo inherits Window {
        outside := Text { text <- "Other"; }
        TableView {
            copyable <- true;
            TableColumn { title <- "Label"; }
            for row in 3 : TableRow {
                Rectangle { clipboard-text <- "Row " + row; Text { text <- "Shown"; } }
            }
        }
    }"#;
    let compiled = compile(source, "table-copy.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"clipboard-text\""));
    assert!(compiled.rust.to_string().contains("copy_table_text"));
    let invalid = source.replace("clipboard-text <- \"Row \" + row", "clipboard-text: row");
    assert!(
        compile(&invalid, "table-copy.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source.replace("text <- \"Other\"", "clipboard-text: \"Other\"");
    assert!(
        compile(&invalid, "table-copy.xr")
            .err()
            .unwrap()
            .contains("direct table cell")
    );
    let raw = lower(source, "table-copy.xr");
    let invalid = raw.replacen("name = \"text\"", "name = \"clipboard-text\"", 1);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("direct table cell")
    );
}

#[test]
fn table_paste_compiles_writable_row_links_and_checks_the_flag_type() {
    let source = r#"component Demo inherits Window {
        in-out property <[string]> names: ["One", "Two"];
        TableView {
            row-height <- 32px;
            pasteable <- true;
            TableColumn { title <- "Name"; }
            for name in root.names : TableRow {
                TableCell { text <-> name; }
            }
        }
    }"#;
    let compiled = compile(source, "table-paste.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"pasteable\""));
    assert!(compiled.mlir.contains("xr.row_link"));
    let rust = compiled.rust.to_string();
    assert!(rust.contains("TableEditHistory"));
    assert!(rust.contains("TableOperations"));
    assert!(rust.contains("prepare_table_paste"));
    assert!(rust.contains("replay_table_edit_at"));
    let edit_only = source.replace("pasteable <- true", "undoable: true");
    let rust = compile(&edit_only, "table-history.xr")
        .unwrap()
        .rust
        .to_string();
    assert!(rust.contains("TableEditHistory"));
    assert!(rust.contains("commit_cell"));
    assert!(!rust.contains("paste_in_order"));
    assert!(
        compile(
            &edit_only.replace("undoable: true", "undoable: 1"),
            "table-history.xr"
        )
        .err()
        .unwrap()
        .contains("type mismatch")
    );
    let invalid = source.replace("pasteable <- true", "pasteable: 1");
    assert!(
        compile(&invalid, "table-paste.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "table-paste.xr");
    let invalid = raw.replacen("name = \"row-height\"", "name = \"pasteable\"", 1);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("pasteable requires a boolean on a table view")
    );
    let invalid = raw.replacen("name = \"row-height\"", "name = \"undoable\"", 1);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("undoable requires a boolean on a table view")
    );
}
