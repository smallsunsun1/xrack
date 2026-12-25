use super::*;

#[test]
fn push_button_click_completes_in_callbacks_and_has_a_signature() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let prefix = format!(
            "component App inherits Window {{ target := {kind} {{}} trigger := Button {{ clicked => {{ target."
        );
        let items = complete_at(&format!("{prefix}| }} }} }}"));
        for name in ["click", "animate-click", "toggle"] {
            assert!(items.iter().any(|item| item["label"] == name));
            let line = format!("{prefix}{name}(");
            let signature = completion::signature_help(&line, (0, line.len()), None);
            assert_eq!(signature["signatures"][0]["label"], format!("{name}()"));
        }
    }
    let value = complete_at(
        "component App inherits Window { target := Button {} out property <bool> result: target.| }",
    );
    assert!(!value.iter().any(|item| item["label"] == "click"));
    assert!(!value.iter().any(|item| item["label"] == "toggle"));
}

#[test]
fn button_appearance_flags_complete_for_controls_and_visual_states() {
    for kind in [
        "Button",
        "ToolButton",
        "RoundButton",
        "DelayButton",
        "DialogButton",
        "StandardButton",
    ] {
        let members = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        for name in ["primary", "flat"] {
            assert!(
                members
                    .iter()
                    .any(|item| item["label"] == name && item["detail"] == "bool"),
                "{kind}.{name}"
            );
        }
    }
    let state = complete_at(
        "component App inherits Window { Button { states [ normal when true: { fla| } ] } }",
    );
    assert!(state.iter().any(|item| item["label"] == "flat"));
}

#[test]
fn button_display_completes_members_and_enum_values() {
    for kind in ["Button", "ToolButton", "RoundButton", "DelayButton"] {
        let source = format!("component App inherits Window {{ {kind} {{ | }} }}");
        let members = complete_at(&source);
        for property in [
            "display",
            "spacing",
            "colorize-icon",
            "ButtonContent",
            "ControlBackground",
        ] {
            assert!(
                members.iter().any(|item| item["label"] == property),
                "{kind}.{property}"
            );
        }
        let source =
            format!("component App inherits Window {{ {kind} {{ display: ButtonDisplay.| }} }}");
        let values = complete_at(&source);
        for value in [
            "icon-only",
            "text-only",
            "text-beside-icon",
            "text-under-icon",
        ] {
            assert!(
                values.iter().any(|item| item["label"] == value),
                "{kind}.{value}"
            );
        }
    }
}

#[test]
fn push_button_group_completion_finds_component_local_groups() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ choices := ButtonGroup {{}} flags := ButtonGroup {{ exclusive: false; }} command := Action {{}} picker := {kind} {{ group: | }} }}"
        ));
        for name in ["choices", "flags"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind}.{name}"
            );
        }
        assert!(!items.iter().any(|item| item["label"] == "command"));
    }
}

#[test]
fn push_buttons_complete_checkable_state_and_toggle_handler() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ pin := {kind} {{ | }} }}"
        ));
        for name in ["checkable", "checked", "toggled"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind}.{name}"
            );
        }
    }
}

#[test]
fn push_buttons_complete_repeat_timing_bindings() {
    for kind in ["Button", "RoundButton", "ToolButton"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ auto-re|"
        ));
        for name in ["auto-repeat", "auto-repeat-delay", "auto-repeat-interval"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind} {name}"
            );
        }
    }
    let options = complete_at("component App inherits Window { CheckBox { auto-re|");
    assert!(
        !options
            .iter()
            .any(|item| item["label"] == "auto-repeat-interval")
    );
}

#[test]
fn push_buttons_complete_press_and_hold_handler_and_interval() {
    for kind in ["Button", "RoundButton", "ToolButton", "TouchArea"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ press-and-|"
        ));
        for name in ["press-and-hold", "press-and-hold-interval"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind} {name}"
            );
        }
    }
    let options = complete_at("component App inherits Window { CheckBox { press-and-|");
    assert!(!options.iter().any(|item| item["label"] == "press-and-hold"));
}

#[test]
fn double_click_completion_includes_push_buttons_and_touch_areas() {
    for kind in ["Button", "RoundButton", "ToolButton", "TouchArea"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ target := {kind} {{ double-cl|"
        ));
        assert!(
            items.iter().any(|item| item["label"] == "double-clicked"),
            "{kind}"
        );
    }
    let items = complete_at("component App inherits Window { target := CheckBox { double-cl|");
    assert!(!items.iter().any(|item| item["label"] == "double-clicked"));
}

