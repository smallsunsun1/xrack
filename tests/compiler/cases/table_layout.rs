use crate::*;

#[test]
fn numeric_control_values_are_typed_reads_and_preserve_writable_aliases() {
    let source = r#"
        export component App inherits Window {
            in-out property <float> slider-alias <-> slider.value;
            out property <float> meter <- slider.value + dial.value + range.lower-value + range.upper-value + decimal.value;
            out property <int> count <- integer.value;
            slider := Slider {}
            dial := Dial {}
            range := RangeSlider {}
            decimal := DoubleSpinBox {}
            integer := SpinBox {}
        }
    "#;
    let compiled = compile(source, "numeric-state.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.control_read\""));
    assert_eq!(
        compiled.mlir.matches("\"xr.numeric_value_read\"").count(),
        6
    );
    let invalid = compiled
        .mlir
        .replace("value = \"upper-value\"", "value = \"value\"");
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("numeric control value"), "{error}");
    let cycle = source
        .replace("in-out property <float> slider-alias <-> slider.value;", "")
        .replace(
            "slider := Slider {}",
            "slider := Slider { value: self.value + 1; }",
        );
    let error = compile(&cycle, "numeric-state.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic"), "{error}");
}

#[test]
fn table_heading_keeps_its_title_and_rejects_interactive_or_multiple_roots() {
    let source = r#"export component App inherits Window {
        TableView {
            TableColumn { title: "ID"; HorizontalLayout { Label { text: "ID"; } } }
            for row in 3 : TableRow { Text { text <- "" + row; } }
        }
    }"#;
    let compiled = compile(source, "header.xr").unwrap();
    for invalid in [
        source.replace("Label", "Button"),
        source.replace("Label", "label := Label"),
        source.replace("HorizontalLayout", "Rectangle {} HorizontalLayout"),
    ] {
        assert!(compile(&invalid, "header.xr").is_err(), "{invalid}");
    }
    assert!(
        mlir::process(
            &compiled
                .mlir
                .replace("#xr.item_kind<Label>", "#xr.item_kind<Button>")
        )
        .is_err()
    );
}

#[test]
fn row_visibility_fields_are_constant_boolean_paths_in_both_table_kinds() {
    let source = r#"
        export struct Flags { shown: bool }
        export struct Entry { title: string, flags: Flags }
        export component App inherits Window {
            in property <[Entry]> entries;
            StandardTableView {
                row-visible-field <- "flags.shown";
                model <- root.entries;
                TableColumn { field <- "title"; }
            }
            TableView {
                row-visible-field <- "flags.shown";
                TableColumn {}
                for entry in root.entries : TableRow { Text { text <- entry.title; } }
            }
        }
    "#;
    let output = compile(source, "row-visible-field.xr").unwrap();
    assert_eq!(
        output
            .rust
            .to_string()
            .matches("projected_rows_with_visibility")
            .count(),
        2
    );
    let wrong_field = source.replace("flags.shown", "title");
    assert!(
        compile(&wrong_field, "row-visible-field.xr")
            .err()
            .unwrap()
            .contains("row-visible-field requires a bool field")
    );
    let dynamic_field = source.replace("\"flags.shown\"", "root.field-name");
    assert!(
        compile(&dynamic_field, "row-visible-field.xr")
            .err()
            .unwrap()
            .contains("row-visible-field requires a constant string field name")
    );
    let raw = lower(source, "row-visible-field.xr").replace("flags.shown", "title");
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("row-visible-field requires a bool field")
    );
}

#[test]
fn table_column_visibility_is_a_typed_binding() {
    let source = r#"
        component ColumnDemo inherits TableView {
            in property <bool> show-detail: true;
            TableColumn { width <- 120px; visible <- root.show-detail; }
            for item in 4 : TableRow { Text { text <- "" + item; } }
        }
    "#;
    assert!(compile(source, "column-visibility.xr").is_ok());
    assert!(
        compile(
            &source.replace("root.show-detail", "12"),
            "column-visibility.xr"
        )
        .is_err()
    );
    let source = source.replace(" visible <- root.show-detail;", "");
    let raw = lower(&source, "column-visibility.xr");
    let invalid = raw.replace("name = \"width\"", "name = \"visible\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("TableColumn.visible requires a bool")
    );
}

