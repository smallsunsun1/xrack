use super::*;

#[test]
fn editor_insets_and_placeholder_colors_complete_with_correct_types() {
    for kind in [
        "TextInput",
        "LineEdit",
        "TextArea",
        "SearchField",
        "ComboBox",
    ] {
        let padded = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ padding-| }} }}"
        ));
        for side in ["left", "right", "top", "bottom"] {
            let property = format!("padding-{side}");
            assert!(
                padded
                    .iter()
                    .any(|item| item["label"] == property && item["detail"] == "length"),
                "{kind}: {padded:?}"
            );
        }
        let ink = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ placeholder-text-c| }} }}"
        ));
        assert!(
            ink.iter()
                .any(|item| item["label"] == "placeholder-text-color" && item["detail"] == "color"),
            "{kind}: {ink:?}"
        );
    }
    let invalid =
        complete_at("component App inherits Window { Rectangle { placeholder-text-c| } }");
    assert!(
        !invalid
            .iter()
            .any(|item| item["label"] == "placeholder-text-color")
    );
}

#[test]
fn password_presentation_is_typed_and_limited_to_single_line_editors() {
    for (kind, available) in [
        ("TextInput", true),
        ("LineEdit", true),
        ("ComboBox", true),
        ("TextArea", false),
        ("SearchField", false),
        ("Rectangle", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ password-| }} }}"
        ));
        for (property, ty) in [
            ("password-character", "string"),
            ("password-mask-delay", "int"),
        ] {
            assert_eq!(
                items
                    .iter()
                    .any(|item| item["label"] == property && item["detail"] == ty),
                available,
                "{kind} {property}: {items:?}"
            );
        }
    }
}

#[test]
fn single_line_text_editors_complete_the_string_input_mask() {
    for (kind, available) in [
        ("TextInput", true),
        ("LineEdit", true),
        ("TextArea", false),
        ("ComboBox", true),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ input-m| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "input-mask" && item["detail"] == "string"),
            available,
            "{items:?}",
        );
    }
}

#[test]
fn keyboard_assistance_completes_and_checks_editor_properties() {
    for source in [
        "component App inherits Window { TextArea { keyboard-capitalization: |",
        "component App inherits Window { LineEdit { keyboard-capitalization: KeyboardCapitalization.|",
    ] {
        let values = complete_at(source);
        for mode in ["auto", "none", "words", "sentences", "characters"] {
            assert!(
                values.iter().any(|item| item["label"] == mode),
                "{values:?}"
            );
        }
    }
    let props = complete_at("component App inherits Window { SearchField { |");
    for name in ["auto-correct", "spell-check"] {
        assert!(
            props
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "bool"),
            "{props:?}"
        );
    }
    let source = "component App inherits Window { TextArea { keyboard-capitalization <- words; auto-correct <- false; spell-check <- true; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("TextArea", "Rectangle");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(report[URI].iter().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("keyboard-capitalization"))
    }));
}

#[test]
fn keyboard_navigation_completes_only_on_text_editors() {
    for (kind, available) in [
        ("TextArea", true),
        ("SearchField", true),
        ("Rectangle", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ keyboard-n|"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "keyboard-navigation" && item["detail"] == "bool"),
            available,
            "{items:?}"
        );
    }

    let source = "component App inherits Window { TextArea { keyboard-navigation <- true; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("true", "3");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn return_key_hints_complete_with_or_without_enum_qualification() {
    for source in [
        "component App inherits Window { LineEdit { return-key: |",
        "component App inherits Window { TextInput { return-key: ReturnKey.|",
    ] {
        let values = complete_at(source);
        for mode in ["auto", "next", "done", "go", "send", "search", "previous"] {
            assert!(
                values.iter().any(|item| item["label"] == mode),
                "{values:?}"
            );
        }
    }
    let valid = "component App inherits Window { LineEdit { return-key <- ReturnKey.send; } TextInput { return-key <- go; } ComboBox { editable <- true; return-key <- search; } LineEdit { return-key <- previous; } }";
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = valid.replace("LineEdit", "TextArea");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(report[URI].iter().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("return-key"))
    }));
}