#[test]
fn button_pressed_completes_as_a_read_only_binding() {
    let reads = complete_at(
        "component App inherits Window { button := Button {} out property <bool> down: button.pre|",
    );
    assert!(reads.iter().any(|item| item["label"] == "pressed"));
    let writes = complete_at("component App inherits Window { button := Button { pre|");
    assert!(
        !writes
            .iter()
            .any(|item| item["label"] == "pressed" && item["kind"] == 10)
    );
}

#[test]
fn button_checked_completes_in_an_expression_and_as_a_binding() {
    for kind in ["Button", "RoundButton", "ToolButton"] {
        let reads = complete_at(&format!(
            "component App inherits Window {{ button := {kind} {{}} out property <bool> selected: button.che|"
        ));
        assert!(
            reads.iter().any(|item| item["label"] == "checked"),
            "{kind}"
        );
        let bindings = complete_at(&format!("component App inherits Window {{ {kind} {{ che|"));
        assert!(
            bindings.iter().any(|item| item["label"] == "checked"),
            "{kind}"
        );
    }
    let rows = complete_at(
        "component App inherits Window { for label in [\"item\"]: RoundButton { checkable: true; text: self.che|",
    );
    assert!(
        rows.iter().any(|item| item["label"] == "checked"),
        "{rows:?}"
    );
}

#[test]
fn range_controls_complete_normalized_positional_reads() {
    for (kind, prefix, property) in [
        ("Slider", "visual-p", "visual-position"),
        ("Dial", "pos", "position"),
        ("RangeSlider", "upper-visual-p", "upper-visual-position"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ slider := {kind} {{}} Label {{ text: slider.{prefix}|"
        ));
        assert!(
            items.iter().any(|item| item["label"] == property
                && item["detail"] == "read-only float · normalized position"),
            "{items:?}"
        );
    }
}

#[test]
fn numeric_controls_offer_typed_committed_values() {
    for (kind, prefix, property, ty) in [
        ("Slider", "val", "value", "float"),
        ("Dial", "val", "value", "float"),
        ("SpinBox", "val", "value", "int"),
        ("RangeSlider", "upper-v", "upper-value", "float"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ editor := {kind} {{}} Label {{ text: editor.{prefix}|"
        ));
        assert!(
            items.iter().any(
                |item| item["label"] == property && item["detail"] == format!("committed {ty}")
            ),
            "{items:?}"
        );
    }
}

#[test]
fn radio_options_offer_checked_from_their_group_or_delegate() {
    for source in [
        "component App inherits Window { RadioGroup { choice := RadioButton {} } Label { text: choice.che|",
        "component App inherits Window { RadioGroup { for name in names: RadioButton { color: self.che|",
        "component App inherits Window { ListView { for item in rows: RadioDelegate { background: self.che|",
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == "checked"),
            "{source}: {items:?}"
        );
    }
}

#[test]
fn toggle_states_complete_with_their_effective_property_types() {
    for (control, property, ty) in [
        ("CheckBox", "check-state", "checkstate"),
        ("CheckBox", "checked", "bool"),
        ("Switch", "checked", "bool"),
    ] {
        let source = format!(
            "component App inherits Window {{ toggle := {control} {{}} Label {{ text: toggle.che|"
        );
        let items = complete_at(&source);
        assert!(
            items.iter().any(
                |item| item["label"] == property && item["detail"] == format!("effective {ty}")
            ),
            "{items:?}"
        );
    }
    let rows = complete_at(
        "component App inherits Window { ListView { for row in rows: CheckDelegate { toggled => { self.che|",
    );
    assert!(
        rows.iter().any(|item| item["label"] == "check-state"),
        "{rows:?}"
    );
}