#[test]
fn table_cell_positioning_has_typed_axes_and_a_table_owner() {
    let source = r#"struct Entry { label: string }
    export component Demo inherits Window {
        table := StandardTableView {
            model <- [Entry { label: "item" }];
            TableColumn { field <- "label"; }
        }
        view := ScrollView {}
        callback jump();
        jump() => {
            table.position-view-at-cell(9000, 0, end, center);
            table.position-view-at-column(0, contain);
            table.position-view-at-row(9000, beginning);
        }
    }"#;
    let compiled = compile(source, "table-position.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.scroll_command\"").count(), 3);
    let rust = compiled.rust.to_string();
    assert!(rust.contains("ScrollCommandMethod :: Cell"));
    assert!(rust.contains("ScrollCommandMethod :: Column"));
    for (from, to, diagnostic) in [
        ("9000, 0, end, center", "9000, 0, end", "takes 4 arguments"),
        (
            "9000, 0, end, center",
            "9000, 0px, end, center",
            "type mismatch",
        ),
        (
            "9000, 0, end, center",
            "9000, 0, 1, center",
            "type mismatch",
        ),
        (
            "table.position-view-at-cell",
            "view.position-view-at-cell",
            "requires a table",
        ),
        (
            "table.position-view-at-row",
            "view.position-view-at-row",
            "requires a table",
        ),
        (
            "table.position-view-at-column",
            "view.position-view-at-column",
            "requires a table",
        ),
        (
            "callback jump()",
            "pure callback jump()",
            "not allowed in a pure callback",
        ),
    ] {
        let error = compile(&source.replace(from, to), "table-position.xr")
            .err()
            .unwrap();
        assert!(error.contains(diagnostic), "{error}");
    }
    let raw = lower(source, "table-position.xr");
    let error = mlir::process(&raw.replace("owner = \"table\"", "owner = \"view\"")).unwrap_err();
    assert!(error.contains("statically addressed table"), "{error}");
    let error = mlir::process(&raw.replace(
        "method = \"position-view-at-column\"",
        "method = \"position-view-at-cell\"",
    ))
    .unwrap_err();
    assert!(
        error.contains("position-view-at-cell(int, int, ScrollAlignment, ScrollAlignment)"),
        "{error}"
    );
}

