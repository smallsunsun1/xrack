use crate::*;

#[test]
fn custom_clipboard_parsers_require_a_pure_typed_projection_to_a_row_link() {
    let source = r#"
        struct Parsed { accepted: bool, value: string }
        component Demo inherits Window {
            in-out property <[string]> names: ["one"];
            pure callback decode(string) -> Parsed;
            decode(raw) => { Parsed { accepted: raw != "", value: raw } }
            TableView {
                pasteable <- true;
                TableColumn { title <- "Name"; }
                for row[index] in root.names : TableRow {
                    HorizontalLayout {
                        Editor {
                            value <-> row;
                            clipboard-target <- "value";
                            clipboard-paste(raw) => { root.decode(raw) }
                        }
                    }
                }
            }
        }
        component Editor inherits Rectangle { in-out property <string> value; }
    "#;
    let compiled = compile(source, "custom-clipboard.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.clipboard_paste\""));
    assert!(compiled.mlir.contains("target = \"value\""));
    for (from, to, expected) in [
        (
            "value <-> row",
            "value: row",
            "must name an in-out property linked",
        ),
        (
            "clipboard-paste(raw)",
            "clipboard-paste(index)",
            "must differ from the row",
        ),
        ("root.decode(raw)", "raw", "must return a record"),
        ("pure callback decode", "callback decode", "impure callback"),
        (
            "clipboard-target <- \"value\";",
            "",
            "requires clipboard-target",
        ),
    ] {
        let error = analyze(&source.replace(from, to)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "custom-clipboard.xr");
    let invalid = raw.replace(
        "target = \"value\", text_parameter",
        "target = \"missing\", text_parameter",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a component input linked to a table model row")
    );
}

#[test]
fn table_edit_links_a_writable_model_to_the_repeat_item() {
    let source = r#"component App inherits Window {
        in-out property <[string]> rows: ["one"];
        TableView {
            TableColumn { title <- "A"; }
            for entry[index] in root.rows : TableRow { TableCell { text <-> entry; } }
        }
    }"#;
    let mlir = lower(source, "table-edit.xr");
    assert!(mlir.contains("\"xr.row_link\""));
    assert!(mlir::process(&mlir).is_ok());
    let wrong_item = mlir.replace("item = \"entry\"", "item = \"other\"");
    assert!(
        mlir::process(&wrong_item)
            .unwrap_err()
            .contains("requires the repeated string item")
    );
    let read_only = mlir.replace("visibility = \"in-out\"", "visibility = \"in\"");
    assert!(mlir::process(&read_only).is_err());
}