#[test]
fn input_purpose_completion_and_diagnostics_follow_single_line_editors() {
    let property = complete_at("component App inherits Window { LineEdit { input-pu|");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "input-purpose" && item["detail"] == "inputpurpose")
    );
    for source in [
        "component App inherits Window { LineEdit { input-purpose: |",
        "component App inherits Window { ComboBox { editable: true; input-purpose: InputPurpose.|",
    ] {
        let values = complete_at(source);
        for purpose in [
            "auto",
            "username",
            "current-password",
            "new-password",
            "one-time-code",
            "email",
            "tel",
            "name",
            "given-name",
            "middle-name",
            "family-name",
            "street-address",
            "address-line1",
            "address-line2",
            "address-city",
            "address-region",
            "postal-code",
            "country-name",
            "address-sublocality",
        ] {
            assert!(
                values.iter().any(|item| item["label"] == purpose),
                "{source}: {values:?}"
            );
        }
    }
    let valid = "component App inherits Window { LineEdit { input-type <- email; input-purpose <- email; } }";
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = valid
        .replace("LineEdit", "TextArea")
        .replace("input-type <- email;", "");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(report[URI].iter().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("input-purpose"))
    }));
}

#[test]
fn contact_input_modes_complete_in_both_enum_forms() {
    for source in [
        "component App inherits Window { LineEdit { input-type: |",
        "component App inherits Window { TextInput { input-type: InputType.|",
        "component App inherits Window { ComboBox { editable: true; input-type: |",
    ] {
        let values = complete_at(source);
        for mode in ["email", "url", "tel"] {
            assert!(
                values.iter().any(|item| item["label"] == mode),
                "{source}: {values:?}"
            );
        }
    }
    let source = "component App inherits Window { LineEdit { input-type <- email; } TextInput { input-type <- InputType.url; } LineEdit { input-type <- tel; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
}

#[test]
fn input_validity_is_completed_as_a_read_only_enum() {
    let property = complete_at(
        "component App inherits Window { editor := LineEdit {} out property <InputValidity> status: editor.input-v| }",
    );
    assert!(property.iter().any(
        |item| item["label"] == "input-validity" && item["detail"] == "read-only InputValidity"
    ));
    let values = complete_at(
        "component App inherits Window { in property <InputValidity> status: InputValidity.| }",
    );
    for expected in ["invalid", "intermediate", "acceptable"] {
        assert!(
            values.iter().any(|item| item["label"] == expected),
            "{values:?}"
        );
    }
    let binding = complete_at("component App inherits Window { TextArea { input-v| } }");
    assert!(!binding.iter().any(|item| item["label"] == "input-validity"));
}

#[test]
fn pattern_validation_completes_the_binding_and_reports_bad_patterns() {
    for kind in ["TextInput", "LineEdit", "TextArea", "TextEdit", "ComboBox"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ input-pa| }} }}"
        ));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "input-pattern" && item["detail"] == "string"),
            "{kind}: {items:?}"
        );
    }
    let source = r#"component App inherits Window { LineEdit { input-pattern <- "["; } }"#;
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report[URI].iter().any(|diagnostic| {
        diagnostic["message"]
            .as_str()
            .is_some_and(|message| message.contains("invalid input-pattern"))
    }));
}

#[test]
fn text_editing_commands_complete_with_typed_arguments() {
    let prefix = "component App inherits Window { editor := LineEdit {} button := Button { clicked => { editor.";
    let items = complete_at(&format!("{prefix}replace-t|"));
    assert!(items.iter().any(|item| item["label"] == "replace-text"));
    let line = format!("{prefix}replace-text(0, 3, ");
    let signature = completion::signature_help(&line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "replace-text(start: int, end: int, text: string)"
    );
    let rich = complete_at(&format!("{prefix}replace-t|").replace("LineEdit", "StyledText"));
    assert!(!rich.iter().any(|item| item["label"] == "replace-text"));
}