#[test]
fn tumbler_completion_uses_the_record_value_role_type() {
    let source = r#"
        struct Entry { label: string, key: int }
        component App inherits Window {
            in-out property <[Entry]> choices;
            in-out property <int> chosen: 2;
            wheel := Tumbler {
                model <- root.choices;
                text-role <- "label";
                value-role <- "key";
                current-value <-> root.chosen;
                value-selected(value) => { root.chosen = value; }
            }
            Text { text <- wheel.current-text; }
        }
    "#;
    let analyzed = analysis::analyze(URI, source, None);
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );

    let detail = |items: &[Value], label| {
        items
            .iter()
            .find(|item| item["label"] == label)
            .map(|item| item["detail"].clone())
    };
    let bindings = complete_at(&source.replace("current-value <-> root.chosen;", "cur|"));
    assert_eq!(detail(&bindings, "current-value"), Some(json!("int")));
    assert_eq!(detail(&bindings, "current-text"), None);
    let usage = complete_at(&source.replace("wheel.current-text", "wheel.curr|"));
    assert_eq!(
        detail(&usage, "current-value"),
        Some(json!("effective int · model value-role"))
    );
    let handler = complete_at(&source.replace(
        "value-selected(value) => { root.chosen = value; }",
        "value-sel|",
    ));
    assert_eq!(
        detail(&handler, "value-selected"),
        Some(json!("event handler (int)"))
    );
}

#[test]
fn combo_option_data_has_model_field_completion_and_hover() {
    let source = "struct State { online: bool } struct Entry { title: string, state: State } component App inherits Window { in property <[Entry]> choices; ComboBox { model: root.choices; text-role: \"title\"; ComboOption { Label { text: option-data.| } } } }";
    let fields = complete_at(source);
    assert!(
        fields.iter().any(|item| item["label"] == "title"),
        "{fields:?}"
    );
    let nested = complete_at(&source.replace("option-data.|", "option-data.state.|"));
    assert!(
        nested.iter().any(|item| item["label"] == "online"),
        "{nested:?}"
    );
    let hover = request_at(
        "textDocument/hover",
        URI,
        &source.replace("option-data.|", "option-da|ta.title;"),
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("Entry")),
        "{hover}"
    );
    let strings = complete_at(
        "component App inherits Window { ComboBox { model: [\"Hi\"]; ComboOption { Label { text: option-da|",
    );
    assert!(
        strings
            .iter()
            .any(|item| item["label"] == "option-data" && item["detail"] == "string"),
        "{strings:?}"
    );
}

#[test]
fn combo_option_completion_and_hover_use_the_template_scope() {
    assert!(
        complete_at("component App inherits Window { ComboBox { ComboOpt|")
            .iter()
            .any(|item| item["label"] == "ComboOption")
    );
    let options = complete_at(
        "component App inherits Window { ComboBox { ComboOption { Label { text: option-|",
    );
    for name in [
        "option-text",
        "option-index",
        "option-enabled",
        "option-selected",
        "option-highlighted",
    ] {
        assert!(options.iter().any(|item| item["label"] == name), "{name}");
    }
    let outside = complete_at("component App inherits Window { Label { text: option-|");
    assert!(!outside.iter().any(|item| item["label"] == "option-text"));
    let hover = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { ComboBox { ComboOption { Label { text: option-te|xt; } } } }",
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("string")),
        "{hover}"
    );
}

#[test]
fn combo_popup_commands_and_state_complete_on_the_receiver() {
    let methods = complete_at(
        "component App inherits Window { choice := ComboBox {} Button { clicked => { choice.| } } }",
    );
    for name in [
        "open-popup",
        "close-popup",
        "popup-open",
        "highlighted-index",
    ] {
        assert!(
            methods.iter().any(|item| item["label"] == name),
            "{name}: {methods:?}"
        );
    }
    let bindings = complete_at("component App inherits Window { ComboBox { highlight-| } }");
    assert!(
        !bindings
            .iter()
            .any(|item| item["label"] == "highlighted-index")
    );
}

#[test]
fn table_heading_offers_passive_artwork_and_combo_popup_accepts_editors() {
    let header = complete_at("component App inherits Window { TableView { TableColumn { |");
    assert!(header.iter().any(|item| item["label"] == "Label"));
    assert!(
        header
            .iter()
            .any(|item| item["label"] == "HorizontalLayout")
    );
    assert!(!header.iter().any(|item| item["label"] == "Button"));
    let popup = complete_at("component App inherits Window { ComboBox { ComboPopup { Sea|");
    assert!(popup.iter().any(|item| item["label"] == "SearchField"));
}

#[test]
fn combo_popup_completes_only_supported_properties() {
    assert!(
        complete_at("component App inherits Window { ComboBox { ComboPop|")
            .iter()
            .any(|item| item["label"] == "ComboPopup")
    );
    let inside = complete_at("component App inherits Window { ComboBox { ComboPopup { |");
    for property in [
        "row-height",
        "max-height",
        "padding",
        "scroll-indicator",
        "height",
        "spacing",
        "close-on-escape",
        "close-on-outside",
    ] {
        assert!(
            inside.iter().any(|item| item["label"] == property),
            "{property}"
        );
    }
    assert!(!inside.iter().any(|item| item["label"] == "x"));
}

