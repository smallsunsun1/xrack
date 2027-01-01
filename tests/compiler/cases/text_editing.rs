use crate::*;

#[test]
fn runtime_bundle_relocates_imported_assets_and_replaces_previous_outputs()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, path::PathBuf};
    let work = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("xrack-runtime-bundle-{}", std::process::id()));
    let ui = work.join("UI");
    let entry = ui.join("main.xr");
    let image = ui.join("assets/panel.svg");
    let font = ui.join("assets/demo.ttc");
    let output = work.join("bundle");
    let resource = output.join("XRackResources.bundle");
    fs::create_dir_all(&output)?;
    fs::create_dir_all(ui.join("components"))?;
    fs::create_dir_all(ui.join("assets"))?;
    fs::write(
        &image,
        include_bytes!("../../../examples/media/assets/nine-slice.svg"),
    )?;
    fs::write(
        &font,
        include_bytes!("../../../examples/layout/fonts/demo.ttc"),
    )?;
    fs::write(ui.join("assets/a.wav"), b"runtime payload")?;
    fs::write(ui.join("assets/old.txt"), b"will be removed")?;
    fs::write(ui.join(".local"), b"excluded")?;
    fs::write(
        ui.join("components/panel.xr"),
        r#"
        import "../assets/demo.ttc";
        export component Panel inherits Rectangle {
            player := SoundEffect { source: "../assets/a.wav"; }
            play := Button { clicked => { player.play(); } }
            Image { source: @image-url("../assets/panel.svg"); }
        }
    "#,
    )?;
    let source = r#"
        import { Panel } from "components/panel.xr";
        export component App inherits Window {
            title: "/absolute/user/literal.xr";
            callback save(value: string);
            Panel {}
        }
    "#;
    fs::write(&entry, source)?;
    xrack_compiler::pack_runtime_bundle(&entry, None, &output, None, None)?;
    assert!(resource.join("assets/old.txt").is_file());
    assert!(!resource.join(".local").exists());
    assert!(!resource.join("components/panel.xr").exists());
    assert!(resource.join("components").is_dir());
    assert_eq!(fs::read(resource.join("assets/a.wav"))?, b"runtime payload");
    fs::remove_file(ui.join("assets/old.txt"))?;
    xrack_compiler::pack_runtime_bundle(&entry, None, &output, None, None)?;
    assert!(!resource.join("assets/old.txt").exists());

    let module = fs::read_to_string(output.join("ui.mlir"))?;
    assert!(module.contains("XRackResources.bundle/components/panel.xr"));
    assert!(module.contains(r#"loc("main.xr":"#));
    assert!(module.contains(r#"loc("components/panel.xr":"#));
    assert!(module.contains("/absolute/user/literal.xr"));
    assert!(!module.contains(ui.canonicalize()?.to_str().unwrap()));
    // Mobile builds stage every generation in a new directory. An unchanged
    // edit must yield identical bytes so the watcher can suppress the reload.
    let other = work.join("separate-stage");
    let second = work.join("second-bundle");
    fs::rename(&ui, &other)?;
    xrack_compiler::pack_runtime_bundle(&other.join("main.xr"), None, &second, None, None)?;
    for file in ["ui.mlir", "ui.json"] {
        assert_eq!(fs::read(output.join(file))?, fs::read(second.join(file))?);
    }
    fs::rename(&other, &ui)?;
    fs::write(
        work.join("external.svg"),
        include_bytes!("../../../examples/media/assets/nine-slice.svg"),
    )?;
    fs::write(
        &entry,
        r#"export component App inherits Window { Image { source: @image-url("../external.svg"); } }"#,
    )?;
    let error = xrack_compiler::pack_runtime_bundle(&entry, None, &output, None, None).unwrap_err();
    assert!(
        error.to_string().contains("outside the XRack bundle root"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(output.join("ui.mlir"))?, module);

    let relocated = work.join("installed");
    fs::rename(&output, &relocated)?;
    fs::remove_dir_all(&ui)?;
    let path = relocated.join("ui.mlir");
    let parsed = mlir::process(&module)?;
    xrack_compiler::check_resources(&parsed, path.to_str().unwrap(), None)?;
    assert!(relocated.join("ui.json").is_file());
    fs::remove_dir_all(work)?;
    Ok(())
}

#[test]
fn canvas_text_queries_require_an_effectful_callback() {
    let source = r#"
        export component CanvasTextDemo inherits Window {
            private property <font> face;
            out property <length> advance: 0px;
            callback measure() => { root.advance = CanvasText.width("O", root.face); }
        }
    "#;
    let compiled = compile(source, "canvas-text.xr").unwrap();
    assert!(compiled.mlir.contains("canvas-text-width"));
    let binding = r#"
        component CanvasTextDemo inherits Window {
            private property <font> face;
            out property <length> advance <- CanvasText.width("O", root.face);
        }
    "#;
    let error = compile(binding, "canvas-text.xr").err().unwrap();
    assert!(
        error.contains("Canvas text queries require an effectful callback"),
        "{error}"
    );
}

#[test]
fn context_menu_opt_out_requires_a_typed_editor_property() {
    let source = "component App inherits Window { LineEdit { context-menu-enabled <- false; } }";
    let compiled = compile(source, "editor-menu.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"context-menu-enabled\""));
    assert!(
        compile(&source.replace("false", "1"), "editor-menu.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "editor-menu.xr").replace(
        "kind = #xr.item_kind<LineEdit>",
        "kind = #xr.item_kind<Button>",
    );
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("context-menu-enabled requires a boolean on a text editor")
    );
}

#[test]
fn text_geometry_types_are_checked_in_the_frontend_and_mlir() {
    let source = r#"struct LabelShape { shape: string, text: string, font: Font, text-scale: float, depth: float, asynchronous: bool }
    struct Actor {
        id: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, geometry: LabelShape,
    }
    export component Demo inherits Window {
        in property <[Actor]> rows;
        property <scenemodel3d> model: Scene3D.prepare(root.rows);
        out property <string> status: Scene3D.geometry-status(root.model, "label");
        out property <string> error: Scene3D.geometry-error(root.model, "label");
        SceneView3D { model: root.model; }
    }"#;
    let generated = compile(source, "raised-text.xr").unwrap().rust.to_string();
    assert!(generated.contains("SceneTextFonts"));
    assert!(generated.contains("geometry_status") && generated.contains("geometry_error"));
    for invalid in [
        source.replace("text: string", "text: int"),
        source.replace("font: Font", "font: string"),
        source.replace("text-scale: float", "text-scale: length"),
        source.replace("asynchronous: bool", "asynchronous: int"),
    ] {
        assert!(analyze(&invalid).unwrap_err().contains("3D geometry field"));
    }
    let raw = lower(source, "raised-text.xr");
    let invalid = raw.replace(
        r#"\22font\22,\22ty\22:\22Font\22"#,
        r#"\22font\22,\22ty\22:\22int\22"#,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid 3D geometry field font")
    );
}

#[test]
fn editor_commands_keep_order_and_verify_operands_and_purity() {
    let source = r#"component Demo inherits Window {
        callback edit-range(int, int);
        edit-range(anchor, caret) => {
            entry.focus();
            entry.set-selection-offsets(anchor, caret);
            entry.paste();
        }
        entry := TextArea { text <- "任务"; }
        other := Button { text <- "编辑"; }
    }"#;
    let compiled = compile(source, "editor-commands.xr").unwrap();
    let focus = compiled.mlir.find("\"xr.focus_command\"").unwrap();
    let selection = compiled
        .mlir
        .find("method = \"set-selection-offsets\"")
        .unwrap();
    let paste = compiled.mlir.find("method = \"paste\"").unwrap();
    assert!(focus < selection && selection < paste);
    assert!(
        compiled
            .rust
            .to_string()
            .contains("FocusCommandMethod :: SetSelection")
    );

    let invalid = source.replace(
        "set-selection-offsets(anchor, caret)",
        "set-selection-offsets(anchor, true)",
    );
    assert!(
        compile(&invalid, "editor-commands.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source
        .replace("callback edit-range", "pure callback edit-range")
        .replace("entry.focus();", "");
    assert!(
        compile(&invalid, "editor-commands.xr")
            .err()
            .unwrap()
            .contains("text commands are not allowed in a pure callback")
    );

    let raw = lower(source, "editor-commands.xr");
    let invalid = raw.replace("method = \"set-selection-offsets\"", "method = \"paste\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires set-selection-offsets(int, int)")
    );
    let invalid = raw.replace(
        "method = \"paste\", owner = \"entry\"",
        "method = \"paste\", owner = \"other\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a statically addressed editor")
    );
}

#[test]
fn cursor_shape_requires_a_typed_value_on_a_pointer_handler() {
    let source = r#"
        component Demo inherits Window {
            in property <CursorShape> shape: CursorShape.crosshair;
            area := HoverHandler { cursor-shape <- root.shape; }
            touch := TouchArea { cursor-shape <- grab; }
        }
    "#;
    let output = compile(source, "cursor.xr").unwrap();
    assert!(output.mlir.contains("!xr.cursorshape"));
    assert!(output.rust.to_string().contains("CursorShape :: Crosshair"));
    let invalid = source.replace("cursor-shape <- grab", "cursor-shape: true");
    assert!(
        compile(&invalid, "cursor.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source.replace("TouchArea", "Rectangle");
    assert!(
        compile(&invalid, "cursor.xr")
            .err()
            .unwrap()
            .contains("cursor-shape")
    );
    let raw = lower(source, "cursor.xr");
    let bad_literal = raw.replace("value = \"grab\"", "value = \"unknown-cursor\"");
    assert!(mlir::process(&bad_literal).is_err());
    let bad_owner = raw.replace(
        "kind = #xr.item_kind<TouchArea>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&bad_owner)
            .unwrap_err()
            .contains("cursor-shape requires a CursorShape")
    );
}

#[test]
fn instance_states_verify_public_inputs_layout_and_composition_dependencies() {
    let source = r#"
        component Badge inherits Rectangle {
            in-out property <string> caption: "Ready";
            out property <string> reported <- root.caption;
            in property <int> count: 0;
            Label { text <- root.caption; }
        }
        export component App inherits Window {
            in-out property <string> caption;
            in property <bool> warning;
            badge := Badge { caption <- root.caption; width <- 100px; }
            states [ attention when root.warning: {
                badge.caption: "Warning";
                badge.width: 160px;
                in-out { animate * { duration: 120ms; } }
            } ]
        }
    "#;
    let compiled = compile(source, "instance-states.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.instance_state\"").count(), 1);
    assert_eq!(compiled.mlir.matches("\"xr.state_timing\"").count(), 2);
    assert!(compiled.rust.to_string().contains("with_state"));
    for (invalid, expected) in [
        (
            source.replace("badge.caption:", "badge.reported:"),
            "public writable component input",
        ),
        (
            source.replace("badge.caption:", "badge.count:"),
            "type mismatch",
        ),
        (
            source.replace(
                "caption <- root.caption; width",
                "caption <-> root.caption; width",
            ),
            "cannot override two-way",
        ),
        (
            source.replace("when root.warning", "when badge.reported == \"Ready\""),
            "cyclic property binding",
        ),
        (
            source.replace(
                "badge.caption: \"Warning\"",
                "badge.caption: root.layout-width > 80px ? \"wide\" : \"narrow\"",
            ),
            "layout feedback",
        ),
    ] {
        let error = compile(&invalid, "instance-states.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "instance-states.xr");
    let change = raw
        .lines()
        .find(|line| line.contains("\"xr.instance_state\""))
        .unwrap();
    for (name, expected) in [
        ("reported", "read-only property"),
        ("count", "property type mismatch"),
    ] {
        let replacement = change.replace("name = \"caption\"", &format!("name = \"{name}\""));
        let error = mlir::process(&raw.replace(change, &replacement)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn accessible_heading_level_requires_an_integer_on_plain_text() {
    let source = r#"export component App inherits Window {
        in property <int> heading-level: 2;
        Text { text <- "Maintenance"; accessible-heading-level <- root.heading-level; }
        Label { text <- "Overview"; accessible-heading-level <- 1; }
    }"#;
    let compiled = compile(source, "headings.xr").unwrap();
    assert!(compiled.mlir.contains("accessible-heading-level"));
    for invalid in [
        source.replace("Text {", "Button {"),
        source.replace(
            "accessible-heading-level <- 1",
            "accessible-heading-level: true",
        ),
    ] {
        assert!(compile(&invalid, "headings.xr").is_err());
    }
    let invalid = lower(source, "headings.xr")
        .replace("name = \"text\"", "name = \"accessible-heading-level\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("accessible-heading-level requires an integer")
    );
}

#[test]
fn accessible_live_requires_a_supported_priority_on_plain_text() {
    let source = r#"export component App inherits Window {
        in property <AccessibleLive> priority;
        Text {
            text <- "Connection lost";
            accessible-live <- root.priority == AccessibleLive.off ? assertive : root.priority;
        }
        Label {
            text <- "Upload complete";
            accessible-live <- polite;
        }
    }"#;
    let compilation = compile(source, "live-region.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.accessiblelive"));
    assert!(
        compilation
            .rust
            .to_string()
            .contains("AccessibleLive :: Assertive")
    );
    let raw = lower(source, "live-region.xr");
    let invalid = raw.replace("name = \"text\"", "name = \"accessible-live\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("accessible-live")
    );
    let invalid = source.replace("accessible-live <- polite", "accessible-live: urgent");
    assert!(compile(&invalid, "live-region.xr").is_err());
    let invalid = source.replace("Label", "Button");
    assert!(compile(&invalid, "live-region.xr").is_err());
}

#[test]
fn dismiss_keyboard_on_drag_requires_a_boolean_on_a_viewport() {
    let source = r#"export component App inherits Window {
        ScrollView { width <- 200px; dismiss-keyboard-on-drag <- true; }
    }"#;
    let compiled = compile(source, "keyboard-drag.xr").unwrap();
    assert!(compiled.mlir.contains("dismiss-keyboard-on-drag"));
    for invalid in [
        source.replace("ScrollView", "Button"),
        source.replace("true", "42"),
    ] {
        assert!(compile(&invalid, "keyboard-drag.xr").is_err());
    }
    let invalid = lower(source, "keyboard-drag.xr")
        .replace("name = \"width\"", "name = \"dismiss-keyboard-on-drag\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("dismiss-keyboard-on-drag requires a boolean")
    );
}

#[test]
fn window_and_control_fonts_keep_typed_bindings_through_mlir() {
    let source = r#"
        export component App inherits Window {
            in property <string> family: "monospace";
            default-font-family <- root.family;
            default-font-size <- 19px;
            default-font-weight <- 400;
            default-font-italic <- true;
            Label { text <- "sample"; font-weight <- 700; font-italic <- false; }
            LineEdit { font-family <- "Arial"; }
        }
    "#;
    let output = compile(source, "fonts.xr").unwrap();
    for property in [
        "default-font-family",
        "default-font-size",
        "default-font-weight",
        "default-font-italic",
        "font-family",
        "font-weight",
        "font-italic",
    ] {
        assert!(output.mlir.contains(&format!("name = \"{property}\"")));
    }
    let wrong = source.replace("font-weight <- 700", "font-weight: true");
    assert!(
        compile(&wrong, "fonts.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );

    let raw = lower(source, "fonts.xr");
    let wrong = raw.replace("name = \"font-italic\"", "name = \"font-family\"");
    assert!(
        mlir::process(&wrong)
            .unwrap_err()
            .contains("incorrect text font property or type")
    );
    let wrong = raw.replace("name = \"font-weight\"", "name = \"default-font-weight\"");
    assert!(
        mlir::process(&wrong)
            .unwrap_err()
            .contains("incorrect window font property or type")
    );
}

#[test]
fn text_assets_are_source_relative_tracked_and_embedded() -> Result<(), Box<dyn std::error::Error>>
{
    use std::{collections::BTreeMap, fs, path::PathBuf};
    use xrack_compiler::{compile_with_inputs, prepare_mlir_preview, prepare_preview};

    let root = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("xrack-text-assets-{}", std::process::id()));
    let imported = root.join("shared");
    fs::create_dir_all(&imported)?;
    let entry = root.join("app.xr");
    let source =
        r#"import { MapText } from "shared/maps.xr"; export component App inherits MapText {}"#;
    let asset = imported.join("courtyard.xrstage");
    let original = "起点\r\n\"goal\"\r\n";
    fs::write(&asset, original)?;
    fs::write(
        imported.join("maps.xr"),
        r#"export component MapText inherits Window {
            out property <string> level-text: @text-file("courtyard.xrstage");
        }"#,
    )?;
    let filename = entry.to_str().ok_or("entry must be UTF-8")?;
    let asset = asset.canonicalize()?;
    let (_, inputs) =
        compile_with_inputs(source, filename, None, Some(std::slice::from_ref(&asset)))?;
    assert!(inputs.contains(&asset));
    let undeclared = compile_with_inputs(source, filename, None, Some(&[])).unwrap_err();
    assert!(
        undeclared
            .to_string()
            .contains("not declared in xr_ui_library")
    );

    let preview = prepare_preview(source, filename, BTreeMap::new())?;
    let overridden = prepare_preview(
        source,
        filename,
        BTreeMap::from([(asset.clone(), "Unsaved courtyard\n".into())]),
    )?;
    fn has_text(module: &mlir::Module, expected: &str) -> bool {
        fn check(op: mlir::OperationRef<'_>, expected: &str) -> bool {
            (op.name() == "xr.text_file" && op.attribute("contents") == Some(expected))
                || op.children().any(|child| check(child, expected))
        }
        module.operations().any(|op| check(op, expected))
    }
    assert!(has_text(&preview.module, original));
    assert!(overridden.inputs.contains(&asset));
    assert!(has_text(&overridden.module, "Unsaved courtyard\n"));
    let document = xrack_compiler::parse_document(source, filename, None)?;
    let lowered = xrack_compiler::lower(&document, filename)?;
    assert!(has_text(&lowered, original));

    fs::write(&asset, [0xff])?;
    let invalid = prepare_preview(source, filename, BTreeMap::new())
        .err()
        .ok_or("invalid UTF-8 accepted")?;
    assert!(invalid.to_string().contains("maps.xr:"));
    assert!(invalid.to_string().contains("text asset must be UTF-8"));
    fs::remove_file(&asset)?;
    let exported = preview.module.to_mlir();
    let restored = prepare_mlir_preview(&exported, filename)?;
    assert!(has_text(&restored.module, original));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn font_imports_are_verified_in_the_declaring_module_and_embedded_once() {
    use std::{fs, path::PathBuf};
    use xrack_compiler::{check_resources, compile_with_inputs, generate_rust, parse_document};

    let directory = std::env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-font-import-{}", std::process::id()));
    let dependency = directory.join("parts/font.xr");
    let font = directory.join("parts/demo.ttc");
    fs::create_dir_all(font.parent().unwrap()).unwrap();
    fs::write(
        &dependency,
        "import \"demo.ttc\";\nexport component FontLabel inherits Label { text <- \"XRACK\"; }\n",
    )
    .unwrap();
    let font_data = include_bytes!("../../../examples/layout/fonts/demo.ttc");
    fs::write(&font, font_data).unwrap();
    let source = r#"import { FontLabel } from "parts/font.xr";
        import "./parts/demo.ttc";
        export component App inherits Window { sample := FontLabel {} }
    "#;
    let filename = directory.join("app.xr");
    let filename = filename.to_str().unwrap();
    let doc = parse_document(source, filename, Some(std::slice::from_ref(&dependency))).unwrap();
    let module = xrack_compiler::lower(&doc, filename).unwrap();
    let imports: Vec<_> = module
        .operations()
        .filter(|op| op.name() == "xr.font")
        .collect();
    assert_eq!(imports.len(), 2);
    assert_eq!(imports[0].attr("path").unwrap(), "parts/demo.ttc");
    assert_eq!(imports[0].source_file(), dependency.to_str());
    let rust = generate_rust(&module, filename, Some(std::slice::from_ref(&font)))
        .unwrap()
        .to_string();
    assert_eq!(rust.matches("b\"ttcf").count(), 1);
    let (_, inputs) = compile_with_inputs(source, filename, None, None).unwrap();
    assert_eq!(
        inputs,
        [
            PathBuf::from(filename),
            dependency.canonicalize().unwrap(),
            font.canonicalize().unwrap(),
        ]
        .into_iter()
        .collect()
    );
    let missing = check_resources(&module, filename, Some(&[]))
        .unwrap_err()
        .to_string();
    assert!(missing.contains("parts/font.xr:1:1") && missing.contains("not declared"));

    fs::write(&font, b"ttcf\0\x01\0\0\xFF\xFF\xFF\xFF").unwrap();
    let invalid = check_resources(&module, filename, None)
        .unwrap_err()
        .to_string();
    assert!(invalid.contains("1 and 256 faces"), "{invalid}");
    fs::write(&font, b"invalid font").unwrap();
    let invalid = check_resources(&module, filename, None)
        .unwrap_err()
        .to_string();
    assert!(
        invalid.contains("parts/font.xr:1:1") && invalid.contains("invalid font face 0"),
        "{invalid}"
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn text_and_label_layout_options_are_typed_in_mlir() {
    let source = r#"
        export component App inherits Window {
            Label {
                text <- "A👩‍💻B";
                horizontal-alignment <- end;
                vertical-alignment <- bottom;
                overflow <- elide;
                wrap <- char-wrap;
                max-lines <- 2;
            }
            Text { wrap <- no-wrap; overflow <- clip; }
        }
    "#;
    let output = compile(source, "label.xr").unwrap();
    for kind in [
        "Label",
        "!xr.textoverflow",
        "!xr.texthorizontalalignment",
        "!xr.textverticalalignment",
    ] {
        assert!(output.mlir.contains(kind), "missing {kind}");
    }
    let raw = lower(source, "label.xr");
    let wrong = raw.replace(
        "name = \"horizontal-alignment\"",
        "name = \"vertical-alignment\"",
    );
    assert!(
        mlir::process(&wrong)
            .unwrap_err()
            .contains("incorrect text layout property type")
    );
    let wrong = source.replace("max-lines <- 2", "max-lines: true");
    assert!(
        compile(&wrong, "label.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn flexbox_layout_keeps_typed_direction_wrap_and_line_alignment() {
    let source = r#"
        export component App inherits Window {
            in property <FlexboxLayoutDirection> direction: row-reverse;
            FlexboxLayout {
                flex-direction <- root.direction;
                flex-wrap <- wrap-reverse;
                cross-axis-line-alignment <- space-evenly;
                spacing-horizontal <- 8px;
                Button { preferred-width <- 100px; }
            }
        }
    "#;
    let result = compile(source, "flex.xr").unwrap();
    assert!(result.mlir.contains("!xr.flexboxlayoutdirection"));
    assert!(result.mlir.contains("!xr.flexboxlayoutwrap"));
    let raw = lower(source, "flex.xr");
    let invalid = raw.replace(
        "name = \"spacing-horizontal\"",
        "name = \"cross-axis-line-alignment\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect FlexboxLayout property type")
    );
    let invalid = source.replace("wrap-reverse", "horizontal");
    assert!(compile(&invalid, "flex.xr").is_err());
}

#[test]
fn time_picker_verifies_types_events_and_time_fields_in_mlir() {
    let source = r#"
        export component App inherits Window {
            in-out property <Time> chosen: Time { hour: 12, minute: 32 };
            in-out property <bool> shown: false;
            out property <int> seconds: root.chosen.second;
            inline := TimePicker { time <-> root.chosen; changed(value) => { root.seconds = value.second; } }
            popup := TimePickerPopup {
                open <-> root.shown;
                time <-> root.chosen;
                accepted(value) => { root.seconds = value.second; }
                canceled => { root.seconds = 0; }
            }
        }
    "#;
    let raw = lower(source, "time.xr");
    for text in ["!xr.time", "xr.make_time", "xr.time_field"] {
        assert!(raw.contains(text), "missing {text}");
    }
    assert!(
        compile(source, "time.xr")
            .unwrap()
            .rust
            .to_string()
            .contains("TimePopupState")
    );
    assert!(
        mlir::process(&raw.replace("value = \"second\"", "value = \"day\""))
            .unwrap_err()
            .contains("requires hour, minute, or second")
    );
    assert!(
        compile(&source.replace("accepted(value)", "accepted()"), "time.xr")
            .err()
            .unwrap()
            .contains("expects one time parameter")
    );
    assert!(
        compile(
            &source.replace(
                "Time { hour: 12, minute: 32 }",
                "Date { year: 2024, month: 1, day: 1 }"
            ),
            "time.xr"
        )
        .err()
        .unwrap()
        .contains("type mismatch")
    );
}

#[test]
fn font_picker_verifies_construction_fields_links_and_callbacks() {
    let source = r#"
        export component App inherits Window {
            in-out property <Font> selected: Font {
                family: "serif", size: 18.5px, weight: 550, italic: false
            };
            out property <string> family <- root.selected.family;
            out property <Font> accepted-font;
            default-font <- root.selected;
            Text { font <- root.selected; font-weight <- 700; }
            picker := FontPickerPopup {
                open <- true;
                font <-> root.selected;
                preview-text <- root.family;
                accepted(value) => { root.accepted-font = value; }
            }
        }
    "#;
    let raw = lower(source, "font.xr");
    let compiled = compile(source, "font.xr").unwrap();
    for op in [
        "xr.make_font",
        "xr.font_field",
        "xr.control_link",
        "!xr.font",
    ] {
        assert!(compiled.mlir.contains(op), "missing {op}");
    }
    assert!(compiled.rust.to_string().contains("FontPopupState"));
    for (from, to, message) in [
        (
            "value = \"family\"",
            "value = \"size\"",
            "incorrect font field or type",
        ),
        (
            "name = \"preview-text\"",
            "name = \"font\"",
            "incorrect font picker property type",
        ),
        (
            "name = \"accepted\"",
            "name = \"canceled\"",
            "invalid picker event or signature",
        ),
    ] {
        let invalid = raw.replace(from, to);
        assert_ne!(raw, invalid);
        let error = mlir::process(&invalid).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    for (from, to, message) in [
        ("size: 18.5px", "size: true", "type mismatch"),
        (", italic: false", "", "missing record field"),
        (".family", ".unknown", "Font has no field"),
        (
            "font <-> root.selected",
            "font <-> root.family",
            "read-only",
        ),
    ] {
        let invalid = source.replacen(from, to, 1);
        let error = compile(&invalid, "font.xr")
            .err()
            .expect("invalid Font compiled");
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn password_mode_and_reveal_are_typed_in_mlir() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> secret;
            in property <InputType> mode: InputType.password;
            in property <bool> reveal: false;
            LineEdit {
                input-type <- root.mode;
                password-visible <- root.reveal;
                text <-> root.secret;
            }
        }
    "#;
    let compilation = compile(source, "password.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.inputtype"));
    assert!(
        compilation
            .rust
            .to_string()
            .contains("InputType :: Password")
    );
    let raw = lower(source, "password.xr");
    assert!(
        mlir::process(&raw.replace("name = \"input-type\"", "name = \"password-visible\""))
            .unwrap_err()
            .contains("incorrect password input property or type")
    );
    assert!(
        compile(&source.replace("LineEdit", "SearchField"), "password.xr")
            .err()
            .unwrap()
            .contains("input-type")
    );
}

#[test]
fn text_editor_constraints_are_verified_in_semantics_and_mlir() {
    let source = r#"
        export component App inherits Window {
            LineEdit { input-type <- number; maximum-length <- 4; }
            TextInput { input-type <- decimal; decimal-separator <- ","; }
            LineEdit { input-type <- search; }
            LineEdit { input-type <- email; }
            TextInput { input-type <- InputType.url; }
            ComboBox { editable <- true; input-type <- tel; }
            TextArea { maximum-length <- 20; }
        }
    "#;
    let compilation = compile(source, "constraints.xr").unwrap();
    let rust = compilation.rust.to_string();
    for mode in ["Number", "Decimal", "Search", "Email", "Url", "Tel"] {
        assert!(rust.contains(&format!("InputType :: {mode}")));
    }
    let wrong_type = source.replace("maximum-length <- 4", "maximum-length: true");
    assert!(compile(&wrong_type, "constraints.xr").is_err());
    assert!(
        compile(
            &source.replace("InputType.url", "InputType.uri"),
            "constraints.xr"
        )
        .is_err()
    );

    let raw = lower(source, "constraints.xr");
    assert!(raw.contains("\"tel\""));
    assert!(mlir::process(&raw.replace("\"tel\"", "\"unsupported-input-type\"")).is_err());
    let wrong_type = raw.replace("name = \"decimal-separator\"", "name = \"maximum-length\"");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("maximum-length requires an integer")
    );
    let wrong_kind = raw.replace(
        "kind = #xr.item_kind<TextArea>",
        "kind = #xr.item_kind<Text>",
    );
    assert!(
        mlir::process(&wrong_kind)
            .unwrap_err()
            .contains("maximum-length requires an integer")
    );
    let wrong_enum = raw.replace("value = \"decimal\"", "value = \"hexadecimal\"");
    assert!(mlir::process(&wrong_enum).is_err());
}

#[test]
fn keyboard_assistance_is_typed_and_verified_in_mlir() {
    let source = r#"
        export component App inherits Window {
            in property <KeyboardCapitalization> capitalization: KeyboardCapitalization.words;
            LineEdit { keyboard-capitalization <- root.capitalization; auto-correct <- false; }
            TextArea { keyboard-capitalization <- characters; spell-check <- true; }
        }
    "#;
    let compilation = compile(source, "keyboard.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.keyboardcapitalization"));
    for name in ["Words", "Characters"] {
        assert!(
            compilation
                .rust
                .to_string()
                .contains(&format!("KeyboardCapitalization :: {name}"))
        );
    }
    assert!(compile(&source.replace("TextArea", "Rectangle"), "keyboard.xr").is_err());
    let raw = lower(source, "keyboard.xr");
    assert!(mlir::process(&raw.replace("\"characters\"", "\"uppercase\"")).is_err());
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<TextArea>",
            "kind = #xr.item_kind<Rectangle>"
        ))
        .is_err()
    );
}

#[test]
fn keyboard_navigation_is_a_boolean_for_text_editors() {
    let source = r#"
        export component App inherits Window {
            in property <bool> navigate: true;
            TextArea { keyboard-navigation <- root.navigate; }
            LineEdit { return-key <- next; keyboard-navigation <- false; }
        }
    "#;
    let compilation = compile(source, "keyboard-navigation.xr").unwrap();
    assert!(compilation.mlir.contains("name = \"keyboard-navigation\""));
    assert!(
        compile(
            &source.replace("root.navigate", "1"),
            "keyboard-navigation.xr"
        )
        .is_err()
    );
    assert!(
        compile(
            &source.replace("TextArea", "Rectangle"),
            "keyboard-navigation.xr"
        )
        .is_err()
    );

    let raw = lower(source, "keyboard-navigation.xr");
    let invalid = raw.replace(
        "kind = #xr.item_kind<TextArea>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("keyboard-navigation requires a boolean")
    );
}

#[test]
fn return_key_hints_are_typed_and_limited_to_single_line_editors() {
    let source = r#"
        export component App inherits Window {
            in property <ReturnKey> action: ReturnKey.next;
            LineEdit { return-key <- root.action; }
            TextInput { return-key <- done; }
            ComboBox { editable <- true; return-key <- auto; }
            LineEdit { return-key <- go; }
            TextInput { return-key <- ReturnKey.send; }
            ComboBox { editable <- true; return-key <- search; }
            LineEdit { return-key <- previous; }
        }
    "#;
    let compilation = compile(source, "return-key.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.returnkey"));
    for mode in ["Next", "Done", "Auto", "Go", "Send", "Search", "Previous"] {
        assert!(
            compilation
                .rust
                .to_string()
                .contains(&format!("ReturnKey :: {mode}"))
        );
    }
    assert!(compile(&source.replace("<ReturnKey>", "<string>"), "return-key.xr").is_err());
    assert!(compile(&source.replace("TextInput", "TextArea"), "return-key.xr").is_err());
    let raw = lower(source, "return-key.xr");
    assert!(mlir::process(&raw.replace("\"previous\"", "\"unsupported\"")).is_err());
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<TextInput>",
            "kind = #xr.item_kind<TextArea>"
        ))
        .is_err()
    );
}

