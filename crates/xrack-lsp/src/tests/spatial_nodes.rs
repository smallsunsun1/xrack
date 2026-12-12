use super::*;

#[test]
fn scene_distance_fade_completes_as_a_float() {
    let items = complete_at("component App inherits Window { SceneView3D { lod-fade-d| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "lod-fade-distance" && item["detail"] == "float")
    );
    let valid = "component App inherits Window { SceneView3D { lod-fade-distance: 2; } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    assert!(
        !analysis::analyze(URI, &valid.replace("2;", "2px;"), None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn scene_fragments_node_references_and_window_preload_complete() {
    let functions = complete_at(
        "component App inherits Window { property <scenemodel3d> scene <- Scene3D.|; }",
    );
    for name in [
        "node-reference",
        "resolve-node",
        "fragment",
        "mount",
        "attach",
        "repeat",
    ] {
        assert!(functions.iter().any(|item| item["label"] == name), "{name}");
    }
    let methods = complete_at(
        "component App inherits Window { view := SceneView3D {} out property <string> ref <- view.pick-n|; }",
    );
    assert!(methods.iter().any(|item| item["label"] == "pick-node"));
    let hover = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { view := SceneView3D {} out property <string> ref <- view.pick-n|ode(Point2D.new(0px, 0px)); }",
        None,
    );
    let documentation = hover["contents"].to_string();
    assert!(
        documentation.contains("target later hit queries"),
        "{hover:?}"
    );
    assert!(
        documentation.contains("select models in a capture"),
        "{hover:?}"
    );
    let properties = complete_at("component App inherits Window { preloa| }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "preload-model" && item["detail"] == "scenemodel3d"),
    );
    let source =
        "component App inherits Window { out property <bool> ready <- root.preload-ready; }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
}

#[test]
fn custom_item_and_baseline_are_available_to_declarative_controls() {
    let source = r#"component App inherits Window {
        label := Label { text: "level"; }
        meter := CustomItem {
            implementation: "level-meter";
            anchor-baseline: label.baseline;
            pointer-event(event) => { let local = event.x; }
            key-pressed(event) => { EventResult.reject }
        }
        out property <length> baseline <- meter.baseline-offset;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let members = complete_at("component App inherits Window { CustomItem { implem| } }");
    assert!(
        members
            .iter()
            .any(|item| item["label"] == "implementation" && item["detail"] == "string")
    );
    let anchors = complete_at(
        "component App inherits Window { label := Label {} CustomItem { anchor-baseline: label.base|; } }",
    );
    assert!(anchors.iter().any(|item| item["label"] == "baseline"));
}

#[test]
fn spatial_transform_animations_complete_and_validate_typed_properties() {
    let source = r#"export component App inherits Window {
        SceneView3D { Model3D {
            position: Point3D.new(0, 0, 0);
            orientation: Quaternion3D.identity();
            scale: Vector3D.new(1, 1, 1);
            animate position, orientation, scale { duration: 200ms; }
        } }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let state = source.replace(
        "animate position, orientation, scale { duration: 200ms; }",
        "states [turn when true: { orientation: Quaternion3D.from-axis-angle(Vector3D.new(0, 1, 0), 90); in-out { animate orientation { duration: 200ms; } } }]",
    );
    assert!(analysis::analyze(URI, &state, None).diagnostics.is_empty());
    let incomplete = source.replace("position, orientation, scale { duration: 200ms; }", "|");
    let items = complete_at(&incomplete);
    for (name, detail) in [
        ("position", "point3d"),
        ("orientation", "quaternion3d"),
        ("scale", "vector3d"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == detail),
            "{name}: {items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "world-position"));
}

#[test]
fn scene_mount_completions_share_group_properties_for_loaders_and_repeaters() {
    for (kind, body) in [
        ("Loader3D", "Tile {}"),
        ("Repeater3D", "for row in [1]: Tile {}"),
        ("MeshLoader3D", "source: \"tile.gltf\";"),
    ] {
        let source = format!(
            r#"
            component Tile inherits SceneView3D {{ Model3D {{ mesh: "primitive:box"; }} }}
            export component Demo inherits Window {{
                group := {kind} {{ {body} PROPERTY }}
                SceneView3D {{ model <- group.scene-model; }}
            }}
        "#
        );
        for (name, typed, ty, value) in [
            ("position", "pos", "point3d", "Point3D.new(1, 2, 3)"),
            (
                "orientation",
                "orie",
                "quaternion3d",
                "Quaternion3D.identity()",
            ),
            ("scale", "scal", "vector3d", "Vector3D.new(2, 2, 1)"),
            ("pivot", "piv", "point3d", "Point3D.new(0, 0, 0)"),
            ("opacity", "opac", "float", "0.5"),
            ("visible", "visi", "bool", "false"),
        ] {
            let snippet = source.replace("PROPERTY", &format!("{typed}|"));
            assert!(
                complete_at(&snippet)
                    .iter()
                    .any(|item| { item["label"] == name && item["detail"] == ty }),
                "{kind}.{name}"
            );
            let reference = source.replace("PROPERTY", "").replace(
                "SceneView3D { model <- group.scene-model; }",
                &format!("out property <{ty}> reading <- group.{typed}|;"),
            );
            assert!(
                complete_at(&reference)
                    .iter()
                    .any(|item| item["label"] == name && item["detail"] == ty),
                "{kind}.{name} reference"
            );
            let full = source.replace("PROPERTY", &format!("{name}: {value};"));
            assert!(
                analysis::analyze(URI, &full, None).diagnostics.is_empty(),
                "{full}"
            );
        }
        let invalid = source.replace("PROPERTY", "opacity: false;");
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty()
        );
        let animation = source.replace("PROPERTY", "animate opac|");
        assert!(
            !complete_at(&animation)
                .iter()
                .any(|item| item["label"] == "opacity")
        );
    }
    let outputs = complete_at(
        "component Demo inherits Window { asset-loader := MeshLoader3D {} out property <bounds3d> b <- asset-loader.world-bou|; }",
    );
    assert!(
        outputs.iter().any(|item| {
            item["label"] == "world-bounds" && item["detail"] == "read-only bounds3d"
        })
    );
}

#[test]
fn spatial_attachment_opacity_is_available_in_properties_and_state_timings() {
    let source = r#"export component App inherits Window {
        SceneView3D { Node3D {
            opacity: 1;
            states [hidden when true: {
                opacity: 0;
                in-out { animate opacity { duration: 200ms; } }
            }]
            Item2D { width: 20px; height: 20px; opacity: 0.8; }
        } }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    for input in [
        source.replace("opacity: 1;", "opac|"),
        source.replace("animate opacity { duration: 200ms; }", "animate opac|"),
    ] {
        assert!(
            complete_at(&input)
                .iter()
                .any(|item| { item["label"] == "opacity" && item["detail"] == "float" }),
            "{input}"
        );
    }
}

#[test]
fn camera_lens_properties_complete_and_diagnose_state_animations() {
    let source = r#"export component App inherits Window {
        SceneView3D { Camera3D {
            camera-kind: "orthographic";
            orthographic-width: 3;
            states [wide when true: {
                orthographic-width: 6;
                in-out { animate orthographic-width { duration: 200ms; } }
            }]
        } }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("orthographic-width: 6", "orthographic-width: false");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
    let items = complete_at(&source.replace(
        "animate orthographic-width { duration: 200ms; }",
        "animate orthographic-w|",
    ));
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "orthographic-width" && item["detail"] == "float" }),
        "{items:?}"
    );
    let clip_normal = source
        .replace(
            "orthographic-width: 3",
            "camera-clip-normal: Vector3D.new(0, 0, -1)",
        )
        .replace(
            "orthographic-width: 6",
            "camera-clip-normal: Vector3D.new(0.3, 0, -1)",
        )
        .replace("animate orthographic-width", "animate camera-clip-normal");
    assert!(
        analysis::analyze(URI, &clip_normal, None)
            .diagnostics
            .is_empty()
    );
    let items = complete_at(&clip_normal.replace(
        "animate camera-clip-normal { duration: 200ms; }",
        "animate camera-clip-n|",
    ));
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "camera-clip-normal" && item["detail"] == "vector3d" }),
        "{items:?}"
    );
}