#[test]
fn progress_bounds_complete_with_read_only_normalized_positions() {
    let properties = complete_at("component App inherits Window { ProgressIndicator { | } }");
    for name in ["minimum", "maximum", "progress"] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "float"),
            "{name}"
        );
    }
    assert!(
        !properties
            .iter()
            .any(|item| item["label"] == "visual-position")
    );
    let members = complete_at(
        "component App inherits Window { meter := ProgressIndicator {} Label { text: meter.| } }",
    );
    for name in ["position", "visual-position"] {
        assert!(
            members.iter().any(|item| item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("read-only float"))),
            "{name}"
        );
    }
}

#[test]
fn content_slot_and_control_parts_offer_contextual_completion() {
    for (text, expected) in [
        (
            "component Panel inherits VerticalLayout { @ch|",
            "@children",
        ),
        (
            "component Demo inherits Window { Button { ButtonCo|",
            "ButtonContent",
        ),
        (
            "component Demo inherits Window { Slider { SliderHa|",
            "SliderHandle",
        ),
        (
            "component Demo inherits Window { ProgressIndicator { ProgressTr|",
            "ProgressTrack",
        ),
        (
            "component Demo inherits Window { ProgressIndicator { ProgressFi|",
            "ProgressFill",
        ),
        (
            "component Demo inherits Window { CheckBox { ToggleInd|",
            "ToggleIndicator",
        ),
        (
            "component Demo inherits Window { RadioGroup { RadioButton { ToggleInd|",
            "ToggleIndicator",
        ),
        (
            "component Demo inherits Window { Switch { ToggleInd|",
            "ToggleIndicator",
        ),
        (
            "component Demo inherits Window { Switch { SwitchTh|",
            "SwitchThumb",
        ),
        (
            "component Demo inherits Window { ListView { for name in [\"one\"] : SwitchDelegate { SwitchTh|",
            "SwitchThumb",
        ),
        (
            "component Demo inherits Window { SpinBox { SpinUpInd|",
            "SpinUpIndicator",
        ),
        (
            "component Demo inherits Window { ComboBox { ComboInd|",
            "ComboIndicator",
        ),
        (
            "component Demo inherits Window { ComboBox { ComboCon|",
            "ComboContent",
        ),
        (
            "component Demo inherits Window { DoubleSpinBox { SpinDownInd|",
            "SpinDownIndicator",
        ),
        (
            "component Demo inherits Window { RangeSlider { RangeLowerH|",
            "RangeLowerHandle",
        ),
        (
            "component Demo inherits Window { RangeSlider { RangeUpperH|",
            "RangeUpperHandle",
        ),
        (
            "component Demo inherits Window { TabBar { TabButton { ButtonCo|",
            "ButtonContent",
        ),
        (
            "component Demo inherits Window { TreeView { for branch in root.branches : TreeRow { TreeDisc|",
            "TreeDisclosure",
        ),
    ] {
        assert!(
            complete_at(text)
                .iter()
                .any(|item| item["label"] == expected),
            "{text}"
        );
    }
    let hover = request_at(
        "textDocument/hover",
        URI,
        "component Panel inherits VerticalLayout { @child|ren }",
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("caller's scope")
    );
    assert!(
        !complete_at("component Demo inherits Window { CheckBox { SwitchTh|")
            .iter()
            .any(|item| item["label"] == "SwitchThumb")
    );
    assert!(
        !complete_at("component Demo inherits Window { TreeView { TreeDisc|")
            .iter()
            .any(|item| item["label"] == "TreeDisclosure")
    );
    assert!(
        !complete_at("component Demo inherits Window { ComboInd|")
            .iter()
            .any(|item| item["label"] == "ComboIndicator")
    );
    assert!(
        !complete_at("component Demo inherits Window { ComboCon|")
            .iter()
            .any(|item| item["label"] == "ComboContent")
    );
    let invalid = "component Panel inherits VerticalLayout { @children @children }";
    assert!(
        analysis::analyze(URI, invalid, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("only once")
    );
}

#[test]
fn combo_box_completes_submission_rules_and_read_only_status() {
    let items = complete_at("component App inherits Window { ComboBox { | } }");
    for property in [
        "input-type",
        "minimum-length",
        "maximum-length",
        "submit-when",
        "minimum-value",
        "maximum-value",
        "decimals",
        "decimal-separator",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{property}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "acceptable-input"));
    let status = complete_at(
        "component App inherits Window { amount := ComboBox {} Button { enabled: amount.acceptable-|",
    );
    assert!(
        status
            .iter()
            .any(|item| item["label"] == "acceptable-input"),
        "{status:?}"
    );
}

