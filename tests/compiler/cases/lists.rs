use crate::*;

#[test]
fn authored_skin_requires_typed_weights_and_a_joint_list() {
    let source = r#"struct Vertex { position: point3d }
    struct Weight { vertex: int, joint: int, weight: float }
    struct Joint { node: string }
    struct Geometry { vertices: [Vertex], indices: [int], skin-weights: [Weight] }
    struct Actor {
        id: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, geometry: Geometry, skin-joints: [Joint],
    }
    component Demo inherits Window {
        in property <[Actor]> actors;
        SceneView3D { model: Scene3D.prepare(root.actors); }
    }"#;
    let compiled = compile(source, "authored-skin.xr").unwrap();
    assert!(compiled.rust.to_string().contains("deformed_geometry"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("prepare_scene_skin_joints")
    );
    let missing = source.replace(", skin-joints: [Joint]", "");
    assert!(
        analyze(&missing)
            .unwrap_err()
            .contains("skin-weights requires vertices and skin-joints")
    );
    let invalid = source.replace("weight: float", "weight: string");
    assert!(analyze(&invalid).unwrap_err().contains("skin-weights"));
    let raw = lower(source, "authored-skin.xr");
    let invalid = raw.replace(
        r#"\22joint\22,\22ty\22:\22int\22"#,
        r#"\22joint\22,\22ty\22:\22float\22"#,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("skin-weights")
    );
}

#[test]
fn drag_auto_scroll_requires_a_boolean_on_a_list_view() {
    let source = r#"export component App inherits Window {
        ListView {
            row-height <- 54px;
            drag-auto-scroll <- true;
            for label in ["Pump"] : Text { text <- label; }
        }
    }"#;
    assert!(
        compile(source, "drag-scroll.xr")
            .unwrap()
            .mlir
            .contains("drag-auto-scroll")
    );
    assert!(compile(&source.replace(" <- true", ": 1"), "drag-scroll.xr").is_err());
    let raw = lower(source, "drag-scroll.xr");
    let invalid = raw.replace("name = \"row-height\"", "name = \"drag-auto-scroll\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("drag-auto-scroll requires a boolean")
    );
}