#[test]
fn spatial_nodes_complete_children_and_typed_properties() {
    for (body, label, detail) in [
        ("Nod|", "Node3D", ""),
        ("Node3D { Cam| }", "Camera3D", ""),
        ("Node3D { pos| }", "position", "point3d"),
        (
            "Camera3D { orthographic-| }",
            "orthographic-height",
            "float",
        ),
        ("Item2D { units-| }", "units-per-pixel", "float"),
        ("Item2D { controller-| }", "controller-input", "bool"),
        ("Item2D { picka| }", "pickable", "bool"),
    ] {
        let source = format!("component App inherits Window {{ SceneView3D {{ {body} }} }}");
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| {
                item["label"] == label && (detail.is_empty() || item["detail"] == detail)
            }),
            "{body}: {items:?}"
        );
    }
}

#[test]
fn spatial_repeat_templates_complete_and_resolve_row_variables() {
    let source = r#"component App inherits SceneView3D {
        Node3D {
            for tile in 4 : Model3D {
                mesh: "primitive:box";
                position <- Point3D.new(tile, 0, 0);
            }
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("Point3D.new(tile", "Point3D.new(ti|le"),
            None,
        ),
        location_at(URI, &source.replace("for tile", "for |tile"), "tile"),
    );
    let items = complete_at(&source.replace("position <-", "po| <-"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "position" && item["detail"] == "point3d"),
        "{items:?}"
    );
}