#[test]
fn combo_box_completes_effective_selection_and_editor_state() {
    let items = complete_at(
        "component App inherits Window { choice := ComboBox {} Text { text: choice.| } }",
    );
    for (name, detail) in [
        ("count", "effective int"),
        ("current-index", "effective int"),
        ("current-text", "effective string"),
        ("current-value", "effective value · model value-role"),
        ("edit-text", "effective string"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == detail),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn editing_finished_completion_offers_the_typed_handler() {
    for kind in ["TextInput", "LineEdit", "TextEdit", "TextArea", "ComboBox"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ editing-f| }} }}"
        ));
        let handler = items
            .iter()
            .find(|item| item["label"] == "editing-finished")
            .unwrap();
        assert_eq!(handler["detail"], "event handler (string, bool)");
    }
    let items = complete_at("component App inherits Window { Rectangle { editing-f| } }");
    assert!(!items.iter().any(|item| item["label"] == "editing-finished"));
}

#[test]
fn expander_offers_the_boolean_property_and_expansion_handler() {
    let items = complete_at("component App inherits Window { detail := Expander { expanded| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "expanded" && item["detail"] == "bool")
    );
    assert!(items.iter().any(|item| item["label"] == "expanded-changed"));
}

#[test]
fn time_field_helpers_and_popup_bounds_are_available_in_lsp() {
    for (prefix, name) in [
        ("par", "parse-iso"),
        ("is-", "is-valid-iso"),
        ("for", "format-iso"),
        ("in-", "in-range"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ out property <bool> allowed: Times.{prefix}| }}"
        ));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let items = complete_at("component App inherits Window { TimePickerPopup { maximum-t| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "maximum-time" && item["detail"] == "time")
    );
}

#[test]
fn date_field_builtins_complete_under_dates() {
    for (prefix, name) in [("par", "parse-iso"), ("is-s", "is-selectable")] {
        let items = complete_at(&format!(
            "component App inherits Window {{ out property <bool> allowed: Dates.{prefix}| }}"
        ));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn date_range_properties_and_day_cell_inputs_complete_with_types() {
    let items = complete_at("component App inherits Window { MonthGrid { highlight-| } }");
    for name in ["highlight-start", "highlight-end"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "date"),
            "{items:?}"
        );
    }
    let items =
        complete_at("component App inherits Window { MonthGrid { DayCell { visible: cell-| } } }");
    for name in ["cell-in-range", "cell-range-start", "cell-range-end"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn calendar_browsing_offers_typed_month_functions_and_grid_mode() {
    let items =
        complete_at("component App inherits Window { out property <[Date]> months: Dates.mon| }");
    for name in ["months", "month-index"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let items = complete_at("component App inherits Window { MonthGrid { fixed-| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "fixed-month" && item["detail"] == "bool")
    );
}

#[test]
fn only_date_selection_controls_offer_disabled_dates_and_weekdays() {
    for (kind, expected) in [
        ("Calendar", true),
        ("MonthGrid", true),
        ("DatePickerPopup", true),
        ("DayOfWeekRow", false),
        ("WeekNumberColumn", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ disabled-| }} }}"
        ));
        for (name, detail) in [
            ("disabled-weekdays", "intlist"),
            ("disabled-dates", "datelist"),
        ] {
            let item = items.iter().find(|item| item["label"] == name);
            assert_eq!(item.is_some(), expected, "{kind}: {items:?}");
            if let Some(item) = item {
                assert_eq!(item["detail"], detail);
            }
        }
    }
}

#[test]
fn radio_group_completes_read_only_focus_and_commands() {
    let read = complete_at(
        "component App inherits Window { options := RadioGroup {} out property <bool> active: options.| }",
    );
    assert!(
        read.iter()
            .any(|item| item["label"] == "has-focus" && item["detail"] == "read-only bool")
    );
    assert!(!read.iter().any(|item| item["label"] == "focus"));
    let binding = complete_at("component App inherits Window { options := RadioGroup { | } }");
    assert!(!binding.iter().any(|item| item["label"] == "has-focus"));
    let command = complete_at(
        "component App inherits Window { options := RadioGroup {} action := Button { clicked => { options.| } } }",
    );
    for name in ["focus", "clear-focus"] {
        assert!(command.iter().any(|item| item["label"] == name));
    }
    let line = "component App inherits Window { options := RadioGroup {} action := Button { clicked => { options.focus(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "focus()");
}