#[test]
fn selection_colors_complete_as_colors_on_text_selection_controls() {
    for (kind, supported) in [
        ("LineEdit", true),
        ("TextArea", true),
        ("SearchField", true),
        ("ComboBox", true),
        ("StyledText", true),
        ("Label", false),
    ] {
        for property in ["selection-color", "selected-text-color"] {
            let items = complete_at(&format!(
                "component App inherits Window {{ {kind} {{ {property}| }} }}"
            ));
            assert_eq!(
                items
                    .iter()
                    .any(|item| item["label"] == property && item["detail"] == "color"),
                supported,
                "{kind}.{property}: {items:?}",
            );
        }
    }
}

#[test]
fn styled_text_completes_read_only_selection_operations() {
    let props = complete_at("component App inherits Window { StyledText { selecta| } }");
    assert!(
        props
            .iter()
            .any(|item| item["label"] == "selectable" && item["detail"] == "bool")
    );
    let methods = complete_at(
        "component App inherits Window { doc := StyledText {} button := Button { clicked => { doc.|",
    );
    for expected in ["select-word", "copy", "selected-text"] {
        assert!(
            methods.iter().any(|item| item["label"] == expected),
            "{expected}: {methods:?}"
        );
    }
    assert!(
        !methods
            .iter()
            .any(|item| item["label"] == "cut" || item["label"] == "paste")
    );
}

#[test]
fn text_view_reads_and_point_queries_complete_only_on_compatible_items() {
    for (kind, prefix, expected) in [
        ("TextArea", "preedit-", "preedit-text"),
        ("TextEdit", "cursor-rec", "cursor-rectangle"),
        ("TextArea", "get-fo", "get-formatted-text"),
        ("TextInput", "display-", "display-text"),
        ("SearchField", "get-te", "get-text"),
        ("LineEdit", "position-a", "position-at"),
        ("ComboBox", "position-to-", "position-to-rectangle"),
        ("StyledText", "link-a", "link-at"),
        ("TextArea", "link-a", "link-at"),
        ("TextEdit", "hovered-", "hovered-link"),
        ("StyledText", "hovered-", "hovered-link"),
        ("Label", "line-co", "line-count"),
        ("Text", "trun", "truncated"),
    ] {
        let items = complete_at(&format!(
            "component Demo inherits Window {{ f := {kind} {{}} out property <int> n <- f.{prefix}|"
        ));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{kind}.{expected} {items:?}"
        );
    }
    let handlers = complete_at("component Demo inherits Window { StyledText { link-h|");
    assert!(
        handlers
            .iter()
            .any(|item| item["label"] == "link-hovered"
                && item["detail"] == "event handler (string)")
    );
    let unrelated =
        complete_at("component Demo inherits Window { f := Button {} out property <int> n <- f.|");
    assert!(!unrelated.iter().any(|item| matches!(
        item["label"].as_str(),
        Some("position-at" | "preedit-text" | "get-text" | "line-count")
    )));
    let call = "component Demo inherits Window { f := TextArea {} out property <int> n <- f.position-at(1px, ";
    let help = completion::signature_help(call, (0, call.len()), None);
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|s| s.contains("position-at(x: length, y: length)")),
        "{help}"
    );
    assert_eq!(help["activeParameter"], 1);
    let valid = r#"export component App inherits Window {
        f := TextArea { text: "山"; }
        out property <bounds2d> box <- f.position-to-rectangle(f.text-length);
        out property <length> caret-y <- f.cursor-rectangle.min.y;
        out property <string> draft <- f.get-text(0, f.cursor-offset);
    }"#;
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.is_empty(), "{report:?}");
    for invalid in [
        valid.replace("f.text-length", "1px"),
        valid.replace("text:", "display-text:"),
        valid
            .replace("f.get-text(0, f.cursor-offset)", "f.link-at(0px, 1px)")
            .replace("TextArea", "LineEdit"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn document_revision_is_an_integer_on_editors_and_selectable_text() {
    for kind in [
        "TextArea",
        "TextEdit",
        "LineEdit",
        "TextInput",
        "SearchField",
        "ComboBox",
        "StyledText",
        "Label",
        "Button",
    ] {
        let items = complete_at(&format!(
            "component Demo inherits Window {{ {kind} {{ document-rev| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "document-revision" && item["detail"] == "int"),
            !matches!(kind, "Label" | "Button"),
            "{kind}"
        );
    }
}

#[test]
fn persistent_selection_completes_on_text_editors() {
    for (kind, supported) in [
        ("TextArea", true),
        ("LineEdit", true),
        ("ComboBox", true),
        ("Label", false),
    ] {
        let choices = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ persistent-sel| }} }}"
        ));
        assert_eq!(
            choices
                .iter()
                .any(|item| item["label"] == "persistent-selection" && item["detail"] == "bool"),
            supported
        );
    }
}

