use crate::*;

#[test]
fn lexical_control_flow_rejects_invalid_exits_and_effects() {
    for source in [
        "component A inherits Object { Text {} }",
        "component A inherits Object {} component B inherits Window { a := A { width: 20px; } }",
        "component A inherits Object { private function hidden() {} } component B inherits Window { a := A {} callback run() => { a.hidden(); } }",
        "component A inherits Window { callback run() => { var x = 1; } }",
    ] {
        assert!(compile(source, "invalid.xr").is_err(), "{source}");
    }
    for (body, message) in [
        ("break;", "enclosing for"),
        ("continue;", "enclosing for"),
        ("return;", "return requires"),
        ("if true { return 1; }", "must return int"),
        ("let mut x = 0; x = false; return x;", "int"),
        ("let mut x = 0; root.count = x; return x;", "pure callback"),
    ] {
        let source = format!(
            "component Test inherits Rectangle {{ property <int> count; pure function run() -> int {{ {body} }} }}"
        );
        let error = compile(&source, "flow.xr").err().unwrap();
        assert!(error.contains(message), "{source}: {error}");
    }
}

#[test]
fn range_position_read_types_directions_and_cycle_checks_match_the_control() {
    let source = r#"
        export component App inherits Window {
            out property <float> rate <- knob.position + slider.visual-position + pair.lower-position + pair.upper-visual-position;
            knob := Dial {}
            slider := Slider { value <- 10; }
            pair := RangeSlider {}
        }
    "#;
    let compiled = compile(source, "range-position.xr").unwrap();
    assert_eq!(
        compiled.mlir.matches("\"xr.range_position_read\"").count(),
        4
    );
    let invalid = compiled
        .mlir
        .replace("value = \"upper-visual-position\"", "value = \"position\"");
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("supported range position"), "{error}");
    let cycle = source.replace(
        "value <- 10;",
        "value <- 10; layout-direction <- self.visual-position < 0.5 ? LayoutDirection.left-to-right : LayoutDirection.right-to-left;",
    );
    let error = compile(&cycle, "range-position.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic"), "{error}");
    let state_cycle = source.replace(
        "slider := Slider { value <- 10; }",
        "Rectangle { states [ mirror when slider.visual-position < 0.5: { layout-direction: LayoutDirection.right-to-left; } ] slider := Slider { value <- 10; } }",
    );
    let error = compile(&state_cycle, "range-position.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic"), "{error}");
    let depends_on_position =
        source.replace("value <- 10;", "value <- 10; step <- self.position + 1;");
    compile(&depends_on_position, "range-position.xr").unwrap();
    let delayed = depends_on_position.replace("value <- 10;", "value <- 10; live: false;");
    let error = compile(&delayed, "range-position.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic"), "{error}");
}

#[test]
fn scale_rotate_handlers_expose_typed_read_only_metrics_and_lifecycle() {
    let source = r#"component App inherits Window {
        out property <float> factor <- gesture.scale;
        out property <float> angle <- gesture.rotation;
        out property <length> centroid <- gesture.center-x;
        out property <bool> recognizing <- gesture.active;
        gesture := ScaleRotateGestureHandler {
            width <- 200px;
            updated() => { }
            Rectangle { width <- 100%; height <- 100%; }
        }
    }"#;
    let compiled = compile(source, "scale-rotate.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.scale_rotate_read\""));
    assert!(compiled.rust.to_string().contains("ScaleRotateHandle"));
    for (from, to, expected) in [
        ("width <- 200px", "scale: 2.0", "read-only"),
        (
            "updated() => { }",
            "updated() => { gesture.rotation = 20.0; }",
            "read-only",
        ),
        ("updated()", "updated(value)", "takes no parameters"),
    ] {
        let error = compile(&source.replace(from, to), "scale-rotate.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "scale-rotate.xr");
    let invalid = raw.replacen("value = \"scale\"", "value = \"center-y\"", 1);
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("typed metric")
    );
}

