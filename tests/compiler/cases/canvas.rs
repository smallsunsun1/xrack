use crate::*;

#[test]
fn canvas_frame_operations_require_an_effectful_callback() {
    let source = r#"
        export component CanvasFramesDemo inherits Window {
            out property <bool> distinct: false;
            out property <int> timestamp: 0;
            callback sample() => {
                let first = CanvasFrames.next-handle();
                let second = CanvasFrames.next-handle();
                root.distinct = first != second;
                root.timestamp = CanvasFrames.timestamp-millis();
            }
        }
    "#;
    let compiled = compile(source, "canvas-frames.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"canvas-frame-handle\"").count(), 2);
    assert!(compiled.mlir.contains("\"canvas-frame-timestamp\""));
    for expr in [
        "CanvasFrames.next-handle()",
        "CanvasFrames.timestamp-millis()",
    ] {
        let binding =
            format!("component App inherits Window {{ out property <int> invalid <- {expr}; }}");
        let error = compile(&binding, "canvas-frames.xr").err().unwrap();
        assert!(
            error.contains("Canvas frame operations require an effectful callback"),
            "{error}"
        );
    }
}

#[test]
fn authored_morph_targets_require_source_indices_and_vector_channels() {
    let source = r#"struct Vertex { position: point3d }
    struct Delta { target: string, vertex: int, normal: vector3d }
    struct Geometry { vertices: [Vertex], indices: [int], morph-deltas: [Delta] }
    struct Targets { lift: float }
    struct Actor {
        id: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, geometry: Geometry, morph-weights: Targets,
    }
    component Demo inherits Window {
        in property <[Actor]> actors;
        SceneView3D { model: Scene3D.prepare(root.actors); }
    }"#;
    let compiled = compile(source, "authored-morph.xr").unwrap();
    let rust = compiled.rust.to_string();
    assert!(rust.contains("deformed_geometry") && rust.contains("SceneMorphDelta"));
    let missing = source.replace("vertices: [Vertex], ", "");
    assert!(
        analyze(&missing)
            .unwrap_err()
            .contains("morph-deltas requires geometry.vertices")
    );
    for invalid in [
        source.replace("target: string", "target: int"),
        source.replace("vertex: int", "vertex: string"),
        source.replace("normal: vector3d", "normal: point3d"),
    ] {
        assert!(analyze(&invalid).unwrap_err().contains("morph-deltas"));
    }
    let tangent = source.replace("normal: vector3d", "tangent: vector3d");
    assert!(
        analyze(&tangent)
            .unwrap_err()
            .contains("morph-deltas tangent requires a vertex tangent")
    );
    let tangent = tangent.replace("position: point3d", "position: point3d, tangent: vector3d");
    assert!(compile(&tangent, "authored-morph-tangent.xr").is_ok());
    let material = tangent.replace(
        "tangent: vector3d }
    struct Geometry",
        "binormal: vector3d, u: float, v1: float, color-a: float }
    struct Geometry",
    );
    assert_ne!(tangent, material);
    assert!(compile(&material, "authored-morph-surface.xr").is_ok());
    let missing_tangent =
        material.replace("position: point3d, tangent: vector3d", "position: point3d");
    assert!(
        analyze(&missing_tangent)
            .unwrap_err()
            .contains("binormal requires a vertex tangent")
    );
    assert!(
        analyze(&material.replace("u: float", "u: length"))
            .unwrap_err()
            .contains("morph-deltas")
    );
    let raw_surface = lower(&material, "authored-morph-surface.xr");
    let invalid_surface = raw_surface.replace(
        r#"\22color-a\22,\22ty\22:\22float\22"#,
        r#"\22color-a\22,\22ty\22:\22length\22"#,
    );
    assert_ne!(raw_surface, invalid_surface);
    assert!(
        mlir::process(&invalid_surface)
            .unwrap_err()
            .contains("morph-deltas")
    );
    let raw = lower(source, "authored-morph.xr");
    let invalid = raw.replace(
        r#"\22normal\22,\22ty\22:\22vector3d\22"#,
        r#"\22normal\22,\22ty\22:\22point3d\22"#,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("morph-deltas")
    );
}