#[test]
fn editors_offer_overwrite_and_select_word_with_signature() {
    let properties = complete_at("component Demo inherits Window { TextArea { overwr| } }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "overwrite-mode" && item["detail"] == "bool")
    );
    let other = complete_at("component Demo inherits Window { Button { overwr| } }");
    assert!(!other.iter().any(|item| item["label"] == "overwrite-mode"));
    let line = "component Demo inherits Window { editor := TextEdit {} Button { clicked => { editor.select-w";
    let items = complete_at(&format!("{line}|"));
    assert!(items.iter().any(|item| item["label"] == "select-word"));
    let call = format!("{line}ord(");
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(help["signatures"][0]["label"], "select-word()");
}

#[test]
fn text_editors_complete_mouse_selection_modes() {
    for kind in [
        "TextInput",
        "LineEdit",
        "TextEdit",
        "TextArea",
        "SearchField",
        "ComboBox",
        "Button",
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ mouse-sel| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "mouse-selection-mode"),
            kind != "Button",
            "{kind}: {items:?}"
        );
    }
    for qualifier in ["", "MouseSelectionMode."] {
        let variants = complete_at(&format!(
            "component App inherits Window {{ LineEdit {{ mouse-selection-mode: {qualifier}| }} }}"
        ));
        for variant in ["characters", "words", "caret"] {
            assert!(
                variants.iter().any(|item| item["label"] == variant),
                "{variants:?}"
            );
        }
    }
}

#[test]
fn text_submission_completes_rules_and_read_only_status() {
    let items = complete_at("component App inherits Window { entry := LineEdit { | } }");
    for property in ["minimum-length", "submit-when"] {
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "acceptable-input"));

    let items = complete_at(
        "component App inherits Window { entry := LineEdit {} Button { enabled: entry.| } }",
    );
    let status = items
        .iter()
        .find(|item| item["label"] == "acceptable-input")
        .unwrap();
    assert!(
        status["detail"]
            .as_str()
            .unwrap()
            .contains("read-only bool")
    );

    let items = complete_at("component App inherits Window { Rectangle { | } }");
    assert!(!items.iter().any(|item| item["label"] == "submit-when"));
}