#[test]
fn item2d_billboard_completes_properties_and_values() {
    let items = complete_at("component App inherits SceneView3D { Item2D { | } }");
    for (name, ty) in [("billboard-mode", "string"), ("panel-origin", "point2d")] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
    for (source, value) in [
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode: "scre|en-aligned"; } }"#,
            "screen-aligned",
        ),
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode <- "upr|"#,
            "upright",
        ),
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode: "screen-pi|"; } }"#,
            "screen-pixels",
        ),
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode: "screen-pixels-cl|"; } }"#,
            "screen-pixels-clamped",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == value),
            "{items:?}"
        );
    }
    let source = r#"component App inherits SceneView3D {
        Item2D {
            billboard-mode: "screen-pixels-clamped";
            panel-origin: Point2D.new(20px, 10px);
            pickable: false;
        }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
}

#[test]
fn mounted_spatial_controls_keep_scene_and_widget_completion() {
    for (body, label, detail) in [
        ("ControlPanel|", "ControlPanel", ""),
        ("Node3D { scene-| }", "scene-model", "scenemodel3d"),
        ("Item2D { units-| }", "units-per-pixel", "float"),
        ("Item2D { Button { click| } }", "clicked", ""),
    ] {
        let source = if label == "ControlPanel" {
            format!(
                "component ControlPanel inherits SceneView3D {{ Item2D {{}} }} component Demo inherits Window {{ Loader3D {{ {body} }} }}"
            )
        } else {
            format!("component ControlPanel inherits SceneView3D {{ {body} }}")
        };
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| {
                item["label"] == label && (detail.is_empty() || item["detail"] == detail)
            }),
            "{source}: {items:?}"
        );
    }
}

#[test]
fn spatial_source_targets_nested_literal_transform_components() {
    let source = r#"
      component Demo inherits Window {
        view := SceneView3D {
          rig := Node3D {
            position: Point3D.new(0, 0, 2);
            object := Model3D {
              position: Point3D.new(-1.5, root.y, 2);
              orientation: Quaternion3D.from-euler(Vector3D.new(0, 10, 0));
              scale: Vector3D.new(1, 2, 3);
              mesh: @mesh-url("car.glb");
            }
          }
        }
      }
    "#;
    let result = completion::scene_object_source(source, "Demo", Some("view"), "rig/object")
        .expect("declarative model");
    let fields = result["fields"].as_array().unwrap();
    let field = |name| fields.iter().find(|field| field["name"] == name);
    assert_eq!(field("x").unwrap()["literal"], "-1.5");
    assert!(field("y").is_none());
    assert_eq!(field("yaw").unwrap()["value"], 10.0);
    assert_eq!(field("scale-z").unwrap()["value"], 3.0);
    assert_eq!(result["asset"]["path"], "car.glb");
    assert!(completion::scene_object_source(source, "Demo", Some("view"), "rig").is_some());
    assert!(completion::scene_object_source(source, "Demo", Some("view"), "object").is_none());
}

#[test]
fn model_numeric_query_completions_include_parameter_types() {
    for (prefix, name, result) in [
        ("min-f", "min-field", "float"),
        ("max-f", "max-field", "float"),
        ("nearest-i", "nearest-index", "int"),
        ("index-o", "index-of", "int"),
    ] {
        let source = format!(
            "component App inherits Window {{ out property <{result}> value <- Model.{prefix}|"
        );
        let items = complete_at(&source);
        let item = items
            .iter()
            .find(|item| item["label"] == name)
            .unwrap_or_else(|| panic!("missing {name} in {items:?}"));
        assert!(item["detail"].as_str().unwrap().contains("field: string"));
    }
}

#[test]
fn imported_scene_node_source_requires_exact_authored_location() {
    let source = r#"export component Panel inherits Rectangle {
    view := SceneView3D {
        object := Model3D {
            mesh: @mesh-url("relative.glb");
            position: Point3D.new(1, 2, 3);
            orientation <- Quaternion3D.from-euler(Vector3D.new(0, root.turn, 0));
        }
    }
}"#;
    let found = completion::scene_object_source_at(source, 3, 9, "group/object")
        .expect("matching imported declaration");
    assert_eq!(found["asset"]["path"], "relative.glb");
    assert_eq!(found["bindings"], serde_json::json!(["orientation"]));
    let fields = found["fields"].as_array().expect("editable fields");
    assert!(
        fields
            .iter()
            .any(|field| field["name"] == "x" && field["value"] == 1.0)
    );
    assert!(!fields.iter().any(|field| field["name"] == "yaw"));
    for (line, column, name) in [(3, 10, "object"), (4, 13, "object"), (3, 9, "other")] {
        assert!(completion::scene_object_source_at(source, line, column, name).is_none());
    }
}

#[test]
fn declared_model3d_and_shared_view_environment_complete() {
    for (source, expected) in [
        (
            "component App inherits Window { SceneView3D { Model3D { geome| } } }",
            "geometry",
        ),
        (
            "component App inherits Window { SceneView3D { Model3D { instance-tab| } } }",
            "instance-table",
        ),
        (
            "component App inherits Window { SceneView3D { Model3D { animation-tim| } } }",
            "animation-time",
        ),
        (
            "component App inherits Window { SceneView3D { Model3D { morph-weig| } } }",
            "morph-weights",
        ),
        (
            "component App inherits Window { SceneView3D { environment-sett| } }",
            "environment-settings",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected),
            "missing {expected}"
        );
    }
}