#[test]
fn gradient_stops_are_typed_and_verified_in_mlir() {
    let source = r#"export component Gallery inherits Window {
        in property <color> accent: #123;
        property <brush> fill <- @linear-gradient(-90deg, #000 20%, #fff, accent 80%);
        background <- fill;
    }"#;
    let output = compile(source, "gallery.xr").unwrap();
    assert!(output.mlir.contains("\"xr.linear_gradient\""));
    assert!(output.mlir.contains("!xr.gradientstop"));
    assert!(output.mlir.contains("value = \"0.5\""));
    assert!(output.mlir.contains("value = \"-90\""));
    let malformed = output.mlir.replace("value = \"0.8\"", "value = \"1.8\"");
    assert!(mlir::process(&malformed).unwrap_err().contains("gradient"));

    for (stops, diagnostic) in [
        ("#fff 120%", "between 0% and 100%"),
        ("#fff 70%, #000 40%", "nondecreasing"),
        ("true 0%", "expected color"),
    ] {
        let source = format!(
            "component Gallery inherits Window {{ background <- @radial-gradient(circle, {stops}); }}"
        );
        let err = compile(&source, "invalid-gradient.xr").err().unwrap();
        assert!(err.contains(diagnostic), "{err}");
    }
}

#[test]
fn image_and_path_bindings_report_resource_errors() {
    let source = r#"component Demo inherits Window {
        Image { source <- @image-url("missing.png"); image-fit <- contain; }
    }"#;
    let ir = mlir::process(&lower(source, "image.xr")).unwrap();
    assert!(ir.to_mlir().contains("\"xr.image_url\""));
    assert!(ir.to_mlir().contains("!xr.imagefit"));
    assert!(ir.to_mlir().contains("!xr.image"));
    let document = parse(source).unwrap();
    let export = xrack_compiler::export_mlir(&document, "image.xr", None)
        .unwrap_err()
        .to_string();
    assert_eq!(export, compile(source, "image.xr").err().unwrap());
    assert!(
        compile(source, "image.xr")
            .err()
            .unwrap()
            .contains("missing.png")
    );
    let empty = source.replace("missing.png", "");
    assert!(compile(&empty, "image.xr").is_ok());

    let bad_path = r#"component Demo inherits Window { Path { commands <- "M0 0 L10"; } }"#;
    assert!(
        compile(bad_path, "path.xr")
            .err()
            .unwrap()
            .contains("invalid Path commands")
    );
}

#[test]
fn rectangle_clip_is_a_typed_binding_and_state_override() {
    let source = r#"export component Demo inherits Window {
        in property <bool> enabled-clip: false;
        mask := Rectangle { clip <- root.enabled-clip; }
        states [ rounded when root.enabled-clip: { mask.clip: true; } ]
    }"#;
    let compiled = compile(source, "clip.xr").unwrap();
    for op in ["xr.bind", "xr.state_set"] {
        assert!(compiled.mlir.lines().any(|line| line.contains(op)
            && line.contains("name = \"clip\"")
            && line.contains("!xr.bool")));
    }
    let invalid = source.replace("clip <- root.enabled-clip", "clip: 10px");
    assert!(
        compile(&invalid, "clip.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "clip.xr");
    let invalid = raw.replace(
        "kind = #xr.item_kind<Rectangle>",
        "kind = #xr.item_kind<Image>",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("clip requires a boolean on Rectangle")
    );
}

#[test]
fn inline_image_values_require_typed_assets_and_dimensions_in_source_and_mlir() {
    let source = r#"export component FieldNote inherits Window {
        in property <image> asset;
        out property <styled-text> icon <- Strings.inline-image(root.asset,"map",24px,16px);
        out property <string> description <- Strings.text-with-alternatives(root.icon);
        StyledText { text <- root.icon; }
    }"#;
    compile(source, "map.xr").unwrap();
    let raw = lower(source, "map.xr");
    for (from, to) in [
        (r#"value = "inline-image""#, r#"value = "from-html""#),
        (
            r#"value = "text-with-alternatives""#,
            r#"value = "inline-image""#,
        ),
        (r#"value = "text-with-alternatives""#, r#"value = "trim""#),
    ] {
        let bad = raw.replacen(from, to, 1);
        assert_ne!(bad, raw);
        assert!(mlir::process(&bad).is_err(), "{from} -> {to}");
    }
    for bad in [
        source.replace("root.asset,", r#""map.png","#),
        source.replace("24px,16px", "24,16px"),
        source.replace("24px,16px", "24px"),
        source.replace("24px,16px", "24px,34px,12px"),
        source.replace(
            "text-with-alternatives(root.icon)",
            "text-with-alternatives(root.asset)",
        ),
    ] {
        assert!(compile(&bad, "invalid-map.xr").is_err(), "{bad}");
    }
}

#[test]
fn ssr_clip_depth_requires_a_bool_in_source_and_mlir() {
    let source = "export component App inherits Window { SceneView3D { ssr-strength: 0.5; } }";
    let error = compile(
        &source.replace("ssr-strength", "ssr-clip-depth"),
        "ssr-clip-depth.xr",
    )
    .err()
    .expect("wrong SSR property type");
    assert!(error.contains("expected bool"), "{error}");
    let raw = lower(source, "ssr-clip-depth.xr").replace("ssr-strength", "ssr-clip-depth");
    assert!(mlir::process(&raw).is_err());
}