#[test]
fn table_editors_verify_typed_record_links() {
    let source = r#"
        struct RowData { units: int, available: bool, load: float }
        export component App inherits Window {
            in-out property <[RowData]> items;
            TableView {
                TableColumn { title <- "数量"; }
                TableColumn { title <- "可用"; }
                TableColumn { title <- "负载"; }
                for row in root.items : TableRow {
                    SpinBox { value <-> row.units; }
                    CheckBox { checked <-> row.available; }
                    Slider { value <-> row.load; }
                }
            }
        }
    "#;
    let ir = lower(source, "editors.xr");
    assert!(mlir::process(&ir).is_ok());
    assert_eq!(ir.matches("\"xr.row_link\"").count(), 3);
    assert!(compile(&source.replace("CheckBox", "Switch"), "editors.xr").is_ok());
    assert!(compile(&source.replace("Slider", "Dial"), "editors.xr").is_ok());
    let malformed = ir.replace("name = \"value\"", "name = \"checked\"");
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("matching field of a table model")
    );
    let wrong_type = source.replace("value <-> row.units", "value <-> row.available");
    assert!(
        compile(&wrong_type, "editors.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let int_slider = source.replace("value <-> row.load", "value <-> row.units");
    assert!(
        compile(&int_slider, "editors.xr")
            .err()
            .unwrap()
            .contains("table editor expects float, found int")
    );
    let read_only = source.replace("in-out property", "in property");
    assert!(
        compile(&read_only, "editors.xr")
            .err()
            .unwrap()
            .contains("writable record list")
    );
    let unlinked = source.replace("value <-> row.units", "value: row.units");
    assert!(
        compile(&unlinked, "editors.xr")
            .err()
            .unwrap()
            .contains("require an anonymous editor")
    );
}

#[test]
fn packed_rust_keeps_assets_stable_across_ui_edits_and_inline_output_self_contained() {
    const SVG: &[u8] = include_bytes!("../../../examples/media/assets/nine-slice.svg");
    let dir = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-rust-pack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("nine-slice.svg"), SVG).unwrap();
    let entry = dir.join("view.xr");
    let path = entry.to_str().unwrap();
    let source = r#"export component Packed inherits Window {
        title: "Before";
        Image { source: @image-url("nine-slice.svg"); }
    }"#;
    let packed = |input: &str| {
        xrack_compiler::generate_document_with_asset_pack(
            &parse(input).unwrap(),
            path,
            None,
            "view.rs.bin",
        )
        .unwrap()
    };
    let (a, first) = packed(source);
    let (b, second) = packed(&source.replace("Before", "After"));
    assert_eq!(first, SVG);
    assert_eq!(first, second);
    assert_ne!(a.to_string(), b.to_string());
    assert_eq!(a.to_string().matches("include_bytes !").count(), 1);
    assert!(a.to_string().contains("view.rs.bin"));
    let inline = xrack_compiler::generate_document(&parse(source).unwrap(), path, None).unwrap();
    assert!(!inline.to_string().contains("include_bytes"));
    let (empty, data) = packed("export component Blank inherits Window {}");
    assert!(data.is_empty());
    assert!(!empty.to_string().contains("include_bytes"));
    let missing = parse(&source.replace("nine-slice.svg", "absent.svg")).unwrap();
    assert!(
        xrack_compiler::generate_document_with_asset_pack(&missing, path, None, "missing.rs.bin")
            .is_err()
    );
}