#[test]
fn projected_row_heights_require_constant_length_fields_in_source_and_mlir() {
    let source = r#"struct Metric { label: string, height: length, id: int, parent: int }
    component Demo inherits Window {
        property <[Metric]> rows;
        property <string> field-name: "height";
        StandardTableView {
            model <- root.rows;
            row-height-field <- "height";
            TableColumn { field <- "label"; }
        }
        StandardListView { model <- root.rows; text-role <- "label"; row-height-field <- "height"; }
        ListView { row-height-field <- "height"; for item in root.rows : Text { text <- item.label; } }
        TableView {
            row-height-field <- "height";
            TableColumn { title <- "Name"; }
            for item in root.rows : TableRow { Text { text <- item.label; } }
        }
        TreeView {
            row-height-field <- "height";
            for item in root.rows : TreeRow { key <- item.id; parent-key <- item.parent; Text { text <- item.label; } }
        }
    }"#;
    let compiled = compile(source, "height-field.xr").unwrap();
    assert_eq!(
        compiled.mlir.matches("name = \"row-height-field\"").count(),
        5
    );
    assert!(compiled.rust.to_string().contains("RowHeightProjection"));
    for (from, to, diagnostic) in [
        (
            "row-height-field <- \"height\"",
            "row-height-field: \"label\"",
            "length field",
        ),
        (
            "row-height-field <- \"height\"",
            "row-height-field: root.field-name",
            "constant string",
        ),
        ("model <- root.rows", "model: [\"text\"]", "record model"),
    ] {
        let invalid = source.replace(from, to);
        assert!(
            compile(&invalid, "height-field.xr")
                .err()
                .unwrap()
                .contains(diagnostic)
        );
    }
    let raw = lower(source, "height-field.xr");
    let invalid = raw
        .lines()
        .map(|line| {
            if line.contains("\"xr.literal\"") && line.contains("height") {
                line.replace("height", "label")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a length field")
    );
}

#[test]
fn table_row_heights_lower_to_a_typed_layout_effect() {
    let source = r#"component Demo inherits Window {
        other := Rectangle {}
        table := TableView {
            resizable-rows <- true;
            TableColumn { title <- "Name"; }
            for entry in 3 : TableRow { Text { text <- "Row " + entry; } }
        }
        resize := Button { clicked() => { table.set-row-height(1, 64px); } }
    }"#;
    let compiled = compile(source, "row-height.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.set_row_height\""));
    assert!(compiled.rust.to_string().contains("RowHeightOverrides"));
    let invalid = source.replace("1, 64px", "1, true");
    assert!(
        compile(&invalid, "row-height.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "row-height.xr");
    let invalid = raw.replace("owner = \"table\"", "owner = \"other\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a statically addressed table")
    );
}

#[test]
fn frozen_rows_and_columns_are_typed_on_tables_only() {
    let source = r#"struct Entry { label: string }
    component Demo inherits Window {
        property <[Entry]> rows;
        StandardTableView {
            model <- root.rows;
            enabled <- true;
            frozen-columns <- 1;
            frozen-rows <- 2;
            TableColumn { field <- "label"; }
        }
    }"#;
    let compiled = compile(source, "frozen-columns.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"frozen-columns\""));
    assert!(compiled.mlir.contains("name = \"frozen-rows\""));
    assert!(
        compile(
            &source.replace("frozen-rows <- 2", "frozen-rows <- true"),
            "rows.xr"
        )
        .is_err()
    );
    let invalid = source.replace(" <- 1", " <- true");
    assert!(
        compile(&invalid, "frozen-columns.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "frozen-columns.xr");
    let invalid = raw.replace("name = \"enabled\"", "name = \"frozen-rows\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("frozen-rows requires an integer on a table")
    );
    let invalid = raw.replace("name = \"enabled\"", "name = \"frozen-columns\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("frozen-columns requires an integer on a table")
    );
    assert!(
        compile(
            "component Demo inherits Window { ScrollView { frozen-columns <- 1; } }",
            "frozen-columns.xr"
        )
        .err()
        .unwrap()
        .contains("unknown property")
    );
}

#[test]
fn moving_table_columns_is_a_typed_effect_and_event() {
    let source = r#"component Demo inherits Window {
        outside := Rectangle {}
        table := TableView {
            movable-columns <- true;
            drag-select <- true;
            column-moved(column, visual) => {}
            TableColumn { title <- "A"; }
            TableColumn { title <- "B"; }
            for value in 3 : TableRow { Text {} Text {} }
        }
        move := Button { clicked() => { table.move-column(0, 1); } }
    }"#;
    let compiled = compile(source, "column-order.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.move_column\""));
    assert!(compiled.mlir.contains("name = \"column-moved\""));
    assert!(compiled.mlir.contains("name = \"drag-select\""));
    for (from, to, error) in [
        (
            "movable-columns <- true",
            "movable-columns: 2",
            "type mismatch",
        ),
        ("drag-select <- true", "drag-select: 2", "type mismatch"),
        (
            "column-moved(column, visual)",
            "column-moved(column)",
            "two int parameters",
        ),
        ("move-column(0, 1)", "move-column(0px, 1)", "type mismatch"),
    ] {
        let wrong = source.replace(from, to);
        assert!(
            compile(&wrong, "column-order.xr")
                .err()
                .unwrap()
                .contains(error)
        );
    }
    let raw = lower(source, "column-order.xr");
    let invalid = raw.replace("owner = \"table\"", "owner = \"outside\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a statically addressed table")
    );
}

#[test]
fn viewport_offset_bindings_require_writable_lengths_and_reject_feedback_cycles() {
    let source = r#"export component Demo inherits Window {
        in-out property <length> shared: -24px;
        first := ScrollView { content-y <-> root.shared; }
        second := ScrollView { content-y <- root.shared; }
    }"#;
    let compiled = compile(source, "offset-link.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.control_link\""));
    assert!(compiled.rust.to_string().contains("bind_offset"));
    for (from, to, diagnostic) in [
        ("in-out property", "in property", "read-only"),
        (
            "<length> shared: -24px",
            "<int> shared: -24",
            "writable length",
        ),
        (
            "content-y <-> root.shared;",
            "content-x <-> root.shared; content-y <-> root.shared;",
            "distinct writable",
        ),
        ("-24px", "first.content-y", "cyclic property binding"),
        (
            "content-y <- root.shared;",
            "content-y: self.content-y;",
            "cyclic property binding",
        ),
    ] {
        let invalid = source.replace(from, to);
        assert!(
            compile(&invalid, "offset-link.xr")
                .err()
                .unwrap()
                .contains(diagnostic)
        );
    }
    let raw = lower(source, "offset-link.xr");
    let invalid = raw.replacen("name = \"content-y\"", "name = \"visible-height\"", 1);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a writable property reference")
    );
}