#[test]
fn day_cell_templates_verify_typed_context_and_visual_content() {
    let source = r#"
        component App inherits Window {
            MonthGrid {
                DayCell {
                    accessible-description <- cell-today ? "Today" : "";
                    Text { text <- "" + cell-date.day + " / " + cell-week; }
                }
            }
        }
    "#;
    let compiled = compile(source, "day-cell.xr").unwrap();
    assert!(compiled.mlir.contains("kind = #xr.item_kind<DayCell>"));
    assert!(compiled.mlir.contains("value = \"cell-week\""));
    let raw = lower(source, "day-cell.xr");
    let invalid = raw.replace("value = \"cell-week\"", "value = \"cell-selected\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid DayCell parameter or type")
    );
    for (invalid, diagnostic) in [
        (
            source.replace("MonthGrid {", "Rectangle {"),
            "DayCell requires an anonymous template",
        ),
        (
            source.replace("DayCell {", "DayCell { Button {}"),
            "DayCell accepts visual elements",
        ),
        (
            source.replace("DayCell {", "DayCell {} DayCell {"),
            "MonthGrid accepts only one DayCell",
        ),
        (
            source.replace("MonthGrid {", "Text { text: cell-date; } MonthGrid {"),
            "unknown property `cell-date`",
        ),
    ] {
        assert!(
            compile(&invalid, "day-cell.xr")
                .err()
                .unwrap()
                .contains(diagnostic)
        );
    }
}

