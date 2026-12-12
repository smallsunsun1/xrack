use super::*;

#[test]
fn canvas_path_transform_signature_exposes_continuation() {
    let source = "component App inherits Window { property <string> path: PathGeometry.transform(\" L 2 3\", Transform2D.identity(), ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 2);
    assert_eq!(
        help["signatures"][0]["label"],
        "PathGeometry.transform(path: string, transform: transform2d, continuation?: bool) -> string"
    );
}

#[test]
fn geometry_values_complete_types_namespaces_and_typed_fields() {
    for (source, expected) in [
        (
            "component Demo inherits Window { property <tra|",
            "transform2d",
        ),
        (
            "component Demo inherits Window { Rectangle { transf|",
            "transform",
        ),
        (
            "component Demo inherits Window { property <transform2d> t: Transform2D.co|",
            "compose",
        ),
        (
            "component Demo inherits Window { property <point2d> p; out property <length> x: root.p.|",
            "x",
        ),
        (
            "component Demo inherits Window { property <vector2d> v; out property <length> y: v.|",
            "y",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected),
            "{source}"
        );
    }
    let source = "component Demo inherits Window { property <point2d> p: Point2D.new(0px, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Point2D.new(x: length, y: length) -> point2d"
    );
}

#[test]
fn scene_hierarchy_record_fields_complete_with_their_types() {
    for (prefix, field, ty) in [
        ("par", "parent", "string"),
        ("vis", "visible", "bool"),
        ("opac", "opacity", "float"),
        ("pivot-", "pivot-x", "float"),
        ("camera-look-", "camera-look-at", "string"),
        ("camera-look-at-p", "camera-look-at-point", "point3d"),
        ("camera-u", "camera-up", "vector3d"),
        ("camera-clip-n", "camera-clip-normal", "vector3d"),
        ("camera-rev", "camera-reverse-depth", "bool"),
        ("camera-w", "camera-width", "float"),
        ("camera-le", "camera-left", "float"),
        ("camera-ri", "camera-right", "float"),
        ("camera-bo", "camera-bottom", "float"),
        ("camera-to", "camera-top", "float"),
        ("ani", "animation", "string"),
        ("animation-t", "animation-time", "float"),
        ("animation-l", "animation-loop", "bool"),
        ("animation-t", "animation-to", "string"),
        ("animation-to-t", "animation-to-time", "float"),
        ("animation-to-l", "animation-to-loop", "bool"),
        ("animation-b", "animation-blend", "float"),
        ("lod-o", "lod-of", "string"),
        ("lod-s", "lod-switch", "bool"),
        ("lod-max", "lod-max-size", "length"),
        ("lod-min", "lod-min-distance", "float"),
        ("camera-lod-", "camera-lod-bias", "float"),
        ("morph-w", "morph-weights", "PanelWeights"),
    ] {
        let source = format!("struct PanelWeights {{ extend: float }} struct Actor {{ parent: string, visible: bool, opacity: float, pivot-x: float, camera-look-at: string, camera-look-at-point: point3d, camera-up: vector3d, camera-clip-normal: vector3d, camera-reverse-depth: bool, camera-width: float, camera-left: float, camera-right: float, camera-bottom: float, camera-top: float, animation: string, animation-time: float, animation-loop: bool, animation-to: string, animation-to-time: float, animation-to-loop: bool, animation-blend: float, lod-switch: bool, lod-of: string, lod-max-size: length, lod-min-distance: float, camera-lod-bias: float, morph-weights: PanelWeights }} component App inherits Window {{
            property <Actor> node: Actor {{ {prefix}| }}
        }}");
        let items = complete_at(&source);
        let item = items
            .iter()
            .find(|item| item["label"] == field)
            .unwrap_or_else(|| panic!("missing {field}: {items:?}"));
        assert!(
            item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains(ty)),
            "{item}"
        );
    }
}

#[test]
fn completes_authored_camera_kinds_in_partial_string_literals() {
    for source in [
        "struct Actor { camera-kind: string } component App { property <Actor> eye: Actor { camera-kind: \"fr|",
        "struct Actor { camera-kind: string } component App { property <Actor> eye: Actor { camera-kind: \"fr|ustum\" }; }",
    ] {
        let items = complete_at(source);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "frustum");
        assert_eq!(items[0]["textEdit"]["newText"], "frustum");
    }
    assert!(complete_at("component App { property <string> camera-kind: \"fr|\"; }").is_empty());
}

#[test]
fn completes_a_partially_typed_named_morph_target() {
    let items = complete_at(
        "struct Weights { extend: float, target-0: float }
         struct Actor { morph-weights: Weights }
         component App inherits Window {
             property <Actor> model: Actor { morph-weights: Weights { ext| } };
         }",
    );
    assert!(items.iter().any(|item| {
        item["label"] == "extend"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("float"))
    }));
}