#[test]
fn standard_table_checks_column_fields_in_source_and_mlir() {
    let source = r#"
        export struct Part { device-name: string, header-label: string, count: int, time: Time, color: color }
        export component App inherits Window {
            in property <[Part]> parts;
            in property <string> field-name: "device-name";
            in-out property <int> current: -1;
            view := StandardTableView {
                model <- root.parts;
                current-row <-> root.current;
                row-header-width <- 72px;
                row-header-field <- "header-label";
                TableColumn { title <- "Device"; field <- "device-name"; }
                TableColumn { title <- "Count"; field <- "count"; }
                TableColumn { title <- "Time"; field <- "time"; }
            }
        }
    "#;
    let output = compile(source, "standard-table.xr").unwrap();
    assert!(
        output
            .mlir
            .contains("kind = #xr.item_kind<StandardTableView>")
    );
    let rust = output.rust.to_string();
    assert!(rust.contains("__table_row_cache_view . render"));
    assert!(rust.contains("TableField :: cell_text (& item . device_name)"));
    assert!(rust.contains("TableField :: cell_text (& item . header_label)"));
    for (replacement, expected) in [
        ("\"missing\"", "has no field `missing`"),
        ("root.field-name", "requires a constant string field name"),
        (
            "\"color\"",
            "requires a string, int, float, bool, Date or Time field",
        ),
    ] {
        for (role, name) in [
            ("field", "device-name"),
            ("row-header-field", "header-label"),
        ] {
            let invalid = source.replace(
                &format!("{role} <- \"{name}\""),
                &format!("{role} <- {replacement}"),
            );
            assert!(
                compile(&invalid, "standard-table.xr")
                    .err()
                    .unwrap()
                    .contains(expected)
            );
        }
    }
    let raw = lower(source, "standard-table.xr");
    assert!(
        mlir::process(&raw.replacen("header-label", "renamed", 1))
            .unwrap_err()
            .contains("record has no field header-label")
    );
    assert!(
        mlir::process(&raw.replacen("device-name", "renamed", 1))
            .unwrap_err()
            .contains("record has no field device-name")
    );
    assert!(
        mlir::process(&raw.replacen("name = \"field\"", "name = \"ignored\"", 1))
            .unwrap_err()
            .contains("requires exactly one field")
    );
}

#[test]
fn table_row_header_text_can_read_the_repeated_item() {
    let source = r#"
        component App inherits Window {
            property <[string]> rows: ["First"];
            TableView {
                row-header-width <- 64px;
                TableColumn { title <- "Value"; }
                for item in root.rows : TableRow {
                    row-header-text <- item;
                    TableCell { text <- item; }
                }
            }
        }
    "#;
    let compiled = compile(source, "row-header.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"row-header-text\""));
    let invalid = source.replace("row-header-text <- item", "row-header-text: 4");
    assert!(compile(&invalid, "row-header.xr").is_err());
}