#[test]
fn calendar_parts_verify_typed_months_weekday_labels_and_activation() {
    let source = r#"
        component App inherits Window {
            in-out property <Date> selected: Date { year: 2021, month: 1, day: 1 };
            in-out property <Date> month: root.selected;
            DayOfWeekRow { week-start <- 7; weekday-labels <- ["M", "T", "W", "T", "F", "S", "S"]; }
            WeekNumberColumn { display-month <- root.month; week-start <- 7; }
            grid := MonthGrid {
                date <-> root.selected;
                display-month <-> root.month;
                today <- root.selected;
                activated(date) => { root.selected = date; }
            }
        }
    "#;
    let compiled = compile(source, "month-grid.xr").unwrap();
    for kind in ["MonthGrid", "DayOfWeekRow", "WeekNumberColumn"] {
        assert!(
            compiled
                .mlir
                .contains(&format!("kind = #xr.item_kind<{kind}>"))
        );
    }
    for invalid in [
        source.replace("today <- root.selected", "today: 7"),
        source.replace(
            "display-month <-> root.month",
            "display-month <-> root.selected",
        ),
        source.replace("activated(date)", "activated()"),
    ] {
        assert!(compile(&invalid, "month-grid.xr").is_err());
    }
    let raw = lower(source, "month-grid.xr");
    let invalid = raw.replace("name = \"today\"", "name = \"weekday-labels\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect Calendar property type")
    );
}