#[test]
fn completes_the_prepared_scene_field_of_a_model_particle() {
    let items = complete_at(
        "struct Emitter { particle-model: string, particle-model-scene: scenemodel3d }
         component App inherits Window {
             property <Emitter> emitter: Emitter { particle-model-sc| };
         }",
    );
    assert!(items.iter().any(|item| {
        item["label"] == "particle-model-scene"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("scenemodel3d"))
    }));
}

#[test]
fn async_geometry_status_and_options_are_visible_in_completion() {
    let scene = "component App inherits Window { property <string> status: Scene3D.geometry-st|; }";
    assert!(
        complete_at(scene)
            .iter()
            .any(|item| item["label"] == "geometry-status")
    );
    let shape = r#"struct Geometry { shape: string, text: string, asynchronous: bool }
        component App inherits Window {
            property <Geometry> geom: Geometry { shape: "text", asy| };
        }"#;
    assert!(
        complete_at(shape)
            .iter()
            .any(|item| item["label"] == "asynchronous" && item["detail"] == "bool")
    );
}

#[test]
fn completes_text_geometry_shape_and_its_scale_field() {
    let prefix = r#"struct Geometry { shape: string, text: string, font: Font, text-scale: float }
         component App inherits Window {
             property <Geometry> material: Geometry { "#;
    let shape = format!("{prefix}shape: \"te|\" }}; }}");
    assert!(
        complete_at(&shape)
            .iter()
            .any(|item| item["label"] == "text")
    );
    let field = format!("{prefix}text-sc| }}; }}");
    assert!(
        complete_at(&field)
            .iter()
            .any(|item| item["label"] == "text-scale" && item["detail"] == "float")
    );
}

#[test]
fn path_geometry_completes_shape_fields_and_named_surfaces() {
    let source = r##"
struct Outline { shape: string, path: string, path-scale: float, even-odd: bool }
struct Finish { base-color: color, slot: string }
struct Finishes { surface: Finish }
component App inherits Window {
    SceneView3D {
        Model3D {
            geometry: Outline { shape: SHAPE, path: "M 0 0 L 1 0 L 1 1 Z", FIELD };
            material-slots: Finishes { surface: Finish { base-color: #fff, slot: SLOT } };
        }
    }
}
"##;
    let source = |shape: &str, field: &str, slot: &str| {
        source
            .replace("SHAPE", shape)
            .replace("FIELD", field)
            .replace("SLOT", slot)
    };
    assert!(
        complete_at(&source("\"pa|\"", "path-scale: 1", "\"front\""))
            .iter()
            .any(|item| item["label"] == "path")
    );
    for (input, label, ty) in [
        ("path-sc", "path-scale", "float"),
        ("even-o", "even-odd", "bool"),
    ] {
        let items = complete_at(&source("\"path\"", &format!("{input}|"), "\"front\""));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && item["detail"] == ty),
            "{items:?}"
        );
    }
    let items = complete_at(&source("\"path\"", "path-scale: 1", "\"|\""));
    for slot in ["front", "back", "side"] {
        assert!(items.iter().any(|item| item["label"] == slot), "{items:?}");
    }
    let input = source("\"path\"", "path-scale: 1, even-odd: true", "\"front\"");
    assert!(analysis::analyze(URI, &input, None).diagnostics.is_empty());
    let invalid = input
        .replace("path-scale: float", "path-scale: string")
        .replace("path-scale: 1", "path-scale: \"\"");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|diagnostic| {
            let message = diagnostic["message"].as_str().unwrap_or_default();
            message.contains("path-scale") && message.contains("float")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn completes_authored_morph_delta_fields_and_types() {
    for (prefix, name, ty) in [
        ("ta", "target", "string"),
        ("ve", "vertex", "int"),
        ("po", "position", "vector3d"),
        ("no", "normal", "vector3d"),
        ("tan", "tangent", "vector3d"),
        ("bin", "binormal", "vector3d"),
        ("u", "u1", "float"),
        ("color-", "color-a", "float"),
    ] {
        let items = complete_at(&format!(
            "struct Vertex {{ position: point3d, tangent: vector3d }}
             struct Delta {{ target: string, vertex: int, position: vector3d, normal: vector3d, tangent: vector3d, binormal: vector3d, u1: float, color-a: float }}
             struct Geometry {{ vertices: [Vertex], morph-deltas: [Delta] }}
             component App inherits Window {{
                 property <Geometry> geo: Geometry {{ vertices: [], morph-deltas: [Delta {{ {prefix}| }}] }};
             }}"
        ));
        assert!(items.iter().any(|item| {
            item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(ty))
        }));
    }
}

#[test]
fn built_in_primitive_keys_and_material_slots_complete() {
    for field in ["mesh", "emitter-mesh", "particle-model"] {
        let source = format!(
            r#"struct Actor {{ FIELD: string }} component App inherits Window {{
                property <Actor> actor: Actor {{ FIELD: "primitive:c|" }};
            }}"#,
        )
        .replace("FIELD", field);
        let candidates = complete_at(&source);
        assert!(
            candidates
                .iter()
                .any(|item| item["label"] == "primitive:cylinder")
        );
        assert!(
            candidates
                .iter()
                .any(|item| item["label"] == "primitive:cone")
        );
    }
    let directory = workspace_fixture("primitive-slots");
    let file = directory.join("main.xr");
    let uri = workspace_file_uri(&file);
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let marked = r#"component App inherits Window { property <Actor> object: Actor {
        mesh: "primitive:cylinder",
        material-slots: Palette { cap: Style { slot: "t|" } }
    } }"#;
    let source = marked.replace('|', "");
    let (line, column) = analysis::Source::new(&source).coordinates(marked.find('|').unwrap());
    let values = completion::complete(&source, line, column, Some(&workspace));
    assert!(values.iter().any(|item| item["label"] == "top"));
}