#[test]
fn table_edit_requests_check_types_purity_and_receiver() {
    let source = r#"
        component App inherits Window {
            in-out property <[string]> records;
            callback edit();
            edit => { table.edit-cell(0, 0); table.cancel-edit(); }
            field := LineEdit {}
            table := TableView {
                edit-on-typing <- true;
                edit-on-tab <- true;
                TableColumn { title <- "Name"; }
                for row in root.records : TableRow { TableCell { text <-> row; } }
            }
        }
    "#;
    let output = compile(source, "table-edit.xr").unwrap();
    assert!(output.mlir.contains("xr.text_command"));
    assert!(
        output
            .rust
            .to_string()
            .contains("xrack_runtime :: next_table_edit_cell")
    );
    assert!(
        output
            .rust
            .to_string()
            .contains("FocusCommandMethod :: EditTableCell")
    );
    for (from, to, expected) in [
        ("edit-cell(0, 0)", "edit-cell(0, true)", "type mismatch"),
        ("edit-cell(0, 0)", "edit-cell(0)", "expects 2 arguments"),
        (
            "callback edit();",
            "pure callback edit();",
            "not allowed in a pure callback",
        ),
        (
            "edit-on-typing <- true",
            "edit-on-typing: 1",
            "type mismatch",
        ),
        ("edit-on-tab <- true", "edit-on-tab: 1", "type mismatch"),
    ] {
        let error = compile(&source.replace(from, to), "table-edit.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "table-edit.xr");
    let invalid = raw.replace("owner = \"table\"", "owner = \"field\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("statically addressed table view")
    );
}

#[test]
fn standard_table_editable_columns_require_a_writable_record_model() {
    let source = r#"
        struct Stock { quantity: int, due: Date, price: float }
        struct Entry { stock: Stock }
        component App inherits Window {
            in-out property <[Entry]> records;
            in property <bool> allow-edit: true;
            table := StandardTableView {
                model <- root.records;
                edit-on-typing <- true;
                pasteable <- true;
                TableColumn { field <- "stock.quantity"; editable <- root.allow-edit; }
                TableColumn { field <- "stock.due"; editable <- true; }
                TableColumn { field <- "stock.price"; editable <- true; }
            }
            callback edit();
            edit => { table.edit-cell(0, 0); }
        }
    "#;
    let rust = compile(source, "editable-projection.xr")
        .unwrap()
        .rust
        .to_string();
    for field_type in [
        ":: core :: primitive :: i64",
        ":: xrack_runtime :: Date",
        ":: core :: primitive :: f64",
    ] {
        assert!(rust.contains(&format!(
            "{field_type} as :: xrack_runtime :: TableField > :: EDITOR"
        )));
    }
    assert!(rust.contains("TableEditHistory"));
    assert!(rust.contains("paste_in_order"));
    for (from, to, expected) in [
        (
            "in-out property <[Entry]>",
            "in property <[Entry]>",
            "read-only",
        ),
        (
            "model <- root.records",
            "model: [Entry { stock: Stock { quantity: 1, due: Date { year: 2026, month: 11, day: 11 }, price: 1.0 } }]",
            "writable model property",
        ),
        (
            "editable <- root.allow-edit",
            "editable: 12",
            "type mismatch",
        ),
        ("pasteable <- true", "pasteable: 12", "type mismatch"),
    ] {
        let error = compile(&source.replace(from, to), "editable-projection.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "editable-projection.xr");
    let read_only = raw.replace("visibility = \"in-out\"", "visibility = \"in\"");
    assert!(
        mlir::process(&read_only)
            .unwrap_err()
            .contains("read-only property")
    );
}

#[test]
fn formatted_editing_requires_one_typed_writable_document_in_source_and_mlir() {
    let source = r##"export component Editor inherits Window {
        in-out property <styled-text> note: @markdown("**text**");
        body := TextEdit {
            styled-content <-> root.note;
            paste-with-formatting: true;
        }
        plain := TextArea {}
        public function apply() {
            body.toggle-bold(); body.toggle-italic(); body.toggle-strikethrough();
            body.toggle-underline(); body.toggle-monospace(); body.clear-formatting();
            body.set-text-color(#ffaa33); body.reset-text-color();
            body.set-text-background(#abc123); body.reset-text-background();
            body.insert-formatted-text(@markdown("**B**"));
        }
    }"##;
    for kind in ["TextArea", "TextEdit"] {
        let code = source.replace("TextEdit", kind);
        if let Err(error) = compile(&code, "formatted.xr") {
            panic!("{error}")
        }
        let raw = lower(&code, "formatted.xr");
        for (from, to) in [
            (r#"method = "toggle-bold""#, r#"method = "set-text-color""#),
            (
                r#"method = "set-text-color""#,
                r#"method = "insert-formatted-text""#,
            ),
            (
                r#"method = "insert-formatted-text""#,
                r#"method = "insert-text""#,
            ),
            (r#"name = "styled-content""#, r#"name = "text""#),
            (r#"owner = "body""#, r#"owner = "plain""#),
        ] {
            let bad = raw.replacen(from, to, 1);
            assert_ne!(bad, raw, "{from} in {raw}");
            assert!(mlir::process(&bad).is_err(), "{from} -> {to}");
        }
    }
    for (from, to) in [
        ("styled-content <->", "styled-content <-"),
        ("in-out property", "in property"),
        ("body.toggle-bold()", "plain.toggle-bold()"),
        ("body.toggle-bold()", "body.toggle-bold(true)"),
        ("body.set-text-color(#ffaa33)", "body.set-text-color(42)"),
        ("paste-with-formatting: true;", r#"text: "different";"#),
        ("paste-with-formatting: true;", r#"input-mask: "999";"#),
        ("TextArea {}", "TextArea { paste-with-formatting: true; }"),
        (r#"@markdown("**B**")"#, r#""plain""#),
        ("public function apply()", "public pure function apply()"),
        ("TextEdit", "LineEdit"),
    ] {
        assert!(
            compile(&source.replace(from, to), "bad-formatted.xr").is_err(),
            "{to}"
        );
    }
}