#[test]
fn multiline_edit_has_a_typed_wrap_and_edit_callback() {
    let source = r#"export component Editor inherits TextArea {
        in-out property <string> value;
        wrap <- TextWrap.char-wrap;
        text <-> root.value;
        edited(text) => { root.value = text; }
    }"#;
    let result = compile(source, "editor.xr").unwrap();
    assert!(result.mlir.contains("!xr.textwrap"));
    assert!(result.mlir.contains("xr.control_link"));
    assert!(
        compile(&source.replace("edited(text)", "edited()"), "editor.xr")
            .err()
            .unwrap()
            .contains("expects one string parameter")
    );
    assert!(
        compile(&source.replace("TextWrap.char-wrap", "true"), "editor.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn markdown_literals_are_typed_in_mlir_and_compiled_to_static_style_ranges() {
    let source = r#"export component App inherits Window {
        in property <styled-text> body: @markdown("**bold** `code`");
        StyledText { text <- root.body; }
    }"#;
    let compiled = compile(source, "markdown.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.markdown\""));
    assert!(compiled.mlir.contains("!xr.styledtext"));
    let tokens = compiled.rust.to_string();
    assert!(tokens.contains("CompiledStyledText :: new (\"bold code\""));
    assert!(tokens.contains("bold : true"));
    assert!(tokens.contains("monospace : true"));
    let invalid = source.replace("StyledText {", "Label {");
    assert!(
        compile(&invalid, "markdown.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );

    let invalid = source.replace("**bold** `code`", "![image](assets/image.png)");
    let error = compile(&invalid, "markdown.xr").err().unwrap();
    assert!(error.contains("markdown.xr:2:"), "{error}");
    assert!(
        error.contains("unsupported Markdown syntax: images"),
        "{error}"
    );

    let raw = lower(source, "markdown.xr");
    let malformed = raw.replace(
        "kind = #xr.item_kind<StyledText>",
        "kind = #xr.item_kind<Label>",
    );
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("incorrect text layout property type")
    );
}

