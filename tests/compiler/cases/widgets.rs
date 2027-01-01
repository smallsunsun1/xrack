use crate::*;

#[test]
fn checked_reads_verify_owners_and_reject_binding_cycles() {
    let source = r#"
        export component App inherits Window {
            out property <bool> selected <- target.checked;
            target := Button { checked <- true; }
        }
    "#;
    let compiled = compile(source, "checked.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.button_checked\""));
    assert!(
        mlir::Module::parse(&compiled.mlir.replace(
            "kind = #xr.item_kind<Button>",
            "kind = #xr.item_kind<Label>"
        ))
        .is_err()
    );
    let assignment = source.replace("checked <- true;", "clicked => { target.checked = false; }");
    assert!(
        compile(&assignment, "checked.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("read-only")
    );
    for declarations in [
        "target := Button { checked: !target.checked; }",
        "shared := Action { checked: target.checked; } target := Button { action: shared; }",
        "group := ActionGroup { current-value: target.checked ? \"x\" : \"\"; item := Action { value: \"x\"; } } target := Button { action: item; }",
        "group := ButtonGroup { current-index: target.checked ? 0 : -1; } target := Button { group: group; }",
        "group := ButtonGroup { current-value: \"x\"; } target := Button { group: group; text: target.checked ? \"x\" : \"\"; }",
    ] {
        let invalid = source.replace("target := Button { checked <- true; }", declarations);
        let error = compile(&invalid, "checked.xr").err().unwrap().to_string();
        assert!(error.contains("cyclic"), "{error}");
    }
    let stable_value = source.replace(
        "target := Button { checked <- true; }",
        "group := ButtonGroup { current-value: \"x\"; } target := Button { group: group; value: \"x\"; text: target.checked ? \"Selected\" : \"Idle\"; }",
    );
    compile(&stable_value, "checked.xr").unwrap();
}

#[test]
fn radio_checked_reads_verify_the_selection_owner_and_reject_cycles() {
    let source = r#"
        export component App inherits Window {
            out property <bool> picked <- item.checked && distributed.checked;
            options := RadioGroup {
                current-value <- "a";
                item := RadioButton { value <- "a"; text <- self.checked ? "yes" : "no"; }
            }
            external := ButtonGroup { current-value <- "a"; }
            distributed := RadioButton { value <- "a"; group <- external; }
        }
    "#;
    let compiled = compile(source, "radio-checked.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.radio_checked\""));
    assert!(compiled.mlir.contains("\"xr.button_checked\""));
    let invalid = compiled
        .mlir
        .replace("value = \"options\"", "value = \"external\"");
    assert_ne!(invalid, compiled.mlir);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("owning selection control"), "{error}");
    let cycle = source.replace("value <- \"a\"; text <- ", "text <- ");
    let error = compile(&cycle, "radio-checked.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic"), "{error}");
}

#[test]
fn toggle_state_reads_validate_types_and_cannot_feed_their_own_storage() {
    let source = r#"
        export component App inherits Window {
            out property <CheckState> state <- choice.check-state;
            out property <bool> checked <- choice.checked && network.checked;
            choice := CheckBox { check-state <- CheckState.partially-checked; }
            network := Switch { checked <- true; }
        }
    "#;
    let compiled = compile(source, "toggle-state.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.toggle_state_read\"").count(), 3);
    let invalid = compiled
        .mlir
        .replace("value = \"check-state\"", "value = \"checked\"");
    assert!(mlir::Module::parse(&invalid).is_err());
    let cycle = source.replace(
        "check-state <- CheckState.partially-checked",
        "check-state: self.checked ? CheckState.checked : CheckState.unchecked",
    );
    let error = compile(&cycle, "toggle-state.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic"), "{error}");
    let invalid = source.replace("choice.check-state", "network.check-state");
    assert!(compile(&invalid, "toggle-state.xr").is_err());
}

#[test]
fn programmatic_toggle_marks_only_its_own_storage_and_rejects_invalid_owners() {
    let source = r#"
        export component App inherits Window {
            callback run();
            target := ToolButton {}
            ignored := ToolButton {}
            run => { target.toggle(); }
        }
    "#;
    let compiled = compile(source, "button-toggle.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.button_toggle\""));
    assert_eq!(
        compiled.mlir.matches("toggle_storage = \"true\"").count(),
        1
    );
    let invalid = compiled
        .mlir
        .replace("toggle_storage = \"true\"", "toggle_storage = \"false\"");
    assert!(mlir::Module::parse(&invalid).is_err());
    let missing = compiled.mlir.replace(", toggle_storage = \"true\"", "");
    assert_ne!(missing, compiled.mlir);
    assert!(mlir::Module::parse(&missing).is_err());
    for (from, to) in [
        ("target.toggle()", "target.toggle(1)"),
        ("callback run();", "pure callback run();"),
        ("target := ToolButton", "target := Rectangle"),
    ] {
        assert!(compile(&source.replace(from, to), "button-toggle.xr").is_err());
    }
}

#[test]
fn button_appearance_bindings_have_paint_effects_and_accept_visual_states() {
    let source = r#"
        export component App inherits Window {
            in property <bool> prominent: true;
            pick := Button {
                primary <- root.prominent;
                flat <- false;
                states [ quiet when !root.prominent: { flat: true; } ]
            }
            Dialog { DialogButton { primary <- root.prominent; flat <- true; } }
        }
    "#;
    let compiled = compile(source, "button-appearance.xr").unwrap();
    for property in ["primary", "flat"] {
        assert!(compiled.mlir.lines().any(|line| {
            line.contains(&format!("name = \"{property}\""))
                && line.contains("xr.update_effect = \"paint\"")
        }));
    }
    assert!(compiled.mlir.contains("\"xr.state_set\""));
    assert!(
        compile(
            &source.replace("primary <- root.prominent", "primary: 12"),
            "button-appearance.xr"
        )
        .is_err()
    );
    assert!(
        compile(
            "component App inherits Window { Rectangle { flat <- true; } }",
            "button-appearance.xr"
        )
        .is_err()
    );
}