#[test]
fn radio_group_completes_options_in_conditional_and_repeated_declarations() {
    for prefix in ["", "if true: ", "for option in 3: ", "option := "] {
        let options = complete_at(&format!(
            "component App inherits Window {{ RadioGroup {{ {prefix}| }} }}"
        ));
        assert!(options.iter().any(|item| item["label"] == "RadioButton"));
        assert!(!options.iter().any(|item| item["label"] == "Button"));
    }
}

#[test]
fn repeated_button_handlers_complete_toggle_and_resolve_its_signature() {
    let text = "component App inherits Window { for item in 3: Button { checkable: false; clicked => { self.";
    let items = complete_at(&format!("{text}|"));
    assert!(
        items.iter().any(|item| item["label"] == "toggle"),
        "{items:?}"
    );
    assert!(
        !items
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("click" | "animate-click")))
    );
    let call = format!("{text}toggle(");
    let signature = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "toggle()");
}

#[test]
fn tumbler_completes_deceleration_and_read_only_motion() {
    let bindings = complete_at("component App inherits Window { Tumbler { | } }");
    assert!(
        bindings
            .iter()
            .any(|item| item["label"] == "flick-deceleration" && item["detail"] == "float")
    );
    assert!(!bindings.iter().any(|item| item["label"] == "moving"));
    let reads = complete_at(
        "component App inherits Window { wheel := Tumbler {} Text { visible: wheel.| } }",
    );
    for property in ["moving", "dragging", "flicking"] {
        assert!(
            reads
                .iter()
                .any(|item| item["label"] == property && item["detail"] == "read-only bool")
        );
    }
    assert!(!reads.iter().any(|item| item["label"] == "rebounding"));
}

#[test]
fn tumbler_option_completes_record_fields_and_displacement() {
    let source = r#"
        struct Entry { label: string, offset: int }
        component App inherits Window {
            in property <[Entry]> entries;
            Tumbler {
                model <- root.entries;
                text-role <- "label";
                TumblerOption {
                    opacity <- Math.abs(option-displacement);
                    Text { text <- option-data.label; }
                }
            }
        }
    "#;
    let analyzed = analysis::analyze(URI, source, None);
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );
    let part = complete_at("component App inherits Window { Tumbler { TumblerO| } }");
    assert!(part.iter().any(|item| item["label"] == "TumblerOption"));
    let record = complete_at(&source.replace("option-data.label", "option-data.|"));
    assert!(record.iter().any(|item| item["label"] == "offset"));
    let displacement = complete_at(&source.replace("option-displacement", "option-dis|"));
    assert!(displacement.iter().any(|item| {
        item["label"] == "option-displacement"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("float"))
    }));
    let number = complete_at(
        "component App inherits Window { Tumbler { count: 12; TumblerOption { Text { text: option-dat|; } } } }",
    );
    assert!(
        number
            .iter()
            .any(|item| item["label"] == "option-data" && item["detail"] == "int")
    );
}

#[test]
fn focus_feedback_and_ime_state_are_read_only_and_scoped() {
    use xrack_syntax::builtins::{ItemKind, item_text_editor};
    for kind in ItemKind::language_items()
        .filter(|&kind| item_text_editor(kind) || kind == ItemKind::Button)
    {
        let editor = item_text_editor(kind);
        let read = complete_at(&format!(
            "component App inherits Window {{ item := {kind} {{}} out property <bool> state: item.| }}"
        ));
        let binding = complete_at(&format!(
            "component App inherits Window {{ item := {kind} {{ | }} }}"
        ));
        for (property, visible) in [("visual-focus", true), ("input-method-composing", editor)] {
            assert_eq!(
                read.iter()
                    .any(|item| item["label"] == property && item["detail"] == "read-only bool"),
                visible,
                "{kind}.{property}"
            );
            assert!(!binding.iter().any(|item| item["label"] == property));
        }
        assert!(
            binding
                .iter()
                .any(|item| item["label"] == "focus-on-tab-navigation"),
            "{kind}"
        );
    }
}
