use crate::*;

#[test]
fn tree_visibility_projects_a_constant_boolean_path_alongside_text_filtering() {
    let source = r#"
        struct Flags { shown: bool }
        struct Entry { key: int, parent: int, label: string, flags: Flags }
        component App inherits TreeView {
            in property <[Entry]> entries;
            row-visible-field <- "flags.shown";
            filter-field <- "label";
            filter-text <- "entry";
            for entry in root.entries : TreeRow {
                key <- entry.key;
                parent-key <- entry.parent;
                Text { text <- entry.label; }
            }
        }
    "#;
    let output = compile(source, "tree-visible.xr").unwrap();
    assert!(output.rust.to_string().contains("project_model"));
    let invalid = source.replace("flags.shown", "parent");
    let error = compile(&invalid, "tree-visible.xr").err().unwrap();
    assert!(error.contains("row-visible-field requires a bool field"));
    let raw = lower(source, "tree-visible.xr").replace("flags.shown", "parent");
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("row-visible-field requires a bool field")
    );
}

#[test]
fn expander_uses_a_boolean_link_and_expansion_event() {
    let source = r#"
        export component App inherits Window {
            in-out property <bool> active: false;
            details := Expander {
                title <- "Details";
                expanded <-> root.active;
                expanded-changed(value) => { root.active = value; }
                Button { text <- "Nested action"; }
            }
        }
    "#;
    let output = compile(source, "expander.xr").unwrap();
    assert!(output.mlir.contains("xr.control_link"));
    assert!(output.mlir.contains(r#"name = "expanded-changed""#));
    assert!(
        compile(
            &source.replace(
                "in-out property <bool> active: false",
                "in-out property <int> active: 1"
            ),
            "expander.xr"
        )
        .is_err()
    );
    let raw = lower(source, "expander.xr").replace(r#"name = "title""#, r#"name = "expanded""#);
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("incorrect Expander property type")
    );
}

#[test]
fn tree_selection_compiles_with_typed_queries_and_effects() {
    let source = r#"
        struct Branch { id: int, parent: int }
        component App inherits Window {
            in property <[Branch]> branches;
            out property <int> count <- tree.selection-count;
            out property <bool> found <- tree.is-key-selected(5) && tree.is-row-selected(0);
            callback choose();
            choose => {
                tree.select-key(5);
                tree.select-row(0);
                tree.toggle-row(1);
                tree.select-all();
                tree.clear-selection();
            }
            tree := TreeView {
                multi-select <- true;
                for row in root.branches : TreeRow { key <- row.id; parent-key <- row.parent; }
            }
        }
    "#;
    let compiled = compile(source, "tree-selection.xr").unwrap();
    for op in [
        "\"xr.tree_query\"",
        "\"xr.table_selection_read\"",
        "\"xr.table_selection_command\"",
        "\"xr.source_selection\"",
    ] {
        assert!(compiled.mlir.contains(op), "missing {op}");
    }
    for (from, to) in [
        ("multi-select <- true", "selection-count: 2"),
        ("is-key-selected(5)", "is-key-selected(true)"),
        ("tree.select-key(5)", "tree.select-column(5)"),
        ("callback choose();", "pure callback choose();"),
        ("multi-select <- true", "multi-select: tree.has-selection"),
    ] {
        assert!(
            compile(&source.replace(from, to), "tree-selection.xr").is_err(),
            "{to}"
        );
    }
    let invalid = compiled
        .mlir
        .replace("method = \"toggle-row\"", "method = \"select-column\"");
    assert_ne!(invalid, compiled.mlir);
    assert!(mlir::Module::parse(&invalid).is_err());
}

#[test]
fn tree_batch_selection_uses_a_typed_integer_model() {
    let source = r#"
        struct Branch { id: int, parent: int }
        export component App inherits Window {
            in property <[Branch]> branches;
            in property <[int]> keys: [9, 3];
            out property <int> first <- Model.at(tree.selected-keys, 0, -1);
            callback choose();
            choose => { tree.select-keys(root.keys); }
            tree := TreeView {
                multi-select <- true;
                for row in root.branches : TreeRow { key <- row.id; parent-key <- row.parent; }
            }
            for key in root.keys : Text { text <- "" + key; }
        }
    "#;
    let compiled = compile(source, "tree-key-batch.xr").unwrap();
    for op in [
        "!xr.intlist",
        "\"xr.int_array\"",
        "\"xr.tree_selection_keys\"",
        "\"xr.model_at\"",
    ] {
        assert!(compiled.mlir.contains(op), "missing {op}");
    }
    for (from, to) in [
        ("multi-select <- true", "selected-keys: [9, 3]"),
        (
            "Model.at(tree.selected-keys, 0, -1)",
            "Model.at(tree.selected-keys, 0, false)",
        ),
        ("select-keys(root.keys)", "select-keys(\"9\")"),
        ("select-keys(root.keys)", "select-keys([9, \"3\"])"),
        ("callback choose();", "pure callback choose();"),
    ] {
        assert!(
            compile(&source.replace(from, to), "tree-key-batch.xr").is_err(),
            "{to}"
        );
    }
    let invalid = compiled
        .mlir
        .replace("method = \"select-keys\"", "method = \"select-key\"");
    assert_ne!(invalid, compiled.mlir);
    assert!(mlir::Module::parse(&invalid).is_err());
}

#[test]
fn tree_view_roles_require_int_fields_from_a_record_model() {
    let source = r#"
        struct Entry { id: int, parent: int, label: string }
        component App inherits Window {
            property <[Entry]> records;
            TreeView {
                for row in root.records : TreeRow {
                    key <- row.id;
                    parent-key <- row.parent;
                    Text { text <- row.label; }
                }
            }
        }
    "#;
    let ir = lower(source, "tree.xr");
    assert!(mlir::process(&ir).is_ok());
    assert!(compile(source, "tree.xr").is_ok());
    let wrong_type = source.replace("key <- row.id", "key: row.label");
    assert!(
        compile(&wrong_type, "tree.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid_role = source.replace("parent-key <- row.parent", "parent-key: 0");
    assert!(
        compile(&invalid_role, "tree.xr")
            .err()
            .unwrap()
            .contains("requires an integer field of the repeated record")
    );
    let malformed = ir.replace("name = \"parent-key\"", "name = \"other\"");
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("TreeRow requires integer key and parent-key")
    );
}

#[test]
fn tree_disclosure_is_a_static_visual_part_of_a_tree_row() {
    let part = r#"TreeDisclosure {
        background: tree.is-expanded(row.id) ? #007d66 : #b15d1e;
        Text { text: row.label; }
    }"#;
    let source = format!(
        r#"
        struct Entry {{ id: int, parent: int, label: string }}
        component App inherits Window {{
            property <[Entry]> rows;
            tree := TreeView {{
                for row in root.rows : TreeRow {{
                    key: row.id;
                    parent-key: row.parent;
                    {part}
                }}
            }}
        }}
        "#
    );
    let compiled = compile(&source, "tree-disclosure.xr").unwrap();
    assert!(
        compiled
            .mlir
            .contains("kind = #xr.item_kind<TreeDisclosure>")
    );
    assert!(compiled.mlir.contains("\"xr.tree_query\""));
    for (replacement, message) in [
        (format!("{part} TreeDisclosure {{}}"), "at most one"),
        (format!("if true : {part}"), "requires a static child"),
        ("TreeDisclosure { width: 80px; }".into(), "unknown property"),
        (
            "TreeDisclosure { TreeCell {} }".into(),
            "visual elements and read-only bindings",
        ),
    ] {
        let broken = source.replace(part, &replacement);
        let error = compile(&broken, "tree-disclosure.xr").err().unwrap();
        assert!(error.contains(message), "{error}");
    }
    let misplaced = "component App inherits Window { TreeDisclosure {} }";
    assert!(
        compile(misplaced, "tree-disclosure.xr")
            .err()
            .unwrap()
            .contains("static child of TreeRow")
    );

    let invalid_mlir = compiled
        .mlir
        .replace("kind = #xr.item_kind<Text>", "kind = #xr.item_kind<Button>");
    assert_ne!(compiled.mlir, invalid_mlir);
    let error = mlir::Module::parse(&invalid_mlir).err().unwrap();
    assert!(
        error.contains("TreeDisclosure accepts visual elements"),
        "{error}"
    );
}

#[test]
fn tree_commands_and_queries_keep_typed_operands_and_owner_validation() {
    let source = r#"
        struct Entry { id: int, parent: int }
        component App inherits Window {
            property <[Entry]> records;
            out property <bool> open <- directory.is-expanded(1);
            out property <int> depth <- directory.depth(3);
            out property <int> position <- directory.row-for-key(3);
            callback reveal();
            reveal => {
                directory.expand-to(3);
                directory.expand-recursively(1, 2);
                directory.collapse-recursively();
                directory.toggle-expanded(1);
            }
            directory := TreeView {
                for row in root.records : TreeRow { key <- row.id; parent-key <- row.parent; Text { text <- "row"; } }
            }
        }
    "#;
    let raw = lower(source, "tree-commands.xr");
    let compiled = compile(source, "tree-commands.xr").unwrap();
    assert!(compiled.mlir.contains("xr.tree_command"));
    assert!(compiled.mlir.contains("xr.tree_query"));
    for (from, to, expected) in [
        (
            "directory.expand-to(3)",
            "directory.expand-to(true)",
            "type mismatch",
        ),
        (
            "directory.expand-to(3)",
            "directory.expand-to()",
            "incorrect number of arguments",
        ),
        (
            "callback reveal();",
            "pure callback reveal();",
            "not allowed in a pure callback",
        ),
    ] {
        let invalid = source.replace(from, to);
        let error = compile(&invalid, "tree-commands.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    for (from, to, expected) in [
        (
            "owner = \"directory\"",
            "owner = \"root\"",
            "statically addressed TreeView",
        ),
        (
            "value = \"is-expanded\"",
            "value = \"depth\"",
            "typed tree query",
        ),
        (
            "method = \"expand-to\"",
            "method = \"unknown\"",
            "invalid tree command",
        ),
    ] {
        let invalid = raw.replace(from, to);
        assert_ne!(raw, invalid);
        let error = mlir::process(&invalid).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let cyclic = source.replace(
        "property <[Entry]> records;",
        "property <[Entry]> records: [Entry { id: directory.depth(1), parent: -1 }];",
    );
    let error = compile(&cyclic, "tree-commands.xr").err().unwrap();
    assert!(error.contains("cyclic"), "{error}");
}

#[test]
fn tree_root_keys_are_typed_and_cannot_form_query_initialization_cycles() {
    let source = r#"
        struct Entry { id: int, parent: int }
        component App inherits Window {
            property <[Entry]> records;
            in property <int> branch: 1;
            directory := TreeView {
                root-key <- root.branch;
                for row in root.records : TreeRow { key <- row.id; parent-key <- row.parent; Text { text <- "row"; } }
            }
        }
    "#;
    assert!(compile(source, "tree-root.xr").is_ok());
    for (value, expected) in [("true", "type mismatch"), ("directory.depth(1)", "cyclic")] {
        let invalid = source.replace("root-key <- root.branch", &format!("root-key: {value}"));
        let error = compile(&invalid, "tree-root.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let labels = source.replace("root-key <- root.branch", "indentation: 18px");
    let invalid =
        lower(&labels, "tree-root.xr").replace("name = \"indentation\"", "name = \"root-key\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("root-key requires an integer")
    );
}

#[test]
fn tree_filters_require_a_typed_record_field() {
    let source = r#"
        struct Details { label: string }
        struct Entry { id: int, parent: int, details: Details }
        component App inherits Window {
            property <[Entry]> records;
            in property <string> query;
            directory := TreeView {
                filter-field <- "details.label";
                filter-text <- root.query;
                for row in root.records : TreeRow { key <- row.id; parent-key <- row.parent; Text { text <- row.details.label; } }
            }
        }
    "#;
    let output = compile(source, "tree-filter.xr").unwrap();
    assert!(output.rust.to_string().contains("project_model"));
    for (from, to, expected) in [
        (
            r#"filter-field <- "details.label";"#,
            "",
            "filter-text requires filter-field",
        ),
        (r#""details.label""#, r#""id""#, "requires a string field"),
        (
            "filter-text <- root.query",
            "filter-text: 1",
            "type mismatch",
        ),
    ] {
        let error = compile(&source.replace(from, to), "tree-filter.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "tree-filter.xr");
    let invalid = raw.replace("details.label", "id");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a string field")
    );
}

#[test]
fn tree_cells_lower_to_verified_writable_record_links() {
    let source = r#"
        struct Entry { id: int, parent: int, label: string, quota: int, active: bool, load: float }
        component App inherits Window {
            in-out property <[Entry]> records;
            tree := TreeView {
                multi-select <- true;
                selection-changed(count) => {}
                for row in root.records : TreeRow {
                    key <- row.id;
                    parent-key <- row.parent;
                    HorizontalLayout {
                        TreeCell { text <-> row.label; }
                        SpinBox { value <-> row.quota; }
                        CheckBox { checked <-> row.active; }
                        if row.active : HorizontalLayout {
                            Slider { value <-> row.load; }
                        }
                    }
                }
            }
        }
    "#;
    let ir = lower(source, "tree-edit.xr");
    let optimized = mlir::process(&ir).unwrap().to_mlir();
    assert_eq!(optimized.matches("xr.row_link").count(), 4);
    assert!(optimized.contains("selection-changed"));
    assert!(compile(source, "tree-edit.xr").is_ok());
    assert!(compile(&source.replace("CheckBox", "Switch"), "tree-edit.xr").is_ok());
    let invalid_kind = ir.replace(
        "kind = #xr.item_kind<TreeCell>",
        "kind = #xr.item_kind<TableCell>",
    );
    assert_ne!(invalid_kind, ir);
    assert!(mlir::process(&invalid_kind).is_err());
    let invalid_link = ir.replace("name = \"value\"", "name = \"checked\"");
    assert!(
        mlir::process(&invalid_link)
            .unwrap_err()
            .contains("matching field of a writable tree model")
    );
    let read_only = source.replace("in-out property", "in property");
    assert!(
        compile(&read_only, "tree-edit.xr")
            .err()
            .unwrap()
            .contains("writable record list")
    );
    let invalid_field = source.replace("text <-> row.label", "text <-> row.id");
    assert!(
        compile(&invalid_field, "tree-edit.xr")
            .err()
            .unwrap()
            .contains("TreeCell editor expects string, found int")
    );
    let unlinked = source.replace("value <-> row.quota", "value: row.quota");
    assert!(
        compile(&unlinked, "tree-edit.xr")
            .err()
            .unwrap()
            .contains("require an anonymous editor")
    );
    let repeated = source.replace(
        "if row.active : HorizontalLayout",
        "for nested in 2 : HorizontalLayout",
    );
    assert!(
        compile(&repeated, "tree-edit.xr")
            .err()
            .unwrap()
            .contains("repeat templates require anonymous display elements")
    );
}