#[test]
fn control_background_is_a_unique_owner_positioned_static_part() {
    let source = r#"export component Template inherits Window {
        Button { ControlBackground { background: #456789; Rectangle {} } }
    }"#;
    let compiled = compile(source, "part.xr").unwrap();
    for kind in ["ToolButton", "RoundButton", "DelayButton", "ComboBox"] {
        compile(&source.replace("Button", kind), "part.xr").unwrap();
    }
    for invalid in [
        source.replace("Button", "Rectangle"),
        source.replace(
            "ControlBackground",
            "ControlBackground {} ControlBackground",
        ),
        source.replace("ControlBackground", "if true: ControlBackground"),
        source.replace("background:", "x: 10px; background:"),
    ] {
        assert!(compile(&invalid, "part.xr").is_err(), "{invalid}");
    }
    assert!(
        mlir::process(
            &compiled
                .mlir
                .replace("#xr.item_kind<Button>", "#xr.item_kind<Rectangle>")
        )
        .is_err()
    );
}

#[test]
fn button_display_and_replaceable_content_are_verified() {
    let source = r#"
        export component App inherits Window {
            in property <ButtonDisplay> mode: ButtonDisplay.text-under-icon;
            Button { display <- root.mode; colorize-icon <- true; spacing <- 3px; }
            ToolButton { ButtonContent { Text { text <- "Tool"; } } }
            RoundButton { ButtonContent { Text { text <- "Round"; } } }
            DelayButton { ButtonContent { Text { text <- "Delay"; } } }
        }
    "#;
    let compilation = compile(source, "button-display.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.buttondisplay"));
    assert!(compilation.mlir.contains("text-under-icon"));
    assert!(
        compile(
            &source.replace("display <- root.mode", "display: true"),
            "button-display.xr"
        )
        .is_err()
    );
}

#[test]
fn push_button_groups_validate_membership_and_state_ownership() {
    let source = r#"
        export component App inherits Window {
            in-out property <bool> checked: false;
            modes := ButtonGroup { current-value <- "list"; }
            flags := ButtonGroup { exclusive <- false; }
            command := Action {}
            ToolButton { group <- modes; value <- "list"; }
            RoundButton { group <- modes; value <- "grid"; checkable <- true; }
            Button { group <- flags; checked <-> root.checked; }
        }
    "#;
    let compiled = compile(source, "button-groups.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.radio_group_ref\""));
    assert!(compiled.mlir.contains("\"xr.check_group_ref\""));
    for (from, to) in [
        (
            "group <- modes; value <- \"list\";",
            "group: modes; checked: true;",
        ),
        (
            "group <- flags; checked <-> root.checked;",
            "group: modes; checked <-> root.checked;",
        ),
        ("checkable <- true;", "checkable: false;"),
        (
            "group <- modes; value <- \"list\";",
            "group: modes; action: command;",
        ),
    ] {
        assert!(compile(&source.replace(from, to), "button-groups.xr").is_err());
    }
}

#[test]
fn checkable_buttons_accept_boolean_bindings_and_zero_argument_toggle() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let source = format!(
            r#"
            export component App inherits Window {{
                in-out property <bool> pinned: false;
                pin := {kind} {{ checkable <- true; checked <-> root.pinned; toggled => {{}} }}
            }}
        "#
        );
        let compiled = compile(&source, "checkable-button.xr").unwrap();
        assert!(compiled.mlir.contains("name = \"checked\""));
        for (from, to) in [
            ("checkable <- true", "checkable: 1"),
            ("toggled =>", "toggled(value) =>"),
        ] {
            assert!(compile(&source.replace(from, to), "checkable-button.xr").is_err());
        }
        let linked = source
            .replace("pin :=", "command := Action {} pin :=")
            .replace("checkable <- true", "action: command");
        assert!(compile(&linked, "checkable-button.xr").is_err());
    }
}