#[test]
fn layout_geometry_reads_are_typed_and_only_flow_into_later_layout_phases() {
    let source = r#"component Demo inherits Window {
        out property <length> measured <- panel.layout-width;
        out property <bool> ready <- panel.layout-ready;
        pure callback metric() -> length;
        metric => { root.measured }
        panel := Rectangle { width <- 120px; height <- 40px; }
        label := Text { width <- 280px; height <- 20px; text <- "width " + (root.metric() / 1px); }
        button := Button {
            details := PopupWindow { width <- panel.layout-width; height <- 36px; }
        }
    }"#;
    let compiled = compile(source, "geometry.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.geometry_read\""));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("GeometryMetric :: LayoutWidth")
    );
    for (from, to) in [
        ("width <- 120px", "width: root.metric()"),
        ("width <- 280px; height <- 20px;", ""),
        (
            "width <- panel.layout-width;",
            "width: details.layout-width;",
        ),
    ] {
        let error = analyze(&source.replace(from, to)).unwrap_err();
        assert!(error.contains("layout feedback"), "{error}");
    }
    let cross_component = r#"component App inherits Window {
        panel := Rectangle { width <- 120px; }
        peer := Peer { size <- panel.layout-width; }
    }
    component Peer inherits Rectangle {
        in property <length> size;
        width <- root.size;
    }"#;
    assert!(
        analyze(cross_component)
            .unwrap_err()
            .contains("layout feedback")
    );
    let read_only = source.replace("width <- 120px;", "layout-width: 120px;");
    assert!(analyze(&read_only).unwrap_err().contains("read-only"));
    let raw = lower(source, "geometry.xr");
    let malformed = raw.replace(
        "value = \"layout-ready\"",
        "value = \"window-bounds-width\"",
    );
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("requires a typed layout geometry")
    );
    let feedback = raw.replace(
        "owner = \"panel\", value = \"layout-width\"",
        "owner = \"details\", value = \"layout-width\"",
    );
    assert!(
        mlir::process(&feedback)
            .unwrap_err()
            .contains("layout feedback")
    );
}

#[test]
fn flow_layout_spacing_and_orientation_are_typed() {
    let source = r#"
        component App inherits Window {
            FlowLayout {
                orientation <- vertical;
                horizontal-spacing <- 12px;
                alignment <- space-evenly;
                cross-axis-alignment <- center;
                Text { text <- "Item"; }
            }
        }
    "#;
    let raw = lower(source, "flow.xr");
    assert!(mlir::process(&raw).is_ok());
    let wrong_type = raw.replace("name = \"orientation\"", "name = \"vertical-spacing\"");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("incorrect FlowLayout property type")
    );
    let wrong_source = source.replace("12px", "true");
    assert!(
        compile(&wrong_source, "flow.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn callback_control_flow_checks_nested_statements_and_loop_bindings() {
    let source = r#"
        export component App inherits Window {
            out property <int> total: 0;
            callback run(bool);
            run(enabled) => {
                if enabled {
                    for item[index] in [2, 3] { root.total += item + index; }
                } else { root.total = 0; }
            }
        }
    "#;
    let ir = lower(source, "callback-control-flow.xr");
    assert!(ir.contains("\"xr.if\""));
    assert!(ir.contains("\"xr.for\""));
    assert!(ir.contains("\"xr.loop_param\""));
    assert!(mlir::process(&ir).is_ok());
    let invalid = ir.replace("value = \"item\"", "value = \"missing\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("unknown loop binding")
    );

    for (from, to, diagnostic) in [
        ("if enabled", "if 1", "expected bool"),
        ("[2, 3]", "true", "for requires a model or an integer count"),
        (
            "item[index]",
            "item[item]",
            "loop item and index must have different names",
        ),
        (
            "root.total += item + index;",
            "item = 0;",
            "loop bindings cannot be assigned",
        ),
        (
            "else { root.total = 0; }",
            "else { root.total = item; }",
            "unknown property `item`",
        ),
        (
            "callback run(bool)",
            "pure callback run(bool)",
            "assignment is not allowed in a pure callback",
        ),
    ] {
        let error = compile(&source.replace(from, to), "callback-control-flow.xr")
            .err()
            .unwrap();
        assert!(error.contains(diagnostic), "{to}: {error}");
    }
}

#[test]
fn split_view_requires_static_panes_and_typed_handle_properties() {
    let source = r#"export component App inherits SplitView {
        orientation <- vertical;
        handle-size <- 10px;
        handle-hit-size <- 24px;
        out property <bool> dragging <- self.resizing;
        Rectangle { min-height <- 35px; }
        Rectangle { preferred-height <- 60px; }
        resized() => { }
    }"#;
    let lowered = lower(source, "split.xr");
    assert!(mlir::process(&lowered).is_ok());
    let output = compile(source, "split.xr").unwrap();
    assert!(output.mlir.contains("xr.split_resizing"));
    let invalid = lowered.replace("name = \"handle-hit-size\"", "name = \"handle-color\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect SplitView property type")
    );
    let invalid = lowered.replace("name = \"handle-hit-size\"", "name = \"resizing\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("SplitView resizing is read-only")
    );
    let invalid = source.replace("handle-hit-size <- 24px", "resizing: true");
    assert!(
        analyze(&invalid)
            .unwrap_err()
            .contains("property `SplitView.resizing` is read-only")
    );
    let repeated = source.replace(
        "Rectangle { min-height",
        "for pane in 2 : Rectangle { min-height",
    );
    assert!(
        compile(&repeated, "split.xr")
            .err()
            .unwrap()
            .contains("stable child positions")
    );
}