#[test]
fn table_selection_gestures_and_live_state_are_typed_and_read_only() {
    let source = r#"
        export component App inherits Window {
            in-out property <SelectionGesture> gesture: press-and-hold;
            property <[string]> rows: ["one", "two"];
            out property <bool> active <- grid.selection-active;
            out property <bool> dragging <- grid.selection-dragging;
            grid := TableView {
                selection-gesture <- root.gesture;
                selection-hold-interval <- 360;
                drag-select <- true;
                multi-select <- true;
                TableColumn { title <- "Label"; }
                for row in root.rows : TableRow { TableCell { text <- row; } }
            }
        }
    "#;
    let compiled = compile(source, "selection_gesture.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.selectiongesture"));
    assert!(compiled.rust.to_string().contains("dragging"));
    for (before, after, message) in [
        (
            "selection-gesture <- root.gesture;",
            "selection-gesture: true;",
            "expected selectiongesture",
        ),
        (
            "selection-hold-interval <- 360;",
            "selection-hold-interval: 360px;",
            "expected int",
        ),
        (
            "drag-select <- true;",
            "selection-active: true;",
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(before, after), "selection_gesture.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn selection_handle_parts_are_static_unique_and_positioned_by_the_table() {
    let source = r#"
        export component App inherits Window {
            property <[string]> labels: ["one", "two"];
            TableView {
                drag-select <- true;
                multi-select <- true;
                TableColumn { title <- "Label"; }
                for row in root.labels : TableRow { TableCell { text <- row; } }
                SelectionStartHandle { width <- 12px; background <- #ee9922; }
                SelectionEndHandle { height <- 14px; }
            }
        }
    "#;
    let compiled = compile(source, "selection_handles.xr").unwrap();
    assert!(compiled.mlir.contains("SelectionStartHandle"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("set_table_selection_part")
    );
    let duplicate = source.replace("SelectionEndHandle", "SelectionStartHandle");
    assert!(
        compile(&duplicate, "selection_handles.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("at most one")
    );
    let misplaced = source.replace("width <- 12px;", "x: 12px;");
    assert!(
        compile(&misplaced, "selection_handles.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("property")
    );
    let raw = lower(source, "selection_handles.xr");
    let error =
        mlir::process(&raw.replace("SelectionEndHandle", "SelectionStartHandle")).unwrap_err();
    assert!(
        error.contains("at most one SelectionStartHandle"),
        "{error}"
    );
}

#[test]
fn group_box_checks_its_header_and_checked_binding_in_mlir() {
    let source = r#"
        export component App inherits Window {
            in-out property <bool> enabled-group: true;
            settings := GroupBox {
                title <- "Settings";
                checkable <- true;
                checked <-> root.enabled-group;
                content-padding <- 12px;
                toggled(active) => { root.enabled-group = active; }
                LineEdit { placeholder-text <- "Address"; }
            }
        }
    "#;
    let result = compile(source, "group.xr").unwrap();
    assert!(result.mlir.contains("xr.control_link"));
    assert!(result.mlir.contains("content-padding"));
    assert!(
        compile(&source.replace("toggled(active)", "toggled()"), "group.xr")
            .err()
            .unwrap()
            .contains("expects one bool parameter")
    );
    let raw = lower(source, "group.xr");
    assert!(
        mlir::process(&raw.replace("name = \"content-padding\"", "name = \"title\""))
            .unwrap_err()
            .contains("incorrect GroupBox property type")
    );
}

#[test]
fn item_delegate_traits_and_writable_fields_are_verified() {
    let source = r#"
        struct Setting { label: string, checked: bool }
        component App inherits Window {
            in-out property <[Setting]> settings;
            ListView {
                for setting in root.settings : CheckDelegate {
                    text <- setting.label;
                    checked <-> setting.checked;
                    highlighted <- true;
                }
            }
        }
    "#;
    let compiled = compile(source, "item-delegate.xr").unwrap();
    assert!(compiled.mlir.contains("delegate = \"CheckDelegate\""));
    assert!(compiled.mlir.contains("xr.row_link"));
    let no_link = source.replace("checked <-> setting.checked", "checked: setting.checked");
    assert!(
        compile(&no_link, "item-delegate.xr")
            .err()
            .unwrap()
            .contains("two-way binding to a writable row field")
    );
    let bad_highlight = source.replace("highlighted <- true", "highlighted: \"true\"");
    assert!(compile(&bad_highlight, "item-delegate.xr").is_err());
    let raw = lower(source, "item-delegate.xr");
    let invalid = raw.replace(
        "delegate = \"CheckDelegate\"",
        "delegate = \"SwitchDelegate\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid item delegate kind")
    );
}

#[test]
fn table_column_and_cell_structure_is_verified_in_mlir() {
    let source = r#"component App inherits Window {
        TableView {
            row-height <- 32px;
            selection-target <- cells;
            TableColumn { title <- "A"; resizable <- false; }
            for row in 3 : TableRow { Text { text <- "Row " + row; } }
        }
    }"#;
    let lowered = lower(source, "table.xr");
    assert!(mlir::process(&lowered).is_ok());
    assert!(lowered.contains("!xr.selectiontarget"));
    let invalid_target = lowered.replace("value = \"cells\"", "value = \"diagonal\"");
    assert!(mlir::process(&invalid_target).is_err());
    for flag in ["resizable-columns", "multi-select"] {
        let invalid_flag = lowered.replace("name = \"row-height\"", &format!("name = \"{flag}\""));
        assert!(
            mlir::process(&invalid_flag)
                .unwrap_err()
                .contains("table interaction flags require a bool value")
        );
    }
    let malformed = lowered.replace(
        "kind = #xr.item_kind<TableColumn>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert_ne!(malformed, lowered);
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("TableView requires static TableColumn")
    );
}

#[test]
fn section_header_template_has_typed_parameters_and_a_sectioned_list_owner() {
    let template = r#"SectionHeader {
        background: section-pinned ? #815329 : #304565;
        accessible-name: section-label;
        Text { text: section-label + " " + section-first-index + " " + section-count; }
    }"#;
    let source = format!(
        r#"
        struct Entry {{ group: string, title: string }}
        component App inherits Window {{
            property <[Entry]> entries;
            StandardListView {{
                model: root.entries;
                text-role: "title";
                section-field: "group";
                {template}
            }}
        }}
        "#
    );
    let compiled = compile(&source, "section-header.xr").unwrap();
    assert!(
        compiled
            .mlir
            .contains("kind = #xr.item_kind<SectionHeader>")
    );
    let invalid_type = compiled
        .mlir
        .replace("value = \"section-label\"", "value = \"section-count\"");
    assert_ne!(compiled.mlir, invalid_type);
    assert!(
        mlir::Module::parse(&invalid_type)
            .err()
            .unwrap()
            .contains("invalid SectionHeader parameter")
    );
    let missing_field = source.replace("section-field: \"group\";", "");
    assert!(
        compile(&missing_field, "section-header.xr")
            .err()
            .unwrap()
            .contains("section-field")
    );
    let duplicate = source.replace(template, &format!("{template} {template}"));
    assert!(
        compile(&duplicate, "section-header.xr")
            .err()
            .unwrap()
            .contains("at most one SectionHeader")
    );
    let outside = source.replace(
        "property <[Entry]> entries;",
        "property <[Entry]> entries; property <string> invalid: section-label;",
    );
    assert!(compile(&outside, "section-header.xr").is_err());
}

#[test]
fn shared_public_records_have_stable_host_names_in_either_import_order() {
    let directory = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-shared-types-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(
        directory.join("types.xr"),
        "export struct Pose { x: float }",
    )
    .unwrap();
    std::fs::write(directory.join("part.xr"),r#"import { Pose } from "types.xr"; export component Part inherits Rectangle { in property <Pose> point; }"#).unwrap();
    let a = r#"import { Pose } from "types.xr";"#;
    let b = r#"import { Part } from "part.xr";"#;
    for imports in [format!("{a}{b}"), format!("{b}{a}")] {
        let text = imports
            + "export component WindowRoot inherits Window { in property <Pose> point; Part {point <- root.point;} }";
        let compiled = compile(&text, &directory.join("main.xr").to_string_lossy()).unwrap();
        assert!(compiled.rust.to_string().contains("pub struct Pose "));
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn table_selection_commands_and_read_properties_are_verified() {
    let source = r#"
        component App inherits Window {
            in property <[string]> records;
            out property <int> column <- table.current-column;
            out property <int> count <- table.selection-count;
            out property <bool> selected <- table.has-selection;
            callback select();
            select => {
                table.select-cell(0, 0);
                table.select-range(0, 0, 2, 1);
                table.set-current-cell(1, 0);
                table.clear-selection();
            }
            table := TableView {
                selection-target <- cells; multi-select <- true;
                current-cell-changed(row, column) => {}
                TableColumn { title <- "Name"; }
                for row in root.records : TableRow { Text { text <- row; } }
            }
        }
    "#;
    let output = compile(source, "table-selection-api.xr").unwrap();
    assert!(output.mlir.contains("xr.table_selection_read"));
    assert!(output.mlir.contains("xr.table_selection_command"));
    for (from, to, expected) in [
        (
            "table.select-cell(0, 0)",
            "table.select-cell(0, true)",
            "type mismatch",
        ),
        (
            "callback select();",
            "pure callback select();",
            "not allowed in a pure callback",
        ),
        (
            "selection-target <- cells",
            "current-column: 0; selection-target: cells",
            "read-only",
        ),
        (
            "current-cell-changed(row, column)",
            "current-cell-changed(row)",
            "expects two int",
        ),
    ] {
        let error = compile(&source.replace(from, to), "table-selection-api.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "table-selection-api.xr");
    let invalid = raw.replace("owner = \"table\"", "owner = \"root\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("statically addressed table")
    );
}

#[test]
fn table_history_controls_verify_types_receivers_and_dependency_cycles() {
    let source = r#"
        component Demo inherits Window {
            in-out property <[string]> records: ["One"];
            out property <bool> available <- table.can-undo;
            callback revert();
            revert => { table.undo(); table.redo(); }
            table := TableView {
                undoable <- true;
                TableColumn { title <- "Name"; }
                for row in root.records : TableRow { TableCell { text <-> row; } }
            }
        }
    "#;
    let compiled = compile(source, "table-history-controls.xr").unwrap();
    assert!(compiled.mlir.contains("xr.table_history_read"));
    assert_eq!(
        compiled
            .mlir
            .matches("\"xr.table_history_command\"")
            .count(),
        2
    );
    for (from, to, expected) in [
        ("table.undo()", "table.undo(1)", "takes no arguments"),
        (
            "callback revert();",
            "pure callback revert();",
            "not allowed in a pure callback",
        ),
        ("undoable <- true", "can-undo: true", "read-only"),
        (
            "undoable <- true",
            "undoable: self.can-undo",
            "cyclic property binding",
        ),
        (
            "records: [\"One\"]",
            "records: table.can-redo ? [\"One\"] : [\"Two\"]",
            "cyclic property binding",
        ),
    ] {
        let error = compile(&source.replace(from, to), "table-history-controls.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "table-history-controls.xr");
    let wrong_owner = raw.replace("owner = \"table\"", "owner = \"root\"");
    assert!(
        mlir::process(&wrong_owner)
            .unwrap_err()
            .contains("statically addressed table")
    );
    let wrong_method = raw.replace("method = \"undo\"", "method = \"clear\"");
    assert!(
        mlir::process(&wrong_method)
            .unwrap_err()
            .contains("requires undo or redo")
    );
}

#[test]
fn styled_text_selectable_enables_read_only_text_commands() {
    let source = r#"
        export component App inherits Window {
            out property <string> selected <- doc.selected-text;
            doc := StyledText { selectable <- true; text <- @markdown("**Bold** [link](#a)"); }
            trigger := Button { clicked => { doc.focus(); doc.select-all(); doc.copy(); } }
        }
    "#;
    let output = compile(source, "selectable.xr").unwrap();
    assert!(output.mlir.contains(r#"name = "selectable""#));
    assert!(output.mlir.contains(r#"method = "copy""#));
    assert!(
        compile(
            &source.replace("doc.copy()", "doc.paste()"),
            "selectable.xr"
        )
        .is_err()
    );
    let raw = lower(source, "selectable.xr");
    let invalid = raw.replace(r#"method = "copy""#, r#"method = "paste""#);
    assert_ne!(invalid, raw);
    assert!(mlir::process(&invalid).is_err());
}

#[test]
fn text_view_accessible_label_requires_a_stable_text_target() {
    let source = r#"export component App inherits Window {
        field := TextArea { accessible-labelled-by: title; }
        LineEdit { accessible-labelled-by: title; }
        ComboBox { editable: true; accessible-labelled-by: title; }
        TextInput { accessible-labelled-by: title; }
        TextEdit { accessible-labelled-by: title; }
        SearchField { accessible-labelled-by: title; }
        title := Label { text: "Message"; accessible-ignored: false; }
        button := Button { text: "Submit"; }
    }"#;
    if let Err(err) = compile(source, "labels.xr") {
        panic!("{err}")
    }
    let raw = lower(source, "labels.xr");
    assert!(raw.contains("accessible_label"));
    let bad = raw.replacen(r#"target = "title""#, r#"target = "button""#, 1);
    assert_ne!(raw, bad);
    assert!(mlir::process(&bad).is_err());
    for (from, to) in [
        (
            "accessible-labelled-by: title",
            "accessible-labelled-by: field",
        ),
        (
            "accessible-labelled-by: title",
            "accessible-labelled-by: \"title\"",
        ),
        (
            "accessible-labelled-by: title",
            "accessible-labelled-by: button",
        ),
        ("accessible-ignored: false", "accessible-ignored: 1"),
        ("field := TextArea {", "field := Button {"),
        (
            "title := Label",
            "for label in [\"a\", \"b\"]: title := Label",
        ),
    ] {
        let invalid = source.replacen(from, to, 1);
        assert!(compile(&invalid, "invalid-labels.xr").is_err(), "{invalid}");
    }
}

#[test]
fn rich_table_creation_navigation_and_observation_require_valid_source_and_ir() {
    let source = r#"export component Plan inherits Window {
        in-out property <styled-text> note: @markdown("| A | B |\n|---|---|\n| 1 | 2 |");
        out property <int> active-row <- editor.table-row;
        out property <bool> active-header <- editor.table-header;
        editor := TextArea {styled-content <-> root.note;}
        public function create() {
            editor.insert-formatted-text(Strings.table(3, 2));
            editor.insert-table-row(); editor.insert-table-column();
            editor.select-next-cell(); editor.select-previous-cell();
            editor.toggle-table-header(); editor.remove-table-row();
            editor.remove-table-column(); editor.remove-table();
        }
    }"#;
    compile(source, "plan.xr").unwrap();
    let raw = lower(source, "plan.xr");
    for (key, replacement) in [
        (r#"value = "table""#, r#"value = "to-html""#),
        (r#"value = "table-row""#, r#"value = "table-header""#),
        (
            r#"method = "insert-table-column""#,
            r#"method = "set-font-size""#,
        ),
    ] {
        let bad = raw.replacen(key, replacement, 1);
        assert_ne!(bad, raw);
        assert!(mlir::process(&bad).is_err(), "{key}");
    }
    for (key, replacement) in [
        ("table(3, 2)", "table(false, 2)"),
        ("table(3, 2)", "table(2)"),
        ("table(3, 2)", "table(2, 36px)"),
        ("insert-table-row()", "insert-table-row(2)"),
        ("<int> active-row", "<bool> active-row"),
        ("styled-content <->", "styled-content <-"),
    ] {
        assert!(compile(&source.replace(key, replacement), "bad-table.xr").is_err());
    }
}

#[test]
fn rust_api_only_exposes_writable_property_setters() {
    let source = r#"export component App inherits Window {
            in property <string> base;
            out property <string> formula <- root.base;
            in-out property <string> stored: root.formula;
        }"#;
    let compiled = compile(source, "setters.xr").unwrap();
    let live = xrack_compiler::generate_live_document(&parse(source).unwrap(), "setters.xr", None)
        .unwrap();
    for rust in [compiled.rust.to_string(), live.to_string()] {
        assert!(rust.contains("pub fn get_formula"));
        assert!(!rust.contains("pub fn set_formula"));
        assert!(rust.contains("pub fn set_stored"));
        assert!(!rust.contains("pub fn reset_stored"));
        assert!(rust.contains("pub fn reset_base"));
    }
}

#[test]
fn in_out_formulas_require_writable_storage_in_source_and_mlir() {
    let source = r#"export component App inherits Window {
        in property <string> source;
        out property <string> display <- root.source;
    }"#;
    let error = compile(
        &source.replace("out property", "in-out property"),
        "formula.xr",
    )
    .err()
    .unwrap();
    assert!(
        error.contains("in-out property `display` has a read-only formula"),
        "{error}"
    );
    let raw =
        lower(source, "formula.xr").replace(r#"visibility = "out""#, r#"visibility = "in-out""#);
    let error = mlir::Module::parse(&raw).err().unwrap();
    assert!(
        error.contains("in-out property requires writable storage"),
        "{error}"
    );
}

#[test]
fn instance_tables_support_read_only_models_and_both_repeater_types() {
    let source = r#"
        export component App inherits Window {
            in-out property <instancetable3d> table;
            out property <int> count <- Model.count(root.table);
            out property <bool> empty <- Model.is-empty(root.table);
            out property <instance3d> first <- Model.at(root.table, 0, Scene3D.table-instance(root.table, -1));
            out property <int> traversed: 0;
            callback inspect-table();
            inspect-table => { for row[index] in root.table { root.traversed = index + (row.decomposable ? 1 : 0); } }
            ListView {
                row-height: 24px;
                for entry in root.table: Text { text <- entry.instance-index + " · " + entry.orientation.w; }
            }
        }
    "#;
    let compiled = compile(source, "instance_model.xr");
    assert!(compiled.is_ok(), "{:?}", compiled.err());

    let invalid = source.replace(
        "for row[index] in root.table { root.traversed = index + (row.decomposable ? 1 : 0); }",
        "Model.clear(root.table);",
    );
    let diagnostic = compile(&invalid, "instance_model.xr")
        .err()
        .expect("immutable instance tables reject model edits");
    assert!(
        diagnostic.contains("model edit requires an int, string, or record list"),
        "{diagnostic}"
    );
}

#[test]
fn leaf_components_do_not_emit_unused_table_routes() {
    let simple = compile(
        "export component Tiny inherits Window { Text { text: \"ok\"; } }",
        "tiny.xr",
    )
    .unwrap();
    let code = simple.rust.to_string();
    for method in [
        "__copy_table_path",
        "__table_paste_stamp",
        "__replay_table_edit",
        "route_table_query",
    ] {
        assert!(!code.contains(method), "unused {method}");
    }
}