#[test]
fn non_exclusive_button_groups_verify_members_reads_and_effects() {
    let source = r#"
        component App inherits Window {
            in property <bool> choice-mode: false;
            out property <CheckState> status <- checks.check-state;
            checks := ButtonGroup { exclusive <- false; }
            master := CheckBox { check-state <-> checks.check-state; }
            CheckBox { group <- checks; text <- "Option"; }
            Switch { group <- checks; text <- "Switch"; }
            callback clear();
            clear() => { checks.set-check-state(CheckState.unchecked); }
        }
    "#;
    let compiled = compile(source, "check-groups.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.check_group_ref\"").count(), 2);
    assert!(compiled.mlir.contains("\"xr.check_group_read\""));
    assert!(compiled.mlir.contains("\"xr.check_group_command\""));
    assert!(compiled.rust.to_string().contains("summarize_checks"));
    for (from, to, expected) in [
        (
            "exclusive <- false",
            "exclusive: root.choice-mode",
            "requires a literal bool",
        ),
        (
            "Switch { group <- checks",
            "RadioButton { group: checks",
            "requires an exclusive ButtonGroup",
        ),
        (
            "exclusive <- false;",
            "exclusive: false; current-index: 0;",
            "require an exclusive ButtonGroup",
        ),
        (
            "group <- checks; text <- \"Option\"",
            "group: checks; check-state: CheckState.checked; text: \"Option\"",
            "require writable check-state",
        ),
        (
            "master := CheckBox {",
            "master := CheckBox { group: checks;",
            "cyclic property binding",
        ),
        (
            "group <- checks; text <- \"Option\"",
            "group: checks; checked: checks.check-state == CheckState.checked",
            "cyclic property binding",
        ),
        (
            "callback clear();",
            "pure callback clear();",
            "not allowed in a pure callback",
        ),
        (
            "set-check-state(CheckState.unchecked)",
            "set-check-state(true)",
            "type mismatch",
        ),
        (
            "checks.set-check-state(CheckState.unchecked)",
            "checks.check-state = CheckState.unchecked",
            "read-only",
        ),
    ] {
        let error = compile(&source.replacen(from, to, 1), "check-groups.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "check-groups.xr");
    let wrong_property = raw.replace("property = \"checked\"", "property = \"check-state\"");
    assert!(
        mlir::process(&wrong_property)
            .unwrap_err()
            .contains("incorrect check group member property")
    );
    let wrong_owner = raw.replace("group = \"checks\"", "group = \"master\"");
    assert!(
        mlir::process(&wrong_owner)
            .unwrap_err()
            .contains("non-exclusive ButtonGroup")
    );
}

#[test]
fn native_check_groups_reject_cycles_between_aggregate_checkboxes() {
    let source = r#"
        component App inherits Window {
            outer := ButtonGroup { exclusive <- false; }
            inner := ButtonGroup { exclusive <- false; }
            CheckBox { group <- outer; check-state <-> inner.check-state; }
            CheckBox { group <- inner; }
        }
    "#;
    assert!(compile(source, "nested-check-groups.xr").is_ok());
    let raw = lower(source, "nested-check-groups.xr");
    let read = raw
        .lines()
        .find(|line| line.contains("\"xr.check_group_read\""))
        .unwrap();
    let wrong = raw.replace(
        read,
        &read.replace("owner = \"inner\"", "owner = \"outer\""),
    );
    assert!(
        mlir::process(&wrong)
            .unwrap_err()
            .contains("cyclic check group links")
    );
}

#[test]
fn button_group_membership_is_a_verified_reference_with_typed_selection() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> mode: "quick";
            in property <bool> show-detail: true;
            modes := ButtonGroup { current-value <-> root.mode; selected(value) => { } }
            HorizontalLayout {
                RadioButton { group <- modes; value <- "quick"; text <- "Quick"; }
                VerticalLayout {
                    if root.show-detail : RadioButton { group <- modes; value <- "detail"; text <- "Detailed"; }
                }
            }
        }
    "#;
    let compiled = compile(source, "button-group.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.radio_group_ref\"").count(), 2);
    assert!(compiled.rust.to_string().contains("bind_button_group"));
    for (from, to, expected) in [
        ("group <- modes", "group: missing", "id of a ButtonGroup"),
        ("group <- modes", "group: \"modes\"", "id of a ButtonGroup"),
        ("value <- \"quick\"", "value: 1", "type mismatch"),
        (
            "current-value <-> root.mode;",
            "current-value <-> root.mode; current-index: 0;",
            "either current-index or current-value",
        ),
    ] {
        let error = compile(&source.replacen(from, to, 1), "button-group.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "button-group.xr").replace("group = \"modes\"", "group = \"missing\"");
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("a ButtonGroup in the same component")
    );
    let nested = "component App inherits Window { VerticalLayout { modes := ButtonGroup {} } }";
    assert!(
        compile(nested, "button-group.xr")
            .err()
            .unwrap()
            .contains("at the component root")
    );
    let double_group = "component App inherits Window { modes := ButtonGroup {} RadioGroup { RadioButton { group <- modes; } } }";
    assert!(
        compile(double_group, "button-group.xr")
            .err()
            .unwrap()
            .contains("already belongs to its parent RadioGroup")
    );
}

#[test]
fn canvas_pixel_reads_validate_scope_and_source_schema() {
    let source = r#"
        struct Incomplete { name: string }
        export component CanvasPixelDemo inherits Window {
            private property <Incomplete> drawing;
            private property <[Incomplete]> sources: [];
            out property <texturedata2d> pixels;
            callback read() => {
                root.pixels = CanvasPixels.read(root.drawing, root.sources, 0, 0, 1, 1, true);
            }
        }
    "#;
    let error = compile(source, "canvas-pixels.xr").err().unwrap();
    assert!(
        error.contains("Canvas snapshot source requires a length field named `width`"),
        "{error}"
    );
    let binding = r#"
        struct Incomplete { name: string }
        component CanvasPixelDemo inherits Window {
            private property <Incomplete> drawing;
            private property <[Incomplete]> sources: [];
            out property <texturedata2d> pixels <- CanvasPixels.read(root.drawing, root.sources, 0, 0, 1, 1, true);
        }
    "#;
    let error = compile(binding, "canvas-pixels.xr").err().unwrap();
    assert!(
        error.contains("Canvas pixel reads require an effectful callback"),
        "{error}"
    );
}

#[test]
fn canvas_source_pinning_validates_scope_and_source_schema() {
    let source = r#"
        struct Incomplete { name: string }
        export component Demo inherits Window {
            private property <Incomplete> source;
            callback pin() => { let pinned = CanvasFrames.pin-source(root.source); }
        }
    "#;
    let error = compile(source, "canvas-pin-source.xr").err().unwrap();
    assert!(
        error.contains("Canvas snapshot source requires a length field named `width`"),
        "{error}"
    );
    let binding = source.replace(
        "callback pin() => { let pinned = CanvasFrames.pin-source(root.source); }",
        "out property <bool> pinned <- CanvasFrames.pin-source(root.source);",
    );
    let error = compile(&binding, "canvas-pin-source.xr").err().unwrap();
    assert!(
        error.contains("Canvas frame operations require an effectful callback"),
        "{error}"
    );
}