#[test]
fn split_handle_template_parameters_are_typed_and_scoped() {
    let source = r#"
        export component App inherits SplitView {
            SplitHandle {
                background <- handle-hovered ? #ff0000 : #0000ff;
                if handle-pressed: Rectangle { visible <- handle-index == 0; }
            }
            Rectangle {}
            Rectangle {}
        }
    "#;
    let result = compile(source, "split-handle.xr").unwrap();
    assert!(result.mlir.contains("kind = #xr.item_kind<SplitHandle>"));
    assert!(result.mlir.contains("value = \"handle-hovered\""));
    assert!(result.rust.to_string().contains(". decorate"));
    let raw = lower(source, "split-handle.xr");
    let wrong_type = raw.replace("value = \"handle-hovered\"", "value = \"handle-index\"");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("invalid SplitHandle parameter or type")
    );
    for (from, to, expected) in [
        (
            "inherits SplitView",
            "inherits Rectangle",
            "directly in SplitView",
        ),
        (
            "SplitHandle {",
            "grip := SplitHandle {",
            "anonymous template",
        ),
        (
            "SplitHandle {",
            "SplitHandle {} SplitHandle {",
            "only one SplitHandle",
        ),
        (
            "if handle-pressed: Rectangle",
            "if handle-pressed: Button",
            "read-only bindings",
        ),
        (
            "Rectangle {}\n        }",
            "Rectangle { visible: handle-pressed; }\n        }",
            "unknown property",
        ),
    ] {
        let invalid = source.replace(from, to);
        assert_ne!(invalid, source);
        let error = analyze(&invalid).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn split_fill_is_a_typed_direct_pane_reference() {
    let source = r#"
        component Editor inherits Rectangle {}
        component Demo inherits Window {
            outside := Rectangle {}
            view := SplitView {
                fill-pane <- editor;
                sidebar := Rectangle { inner := Rectangle {} }
                editor := Editor {}
            }
        }
    "#;
    let result = compile(source, "split-fill.xr").unwrap();
    assert!(result.mlir.contains("xr.split_fill"));
    let rust = result.rust.to_string();
    assert!(rust.contains(":: xrack_runtime :: SplitState"));
    assert!(
        rust.match_indices(". populate (& mut ").any(|(start, _)| {
            rust[start..]
                .split_once(';')
                .is_some_and(|(call, _)| call.trim_end().ends_with(", Some (1usize))"))
        }),
        "{rust}"
    );
    for target in ["outside", "inner", "missing"] {
        let error =
            analyze(&source.replace("fill-pane <- editor", &format!("fill-pane: {target}")))
                .unwrap_err();
        assert!(
            error.contains("fill-pane requires a named direct pane"),
            "{error}"
        );
    }
    let raw = lower(source, "split-fill.xr");
    assert!(
        mlir::process(&raw.replace("target = \"editor\"", "target = \"outside\""))
            .unwrap_err()
            .contains("fill-pane requires a named direct pane")
    );
}

#[test]
fn image_clips_alignments_and_intrinsic_dimensions_are_typed_in_mlir() {
    let source = r#"export component Atlas inherits Window {
        in property <image> atlas: @image-url("");
        out property <int> pixels <- root.atlas.width * root.atlas.height;
        Image {
            source <- root.atlas;
            source-clip-x <- 1; source-clip-y <- -2;
            source-clip-width <- root.atlas.width;
            horizontal-alignment <- right;
            vertical-alignment <- bottom;
            image-rendering <- pixelated;
        }
        AnimatedImage {
            source <- root.atlas;
            source-clip-height <- 4;
            horizontal-tile-mode <- repeat;
        }
    }"#;
    let result = compile(source, "atlas.xr").unwrap();
    assert!(result.mlir.contains("\"xr.image_dimension\""));
    assert!(result.mlir.contains("!xr.imagehorizontalalignment"));
    assert!(result.mlir.contains("!xr.imageverticalalignment"));
    assert!(result.mlir.contains("!xr.imagerendering"));
    assert!(result.rust.to_string().contains(". size ()"));
    let invalid = source.replace("source-clip-x <- 1", "source-clip-x: 1px");
    assert!(
        compile(&invalid, "atlas.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source.replace("root.atlas.height", "root.atlas.depth");
    assert!(
        compile(&invalid, "atlas.xr")
            .err()
            .unwrap()
            .contains("image has no field")
    );
    let raw = lower(source, "atlas.xr");
    let invalid = raw.replace("value = \"width\"", "value = \"depth\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("image dimension must be width or height")
    );
    let invalid = raw.replace("name = \"source-clip-x\"", "name = \"image-rendering\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect Image property type")
    );
}

#[test]
fn transforms_are_typed_on_visual_nodes_instances_and_states() {
    let source = r#"component Tile inherits Rectangle { background <- #234; }
    export component Demo inherits Window {
        in property <bool> turned: false;
        tile := Rectangle {
            transform-rotation <- 45;
            transform-scale <- 125%;
            transform-scale-x <- -1.0;
            transform-origin-x <- 30%;
            transform-origin-y <- 2px;
            animate transform-rotation { duration: 120ms; }
        }
        Tile { transform-origin-x <- 50%; transform-rotation <- 90; }
        states [ turned when root.turned: { tile.transform-rotation: 0; } ]
    }"#;
    let compiled = compile(source, "transform.xr").unwrap();
    assert!(
        compiled
            .mlir
            .lines()
            .any(|line| line.contains("xr.layout_bind")
                && line.contains("transform-origin-x")
                && line.contains("!xr.percent"))
    );
    assert!(
        compiled
            .mlir
            .lines()
            .any(|line| line.contains("xr.state_set")
                && line.contains("transform-rotation")
                && line.contains("!xr.float"))
    );
    let invalid = source.replace("transform-rotation <- 45", "transform-rotation: 45px");
    assert!(
        compile(&invalid, "transform.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "transform.xr");
    let invalid = raw.replace(
        "name = \"transform-origin-y\"",
        "name = \"transform-scale-y\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect visual transform property or type")
    );
}

#[test]
fn child_positioning_checks_the_target_and_both_alignment_types() {
    let source = r#"
        component Card inherits Rectangle { width <- 40px; height <- 30px; }
        export component App inherits Window {
            callback jump();
            jump() => { view.position-view-at-child(card, center, contain); }
            view := ScrollView {
                Rectangle { card := Card {} }
            }
            elsewhere := Card {}
        }
    "#;
    let compiled = compile(source, "position-child.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.position_child\""));
    assert!(compiled.mlir.contains("target = \"card\""));
    for (from, to, message) in [
        (
            "card, center",
            "elsewhere, center",
            "descendant in the viewport",
        ),
        ("card, center", "\"card\", center", "named descendant"),
        ("center, contain", "2, contain", "expected scrollalignment"),
        ("callback jump()", "pure callback jump()", "pure callback"),
        (
            "Rectangle { card",
            "PopupWindow { card",
            "descendant in the viewport",
        ),
    ] {
        let error = compile(&source.replace(from, to), "position-child.xr")
            .err()
            .unwrap();
        assert!(error.contains(message), "{to}: {error}");
    }
    let raw = lower(source, "position-child.xr");
    let op = raw
        .lines()
        .find(|line| line.contains("\"xr.position_child\""))
        .unwrap();
    let invalid = raw.replace(
        op,
        &op.replace("target = \"card\"", "target = \"elsewhere\""),
    );
    let error = xrack_compiler::mlir::process(&invalid).unwrap_err();
    assert!(error.contains("descendant in the viewport"), "{error}");
}

#[test]
fn native_window_geometry_preserves_declared_properties() {
    let window = compile(
        r#"
        export component Main inherits Window {
            in property <length> content-height: 42px;
            out property <length> declared-height <- root.content-height;
            out property <length> inset <- root.safe-area-bottom;
            out property <bool> covered <- root.keyboard-visible;
        }
        "#,
        "window-geometry.xr",
    )
    .expect("declared and native window properties compile together");
    let reads: Vec<_> = window
        .mlir
        .lines()
        .filter(|line| line.contains("xr.window_geometry_read"))
        .collect();
    assert!(reads.iter().any(|line| line.contains("safe-area-bottom")));
    assert!(reads.iter().any(|line| line.contains("keyboard-visible")));
    assert!(!reads.iter().any(|line| line.contains("content-height")));
}