#[test]
fn primitive_sizes_complete_and_accept_only_float_material_fields() {
    let source = r##"
struct PointFinish { WIDTH: float }
struct Actor {
    id: string, mesh: string, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
    color: color, material: PointFinish,
}
export component Points inherits Window {
    property <PointFinish> finish: PointFinish { FIELD };
    SceneView3D { model: [
        Actor {
            id: "shape", mesh: "primitive:rectangle", x: 0, y: 0, z: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
            color: #fff, material: root.finish,
        }
    ]; }
}
"##;
    for field in ["point-size", "line-width"] {
        let source = source.replace("WIDTH", field);
        let items = complete_at(&source.replace("FIELD", &format!("{}|", &field[..6])));
        assert!(items.iter().any(|item| item["label"] == field));
        let valid = source.replace("FIELD", &format!("{field}: 5"));
        assert!(analysis::analyze(URI, &valid, None).diagnostics.is_empty());
        let cursor = analysis::Source::new(&valid).coordinates(valid.rfind(field).unwrap());
        let hover = completion::query("textDocument/hover", URI, &valid, Some(cursor), None);
        assert!(
            hover["contents"]["value"]
                .as_str()
                .is_some_and(|text| text.contains(&format!("{field}: float"))),
            "{hover:?}"
        );
        let invalid = valid
            .replace(&format!("{field}: float"), &format!("{field}: length"))
            .replace(&format!("{field}: 5"), &format!("{field}: 5px"));
        assert!(
            analysis::analyze(URI, &invalid, None)
                .diagnostics
                .values()
                .flatten()
                .any(|item| item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(field) && message.contains("float")))
        );
    }
}

#[test]
fn path_followers_complete_properties_interpolations_and_scoped_references() {
    let items = complete_at("component Demo inherits SceneView3D { Path| }");
    for name in ["Path3D", "PathFollower3D"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let items = complete_at("component Demo inherits SceneView3D { PathFollower3D { | } }");
    for (name, ty) in [
        ("path", "string"),
        ("progress", "float"),
        ("path-up", "vector3d"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty)
        );
    }
    let items =
        complete_at(r#"component Demo inherits SceneView3D { Path3D { interpolation: "cat|"; } }"#);
    assert!(
        items.iter().any(|item| item["label"] == "catmull-rom"),
        "{items:?}"
    );
    let source = r#"component Demo inherits SceneView3D {
        rail := Path3D {}
        bay := Node3D {
            rail := Path3D {}
            rail-mesh := Model3D {}
            runner := PathFollower3D { path: "ra|il"; }
        }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "rail");
    let expected = location_at(
        URI,
        &source
            .replace('|', "")
            .replace("            rail :=", "            |rail :="),
        "rail",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        expected
    );
}