#[test]
fn pane_and_frame_validate_padding_available_size_and_layout_feedback() {
    let source = r#"
        component Demo inherits Window {
            out property <length> inner <- frame.available-width;
            pane := Pane {
                content-width <- 120px; padding-left <- 8px;
                frame := ControlFrame { padding <- 4px; clip <- true; border-radius <- 5px; }
            }
        }
    "#;
    let compiled = compile(source, "pane.xr").unwrap();
    assert!(compiled.mlir.contains("value = \"available-width\""));
    for (from, to, expected) in [
        ("padding-left <- 8px", "padding-left: true", "type mismatch"),
        ("padding-left <- 8px", "available-width: 8px", "read-only"),
        (
            "padding <- 4px",
            "padding: self.available-width",
            "layout feedback",
        ),
    ] {
        let error = analyze(&source.replace(from, to)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "pane.xr");
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<ControlFrame>",
            "kind = #xr.item_kind<Rectangle>"
        ))
        .unwrap_err()
        .contains("available size requires a Pane or ControlFrame")
    );
}

#[test]
fn animation_node_overrides_validate_optional_channels_and_destination_name() {
    let source = r##"struct Edit { node: string, translation: vector3d, rotation: quaternion3d, weight: float }
    struct Actor {
        id: string, mesh: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, animation-node-overrides: [Edit],
    }
    component Demo inherits Window {
        in property <[Actor]> rows;
        SceneView3D { model: Scene3D.prepare(root.rows); }
    }"##;
    let compiled = compile(source, "node-overrides.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("prepare_animation_node_overrides")
    );
    let invalid = source.replace("rotation: quaternion3d", "rotation: vector3d");
    let error = analyze(&invalid).unwrap_err();
    assert!(
        error.contains("animation-node-overrides") && error.contains("rotation"),
        "{error}"
    );
    let raw = lower(source, "node-overrides.xr");
    let invalid = raw.replace(
        r#"\22node\22,\22ty\22:\22string\22"#,
        r#"\22node\22,\22ty\22:\22int\22"#,
    );
    assert_ne!(raw, invalid);
    let error = mlir::process(&invalid).unwrap_err();
    assert!(
        error.contains("animation-node-overrides") && error.contains("node"),
        "{error}"
    );
}

