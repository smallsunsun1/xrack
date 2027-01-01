use crate::*;

#[test]
fn combo_enabled_role_requires_a_constant_nested_boolean_field() {
    let source = r#"
        struct Access { allowed: bool }
        struct OptionRow { title: string, access: Access }
        component App inherits Window {
            in property <[OptionRow]> options;
            in property <string> role: "access.allowed";
            ComboBox { model <- root.options; text-role <- "title"; enabled-role <- "access.allowed"; }
        }
    "#;
    let compiled = compile(source, "enabled-role.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("ComboItems :: with_enabled")
    );
    for (from, to, expected) in [
        (
            "enabled-role <- \"access.allowed\"",
            "enabled-role: \"title\"",
            "requires a bool field",
        ),
        (
            "enabled-role <- \"access.allowed\"",
            "enabled-role: root.role",
            "requires a constant string",
        ),
        (
            "model <- root.options",
            "model: [\"One\"]",
            "roles require a record model",
        ),
    ] {
        let error = compile(&source.replace(from, to), "enabled-role.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "enabled-role.xr").replace("access.allowed", "title");
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("enabled-role requires a bool field")
    );
}

#[test]
fn combo_roles_and_business_value_types_are_verified() {
    let source = r#"
        struct OptionRow { title: string, key: int }
        export component App inherits Window {
            in-out property <[OptionRow]> rows: [OptionRow { title: "One", key: 1 }];
            in-out property <int> selection: 1;
            choice := ComboBox {
                model <- root.rows;
                text-role <- "title";
                value-role <- "key";
                current-value <-> root.selection;
                value-selected(value) => { root.selection = value; }
            }
        }
    "#;
    let compiled = compile(source, "combo_roles.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.recordlist"));
    assert!(compiled.rust.to_string().contains("ComboItems :: new"));
    let raw = lower(source, "combo_roles.xr");
    let bad_role = raw.replace(r#"value = "\22key\22""#, r#"value = "\22title\22""#);
    assert!(
        mlir::process(&bad_role)
            .unwrap_err()
            .contains("ComboBox current-value requires string")
    );
    assert!(
        compile(
            &source.replace("text-role <- \"title\"", "text-role: \"key\""),
            "combo_roles.xr"
        )
        .is_err()
    );
    assert!(
        compile(
            &source.replace("value-role <- \"key\"", "value-role: \"unknown\""),
            "combo_roles.xr"
        )
        .is_err()
    );
}

#[test]
fn combo_popup_commands_and_state_are_checked_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            out property <bool> showing <- choice.popup-open;
            out property <int> active-option <- choice.highlighted-index;
            choice := ComboBox { model <- ["Alpha"]; }
            trigger := Button { clicked => { choice.open-popup(); choice.close-popup(); } }
        }
    "#;
    let compiled = compile(source, "combo_popup_commands.xr").unwrap();
    assert!(compiled.mlir.contains("xr.combo_popup_read"));
    assert!(compiled.mlir.contains("action = \"open-popup\""));
    assert!(compiled.mlir.contains("action = \"close-popup\""));
    for (from, to, expected) in [
        (
            "choice.open-popup()",
            "choice.open-popup(1)",
            "takes no arguments",
        ),
        (
            "model <- [\"Alpha\"];",
            "model: [\"Alpha\"]; highlighted-index: 0;",
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(from, to), "combo_popup_commands.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let bad_target = compiled
        .mlir
        .replace("target = \"choice\"", "target = \"trigger\"");
    assert_ne!(bad_target, compiled.mlir);
    assert!(
        mlir::process(&bad_target)
            .unwrap_err()
            .contains("popup commands require a ComboBox target")
    );
    let bad_type = compiled
        .mlir
        .replace("value = \"highlighted-index\"", "value = \"popup-open\"");
    assert!(
        mlir::process(&bad_type)
            .unwrap_err()
            .contains("ComboBox popup state property of matching type")
    );
}

#[test]
fn combo_popup_checks_stock_rows_and_custom_content() {
    let source = r#"
        export component App inherits Window {
            ComboBox {
                ComboPopup { width <- 208px; row-height <- 32px; scroll-indicator <- true; }
            }
        }
    "#;
    let compiled = compile(source, "combo_popup.xr").unwrap();
    assert!(compiled.mlir.contains("kind = #xr.item_kind<ComboPopup>"));
    assert!(
        compile(
            &source.replace("width <- 208px", "width: 125%; max-height: 60%"),
            "combo_popup.xr"
        )
        .is_ok()
    );
    for (from, to, expected) in [
        (
            "ComboBox {",
            "Rectangle {",
            "requires a static child of ComboBox",
        ),
        (
            "ComboPopup {",
            "ComboPopup {} ComboPopup {",
            "at most one ComboPopup",
        ),
        (
            "ComboPopup {",
            "ComboPopup { SearchField {} ",
            "owns its rows and scrolling",
        ),
        (
            "row-height <- 32px",
            "row-height: \"32px\"",
            "type mismatch",
        ),
    ] {
        let error = compile(&source.replace(from, to), "combo_popup.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let custom = source.replace(
        "row-height <- 32px; scroll-indicator <- true;",
        "height: 118px; SearchField {}",
    );
    let custom = compile(&custom, "custom_combo.xr").unwrap();
    assert!(custom.mlir.contains("kind = #xr.item_kind<ComboPopup>"));
    assert!(
        mlir::process(
            &custom
                .mlir
                .replace("name = \"height\"", "name = \"row-height\"")
        )
        .is_err()
    );
    let invalid = compiled
        .mlir
        .replace("name = \"row-height\"", "name = \"x\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid ComboPopup property or type")
    );
}

#[test]
fn combo_content_is_a_single_static_child() {
    let source = r#"
        export component App inherits Window {
            choice := ComboBox {
                model <- ["Alpha", "Beta"];
                ComboContent { Label { text <- choice.current-text; } }
            }
        }
    "#;
    let compiled = compile(source, "combo_content.xr").unwrap();
    assert!(compiled.mlir.contains("kind = #xr.item_kind<ComboContent>"));
    assert!(compiled.rust.to_string().contains("combo_editable"));
    for (from, to, expected) in [
        (
            "ComboBox {",
            "Rectangle {",
            "requires a static child of ComboBox",
        ),
        (
            "ComboContent {",
            "if true : ComboContent {",
            "requires a static child of ComboBox",
        ),
        (
            "ComboContent {",
            "ComboContent {} ComboContent {",
            "at most one ComboContent",
        ),
    ] {
        let changed = source.replace(from, to);
        let error = compile(&changed, "combo_content.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let invalid_ir = compiled.mlir.replace(
        "kind = #xr.item_kind<ComboBox>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid_ir)
            .unwrap_err()
            .contains("requires a static child of ComboBox")
    );
}

#[test]
fn combo_option_data_preserves_the_model_item_type() {
    let source = r#"
        struct Detail { online: bool }
        struct Entry { title: string, detail: Detail }
        export component App inherits Window {
            in property <[Entry]> choices;
            ComboBox {
                model <- root.choices;
                text-role <- "title";
                ComboOption {
                    background <- option-data.detail.online ? #ffffff : #000000;
                    Label { text <- option-data.title; }
                }
            }
            ComboBox {
                model <- ["Alpha", "Beta"];
                ComboOption { Label { text <- option-data; } }
            }
        }
    "#;
    let compiled = compile(source, "combo_data.xr").unwrap();
    assert!(compiled.mlir.contains("value = \"option-data\""));
    assert!(compiled.rust.to_string().contains("record_data"));
    assert!(
        compile(
            &source.replace("option-data.title", "option-data.missing"),
            "combo_data.xr"
        )
        .is_err()
    );
    assert!(
        compile(
            &source.replace(
                "Label { text <- option-data; }",
                "Label { text <- option-data.title; }"
            ),
            "combo_data.xr"
        )
        .is_err()
    );
    let wrong_types = compiled
        .mlir
        .replace("value = \"option-data\"", "value = \"option-text\"");
    let error = mlir::process(&wrong_types).unwrap_err();
    assert!(
        error.contains("invalid ComboOption parameter or type"),
        "{error}"
    );
}

#[test]
fn combo_option_templates_are_visual_and_use_typed_row_inputs() {
    let source = r#"
        export component App inherits Window {
            ComboBox {
                model <- ["Alpha", "Beta"];
                ComboOption {
                    background <- option-highlighted ? #ffffff : #000000;
                    Label { text <- (option-index + 1) + " " + option-text; }
                }
            }
        }
    "#;
    let compiled = compile(source, "combo_option.xr").unwrap();
    assert!(compiled.mlir.contains("kind = #xr.item_kind<ComboOption>"));
    assert!(compiled.rust.to_string().contains("ComboOptionRenderer"));
    for (from, to, expected) in [
        (
            "ComboBox {",
            "Rectangle {",
            "requires a static child of ComboBox",
        ),
        (
            "ComboOption {",
            "row := ComboOption {",
            "templates are anonymous",
        ),
        (
            "ComboOption {",
            "ComboOption {} ComboOption {",
            "at most one ComboOption",
        ),
        (
            "Label {",
            "Button {",
            "visual elements and read-only bindings",
        ),
    ] {
        let changed = source.replace(from, to);
        let error = compile(&changed, "combo_option.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let bad_parameter = compiled
        .mlir
        .replace("value = \"option-text\"", "value = \"option-enabled\"");
    assert_ne!(compiled.mlir, bad_parameter);
    let error = mlir::process(&bad_parameter).unwrap_err();
    assert!(
        error.contains("invalid ComboOption parameter or type"),
        "{error}"
    );
}

#[test]
fn combo_indicator_is_a_single_static_child_of_a_combo_box() {
    let source = r#"
        export component App inherits Window {
            ComboBox {
                ComboIndicator {
                    width <- 44px; height <- 24px;
                    Rectangle { background <- #437599; }
                }
            }
        }
    "#;
    let raw = lower(source, "combo_indicator.xr");
    assert!(raw.contains("kind = #xr.item_kind<ComboIndicator>"));
    let message = "ComboIndicator requires a static child of ComboBox";
    for misplaced in [
        source.replace("ComboBox {", "Rectangle {"),
        source.replace("ComboIndicator {", "if true : ComboIndicator {"),
    ] {
        let error = compile(&misplaced, "combo_indicator.xr").err().unwrap();
        assert!(error.contains(message), "{error}");
    }
    let duplicate = source.replace("ComboBox {", "ComboBox { ComboIndicator {}");
    assert!(
        compile(&duplicate, "combo_indicator.xr")
            .err()
            .unwrap()
            .contains("at most one ComboIndicator")
    );
    let invalid_ir = raw.replace(
        "kind = #xr.item_kind<ComboBox>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid_ir)
            .unwrap_err()
            .contains("requires a static child of ComboBox")
    );
}

#[test]
fn combo_state_read_types_and_dependencies_are_verified() {
    let source = r#"
        struct OptionRow { title: string, code: int }
        export component App inherits Window {
            in property <[OptionRow]> options: [OptionRow { title: "First", code: 42 }];
            out property <int> picked <- choice.current-value;
            out property <string> label <- choice.current-text;
            out property <int> size <- choice.count;
            choice := ComboBox {
                model <- root.options;
                text-role <- "title";
                value-role <- "code";
            }
        }
    "#;
    let compiled = compile(source, "combo_state.xr").unwrap();
    assert!(compiled.mlir.contains("xr.combo_state_read"));
    let wrong_type = compiled
        .mlir
        .replace("value = \"current-value\"", "value = \"current-text\"");
    assert_ne!(wrong_type, compiled.mlir);
    let error = mlir::Module::parse(&wrong_type).err().unwrap();
    assert!(
        error.contains("ComboBox state property of matching type"),
        "{error}"
    );

    for condition in ["self.count > 0", "self.current-value > 0"] {
        let cycle = source.replace(
            "model <- root.options",
            &format!("model: {condition} ? root.options : root.options"),
        );
        let error = compile(&cycle, "combo_cycle.xr").err().unwrap();
        assert!(error.contains("cycl"), "{error}");
    }
}

#[test]
fn editable_combo_box_validates_text_types_and_keeps_links_independent() {
    let source = r#"
        component App inherits Window {
            in-out property <string> draft;
            in-out property <string> chosen;
            choices := ComboBox {
                editable <- true;
                auto-complete <- true;
                edit-text <-> root.draft;
                current-value <-> root.chosen;
                accepted(text) => {}
                edited(text) => {}
            }
        }
    "#;
    assert!(compile(source, "combo.xr").is_ok());
    let alias = source.replace(
        "current-value <-> root.chosen",
        "current-value <-> root.draft",
    );
    assert!(
        compile(&alias, "combo.xr")
            .err()
            .unwrap()
            .contains("distinct writable properties")
    );
    let raw = lower(source, "combo.xr");
    assert!(raw.contains("name = \"auto-complete\""));
    let native_alias = raw.replace("value = \"chosen\"", "value = \"draft\"");
    assert!(
        mlir::process(&native_alias)
            .unwrap_err()
            .contains("distinct writable properties")
    );
    let wrong_type = raw.replace("name = \"editable\"", "name = \"placeholder-text\"");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("incorrect editable ComboBox property type")
    );
    let invalid_completion = source.replace("auto-complete <- true", "auto-complete: 1");
    assert!(
        compile(&invalid_completion, "combo.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn numeric_and_choice_controls_validate_bindings_and_events() {
    let source = r#"export component Demo inherits Window {
        in-out property <int> quantity: 2;
        in-out property <int> selection-index: 0;
        spin := SpinBox { value <-> root.quantity; edited(value) => { root.quantity = value; } }
        picker := ComboBox { model <- ["alpha"]; current-index <-> root.selection-index; selected(value) => {} }
    }"#;
    let compilation = compile(source, "selection.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.stringlist"));
    assert!(compilation.mlir.contains("\"xr.control_link\""));
    let bad = source.replace("edited(value)", "edited()");
    assert!(
        compile(&bad, "selection.xr")
            .err()
            .unwrap()
            .contains("expects one int parameter")
    );
    let bad = source.replace(
        "current-index <-> root.selection-index;",
        "current-index <-> root.selection-index; current-value: \"alpha\";",
    );
    assert!(
        compile(&bad, "selection.xr")
            .err()
            .unwrap()
            .contains("either current-index or current-value")
    );
}

#[test]
fn combo_submission_rules_are_typed_and_follow_the_draft() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> draft: "12,50";
            out property <bool> ready <- amount.acceptable-input;
            amount := ComboBox {
                editable <- true;
                input-type <- InputType.decimal;
                decimal-separator <- ",";
                minimum-value <- 10.0; maximum-value <- 25.0;
                minimum-length <- 2; maximum-length <- 5; decimals <- 2;
                edit-text <-> root.draft;
            }
        }
    "#;
    let compiled = compile(source, "combo_submission.xr").unwrap();
    assert!(compiled.mlir.contains("xr.text_accepts"));
    let conditional_model = source.replace(
        "edit-text <-> root.draft;",
        "edit-text <-> root.draft; model: root.ready ? [\"12,50\"] : [\"20,25\"];",
    );
    assert!(compile(&conditional_model, "combo_submission.xr").is_ok());
    for (from, to, expected) in [
        (
            "minimum-length <- 2",
            "minimum-length: true",
            "type mismatch",
        ),
        ("minimum-length <- 2", "acceptable-input: true", "read-only"),
        ("minimum-length <- 2", "submit-when: root.ready", "cyclic"),
    ] {
        let error = compile(&source.replace(from, to), "combo_submission.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let text_cycle = source.replace(
        "edit-text <-> root.draft",
        "edit-text: root.ready ? \"yes\" : \"no\"",
    );
    let error = compile(&text_cycle, "combo_submission.xr").err().unwrap();
    assert!(error.contains("cyclic"), "{error}");
}