#[test]
fn tumbler_flick_properties_are_float_and_read_only_motion() {
    let source = r#"
        export component App inherits Window {
            out property <bool> moving <- wheel.moving;
            out property <bool> dragging <- wheel.dragging;
            out property <bool> flicking <- wheel.flicking;
            wheel := Tumbler { count <- 60; flick-deceleration <- 1600; }
        }
    "#;
    let compiled = compile(source, "tumbler_motion.xr").unwrap();
    assert!(compiled.mlir.contains("xr.flick_motion_read"));
    let conflict = source.replace("count <- 60;", "count: 60; moving: true;");
    let error = compile(&conflict, "tumbler_motion.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("read-only"), "{error}");
    let raw = lower(source, "tumbler_motion.xr");
    let error = mlir::process(&raw.replace(r#"value = "flicking""#, r#"value = "rebounding""#))
        .unwrap_err();
    assert!(
        error.contains("motion property on a statically addressed Tumbler"),
        "{error}"
    );
}

#[test]
fn tumbler_option_templates_are_typed_and_confined_to_wheels() {
    let source = r#"
        export component App inherits Window {
            Tumbler {
                count <- 80;
                TumblerOption {
                    opacity <- Math.abs(option-displacement);
                    Text { text <- option-data % 12 + " o'clock"; }
                }
            }
        }
    "#;
    let compiled = compile(source, "tumbler_option.xr").unwrap();
    assert!(compiled.rust.to_string().contains("ComboOptionRenderer"));
    let raw = lower(source, "tumbler_option.xr");
    assert!(
        mlir::process(&raw.replace("option-displacement", "option-index"))
            .unwrap_err()
            .contains("invalid TumblerOption parameter or type")
    );
    for (from, to, message) in [
        (
            "Tumbler {",
            "Rectangle {",
            "requires a static child of Tumbler",
        ),
        (
            "TumblerOption {",
            "named := TumblerOption {",
            "templates are anonymous",
        ),
        (
            "TumblerOption {",
            "TumblerOption {} TumblerOption {",
            "at most one TumblerOption",
        ),
        (
            "TumblerOption {",
            "if true: TumblerOption {",
            "requires a static child of Tumbler",
        ),
        (
            "Text { text <- option-data % 12 + \" o'clock\"; }",
            "Button {}",
            "accepts visual elements",
        ),
    ] {
        let error = compile(&source.replace(from, to), "tumbler_option.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }

    let strings = source
        .replace("count <- 80;", r#"model: ["A", "B"];"#)
        .replace("option-data % 12", "option-data");
    compile(&strings, "tumbler_option.xr").unwrap();
}

#[test]
fn programmatic_list_selection_compiles_with_typed_queries_and_read_only_state() {
    let source = r#"
        component App inherits Window {
            out property <int> count <- list.selection-count;
            out property <bool> found <- list.is-row-selected(1);
            callback choose();
            choose => { list.select-row(1); list.toggle-row(0); list.select-all(); list.clear-selection(); }
            list := StandardListView {
                model <- ["one", "two"];
                multi-select <- true;
            }
        }
    "#;
    let compiled = compile(source, "list-selection-api.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.list_row_selected\""));
    assert!(compiled.mlir.contains("\"xr.table_selection_command\""));
    assert!(compiled.mlir.contains("method = \"toggle-row\""));
    let readonly = source.replace("multi-select <- true", "selection-count: 2");
    assert!(compile(&readonly, "list-selection-api.xr").is_err());
    let bad_query = source.replace("is-row-selected(1)", "is-row-selected(true)");
    assert!(compile(&bad_query, "list-selection-api.xr").is_err());
    let pure = source.replace("callback choose();", "pure callback choose();");
    assert!(compile(&pure, "list-selection-api.xr").is_err());
}

#[test]
fn live_integer_list_bindings_emit_explicit_runtime_values() {
    let document = parse(
        r#"
        export component App inherits Window {
            in-out property <[int]> numbers: [1, 2];
            pure callback echo([int]) -> [int];
            echo(keys) => { keys }
        }
    "#,
    )
    .unwrap();
    let rust = xrack_compiler::generate_live_document(&document, "numbers.xr", None)
        .unwrap()
        .to_string();
    assert!(rust.contains("Value :: IntList (value)"));
    assert!(rust.contains("Value :: IntList (arg0)"));
}

#[test]
fn stack_path_operations_verify_list_arguments_and_literal_routes() {
    let source = r#"
        component App inherits Window {
            go := Button { clicked() => { nav.reset-to(["home", "detail"]); } }
            nav := StackView {
                home := StackPage {}
                detail := StackPage {}
            }
        }
    "#;
    let raw = lower(source, "stack-path.xr");
    assert!(
        mlir::process(&raw)
            .unwrap()
            .to_mlir()
            .contains("method = \"reset-to\"")
    );
    assert!(compile(source, "stack-path.xr").is_ok());
    let invalid_method = raw.replace("method = \"reset-to\"", "method = \"push\"");
    assert!(
        mlir::process(&invalid_method)
            .unwrap_err()
            .contains("navigation method or arguments")
    );
    let duplicate = source.replace("[\"home\", \"detail\"]", "[\"home\", \"home\"]");
    assert!(
        compile(&duplicate, "stack-path.xr")
            .err()
            .unwrap()
            .contains("duplicate StackPage route")
    );
}

#[test]
fn structured_lists_commands_parsers_and_observations_are_typed_in_source_and_mlir() {
    let source = r#"export component Outline inherits Window {
        in-out property <styled-text> content: @markdown("body");
        in property <string> source;
        body := TextArea {styled-content <-> root.content;}
        out property <string> item <- body.list-marker;
        out property <bool> done <- body.task-checked;
        out property <int> depth <- body.list-depth;
        out property <styled-text> html <- Strings.from-html(root.source);
        out property <styled-text> markdown <- Strings.from-markdown(root.source);
        public function apply(n:int) {
            body.set-numbered-list(n); body.set-task-list(); body.toggle-task();
            body.set-bulleted-list(); body.indent-list(); body.outdent-list(); body.clear-list();
        }
    }"#;
    for kind in ["TextArea", "TextEdit"] {
        let valid = source.replace("TextArea", kind);
        compile(&valid, "outline.xr").unwrap();
        let raw = lower(&valid, "outline.xr");
        for (from, to) in [
            (
                r#"method = "set-numbered-list""#,
                r#"method = "set-task-list""#,
            ),
            (
                r#"method = "set-bulleted-list""#,
                r#"method = "set-numbered-list""#,
            ),
            (r#"value = "list-marker""#, r#"value = "task-checked""#),
            (r#"value = "list-depth""#, r#"value = "list-marker""#),
        ] {
            let bad = raw.replacen(from, to, 1);
            assert_ne!(bad, raw, "{from}");
            assert!(mlir::process(&bad).is_err(), "{from} -> {to}");
        }
        for (from, to) in [
            ("styled-content <->", "styled-content <-"),
            ("set-numbered-list(n)", "set-numbered-list(false)"),
            ("set-bulleted-list()", "set-bulleted-list(n)"),
            ("clear-list()", "clear-list(true)"),
            ("toggle-task()", "toggle-task(1)"),
            ("<string> item", "<int> item"),
            ("from-html(root.source)", "from-html(42)"),
            ("from-markdown(root.source)", "from-markdown()"),
        ] {
            assert!(
                compile(&valid.replace(from, to), "invalid-outline.xr").is_err(),
                "{to}"
            );
        }
    }
}