#[test]
fn translation_catalogs_validate_imported_calls_and_track_build_inputs() {
    use std::{fs, path::PathBuf};
    use xrack_compiler::{compile_with_inputs, export_mlir, parse_document, prepare_mlir_preview};

    let directory = std::env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-translations-{}", std::process::id()));
    let catalog = directory.join("i18n/catalog.toml");
    let english = directory.join("i18n/en.ftl");
    let chinese = directory.join("i18n/zh.ftl");
    let child = directory.join("child.xr");
    fs::create_dir_all(catalog.parent().unwrap()).unwrap();
    fs::write(
        &catalog,
        "default = \"en-US\"\n[locales]\nen-US = \"en.ftl\"\nzh-CN = \"zh.ftl\"\n",
    )
    .unwrap();
    fs::write(&english, "title = Example\ncount = { $count } items\n").unwrap();
    fs::write(&chinese, "count = 共 { $count } 条\n").unwrap();
    fs::write(
        &child,
        r#"export component Child inherits Text { text <- @tr("count", count: 3); }"#,
    )
    .unwrap();
    let entry = directory.join("app.xr");
    let filename = entry.to_str().unwrap();
    let source = r#"translations "i18n/catalog.toml";
        import { Child } from "child.xr";
        export component App inherits Window { title <- @tr("title"); Child {} }"#;
    let assets = [catalog.clone(), english.clone(), chinese.clone()];
    let (rust, inputs) = compile_with_inputs(source, filename, None, Some(&assets)).unwrap();
    assert!(rust.to_string().contains("共 { $count } 条"));
    for path in [&catalog, &english, &chinese, &child] {
        assert!(inputs.contains(&path.canonicalize().unwrap()), "{path:?}");
    }
    let document = parse_document(source, filename, None).unwrap();
    let mlir_text = export_mlir(&document, filename, Some(&assets)).unwrap();
    let exported = prepare_mlir_preview(&mlir_text, filename).unwrap();
    assert_eq!(exported.components, ["App"]);
    let restricted = export_mlir(&document, filename, Some(&assets[..2]))
        .unwrap_err()
        .to_string();
    let error = compile_with_inputs(source, filename, None, Some(&assets[..2]))
        .unwrap_err()
        .to_string();
    assert_eq!(restricted, error);
    assert!(
        error.contains("zh.ftl") && error.contains("not declared"),
        "{error}"
    );

    fs::write(&chinese, "count = { other }\nother = { $missing }\n").unwrap();
    let error = compile_with_inputs(source, filename, None, Some(&assets))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("child.xr") && error.contains("requires argument 'missing'"),
        "{error}"
    );

    fs::write(&chinese, "count = 共 { $count } 条\n").unwrap();
    let unreachable = source.replace("Child {}", "if false : Text { text: @tr(\"missing\"); }");
    let error = compile_with_inputs(&unreachable, filename, None, Some(&assets))
        .unwrap_err()
        .to_string();
    let document = parse_document(&unreachable, filename, None).unwrap();
    let exported = export_mlir(&document, filename, Some(&assets)).unwrap_err();
    assert_eq!(exported.to_string(), error);
    let raw = xrack_compiler::mlir::lower(&document, filename).unwrap();
    let from_text = prepare_mlir_preview(&raw, filename).err().unwrap();
    assert_eq!(from_text.to_string(), error);
    assert!(
        error.contains("default language") && error.contains("'missing'"),
        "{error}"
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn progress_range_positions_are_typed_read_only_and_acyclic() {
    let source = r#"
        export component App inherits Window {
            out property <float> fraction <- meter.position;
            out property <float> visual <- meter.visual-position;
            meter := ProgressIndicator { minimum <- 100; maximum <- 900; progress <- 380; }
        }
    "#;
    let compiled = compile(source, "progress_range.xr").unwrap();
    assert!(compiled.mlir.contains("xr.range_position_read"));
    assert!(compiled.rust.to_string().contains("ProgressRange"));
    for (from, to, expected) in [
        ("minimum <- 100", "minimum: true", "type mismatch"),
        ("minimum <- 100", "position: 0.5", "read-only"),
        ("progress <- 380", "progress: root.fraction", "cyclic"),
    ] {
        let error = compile(&source.replace(from, to), "progress_range.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let bad_position = compiled
        .mlir
        .replace("value = \"visual-position\"", "value = \"upper-position\"");
    assert!(
        mlir::process(&bad_position)
            .unwrap_err()
            .contains("requires a supported range position")
    );
}

#[test]
fn progress_artwork_parts_are_unique_static_children_of_the_indicator() {
    let source = r#"
        export component App inherits Window {
            ProgressIndicator {
                progress <- 40%;
                ProgressTrack { background <- #273b55; }
                ProgressFill { Rectangle { background <- #53af9b; } }
            }
        }
    "#;
    let compiled = compile(source, "progress_parts.xr").unwrap();
    assert!(
        compiled
            .mlir
            .contains("kind = #xr.item_kind<ProgressTrack>")
    );
    assert!(compiled.mlir.contains("kind = #xr.item_kind<ProgressFill>"));
    for (from, to, expected) in [
        (
            "ProgressIndicator {",
            "Rectangle {",
            "requires a static child of ProgressIndicator",
        ),
        (
            "ProgressFill {",
            "ProgressFill {} ProgressFill {",
            "at most one ProgressFill",
        ),
        (
            "ProgressFill {",
            "if true : ProgressFill {",
            "requires a static child of ProgressIndicator",
        ),
    ] {
        let error = compile(&source.replace(from, to), "progress_parts.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let invalid = compiled.mlir.replace(
        "kind = #xr.item_kind<ProgressIndicator>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a static child of ProgressIndicator")
    );
    let feedback = source
        .replace("progress <- 40%", "progress: fill-art.layout-width / 100px")
        .replace("ProgressFill {", "fill-art := ProgressFill {");
    assert!(
        compile(&feedback, "progress_parts.xr")
            .err()
            .unwrap()
            .contains("layout feedback")
    );
}

#[test]
fn spinner_and_busy_indicator_verify_progress_and_motion_types() {
    let source = r#"
        export component App inherits Window {
            in property <bool> loading: true;
            BusyIndicator { running <- root.loading; stroke-width <- 3px; animated <- false; }
            Spinner { progress <- 65%; track-color <- #384761; }
        }
    "#;
    let result = compile(source, "indicators.xr").unwrap();
    assert!(result.mlir.contains("kind = #xr.item_kind<BusyIndicator>"));
    assert!(result.mlir.contains("kind = #xr.item_kind<Spinner>"));
    let raw = lower(source, "indicators.xr");
    assert!(
        mlir::process(&raw.replace("name = \"stroke-width\"", "name = \"track-color\""))
            .unwrap_err()
            .contains("incorrect activity indicator property type")
    );
    assert!(
        compile(
            &source.replace("running <- root.loading", "progress: 0.5"),
            "indicators.xr"
        )
        .err()
        .unwrap()
        .contains("progress")
    );
}

#[test]
fn delay_button_verifies_delay_checked_link_and_activation_handler() {
    let source = r#"
        export component App inherits Window {
            in-out property <bool> confirmed: false;
            confirm := DelayButton {
                delay <- 250;
                checked <-> root.confirmed;
                progress-color <- #366483;
                activated() => {}
            }
        }
    "#;
    let compilation = compile(source, "hold.xr").unwrap();
    assert!(compilation.mlir.contains("xr.control_link"));
    assert!(
        compilation
            .rust
            .to_string()
            .contains("ControlAction :: DelayButton")
    );
    assert!(
        compile(&source.replace("activated()", "clicked()"), "hold.xr")
            .err()
            .unwrap()
            .contains("unknown event")
    );
    let raw = lower(source, "hold.xr");
    assert!(
        mlir::process(&raw.replace("name = \"delay\"", "name = \"progress-color\""))
            .unwrap_err()
            .contains("incorrect DelayButton property type")
    );
}

#[test]
fn decimal_spin_box_uses_float_links_and_typed_precision() {
    let source = r#"
        export component App inherits Window {
            in-out property <float> amount: 0.5;
            out property <float> last: 0.0;
            amount-field := DoubleSpinBox {
                value <-> root.amount;
                decimals <- 2;
                step-size <- 0.05;
                edited(value) => { root.last = value; }
            }
        }
    "#;
    let compiled = compile(source, "decimal-spin.xr").unwrap();
    assert!(compiled.mlir.contains("xr.control_link"));
    let rust = compiled
        .rust
        .to_string()
        .split_whitespace()
        .collect::<String>();
    assert!(rust.contains("Value::Float(__xr_value))=action.value_after(node)"));
    assert!(rust.contains("spin_view_is_current("));
    let raw = lower(source, "decimal-spin.xr");
    assert!(
        mlir::process(&raw.replace("name = \"decimals\"", "name = \"maximum\""))
            .unwrap_err()
            .contains("incorrect DoubleSpinBox property type")
    );
    let wrong = source.replace("<float> amount: 0.5", "<int> amount: 1");
    assert!(
        compile(&wrong, "decimal-spin.xr")
            .err()
            .unwrap()
            .contains("two-way binding requires a writable float property")
    );
    assert!(
        compile(
            "export component Amount inherits DoubleSpinBox { edited(value) => {} }",
            "decimal-root.xr",
        )
        .is_ok()
    );
}

#[test]
fn calendar_lowers_date_values_and_rejects_invalid_schema_and_aliases() {
    let source = r#"
        export component App inherits Window {
            in-out property <Date> selection: Date { year: 2024, month: 2, day: 29 };
            in-out property <Date> month: Date { year: 2024, month: 2, day: 1 };
            out property <int> picked: 0;
            picker := Calendar {
                date <-> root.selection;
                display-month <-> root.month;
                changed(value) => { root.picked = value.day; }
            }
        }
    "#;
    let result = compile(source, "calendar.xr").unwrap();
    assert!(result.mlir.contains("!xr.date"));
    assert!(result.mlir.contains("xr.make_date"));
    assert!(result.mlir.contains("xr.date_field"));
    assert!(result.mlir.contains("xr.control_link"));
    assert!(result.rust.to_string().contains("xrack_runtime :: Date"));
    let raw = lower(source, "calendar.xr");
    assert!(
        mlir::process(&raw.replace("value = \"day\"", "value = \"hours\""))
            .unwrap_err()
            .contains("requires year, month, or day")
    );
    assert!(
        compile(&source.replace("value.day", "value.hours"), "calendar.xr")
            .err()
            .unwrap()
            .contains("Date has no field")
    );
    assert!(
        compile(
            &source.replace(
                "display-month <-> root.month",
                "display-month <-> root.selection"
            ),
            "calendar.xr"
        )
        .err()
        .unwrap()
        .contains("require distinct writable properties")
    );
}

#[test]
fn split_state_uses_typed_reads_and_validates_restore_effects() {
    let source = r#"
        export component App inherits Window {
            out property <string> layout <- split.save-state();
            in property <string> saved;
            callback restore();
            restore => { split.restore-state(root.saved); }
            split := SplitView { left := Rectangle {} right := Rectangle {} }
        }
    "#;
    let output = compile(source, "split-state.xr").unwrap();
    assert!(output.mlir.contains("xr.split_state_read"));
    assert!(output.mlir.contains("xr.split_restore"));
    assert!(output.rust.to_string().contains("save_split_state"));
    for (from, to, expected) in [
        (
            "split.save-state()",
            "split.save-state(1)",
            "takes no arguments",
        ),
        (
            "split.restore-state(root.saved)",
            "split.restore-state(1)",
            "type mismatch",
        ),
        (
            "callback restore();",
            "pure callback restore();",
            "not allowed in a pure callback",
        ),
    ] {
        let error = compile(&source.replace(from, to), "split-state.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "split-state.xr");
    let wrong_owner = raw.replace("owner = \"split\"", "owner = \"root\"");
    assert!(
        mlir::process(&wrong_owner)
            .unwrap_err()
            .contains("statically addressed SplitView")
    );
}

#[test]
fn range_slider_verifies_both_links_and_pair_events() {
    let source = r#"
        export component App inherits Window {
            in-out property <float> lo: 15;
            in-out property <float> hi: 85;
            range := RangeSlider {
                lower-value <-> root.lo;
                upper-value <-> root.hi;
                orientation <- vertical;
                changed(first, second) => {}
                released(first, second) => {}
            }
        }
    "#;
    let ir = lower(source, "interval.xr");
    let module = mlir::process(&ir).unwrap();
    assert_eq!(module.to_mlir().matches("xr.control_link").count(), 2);
    assert!(compile(source, "interval.xr").is_ok());
    let alias = source.replace("upper-value <-> root.hi", "upper-value <-> root.lo");
    assert!(
        compile(&alias, "interval.xr")
            .err()
            .unwrap()
            .contains("distinct writable properties")
    );
    let native_alias = ir.replace("value = \"hi\"", "value = \"lo\"");
    assert_ne!(native_alias, ir);
    assert!(
        mlir::process(&native_alias)
            .unwrap_err()
            .contains("distinct writable properties")
    );
    let wrong_arity = source.replace("released(first, second)", "released(first)");
    assert!(
        compile(&wrong_arity, "interval.xr")
            .err()
            .unwrap()
            .contains("two float parameters")
    );
    let native_event = ir.replace("name = \"released\"", "name = \"unexpected\"");
    assert!(
        mlir::process(&native_event)
            .unwrap_err()
            .contains("two float parameters")
    );
}

#[test]
fn dial_keeps_its_typed_input_mode_through_mlir() {
    let source = r#"
        export component App inherits Window {
            in-out property <float> value: 20;
            in-out property <DialInputMode> mode: DialInputMode.vertical;
            knob := Dial {
                value <-> root.value;
                input-mode <- root.mode;
                start-angle <- -120;
                end-angle <- 100;
                wrap <- true;
                changed(next) => {}
                released(last) => {}
            }
        }
    "#;
    let raw = lower(source, "dial.xr");
    let optimized = mlir::process(&raw).unwrap().to_mlir();
    assert!(optimized.contains("!xr.dialinputmode"));
    assert!(optimized.contains("xr.control_link"));
    assert!(compile(source, "dial.xr").is_ok());
    let invalid_mode = raw.replace("value = \"vertical\"", "value = \"diagonal\"");
    assert_ne!(invalid_mode, raw);
    assert!(mlir::process(&invalid_mode).is_err());
    let invalid_binding = source.replace("input-mode <- root.mode", "input-mode: 42");
    assert!(
        compile(&invalid_binding, "dial.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn slider_callbacks_and_progress_ratios_have_typed_mlir() {
    let source = r#"export component Demo inherits Window {
        in-out property <float> level: 12;
        adjustment := Slider {
            orientation <- Orientation.vertical;
            value <-> root.level;
            changed(value) => { root.level = value; }
        }
        ProgressIndicator { progress <- 65%; }
    }"#;
    let compilation = compile(source, "controls.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.orientation"));
    assert!(lower(source, "controls.xr").contains("\"xr.to_ratio\""));
    assert!(compilation.mlir.contains("\"xr.control_link\""));
    let bad = source.replace("changed(value)", "changed()");
    assert!(
        compile(&bad, "controls.xr")
            .err()
            .unwrap()
            .contains("expects one float parameter")
    );
    let bad = source.replace("property <float> level", "property <int> level");
    assert!(
        compile(&bad, "controls.xr")
            .err()
            .unwrap()
            .contains("writable float property")
    );
}

#[test]
fn property_aliases_verify_controls_types_and_cycles() {
    let styled = r#"export component Editor inherits Window {
        in-out property <styled-text> note;
        in-out property <string> document <-> entry.text;
        entry := TextArea {}
        body := TextEdit { styled-content <-> root.note; }
    }"#;
    assert!(
        analyze(&styled.replace("entry.text", "body.text"))
            .unwrap_err()
            .contains("styled-content")
    );
    let ir = lower(styled, "styled-alias.xr");
    let invalid = ir.replace(
        "owner = \"entry\", value = \"text\"",
        "owner = \"body\", value = \"text\"",
    );
    assert_ne!(ir, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("supported writable control")
    );
    let source = r#"export component Editor inherits Rectangle {
        in-out property <string> document <-> entry.text;
        entry := LineEdit {}
    }"#;
    let compiled = compile(source, "aliases.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.control_read\""));
    assert!(compiled.mlir.contains("alias = \"true\""));
    let raw = lower(source, "aliases.xr");
    let invalid = raw.replace(
        "owner = \"entry\", value = \"text\"",
        "owner = \"entry\", value = \"enabled\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("supported writable control")
    );
    assert!(
        analyze(&source.replace("<string> document", "<int> document"))
            .unwrap_err()
            .contains("property alias type mismatch")
    );
    let cycle = source.replace("LineEdit {}", "LineEdit { text <-> root.document; }");
    assert!(
        analyze(&cycle)
            .unwrap_err()
            .contains("cyclic property binding")
    );
    let read_only = source.replace("LineEdit {}", "LineEdit { text <- root.document; }");
    assert!(analyze(&read_only).unwrap_err().contains("read-only"));

    let raw = lower(
        r#"component App inherits Window {
        property <string> data: "value";
        property <string> alias <-> root.data;
    }"#,
        "aliases.xr",
    );
    assert!(
        mlir::process(&raw.replace("value = \"data\"", "value = \"alias\""))
            .unwrap_err()
            .contains("cyclic property alias")
    );
}

#[test]
fn nine_slice_keeps_typed_edges_and_validates_against_the_embedded_asset() {
    const SVG: &[u8] = include_bytes!("../../../examples/media/assets/nine-slice.svg");
    let dir = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-nine-slice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("media.xr");
    let asset = dir.join("frame.svg");
    std::fs::write(&asset, SVG).unwrap();
    let file = path.to_str().unwrap();
    let source = r#"export component Media inherits Window {
        Image {
            source <- @image-url("frame.svg", nine-slice(4 6 8 10));
            horizontal-tile-mode <- repeat;
            vertical-tile-mode <- round;
        }
    }"#;
    let compiled = compile(source, file).unwrap();
    assert!(compiled.mlir.contains("\"xr.nine_slice\""));
    assert!(compiled.mlir.contains("!xr.imagetilemode"));
    let tokens = compiled.rust.to_string();
    assert!(
        tokens.contains("NineSlice { top : 4u32 , right : 6u32 , bottom : 8u32 , left : 10u32")
    );
    assert!(tokens.contains("ImageTileMode :: Repeat"));
    let malformed = lower(source, file).replace("value = \"10\"", "value = \"-1\"");
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("nonnegative integer literals")
    );
    for (edges, diagnostic) in [
        ("3 1 2", "expects one, two or four edges"),
        ("2.5", "nonnegative integers"),
        ("18", "must leave a nonempty center"),
        ("4294967295", "must leave a nonempty center"),
    ] {
        let invalid = source.replace("4 6 8 10", edges);
        assert!(compile(&invalid, file).err().unwrap().contains(diagnostic));
    }
    let invalid = source.replace("4 6 8 10", "16");
    let module = xrack_compiler::lower(&parse(&invalid).unwrap(), file).unwrap();
    assert!(
        xrack_compiler::check_resources(&module, file, Some(std::slice::from_ref(&asset)))
            .unwrap_err()
            .to_string()
            .contains("must leave a nonempty center")
    );
    for (edges, top, right) in [("4", 4, 4), ("4 7", 4, 7)] {
        let source = source.replace("4 6 8 10", edges);
        let tokens = compile(&source, file).unwrap().rust.to_string();
        assert!(tokens.contains(&format!(
            "NineSlice {{ top : {top}u32 , right : {right}u32 , bottom : {top}u32 , left : {right}u32"
        )));
    }
    std::fs::remove_file(asset).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn disabled_weekdays_are_typed_in_source_and_raw_mlir() {
    let source =
        r#"export component App inherits Window { Calendar { disabled-weekdays <- [6, 7]; } }"#;
    assert!(
        compile(source, "weekdays.xr")
            .unwrap()
            .mlir
            .contains(r#"name = "disabled-weekdays""#)
    );
    assert!(
        compile(
            &source.replace("Calendar", "WeekNumberColumn"),
            "weekdays.xr"
        )
        .is_err()
    );
    let wrong_type = r#"export component App inherits Window { Calendar { week-start <- 6; } }"#;
    let raw = lower(wrong_type, "weekdays.xr")
        .replace(r#"name = "week-start""#, r#"name = "disabled-weekdays""#);
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("disabled-weekdays requires [int]")
    );
}

#[test]
fn input_pattern_checks_binding_types_and_reports_invalid_literals() {
    let source = r#"
        export component App inherits Window {
            editor := LineEdit { input-pattern <- "[A-Z]{2}-[0-9]{3}"; maximum-length <- 6; }
            out property <bool> valid <- editor.acceptable-input;
        }
    "#;
    let output = compile(source, "input-pattern.xr").unwrap();
    assert!(output.mlir.contains(r#"name = "input-pattern""#));
    assert!(output.mlir.contains("xr.text_accepts"));
    let invalid = source.replace("[A-Z]{2}-[0-9]{3}", "[");
    let error = compile(&invalid, "input-pattern.xr").err().unwrap();
    assert!(error.contains("invalid input-pattern"), "{error}");
    let oversized = source.replace("[A-Z]{2}-[0-9]{3}", "a{1000000000}");
    assert!(
        compile(&oversized, "input-pattern.xr")
            .err()
            .unwrap()
            .contains("invalid input-pattern")
    );
    let wrong_type = source.replace(r#""[A-Z]{2}-[0-9]{3}""#, "true");
    assert!(compile(&wrong_type, "input-pattern.xr").is_err());
    let cycle = source.replace(
        r#""[A-Z]{2}-[0-9]{3}""#,
        r#"self.acceptable-input ? "A" : "B""#,
    );
    assert!(
        compile(&cycle, "input-pattern.xr")
            .err()
            .unwrap()
            .contains("cycl")
    );

    let raw = lower(
        &source.replace(r#"input-pattern <- "[A-Z]{2}-[0-9]{3}"; "#, ""),
        "input-pattern.xr",
    );
    let invalid = raw.replace(r#"name = "maximum-length""#, r#"name = "input-pattern""#);
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("input-pattern requires a string")
    );
}

#[test]
fn view_counts_are_read_only_and_check_projection_dependencies() {
    let source = r#"
        export component App inherits Window {
            out property <int> rows <- list.row-count;
            list := ListView { for item in 3 : Text { text <- "" + item; } }
        }
    "#;
    let built = compile(source, "view_counts.xr").unwrap();
    assert!(built.mlir.contains("\"xr.view_count\""));
    let write = source.replace("for item", "row-count: 3; for item");
    assert!(
        compile(&write, "view_counts.xr")
            .err()
            .unwrap()
            .contains("read-only")
    );
    let cycle = source.replace("in 3 :", "in root.rows :");
    assert!(
        compile(&cycle, "view_counts.xr")
            .err()
            .unwrap()
            .contains("cycl")
    );

    let cyclic_mlir = built.mlir.replace(
        r#""xr.literal"() <{value = "3"}>"#,
        r#""xr.view_count"() <{owner = "list", value = "source-row-count"}>"#,
    );
    assert_ne!(built.mlir, cyclic_mlir);
    let error = mlir::Module::parse(&cyclic_mlir).err().unwrap();
    assert!(error.contains("cyclic"), "{error}");

    let invalid = built
        .mlir
        .replace("value = \"row-count\"", "value = \"invalid\"");
    assert_ne!(built.mlir, invalid);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("requires a row count property"), "{error}");
}

#[test]
fn exposure_meter_requires_a_switch_and_numeric_controls() {
    let flag =
        "export component App inherits Window { SceneView3D { scene-auto-exposure <- true; } }";
    let number = "export component App inherits Window { SceneView3D { scene-exposure <- 1.25; } }";
    let raw_flag = lower(flag, "meter-flag.xr");
    let raw_value = lower(number, "meter-value.xr");
    for name in [
        "scene-exposure-min",
        "scene-exposure-max",
        "scene-exposure-target",
        "scene-exposure-rate",
    ] {
        let valid = number.replace("scene-exposure", name);
        assert!(compile(&valid, "exposure.xr").is_ok());
        assert!(compile(&flag.replace("scene-auto-exposure", name), "exposure.xr").is_err());
        assert!(mlir::process(&raw_flag.replace("scene-auto-exposure", name)).is_err());
    }
    assert!(
        compile(
            &number.replace("scene-exposure", "scene-auto-exposure"),
            "exposure.xr"
        )
        .is_err()
    );
    assert!(mlir::process(&raw_value.replace("scene-exposure", "scene-auto-exposure")).is_err());
}

#[test]
fn viewport_scissor_validates_rect_fields_and_only_affects_paint() {
    let text = r#"
        struct Region { x: length, y: length, width: length, height: length, enabled: bool }
        export component App inherits Window {
            in-out property <Region> rect: Region { x: 0px, y: 0px, width: 80px, height: 40px, enabled: true };
            SceneView3D { scissor-rect <- root.rect; }
        }
    "#;
    let raw = lower(text, "scissor.xr");
    let mlir = mlir::process(&raw)
        .expect("verify viewport scissor")
        .to_mlir();
    assert!(
        mlir.lines()
            .any(|line| line.contains("scissor-rect")
                && line.contains("xr.update_effect = \"paint\""))
    );
    let invalid = text
        .replace("width: length", "width: int")
        .replace("width: 80px", "width: 80");
    assert!(compile(&invalid, "scissor.xr").is_err());
    let raw = lower(
        &invalid.replace("scissor-rect", "environment-sky"),
        "scissor.xr",
    )
    .replace("environment-sky", "scissor-rect");
    assert!(
        mlir::process(&raw)
            .expect_err("verify rect width")
            .contains("length")
    );
}

#[test]
fn raw_mlir_checks_nested_callback_writes_on_the_correct_instance() {
    let raw = lower(
        r#"component Leaf inherits Rectangle {
            in-out property <string> text;
            callback rename(string);
            rename(v) => { root.text = v; }
        }
        component Editor inherits Rectangle {
            leaf := Leaf {}
            in-out property <string> caption <-> leaf.text;
            callback change <-> leaf.rename;
        }
        export component App inherits Window {
            in-out property <string> source: "old";
            locked := Editor { caption <- root.source; }
            writable := Editor { caption <-> root.source; }
            callback act();
            act => { writable.change("new"); }
        }"#,
        "nested-callback.xr",
    );
    mlir::Module::parse(&raw).unwrap().optimize().unwrap();
    let invalid = raw.replace(r#"owner = "writable""#, r#"owner = "locked""#);
    assert_ne!(raw, invalid);
    let error = mlir::Module::parse(&invalid).unwrap_err();
    assert!(
        error.contains("one-way input")
            && error.contains("locked")
            && error.contains("nested-callback.xr"),
        "{error}"
    );
}