#[test]
fn text_view_accessible_labels_complete_only_stable_static_text_targets() {
    for kind in [
        "TextArea",
        "TextEdit",
        "LineEdit",
        "TextInput",
        "SearchField",
        "ComboBox",
    ] {
        let items = complete_at(&format!(
            "component Demo inherits Window {{ {kind} {{ cursor-|"
        ));
        for (name, ty) in [
            ("cursor-visible", "bool"),
            ("cursor-color", "color"),
            ("cursor-width", "length"),
        ] {
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == name && item["detail"] == ty),
                "{kind}.{name}"
            );
        }
        assert!(!items.iter().any(|item| item["label"] == "cursor-rectangle"));
        let items = complete_at(&format!(
            "component Demo inherits Window {{ {kind} {{ selection-|"
        ));
        for (name, ty) in [
            ("selection-handle-radius", "length"),
            ("selection-handle-color", "color"),
            ("selection-magnification", "float"),
        ] {
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == name && item["detail"] == ty),
                "{kind}.{name}"
            );
        }
    }
    let source = "component Demo inherits Window { title := Label {} note := StyledText {} other := Button {} input := TextInput { accessible-labelled-by: | } }";
    let items = complete_at(source);
    for id in ["title", "note"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == id && item["detail"] == "accessible label"),
            "{id}: {items:?}"
        );
    }
    assert!(
        !items
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("input" | "other")))
    );
    let items = complete_at("component Demo inherits Window { Text { accessible-i|");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "accessible-ignored" && item["detail"] == "bool")
    );
    let valid = source.replace('|', "title;");
    let report = analysis::analyze(URI, &valid, None).diagnostics;
    assert!(report.is_empty(), "{report:?}");
    for id in ["other", "input", "missing", "\"title\""] {
        let invalid = source.replace('|', &format!("{id};"));
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{id}"
        );
    }
}

#[test]
fn rich_text_marks_and_clipboard_are_scoped_to_rich_surfaces() {
    for kind in [
        "TextArea",
        "TextEdit",
        "StyledText",
        "TextInput",
        "LineEdit",
        "Label",
        "SearchField",
    ] {
        let supported = matches!(kind, "TextArea" | "TextEdit" | "StyledText");
        let bindings = complete_at(&format!("component Demo inherits Window {{ {kind} {{ |"));
        for (name, ty) in [
            ("copy-with-formatting", "bool"),
            ("link-color", "color"),
            ("link-activated", "event handler (string)"),
            ("link-hovered", "event handler (string)"),
        ] {
            assert_eq!(
                bindings
                    .iter()
                    .any(|i| i["label"] == name && i["detail"] == ty),
                supported,
                "{kind}.{name}"
            );
        }
        let reads = complete_at(&format!(
            "component Demo inherits Window {{ field := {kind} {{}} out property <CheckState> mark <- field.|"
        ));
        for name in [
            "selection-bold",
            "selection-italic",
            "selection-underline",
            "selection-strikethrough",
            "selection-overline",
            "selection-monospace",
            "selection-superscript",
            "selection-subscript",
            "selection-font-family-state",
            "selection-font-size-state",
            "selection-text-color-state",
            "selection-text-background-state",
            "selection-font-weight-state",
            "selection-word-spacing-state",
            "selection-letter-spacing-state",
            "selection-font-variations-state",
            "selection-font-features-state",
        ] {
            assert_eq!(
                reads.iter().any(|i| i["label"] == name
                    && i["detail"]
                        .as_str()
                        .is_some_and(|ty| ty.eq_ignore_ascii_case("read-only CheckState"))),
                supported,
                "{kind}.{name}"
            );
            assert!(
                !bindings.iter().any(|i| i["label"] == name),
                "{kind}.{name}"
            );
        }
    }
}