#[test]
fn path3d_sweep_completes_profiles_and_typed_geometry_properties() {
    let items =
        complete_at(r#"component Demo inherits SceneView3D { Path3D { sweep-profile: "tu|"; } }"#);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "tube");
    let items = complete_at("component Demo inherits SceneView3D { Path3D { | } }");
    for (name, ty) in [
        ("sweep-width", "float"),
        ("sweep-up", "vector3d"),
        ("sweep-sides", "int"),
        ("sweep-capped", "bool"),
        ("pickable", "bool"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn parametric_geometry_completes_shapes_and_checks_field_types() {
    let template = r##"
struct Shape { shape: string, segments: int, grid-xy: bool }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, geometry: Shape,
}
export component Demo inherits Window {
    SceneView3D {
        model <- [Actor { id: "shape", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            geometry: Shape { shape: KIND, segments: VALUE, grid-xy: true },
        }];
    }
}
"##;
    for (prefix, shape) in [
        ("to", "torus"),
        ("axis-", "axis-grid"),
        ("ca", "capsule"),
        ("sp", "sphere"),
        ("cy", "cylinder"),
    ] {
        let items = complete_at(
            &template
                .replace("KIND", &format!("\"{prefix}|\""))
                .replace("VALUE", "16"),
        );
        assert!(items.iter().any(|item| item["label"] == shape), "{items:?}");
    }
    let good = template
        .replace("KIND", "\"axis-grid\"")
        .replace("VALUE", "16");
    let wrong_plane_type = good
        .replace("grid-xy: bool", "grid-xy: int")
        .replace("grid-xy: true", "grid-xy: 1");
    let diagnostics = analysis::analyze(URI, &wrong_plane_type, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"].as_str().is_some_and(|message| {
                message.contains("3D geometry")
                    && message.contains("grid-xy")
                    && message.contains("bool")
            })
        }),
        "{diagnostics:?}"
    );
    assert!(analysis::analyze(URI, &good, None).diagnostics.is_empty());
    let bad = good
        .replace("segments: int", "segments: float")
        .replace("segments: 16", "segments: 16.5");
    let diagnostics = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("3D geometry")
                && message.contains("segments")
                && message.contains("int")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn volume_texture_completes_the_constructor_and_depth() {
    for (source, label) in [
        (
            "component App inherits Window { property <texturedata3|",
            "texturedata3d",
        ),
        (
            "component App inherits Window { property <texturedata3d> density <- TextureData3D.rgb|",
            "rgba8",
        ),
        (
            "component App inherits Window { property <texturedata3d> density; property <int> d <- root.density.de| }",
            "depth",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label),
            "{source}"
        );
    }
    let source =
        "component App inherits Window { property <texturedata3d> density <- TextureData3D.rgba8(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "TextureData3D.rgba8(width: int, height: int, depth: int, voxels: [int]) -> texturedata3d"
    );
    let invalid = r#"
        export component App inherits Window {
            property <texturedata3d> density <- TextureData3D.rgba8(1, 2, 3, true);
        }
    "#;
    assert!(
        analysis::analyze(URI, invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("expected intlist, found bool"))
            })
    );
}

#[test]
fn volume_sampler_completes_depth_addressing_and_validates_the_field_type() {
    let source = r#"
        struct Volume { data: texturedata3d, wrap-w: string, mip-filter: string }
        struct Pass { shader: string, buffers: [Volume] }
        component Demo inherits Window {
            property <texturedata3d> voxels;
            SceneView3D { scene-effects: [Pass {
                shader: "", buffers: [Volume { data: root.voxels, wrap-w: "mirror", mip-filter: "linear" }],
            }]; }
        }
    "#;
    let items = complete_at(&source.replace(r#""mirror""#, r#""mi|""#));
    assert!(
        items.iter().any(|item| item["label"] == "mirror"),
        "{items:?}"
    );
    let items = complete_at(&source.replace(r#"wrap-w: "mirror""#, "wrap-|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "wrap-w" && item["detail"] == "string"),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(valid.diagnostics.get(URI).is_none_or(Vec::is_empty));
    let bad = source
        .replace("wrap-w: string", "wrap-w: int")
        .replace(r#"wrap-w: "mirror""#, "wrap-w: 1");
    assert!(
        analysis::analyze(URI, &bad, None)
            .diagnostics
            .values()
            .flatten()
            .any(|entry| {
                entry["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("wrap-w"))
            })
    );
}

#[test]
fn procedural_texture_types_complete_and_validate_pixel_models() {
    for (source, label) in [
        (
            "component App inherits Window { property <textureda|",
            "texturedata2d",
        ),
        (
            "component App inherits Window { property <texturedata2d> image: TextureData2D.rgb|",
            "rgba8",
        ),
        (
            "component App inherits Window { property <texturedata2d> image; property <int> w: root.image.wi| }",
            "width",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label),
            "{label}: {source}"
        );
    }
    let text =
        "component App inherits Window { property <texturedata2d> image: TextureData2D.rgba8(";
    let help = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "TextureData2D.rgba8(width: int, height: int, pixels: [int]) -> texturedata2d"
    );
    let source = r#"
        export component App inherits Window {
            property <[int]> pixels: [10, 20, 30, 255];
            property <texturedata2d> image: TextureData2D.rgba8(1, 1, root.pixels);
            out property <bool> valid: root.image.valid;
        }
    "#;
    assert!(
        analysis::analyze(URI, source, None)
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );
    let broken = source.replace("root.pixels);", "true);");
    assert!(
        analysis::analyze(URI, &broken, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("expected intlist, found bool"))
            })
    );
}