#[test]
fn markdown_links_compile_with_a_typed_activation_handler() {
    let source = r#"export component App inherits Window {
        out property <string> destination: "";
        body := StyledText {
            text <- @markdown("[**manual**](#docs)");
            link-color <- #41a6e7;
            link-activated(target) => { root.destination = target; }
        }
    }"#;
    let compiled = compile(source, "links.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"link-activated\""));
    let tokens = compiled.rust.to_string();
    assert!(tokens.contains("StyledLink"));
    assert!(tokens.contains("Borrowed (\"#docs\")"));
    assert!(tokens.contains("ControlAction :: ActivateTextLink"));
    let raw = lower(source, "links.xr");
    let malformed = raw.replace("link-activated", "clicked");
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("StyledText requires link-activated(string)")
    );
    let malformed = source.replace("link-activated(target)", "link-activated(target, extra)");
    assert!(
        compile(&malformed, "links.xr")
            .err()
            .unwrap()
            .contains("expects one string parameter")
    );
}

#[test]
fn composition_properties_have_typed_bindings_on_nodes_and_instances() {
    let source = r#"component Card inherits Rectangle { background <- #024; }
    export component App inherits Window {
        in property <bool> raised: true;
        panel := Rectangle {
            opacity <- 0.5;
            z <- 2;
            animate opacity { duration: 120ms; }
        }
        Card { opacity <- 0.75; z <- -1; }
        states [ raise when root.raised: { panel.opacity: 1; panel.z: 3; } ]
    }"#;
    let result = compile(source, "compositing.xr").unwrap();
    for line in result
        .mlir
        .lines()
        .filter(|line| line.contains("name = \"opacity\"") || line.contains("name = \"z\""))
    {
        if !line.contains("xr.animate") {
            assert!(line.contains("!xr.float"), "{line}");
        }
    }
    assert!(
        result
            .mlir
            .lines()
            .any(|line| line.contains("\"xr.layout_bind\"") && line.contains("name = \"z\""))
    );
    let invalid = source.replace("opacity <- 0.5", "opacity: true");
    assert!(
        compile(&invalid, "compositing.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source.replace("opacity <- 0.5;", "Timer { opacity: 0.5; }");
    assert!(compile(&invalid, "compositing.xr").is_err());

    let raw = lower(source, "compositing.xr");
    let invalid = raw.replace("name = \"background\"", "name = \"opacity\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("z and opacity require")
    );
}

#[test]
fn editor_preview_compiles_open_buffers_and_reports_import_dependencies() {
    let dir = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-editor-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let entry = dir.join("editor.xr");
    let imported = dir.join("widget.xr");
    let new_import = dir.join("new.xr");
    std::fs::write(&entry, "unparseable saved entry").unwrap();
    std::fs::write(&imported, "unparseable saved import").unwrap();
    let preview = xrack_compiler::compile_preview(
        r#"import { Card as Tile } from "widget.xr";
        import { NewItem } from "new.xr";
        component Internal inherits Rectangle {}
        export component App inherits Window { Tile {} NewItem {} }"#,
        entry.to_str().unwrap(),
        [
            (
                imported.clone(),
                "export component Card inherits Rectangle { width <- 37px; }".into(),
            ),
            (
                new_import.clone(),
                "export component NewItem inherits Rectangle { width <- 41px; }".into(),
            ),
        ]
        .into(),
    )
    .unwrap();
    assert_eq!(preview.components, ["App", "Internal"]);
    assert_eq!(
        preview.inputs,
        [
            entry,
            imported.canonicalize().unwrap(),
            dir.canonicalize().unwrap().join("new.xr"),
        ]
        .into()
    );
    let rust = preview.rust.to_string();
    assert!(
        rust.contains("__xrack_preview_component") && rust.contains("37") && rust.contains("41")
    );
    assert!(!new_import.exists());
    assert_eq!(
        std::fs::read_to_string(imported).unwrap(),
        "unparseable saved import"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn editing_finished_handler_is_typed_and_scoped_to_text_editors() {
    let source = r#"
        export component App inherits Window {
            out property <string> saved;
            notes := TextArea {
                editing-finished(text, acceptable) => {
                    root.saved = acceptable ? text : "";
                }
            }
        }
    "#;
    assert!(compile(source, "editor-events.xr").is_ok());
    assert!(compile(&source.replace("TextArea", "Button"), "editor-events.xr").is_err());
    assert!(
        compile(
            &source.replace("(text, acceptable)", "()"),
            "editor-events.xr"
        )
        .is_err()
    );
    let ir = lower(source, "editor-events.xr");
    assert!(mlir::process(&ir).is_ok());
    let invalid = ir.replace(r#"\22ty\22:\22bool\22"#, r#"\22ty\22:\22int\22"#);
    assert_ne!(ir, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("editing-finished requires")
    );
}

#[test]
fn input_mask_type_and_pattern_are_checked() {
    let source = r#"
        export component App inherits Window {
            code := LineEdit { input-mask <- "AA-999"; maximum-length <- 6; }
            out property <bool> ready <- code.acceptable-input;
        }
    "#;
    assert!(compile(source, "masked.xr").is_ok());
    let cycle = source.replace(r#""AA-999""#, r#"self.acceptable-input ? "A" : "9""#);
    assert!(compile(&cycle, "masked.xr").is_err());
    let invalid = source.replace(r#""AA-999""#, r#""---""#);
    assert!(
        compile(&invalid, "masked.xr")
            .err()
            .unwrap()
            .contains("requires at least one slot")
    );
    let invalid = source.replace("LineEdit", "TextArea");
    assert!(
        compile(&invalid, "masked.xr")
            .err()
            .unwrap()
            .contains("input-mask")
    );
    let raw = lower(
        &source.replace(r#"input-mask <- "AA-999";"#, ""),
        "masked.xr",
    );
    let invalid = raw.replace(r#"name = "maximum-length""#, r#"name = "input-mask""#);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("input-mask requires a string")
    );
}

#[test]
fn input_validity_is_a_typed_read_only_editor_property() {
    let source = r#"
        export component App inherits Window {
            editor := LineEdit { text <- "AB"; }
            out property <InputValidity> state <- editor.input-validity;
            out property <bool> may-submit <- root.state == InputValidity.acceptable;
        }
    "#;
    let output = compile(source, "input-validity.xr").unwrap();
    assert!(output.mlir.contains("xr.text_validity"));
    assert!(output.mlir.contains("!xr.inputvalidity"));
    let invalid = source.replace(
        r#"text <- "AB";"#,
        "input-validity: InputValidity.acceptable;",
    );
    assert!(
        compile(&invalid, "input-validity.xr")
            .err()
            .unwrap()
            .contains("read-only")
    );
    let raw = lower(source, "input-validity.xr");
    let wrong_owner = raw.replace(
        "kind = #xr.item_kind<LineEdit>",
        "kind = #xr.item_kind<Button>",
    );
    assert_ne!(raw, wrong_owner);
    assert!(
        mlir::process(&wrong_owner)
            .unwrap_err()
            .contains("input-validity requires a statically addressed text editor")
    );
    let invalid_case = raw.replace(r#"value = "acceptable""#, r#"value = "pending""#);
    assert_ne!(raw, invalid_case);
    assert!(mlir::process(&invalid_case).is_err());
}

#[test]
fn iso_time_helpers_and_popup_bounds_use_typed_ir() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> text: "13:30:42";
            in property <Time> latest: Time { hour: 17 };
            out property <Time> typed <- Times.parse-iso(root.text, root.latest);
            out property <bool> valid <- Times.is-valid-iso(root.text) && Times.in-range(root.typed, Time { hour: 9 }, root.latest);
            out property <string> display <- Times.format-iso(root.typed, false);
            TimePickerPopup { minimum-time <- Time { hour: 9 }; maximum-time <- root.latest; }
        }
    "#;
    let output = compile(source, "time-field.xr").unwrap();
    for op in [
        "xr.time_parse_iso",
        "xr.time_is_valid_iso",
        "xr.time_in_range",
        "xr.time_format_iso",
        r#"name = "maximum-time""#,
    ] {
        assert!(output.mlir.contains(op), "{op}");
    }
    assert!(
        compile(
            &source.replace("maximum-time <- root.latest", "maximum-time: 17"),
            "time-field.xr"
        )
        .is_err()
    );
    assert!(
        compile(
            &source.replace("TimePickerPopup", "TimePicker"),
            "time-field.xr"
        )
        .is_err()
    );
    let raw = lower(
        r#"export component App inherits Window { TimePickerPopup { show-seconds <- true; } }"#,
        "time-field.xr",
    );
    let raw = raw.replace(r#"name = "show-seconds""#, r#"name = "minimum-time""#);
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("time bounds require a Time on TimePickerPopup")
    );
}

#[test]
fn editor_appearance_checks_types_and_owners() {
    let source = r#"
        export component App inherits Window {
            editor := LineEdit { padding-left <- 16px; placeholder-text-color <- #ffb554; }
        }
    "#;
    let output = compile(source, "appearance.xr").unwrap();
    assert!(output.mlir.contains(r#"name = "padding-left""#));
    assert!(output.mlir.contains(r#"name = "placeholder-text-color""#));
    assert!(compile(&source.replace("LineEdit", "Rectangle"), "appearance.xr").is_err());
    assert!(compile(&source.replace("16px", "false"), "appearance.xr").is_err());
    let invalid = lower(
        &source.replace(
            "placeholder-text-color <- #ffb554;",
            "placeholder-text: \"hint\";",
        ),
        "appearance.xr",
    )
    .replace(
        r#"name = "placeholder-text""#,
        r#"name = "placeholder-text-color""#,
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect text editor appearance property or type")
    );
}

#[test]
fn password_character_checks_element_and_type_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            editor := LineEdit { input-type <- password; password-character <- "🔒"; }
        }
    "#;
    let output = compile(source, "password-character.xr").unwrap();
    assert!(output.mlir.contains(r#"name = "password-character""#));
    assert!(compile(&source.replace(r#""🔒""#, "true"), "password-character.xr").is_err());
    let wrong_element = source
        .replace("LineEdit", "TextArea")
        .replace("input-type <- password;", "");
    assert!(compile(&wrong_element, "password-character.xr").is_err());
    let wrong_type = lower(
        &source.replace(r#"password-character <- "🔒";"#, "password-visible: true;"),
        "password-character.xr",
    );
    let invalid = wrong_type.replace(
        r#"name = "password-visible""#,
        r#"name = "password-character""#,
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect password input property or type")
    );
}

#[test]
fn password_mask_delay_checks_raw_mlir_and_source_types() {
    let source = r#"
        export component App inherits Window {
            editor := LineEdit { input-type <- password; password-mask-delay <- 750; }
        }
    "#;
    let output = compile(source, "password-mask-delay.xr").unwrap();
    assert!(output.mlir.contains(r#"name = "password-mask-delay""#));
    assert!(compile(&source.replace("750", "true"), "password-mask-delay.xr").is_err());
    let invalid = lower(
        &source.replace("password-mask-delay <- 750;", "password-visible: true;"),
        "password-mask-delay.xr",
    )
    .replace(
        r#"name = "password-visible""#,
        r#"name = "password-mask-delay""#,
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect password input property or type")
    );
}

#[test]
fn text_editing_commands_check_operand_types_and_read_only_targets() {
    let source = r#"
        export component App inherits Window {
            field := LineEdit {}
            button := Button {
                clicked => {
                    field.insert-text(3, "note");
                    field.replace-text(1, 2, "é");
                    field.remove-text(0, 1);
                    field.append-text("!");
                    field.clear-text();
                }
            }
        }
    "#;
    let output = compile(source, "text-commands.xr").unwrap();
    assert!(output.mlir.contains(r#"method = "replace-text""#));
    assert!(output.mlir.contains("!xr.string"));
    assert!(
        compile(&source.replace(r#"3, "note""#, "3, 4"), "text-commands.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    assert!(
        compile(
            &source.replace("LineEdit", "StyledText"),
            "text-commands.xr"
        )
        .is_err()
    );
    let raw = lower(source, "text-commands.xr");
    let bad = raw.replace(r#"method = "replace-text""#, r#"method = "remove-text""#);
    assert_ne!(raw, bad);
    assert!(
        mlir::process(&bad)
            .unwrap_err()
            .contains("valid text edit signature")
    );
}

#[test]
fn text_selection_colors_are_bound_and_type_checked() {
    let source = r#"
        export component App inherits Window {
            in-out property <color> ink: #ffe600;
            LineEdit { selection-color <- #603fa2; selected-text-color <- root.ink; }
            TextArea { selection-color <- #603fa2; selected-text-color <- root.ink; }
            StyledText { selectable <- true; selected-text-color <- root.ink; }
        }
    "#;
    let output = compile(source, "selection-colors.xr").unwrap();
    assert!(output.mlir.contains(r#"name = "selected-text-color""#));
    assert!(
        compile(&source.replace("root.ink", "true"), "selection-colors.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    assert!(compile(&source.replace("TextArea", "Label"), "selection-colors.xr").is_err());
    let raw = lower(source, "selection-colors.xr");
    let invalid = raw.replace(
        "kind = #xr.item_kind<LineEdit>",
        "kind = #xr.item_kind<Label>",
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a color on a text editor or StyledText")
    );
}

#[test]
fn typography_commands_and_selection_properties_remain_typed_in_raw_mlir() {
    let source = r#"export component Typeset inherits Window {
        in-out property <styled-text> content: @markdown("Hello");
        body := TextArea { styled-content <-> root.content; }
        out property <CheckState> hi <- body.selection-superscript;
        out property <CheckState> lo <- body.selection-subscript;
        out property <int> level <- body.heading-level;
        out property <string> link <- body.selection-link;
        out property <length> selected-size <- body.selection-font-size;
        out property <color> selected-color <- body.selection-text-color;
        out property <CheckState> bg <- body.selection-text-background-state;
        out property <length> before <- body.paragraph-space-before;
        out property <length> after <- body.paragraph-space-after;
        out property <int> quote-depth <- body.quote-depth;
        out property <float> adjustable <- body.paragraph-line-height-factor;
        out property <int> colspan-value <- body.table-column-span;
        out property <string> axes <- body.selection-font-variations;
        out property <CheckState> toggles <- body.selection-font-features-state;
        out property <TextHorizontalAlignment> alignment <- body.paragraph-alignment;
        out property <LayoutDirection> direction <- body.paragraph-direction;
        public function choose(name:string, size:length) {
            body.set-font-family(name); body.set-font-size(size);
            body.set-link(name); body.remove-link(); body.duplicate-selection();
            body.set-heading-level(2); body.set-paragraph-alignment(TextHorizontalAlignment.center);
            body.set-paragraph-space-before(4px); body.set-paragraph-space-after(12px);
            body.set-paragraph-line-height-factor(1.5); body.set-first-line-indent(-8px);
            body.set-quote-depth(2); body.insert-horizontal-rule();
            body.set-paragraph-alignment(TextHorizontalAlignment.justify);
            body.merge-cell-right(); body.split-cell();
            body.set-column-width(125px); body.set-table-width-percent(100.0);
            body.set-font-features("kern=0"); body.set-font-variations("wght=600");
            body.set-letter-spacing(2px); body.set-font-weight(600);
            body.reset-paragraph-alignment();
            body.set-paragraph-direction(LayoutDirection.right-to-left);
            body.reset-paragraph-direction();
            body.toggle-superscript(); body.toggle-subscript();
            body.reset-font-size(); body.reset-font-family();
        }
    }"#;
    for kind in ["TextArea", "TextEdit"] {
        let valid = source.replace("TextArea", kind);
        compile(&valid, "typography.xr").unwrap();
        let raw = lower(&valid, "typography.xr");
        for (from, to) in [
            (
                r#"method = "set-font-family""#,
                r#"method = "set-font-size""#,
            ),
            (
                r#"method = "set-font-size""#,
                r#"method = "set-font-family""#,
            ),
            (
                r#"method = "set-font-size""#,
                r#"method = "toggle-subscript""#,
            ),
            (
                r#"method = "toggle-superscript""#,
                r#"method = "set-font-size""#,
            ),
            (
                r#"value = "selection-subscript""#,
                r#"value = "text-length""#,
            ),
            (
                r#"method = "set-paragraph-line-height-factor""#,
                r#"method = "set-paragraph-line-height""#,
            ),
            (
                r#"method = "set-table-width-percent""#,
                r#"method = "set-column-width""#,
            ),
            (
                r#"value = "paragraph-line-height-factor""#,
                r#"value = "paragraph-line-height""#,
            ),
        ] {
            let bad = raw.replacen(from, to, 1);
            assert_ne!(raw, bad, "{from}");
            assert!(mlir::process(&bad).is_err(), "{from} -> {to}");
        }
        for (from, to) in [
            ("set-font-family(name)", "set-font-family(size)"),
            ("set-link(name)", "set-link(size)"),
            ("duplicate-selection()", "duplicate-selection(1)"),
            ("remove-link()", "remove-link(false)"),
            ("<color> selected-color", "<string> selected-color"),
            ("<length> selected-size", "<int> selected-size"),
            ("<CheckState> bg", "<bool> bg"),
            ("set-heading-level(2)", "set-heading-level(true)"),
            (
                "set-paragraph-direction(LayoutDirection.right-to-left)",
                "set-paragraph-direction(TextHorizontalAlignment.left)",
            ),
            ("<LayoutDirection> direction", "<int> direction"),
            (
                "set-paragraph-space-before(4px)",
                "set-paragraph-space-before(4)",
            ),
            (
                "set-paragraph-space-after(12px)",
                "set-paragraph-space-after(false)",
            ),
            ("<length> after", "<int> after"),
            (
                "set-paragraph-line-height-factor(1.5)",
                "set-paragraph-line-height-factor(4px)",
            ),
            ("set-quote-depth(2)", "set-quote-depth(2px)"),
            (
                "set-first-line-indent(-8px)",
                "set-first-line-indent(false)",
            ),
            ("merge-cell-right()", "merge-cell-right(1)"),
            ("set-column-width(125px)", "set-column-width(125)"),
            ("<string> axes", "<bool> axes"),
            ("set-font-weight(600)", "set-font-weight(false)"),
            ("<float> adjustable", "<length> adjustable"),
            ("<int> colspan-value", "<string> colspan-value"),
            (
                "set-paragraph-alignment(TextHorizontalAlignment.center)",
                "set-paragraph-alignment(2)",
            ),
            ("set-font-size(size)", "set-font-size(18)"),
            ("toggle-subscript()", "toggle-subscript(false)"),
            ("reset-font-family()", "reset-font-family(name)"),
            ("<CheckState> hi", "<bool> hi"),
            ("styled-content <->", "styled-content <-"),
        ] {
            assert!(
                compile(&valid.replace(from, to), "invalid-typography.xr").is_err(),
                "{to}"
            );
        }
    }
}

#[test]
fn rich_text_links_marks_and_exports_have_verified_types() {
    let source = r##"export component App inherits Window {
        out property <string> last: "";
        body := TextArea {
            text: "North"; styled-content: @markdown("**[North](#n)**");
            copy-with-formatting: true; link-color: #00765b;
            link-activated(href) => {root.last=href;}
            link-hovered(href) => {root.last=href;}
        }
        out property <CheckState> strong <- body.selection-bold;
        out property <string> url <- body.link-at(1px,2px);
        out property <string> hover <- body.hovered-link;
        out property <string> html <- Strings.to-html(body.get-formatted-text(0,5));
    }"##;
    for kind in ["TextArea", "TextEdit"] {
        let code = source.replace("TextArea", kind);
        if let Err(error) = compile(&code, "rich.xr") {
            panic!("{error}")
        }
        let raw = lower(&code, "rich.xr");
        for (from, to) in [
            (r#"value = "selection-bold""#, r#"value = "display-text""#),
            (r#"value = "hovered-link""#, r#"value = "selection-bold""#),
            (r#"value = "to-html""#, r#"value = "from-html""#),
            (
                r#"name = "copy-with-formatting""#,
                r#"name = "selection-underline""#,
            ),
        ] {
            let bad = raw.replacen(from, to, 1);
            assert_ne!(raw, bad);
            assert!(mlir::process(&bad).is_err(), "{from} -> {to}");
        }
    }
    for (from, to) in [
        ("copy-with-formatting: true", "copy-with-formatting: 1"),
        (
            "copy-with-formatting: true",
            "selection-italic: CheckState.checked",
        ),
        ("link-activated(href)", "link-activated()"),
        ("body.get-formatted-text", "body.get-text"),
        ("body.link-at(1px,2px)", "body.link-at(1,2)"),
        ("<CheckState> strong", "<bool> strong"),
        ("link-color: #00765b", "link-color: true"),
    ] {
        assert!(
            compile(&source.replace(from, to), "invalid-rich.xr").is_err(),
            "{to}"
        );
    }
}

#[test]
fn text_view_queries_check_receiver_arguments_and_result_types_in_mlir() {
    let source = r#"export component Demo inherits Window {
        f := TextArea { text: "北👩‍💻"; }
        out property <int> index <- f.position-at(2px,3px);
        out property <bounds2d> box <- f.position-to-rectangle(1);
        out property <bounds2d> caret <- f.cursor-rectangle;
        out property <string> display <- f.display-text;
        out property <string> mark <- f.preedit-text;
        single := TextInput {}
        out property <string> typing <- single.preedit-text;
        out property <bool> rtl <- f.is-right-to-left(0, f.text-length);
        out property <length> width-read <- f.content-width;
        out property <int> count <- f.line-count;
        t := StyledText { text: @markdown("[title](#url)"); }
        out property <string> url <- t.link-at(2px,3px);
        out property <string> hover <- t.hovered-link;
        out property <string> sub <- t.get-text(0,2);
        out property <styled-text> part <- t.get-formatted-text(0,2);
        out property <styled-text> html <- Strings.from-html(root.sub);
        out property <styled-text> md <- Strings.from-markdown(root.sub);
        out property <string> plain <- Strings.plain-text(root.part);
        label := Label { text:"truncated"; max-lines: 1; }
        out property <bool> clipped <- label.truncated;
    }"#;
    if let Err(error) = compile(source, "queries.xr") {
        panic!("{error}")
    }
    let raw = lower(source, "queries.xr");
    assert!(raw.contains("text_query"));
    for (from, to) in [
        (
            r#"value = "cursor-rectangle""#,
            r#"value = "content-width""#,
        ),
        (r#"value = "position-at""#, r#"value = "get-text""#),
        (r#"value = "get-formatted-text""#, r#"value = "get-text""#),
        (r#"value = "from-html""#, r#"value = "plain-text""#),
        (r#"value = "plain-text""#, r#"value = "trim""#),
        (r#"value = "preedit-text""#, r#"value = "link-at""#),
    ] {
        let bad = raw.replacen(from, to, 1);
        assert_ne!(raw, bad);
        assert!(mlir::process(&bad).is_err(), "{from} replaced with {to}");
    }
    for (from, to) in [
        ("f.position-at(2px,3px)", "f.position-at(2px)"),
        ("f.position-to-rectangle(1)", "f.position-to-rectangle(1px)"),
        ("f.display-text", "label.display-text"),
        ("f.line-count", "label.position-at(1px,2px)"),
        ("t.link-at", "single.link-at"),
        ("single.preedit-text", "single.hovered-link"),
        (
            "Strings.from-html(root.sub)",
            "Strings.from-html(root.part)",
        ),
        (
            "Strings.from-markdown(root.sub)",
            "Strings.from-markdown(2)",
        ),
        (
            "Strings.plain-text(root.part)",
            "Strings.plain-text(root.sub)",
        ),
        ("f := TextArea {", "f := TextArea { line-count: 2;"),
    ] {
        assert!(
            compile(&source.replace(from, to), "bad-query.xr").is_err(),
            "{to}"
        );
    }
}

#[test]
fn editor_document_revisions_use_integer_bindings_in_both_frontends() {
    let source = r#"export component App inherits Window {
        in property <int> revision;
        TextArea { document-revision <- root.revision; }
        TextEdit { document-revision: 1; }
        LineEdit { document-revision: 2; }
        SearchField { document-revision: 3; }
        TextInput { document-revision: 4; }
        ComboBox { editable: true; document-revision: 5; }
        StyledText { selectable: true; document-revision: 6; }
    }"#;
    if let Err(error) = compile(source, "revision.xr") {
        panic!("{error}");
    }
    assert!(compile(&source.replace("TextArea", "Label"), "revision.xr").is_err());
    assert!(compile(&source.replace("root.revision", "false"), "revision.xr").is_err());
    let raw = lower(source, "revision.xr");
    let other = raw.replacen(
        "kind = #xr.item_kind<TextArea>",
        "kind = #xr.item_kind<Label>",
        1,
    );
    assert_ne!(raw, other);
    assert!(
        mlir::process(&other)
            .unwrap_err()
            .contains("document-revision")
    );
}

#[test]
fn persistent_selection_is_a_boolean_editor_binding() {
    let source = r#"
        export component App inherits Window {
            TextArea { persistent-selection <- true; }
            LineEdit { persistent-selection <- false; }
            ComboBox { editable <- true; persistent-selection <- true; }
        }
    "#;
    assert!(compile(source, "persistent.xr").is_ok());
    assert!(
        compile(&source.replace("TextArea", "Label"), "persistent.xr")
            .err()
            .unwrap()
            .contains("persistent-selection")
    );
    assert!(
        compile(
            &source.replace("persistent-selection <- true", "persistent-selection: 2"),
            "persistent.xr"
        )
        .err()
        .unwrap()
        .contains("type mismatch")
    );
    let raw = lower(source, "persistent.xr");
    let bad = raw.replacen(
        "kind = #xr.item_kind<TextArea>",
        "kind = #xr.item_kind<Label>",
        1,
    );
    assert_ne!(raw, bad);
    assert!(
        mlir::process(&bad)
            .unwrap_err()
            .contains("persistent-selection requires a boolean on a text editor")
    );
}

#[test]
fn editor_overwrite_and_select_word_are_checked() {
    let source = r#"
        export component Editor inherits Window {
            in-out property <bool> overwrite: true;
            line := LineEdit { overwrite-mode <- root.overwrite; }
            TextArea { overwrite-mode <- true; }
            ComboBox { editable <- true; overwrite-mode <- root.overwrite; }
            select-tool := Button { clicked => { line.select-word(); } }
        }
    "#;
    let compiled = compile(source, "overwrite.xr").unwrap();
    assert!(compiled.mlir.contains(r#"name = "overwrite-mode""#));
    assert!(compiled.mlir.contains(r#"method = "select-word""#));
    for (from, to, expected) in [
        ("TextArea {", "Label {", "overwrite-mode"),
        (
            "overwrite-mode <- true",
            "overwrite-mode: 10",
            "type mismatch",
        ),
        (
            "line.select-word()",
            "line.select-word(1)",
            "expects 0 arguments",
        ),
    ] {
        let error = compile(&source.replace(from, to), "overwrite.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "overwrite.xr");
    let invalid = raw.replacen(
        "kind = #xr.item_kind<TextArea>",
        "kind = #xr.item_kind<Label>",
        1,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("overwrite-mode requires")
    );
}

#[test]
fn text_submission_status_is_read_only_and_cannot_feed_its_own_rule() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> code: "";
            entry := LineEdit {
                minimum-length <- 4;
                submit-when <- root.code != "0000";
                text <-> root.code;
            }
            send := Button { enabled <- entry.acceptable-input; }
        }
    "#;
    let compiled = compile(source, "text_submission.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.text_accepts\""));

    let writable = source.replace("minimum-length <- 4", "acceptable-input: true");
    let error = compile(&writable, "text_submission.xr").err().unwrap();
    assert!(error.contains("read-only"), "{error}");

    let assignment = source.replace(
        "enabled <- entry.acceptable-input;",
        "clicked => { entry.acceptable-input = true; }",
    );
    let error = compile(&assignment, "text_submission.xr").err().unwrap();
    assert!(error.contains("read-only"), "{error}");

    let cyclic = source.replace("root.code != \"0000\"", "self.acceptable-input");
    let error = compile(&cyclic, "text_submission.xr").err().unwrap();
    assert!(error.contains("cycl"), "{error}");

    let invalid = compiled
        .mlir
        .replace("value = \"acceptable-input\"", "value = \"invalid\"");
    assert_ne!(compiled.mlir, invalid);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(
        error.contains("statically addressed text editor"),
        "{error}"
    );
}

#[test]
fn text_editor_numeric_limits_are_typed_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            entry := TextInput { input-type <- decimal; minimum-value <- -1; decimals <- 2; }
            send := Button { enabled <- entry.acceptable-input; }
        }
    "#;
    let compiled = compile(source, "numeric_validation.xr").unwrap();
    for (old, new) in [
        ("minimum-value <- -1", "minimum-value: false"),
        ("decimals <- 2", "decimals: 2.5"),
        ("minimum-value <- -1", "maximum-value: \"100\""),
    ] {
        assert!(compile(&source.replace(old, new), "numeric_validation.xr").is_err());
    }
    let animation = source.replace(
        "decimals <- 2;",
        "decimals: 2; animate decimals { duration: 1ms; }",
    );
    let error = compile(&animation, "numeric_validation.xr").err().unwrap();
    assert!(error.contains("cannot animate"), "{error}");

    let invalid = compiled
        .mlir
        .replace("name = \"decimals\"", "name = \"maximum-value\"");
    assert_ne!(compiled.mlir, invalid);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("requires a float"), "{error}");

    let cyclic = source.replace(
        "minimum-value <- -1",
        "minimum-value: self.acceptable-input ? -1 : 0",
    );
    let error = compile(&cyclic, "numeric_validation.xr").err().unwrap();
    assert!(error.contains("cycl"), "{error}");
}

#[test]
fn text_selection_reads_verify_type_owner_and_read_only_access() {
    let source = r#"
        export component App inherits Window {
            out property <int> caret <- entry.cursor-offset;
            out property <string> selection <- entry.selected-text;
            entry := TextArea {}
            panel := Rectangle {}
            run := Button {}
        }
    "#;
    let compiled = compile(source, "editor_selection.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.text_selection_read\""));

    for invalid in [
        source.replace("entry.selected-text", "panel.selected-text"),
        source.replace("TextArea {}", "TextArea { cursor-offset: 0; }"),
        source.replace(
            "Button {}",
            "Button { clicked => { entry.selected-text = \"x\"; } }",
        ),
    ] {
        assert!(
            compile(&invalid, "editor_selection.xr").is_err(),
            "{invalid}"
        );
    }
    let wrong_type = compiled.mlir.replace(
        "value = \"selected-text\"",
        "value = \"selection-end-offset\"",
    );
    assert_ne!(compiled.mlir, wrong_type);
    let error = mlir::Module::parse(&wrong_type).err().unwrap();
    assert!(error.contains("matching type"), "{error}");
}

#[test]
fn text_command_availability_is_read_only_and_lowers_to_a_boolean() {
    let source = r#"
        export component App inherits Window {
            document := TextEdit {}
            undo-button := Button { enabled <- document.can-undo; }
            copy-button := Button { enabled <- document.can-copy; }
        }
    "#;
    let compiled = compile(source, "edit_commands.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.text_command_available\""));
    let invalid = compiled
        .mlir
        .replace("value = \"can-copy\"", "value = \"can-paste\"");
    assert_ne!(compiled.mlir, invalid);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(
        error.contains("requires a text command property"),
        "{error}"
    );
    let writable = source.replace("TextEdit {}", "TextEdit { can-undo: true; }");
    let error = compile(&writable, "edit_commands.xr").err().unwrap();
    assert!(error.contains("read-only"), "{error}");
}

#[test]
fn editor_horizontal_alignment_is_typed_through_mlir() {
    let source = r#"
        export component App inherits Window {
            layout-direction <- right-to-left;
            LineEdit { horizontal-alignment <- start; }
            TextArea { horizontal-alignment <- end; }
        }
    "#;
    let compiled = compile(source, "rtl_text.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.texthorizontalalignment"));
    assert!(
        compile(
            &source.replace(
                "horizontal-alignment <- start",
                "horizontal-alignment: false"
            ),
            "rtl_text.xr"
        )
        .is_err()
    );
}

#[test]
fn live_preview_reuses_only_unchanged_syntax_and_recovers_from_invalid_edits()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{collections::BTreeMap, path::Path};
    use xrack_compiler::{PreviewCompiler, prepare_preview};

    let entry = "preview-cache.xr";
    let root = r#"import { RowView as Content } from "row-view.xr";
        export component App inherits Window { Content {} }"#;
    let row = r#"import { Badge } from "badge.xr";
        export component RowView inherits Rectangle { Badge {} }"#;
    let original = r#"export component Badge inherits Rectangle { width: 23px; }"#;
    let mut compiler = PreviewCompiler::default();
    let buffers = |badge: &str| {
        BTreeMap::from([
            (Path::new("row-view.xr").to_owned(), row.to_owned()),
            (Path::new("badge.xr").to_owned(), badge.to_owned()),
        ])
    };
    let old = compiler.prepare(root, entry, buffers(original))?;
    let invalid = compiler.prepare(root, entry, buffers("export component Badge inherits {"));
    assert!(
        invalid
            .err()
            .ok_or("Invalid import was accepted")?
            .to_string()
            .contains("badge.xr")
    );
    let edited = original.replace("23px", "31px");
    let repaired = compiler.prepare(root, entry, buffers(&edited))?;
    let cold = prepare_preview(root, entry, buffers(&edited))?;
    assert_ne!(old.module.to_mlir(), repaired.module.to_mlir());
    assert_eq!(repaired.inputs, cold.inputs);
    assert_eq!(repaired.module.to_mlir(), cold.module.to_mlir());
    let transfer = repaired.module.prepare_transfer()?;
    let reopened = std::thread::spawn(move || transfer.open().map(|module| module.to_mlir()))
        .join()
        .map_err(|_| "Live transfer thread stopped")??;
    assert_eq!(reopened, cold.module.to_mlir());
    let empty = compiler.prepare(
        "export component App inherits Window {}",
        entry,
        Default::default(),
    )?;
    assert_eq!(empty.inputs.len(), 1);
    let restored = compiler.prepare(root, entry, buffers(original))?;
    assert_eq!(old.module.to_mlir(), restored.module.to_mlir());
    Ok(())
}

#[test]
fn visual_focus_and_ime_feedback_are_typed_and_owner_checked() {
    let source = r#"export component App inherits Window {
        out property <bool> pending <- field.input-method-composing;
        out property <bool> ring <- save.visual-focus;
        field := LineEdit {}
        save := Button { focus-on-tab-navigation: false; }
    }"#;
    let compiled = compile(source, "editor-state.xr").unwrap();
    for property in ["visual-focus", "input-method-composing"] {
        assert!(compiled.mlir.contains(property));
        let bad = source.replace(
            "field := LineEdit {}",
            &format!("field := LineEdit {{ {property}: true; }}"),
        );
        assert!(
            compile(&bad, "editor-state.xr")
                .err()
                .unwrap()
                .contains("read-only")
        );
    }
    assert!(
        compile(
            &source.replace(
                "field.input-method-composing",
                "save.input-method-composing"
            ),
            "editor-state.xr"
        )
        .is_err()
    );
    assert!(
        compile(
            &source.replace(
                "focus-on-tab-navigation: false",
                "focus-on-tab-navigation: 3px"
            ),
            "editor-state.xr"
        )
        .is_err()
    );
    let raw = lower(source, "editor-state.xr");
    let bad = raw.replace(
        "value = \"visual-focus\"",
        "value = \"input-method-composing\"",
    );
    assert!(
        mlir::process(&bad)
            .unwrap_err()
            .contains("focus state property")
    );
}