#[test]
fn text_view_live_markup_has_typed_signatures_and_diagnostics() {
    for (member, signature) in [
        ("to-html", "Strings.to-html(value: styled-text) -> string"),
        (
            "to-markdown",
            "Strings.to-markdown(value: styled-text) -> string",
        ),
        (
            "table",
            "Strings.table(rows: int, columns: int) -> styled-text",
        ),
        (
            "inline-image",
            "Strings.inline-image(source: image, description: string, width: length, height: length) -> styled-text",
        ),
        (
            "text-with-alternatives",
            "Strings.text-with-alternatives(value: styled-text) -> string",
        ),
        (
            "from-html",
            "Strings.from-html(text: string) -> styled-text",
        ),
        (
            "from-markdown",
            "Strings.from-markdown(text: string) -> styled-text",
        ),
        (
            "plain-text",
            "Strings.plain-text(value: styled-text) -> string",
        ),
    ] {
        let call = format!(
            "component App inherits Window {{ property <styled-text> body <- Strings.{member}("
        );
        let help = completion::signature_help(&call, (0, call.len()), None);
        assert_eq!(help["signatures"][0]["label"], signature);
        let items =
            complete_at("component App inherits Window { property <styled-text> body <- Strings.|");
        assert!(items.iter().any(|item| item["label"] == member), "{member}");
    }
    let source = r#"export component App inherits Window {
        in property <string> input;
        property <styled-text> rich <- Strings.from-html(root.input);
        field := TextArea {
            text <- Strings.plain-text(root.rich);
            styled-content <- root.rich;
        }
        StyledText { text <- field.get-formatted-text(0, field.text-length); }
    }"#;
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.is_empty(), "{report:?}");
    for bad in [
        source.replace("from-html(root.input)", "from-html(true)"),
        source.replace(
            "from-html(root.input)",
            "inline-image(root.input, root.input, 12px, 9px)",
        ),
        source.replace(
            "plain-text(root.rich)",
            "text-with-alternatives(root.input)",
        ),
        source.replace("plain-text(root.rich)", "plain-text(root.input)"),
        source.replace("get-formatted-text", "get-text"),
    ] {
        assert!(!analysis::analyze(URI, &bad, None).diagnostics.is_empty());
    }
}

#[test]
fn single_line_editors_complete_numeric_validation_bindings() {
    let items = complete_at("component App inherits Window { TextInput { | } }");
    for (property, ty) in [
        ("minimum-value", "float"),
        ("maximum-value", "float"),
        ("decimals", "int"),
    ] {
        let binding = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(binding["detail"], ty);
    }
    let items = complete_at("component App inherits Window { TextArea { | } }");
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "minimum-value" || item["label"] == "decimals")
    );
}

#[test]
fn editor_selection_completions_offer_read_only_offsets_and_text() {
    let items = complete_at(
        "component App inherits Window { entry := LineEdit {} Text { text: entry.| } }",
    );
    for (property, ty) in [
        ("cursor-offset", "int"),
        ("selection-start-offset", "int"),
        ("selection-end-offset", "int"),
        ("selected-text", "string"),
    ] {
        let item = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(item["detail"], format!("read-only {ty}"));
    }
    let items = complete_at("component App inherits Window { LineEdit { | } }");
    assert!(!items.iter().any(|item| item["label"] == "selected-text"));
}

#[test]
fn editor_command_availability_completes_as_read_only() {
    let items = complete_at(
        "component App inherits Window { entry := TextEdit {} Button { enabled: entry.| } }",
    );
    for property in ["can-undo", "can-redo", "can-copy", "can-cut"] {
        let item = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(item["detail"], "read-only bool");
    }
    let items = complete_at("component App inherits Window { TextEdit { | } }");
    assert!(!items.iter().any(|item| item["label"] == "can-undo"));
}

#[test]
fn formatted_commands_require_a_writable_styled_owner_and_typed_arguments() {
    for kind in ["TextEdit", "TextArea"] {
        for (setup, enabled) in [
            ("styled-content <-> root.note;", true),
            ("styled-content <- root.note;", false),
            ("", false),
        ] {
            let prefix = format!(
                "component Doc inherits Window {{ property <styled-text> note; body := {kind} {{ {setup}"
            );
            let bindings = complete_at(&format!("{prefix} | }} }}"));
            let aliases = complete_at(&format!(
                "{prefix} }} in-out property <string> alias <-> body.|; }}"
            ));
            assert_eq!(
                aliases.iter().any(|item| item["label"] == "text"),
                !enabled,
                "{setup}"
            );
            for (name, available) in [
                ("text", !enabled),
                ("input-mask", false),
                ("paste-with-formatting", enabled),
                ("styled-edited", enabled),
            ] {
                assert_eq!(
                    bindings.iter().any(|i| i["label"] == name),
                    available,
                    "{kind}.{name} {setup}"
                );
            }
            let prefix = format!("{prefix} }} Button {{ clicked => {{ body.");
            let methods = complete_at(&format!("{prefix}| }} }} }}"));
            for name in [
                "toggle-bold",
                "toggle-italic",
                "toggle-underline",
                "toggle-strikethrough",
                "toggle-overline",
                "toggle-monospace",
                "set-text-color",
                "reset-text-color",
                "set-text-background",
                "reset-text-background",
                "set-font-size",
                "set-font-family",
                "reset-font-size",
                "reset-font-family",
                "toggle-superscript",
                "toggle-subscript",
                "set-heading-level",
                "set-link",
                "insert-table-row",
                "remove-table-row",
                "insert-table-column",
                "remove-table-column",
                "toggle-table-header",
                "remove-table",
                "select-previous-cell",
                "select-next-cell",
                "remove-link",
                "duplicate-selection",
                "set-paragraph-space-before",
                "set-paragraph-space-after",
                "set-font-weight",
                "reset-font-weight",
                "set-letter-spacing",
                "reset-letter-spacing",
                "set-word-spacing",
                "reset-word-spacing",
                "set-font-features",
                "reset-font-features",
                "set-font-variations",
                "reset-font-variations",
                "merge-cell-right",
                "merge-cell-down",
                "split-cell",
                "set-table-width",
                "set-table-width-percent",
                "reset-table-width",
                "set-column-width",
                "set-column-width-percent",
                "reset-column-width",
                "set-cell-padding",
                "reset-cell-padding",
                "set-cell-spacing",
                "set-cell-vertical-alignment",
                "set-table-border-width",
                "set-table-border-color",
                "reset-table-border-color",
                "set-paragraph-margin-left",
                "set-paragraph-margin-right",
                "set-first-line-indent",
                "set-paragraph-line-height",
                "set-paragraph-line-height-factor",
                "reset-paragraph-line-height",
                "set-quote-depth",
                "set-paragraph-background",
                "reset-paragraph-background",
                "insert-horizontal-rule",
                "set-paragraph-alignment",
                "set-paragraph-direction",
                "reset-paragraph-direction",
                "reset-paragraph-alignment",
                "set-bulleted-list",
                "set-task-list",
                "set-numbered-list",
                "toggle-task",
                "indent-list",
                "outdent-list",
                "clear-list",
                "insert-formatted-text",
                "clear-formatting",
            ] {
                assert_eq!(
                    methods.iter().any(|i| i["label"] == name),
                    enabled,
                    "{kind}.{name} {setup}"
                );
            }
            let call = format!("{prefix}insert-formatted-text(");
            let info = completion::signature_help(&call, (0, call.len()), None);
            assert_eq!(
                info["signatures"][0]["label"] == "insert-formatted-text(fragment: styled-text)",
                enabled,
                "{info}"
            );
            for (method, signature) in [
                ("set-font-family", "set-font-family(family: string)"),
                ("set-font-size", "set-font-size(size: length)"),
            ] {
                let call = format!("{prefix}{method}(");
                let info = completion::signature_help(&call, (0, call.len()), None);
                assert_eq!(
                    info["signatures"][0]["label"] == signature,
                    enabled,
                    "{kind} {info}"
                );
            }
        }
    }
    let valid = r#"export component Doc inherits Window {
        in-out property <styled-text> note: @markdown("**North**");
        field := TextEdit {styled-content <-> root.note; paste-with-formatting:true;}
        public function toggle() {field.toggle-bold();field.set-text-color(#123456);field.insert-formatted-text(root.note);}
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for bad in [
        valid.replace(" <-> ", " <- "),
        valid.replace("paste-with-formatting:true;", r#"text:"conflict";"#),
        valid.replace("root.note);", "true);"),
        valid.replace("#123456", "false"),
        valid.replace("toggle-bold()", "toggle-bold(1)"),
    ] {
        assert!(
            !analysis::analyze(URI, &bad, None).diagnostics.is_empty(),
            "{bad}"
        );
    }
}
