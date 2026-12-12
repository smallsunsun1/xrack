use super::*;

#[test]
fn model3d_attachment_completes_selectors_from_the_enclosing_asset() {
    let unrelated = complete_at("component Rig inherits SceneView3D { Node3D { par| } }");
    assert!(!unrelated.iter().any(|item| item["label"] == "parent-node"));
    let root = workspace_fixture("model3d-attachments");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (path, node) in [("panel.gltf", "Hinge"), ("other.gltf", "Hidden")] {
        let gltf = json!({
            "asset": {"version": "2.0"},
            "scenes": [{"nodes": [0]}],
            "nodes": [{"name": node}],
        });
        std::fs::write(root.join(path), gltf.to_string()).unwrap();
    }
    let template = r#"component Rig inherits SceneView3D {
        loader := MeshLoader3D { source: "panel.gltf"; }
        previous := Model3D { mesh: @mesh-url("other.gltf"); }
        panel := Model3D {
            mesh-asset <- loader.asset;
            CHILD { SELECTOR }
        }
    }"#;
    for kind in [
        "Node3D",
        "Model3D",
        "Item2D",
        "Camera3D",
        "Light3D",
        "ReflectionProbe3D",
        "ParticleSystem3D",
    ] {
        let source = template.replace("CHILD", kind);
        let properties = source.replace("SELECTOR", "par|");
        assert!(
            complete_at(&properties)
                .iter()
                .any(|item| item["label"] == "parent-node"),
            "{kind}"
        );
        for binding in [r#"parent-node: "Hi|";"#, r#"parent-node <- "Hi|";"#] {
            let marked = source.replace("SELECTOR", binding);
            let marker = marked.find('|').unwrap();
            let text = marked.replace('|', "");
            let (line, column) = analysis::Source::new(&text).coordinates(marker);
            let items = completion::complete(&text, line, column, Some(&workspace));
            assert!(
                items
                    .iter()
                    .any(|item| item["textEdit"]["newText"] == "Hinge")
                    && !items.iter().any(|item| item["label"] == "Hidden"),
                "{kind} {binding}: {items:?}",
            );
        }
    }
}

#[test]
fn completes_model3d_deformation_properties_and_asset_selectors() {
    let properties = complete_at("component App inherits SceneView3D { Model3D { | } }");
    for name in [
        "animation-layers",
        "animation-node-overrides",
        "skin-joints",
    ] {
        assert!(
            properties.iter().any(|item| item["label"] == name),
            "{name}"
        );
    }
    let root = workspace_fixture("model3d-deformation");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    std::fs::write(
        root.join("rig.gltf"),
        br#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"name":"Hinge"}],"animations":[{"name":"Bend"}]}"#,
    )
    .unwrap();
    for (binding, expected) in [
        (r#"animation-layers <- [Layer { clip: "Be|" }];"#, "Bend"),
        (
            r#"animation-layers: [Layer { root-node: "Hi|" }];"#,
            "Hinge",
        ),
        (r#"animation-layers: [Layer { mode: "ad|" }];"#, "additive"),
        (r#"animation-layers: [Layer { mode: "bl|" }];"#, "blend"),
        (
            r#"animation-node-overrides <- [Pose { node: "Hi|" }];"#,
            "Hinge",
        ),
    ] {
        let source = format!(
            r#"component App inherits SceneView3D {{
                property <string> asset: @mesh-url("rig.gltf");
                Model3D {{ mesh <- root.asset; {binding} }}
            }}"#,
        );
        let marker = source.find('|').unwrap();
        let source = source.replace('|', "");
        let (line, column) = analysis::Source::new(&source).coordinates(marker);
        let items = completion::complete(&source, line, column, Some(&workspace));
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == expected),
            "{binding}: {items:?}",
        );
    }
}

#[test]
fn declared_skin_joint_completes_and_jumps_within_its_own_viewport() {
    let source = r#"struct Joint { node: string }
    component Rig inherits SceneView3D {
        rig := Node3D {
            hinge := Node3D {}
            ribbon := Model3D { skin-joints <- [Joint { node: "rig/hi|" }]; }
        }
    }
    component Other inherits SceneView3D {
        rig := Node3D { hidden := Node3D {} }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "rig/hinge");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("rig/hi|", "rig/hi|nge"),
            None,
        ),
        location_at(
            URI,
            &source
                .replace("rig/hi|", "rig/hinge")
                .replace("hinge :=", "|hinge :="),
            "hinge",
        ),
    );
}

#[test]
fn authored_skin_joint_names_complete_and_jump_to_unique_rows() {
    let source = r#"struct Joint { node: string }
    struct Actor { id: string, skin-joints: [Joint] }
    component Demo inherits Window {
        property <[Actor]> actors: [
            Actor { id: "hinge", skin-joints: [] },
            Actor { id: "hidden", skin-joints: [] },
            Actor { id: "hidden", skin-joints: [] },
            Actor { id: "skin", skin-joints: [Joint { node: "hi|" }] },
        ];
    }"#;
    let options = complete_at(source);
    assert_eq!(options.len(), 1, "{options:?}");
    assert_eq!(options[0]["label"], "hinge");
    let definition = source
        .replace("hi|", "hinge")
        .replace("id: \"hinge\"", "id: \"|hinge\"");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("hi|", "hi|nge"),
            None
        ),
        location_at(URI, &definition, "hinge"),
    );
}

#[test]
fn node_scene_model_bindings_offer_typed_completions() {
    for kind in ["Node3D", "Model3D"] {
        let fragment = format!("component Rig inherits SceneView3D {{ {kind} {{ scene-mo| }} }}");
        let items = complete_at(&fragment);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "scene-model" && item["detail"] == "scenemodel3d"),
            "{fragment}: {items:?}"
        );
    }
    let source = r#"
        component Cargo inherits SceneView3D { Model3D { mesh: "primitive:box"; } }
        export component App inherits Window {
            tray := Loader3D { Cargo {} }
            SceneView3D {
                Node3D { scene-model <- tray.scene-model; }
                Model3D { scene-model <- tray.scene-model; }
            }
        }
    "#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.values().flatten().next().is_none(), "{valid:?}");
    let invalid = source.replace("scene-model <- tray.scene-model", "scene-model: true");
    let issues = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        issues.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("scenemodel3d"))
        }),
        "{issues:?}"
    );
}

#[test]
fn composed_scene_placement_signatures_describe_reusable_scenes() {
    let prefix = "component App inherits Window { property <scenemodel3d> scene: Scene3D.";
    for function in ["mount", "repeat", "repeat-rows"] {
        let call = format!("{prefix}{function}(");
        let help = completion::signature_help(&call, (0, call.len()), None);
        let signature = &help["signatures"][0];
        assert!(
            signature["documentation"]["value"]
                .as_str()
                .is_some_and(|doc| doc.contains("composed")),
            "{help:?}"
        );
        assert!(
            signature["label"]
                .as_str()
                .is_some_and(|label| label
                    .starts_with(&format!("Scene3D.{function}(fragment: scenemodel3d"))),
            "{help:?}"
        );
    }
    let source = r#"
        export component App inherits Window {
            private property <scenemodel3d> first;
            private property <scenemodel3d> second;
            private property <scenemodel3d> kit <- Scene3D.combine(root.first, root.second);
            out property <scenemodel3d> placed <- Scene3D.mount(root.kit, "rack", Point3D.new(0, 0, 0));
            SceneView3D { model <- root.placed; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().all(Vec::is_empty), "{diagnostics:?}");
}

#[test]
fn scene_attach_signatures_accept_live_child_scenes() {
    let prefix = "component App inherits Window { property <scenemodel3d> scene: Scene3D.";
    assert!(
        complete_at(&(prefix.to_owned() + "atta|"))
            .iter()
            .any(|item| item["label"] == "attach")
    );
    let call = prefix.to_owned() + "attach(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.attach(scene: scenemodel3d, parent: string, child: scenemodel3d, key: string, active?: bool) -> scenemodel3d"
    );
    assert!(
        help["signatures"][0]["documentation"]["value"]
            .as_str()
            .is_some_and(|doc| doc.contains("stable node references")),
        "{help:?}"
    );

    let source = r#"
        component Payload inherits SceneView3D { Model3D { mesh: "primitive:box"; } }
        export component App inherits Window {
            cargo := Loader3D { Payload {} }
            anchors := SceneView3D { rack := Node3D { socket := Node3D {} } }
            out property <scenemodel3d> scene <- Scene3D.attach(
                anchors.prepared-model(), "rack/socket", cargo.scene-model, "cargo", true);
        }
    "#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.values().flatten().next().is_none(), "{valid:?}");
    let invalid = source.replace("cargo.scene-model", "false");
    assert!(
        analysis::analyze(URI, &invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("scenemodel3d"))
            })
    );
}

#[test]
fn model3d_render_controls_offer_typed_completions_and_diagnostics() {
    let fields = complete_at("component Room inherits SceneView3D { Model3D { | } }");
    for (name, ty) in [
        ("depth-bias", "float"),
        ("motion-vector-enabled", "bool"),
        ("motion-vector-scale", "float"),
    ] {
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}"
        );
    }
    let source = r#"
        export component Room inherits Window {
            SceneView3D { Model3D {
                mesh: "primitive:box";
                depth-bias: -0.5;
                motion-vector-enabled: true;
                motion-vector-scale: 0.25;
            } }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("motion-vector-scale: 0.25", "motion-vector-scale: false");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("float"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn declared_random_instances_complete_settings_and_check_count() {
    let props = complete_at("component Rig inherits SceneView3D { Model3D { random-inst| } }");
    assert!(
        props.iter().any(|item| item["label"] == "random-instances"),
        "{props:?}"
    );
    let source = r#"
        struct Scatter { count: int, color-model: string, grid-spacing: vector3d }
        export component Rig inherits Window {
            SceneView3D { Model3D { mesh: "primitive:box"; random-instances: Scatter {
                count: 4, color-model: "hsv", grid-spacing: Vector3D.new(1, 0, 0),
            }; } }
        }
    "#;
    let results = analysis::analyze(URI, source, None);
    assert!(
        results.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        results.diagnostics
    );
    let modes = complete_at(&source.replace(r#""hsv""#, r#""h|sv""#));
    for mode in ["hsv", "hsl"] {
        assert!(modes.iter().any(|item| item["label"] == mode), "{modes:?}");
    }
    let fields = complete_at(&source.replace("grid-spacing: Vector3D.new(1, 0, 0)", "grid-sp|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "grid-spacing" && item["detail"] == "vector3d")
    );
    let invalid = source
        .replace("count: int", "count: bool")
        .replace("count: 4", "count: true");
    assert!(
        analysis::analyze(URI, &invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|item| {
                item["message"].as_str().is_some_and(|message| {
                    message.contains("random-instances")
                        && message.contains("`count`")
                        && message.contains("int")
                })
            })
    );
}

#[test]
fn declared_instances_complete_prototypes_and_coordinate_roots() {
    let prototype = r#"component Rig inherits SceneView3D {
        rack := Node3D {
            prototype := Model3D { mesh: "primitive:box"; instance-template: true; }
            proxy := Model3D { mesh: "primitive:sphere"; instance-of: "rack/prototype"; }
        }
        copy := Model3D { instance-of: "rack/pro|"; }
    }"#;
    let root = r#"component Rig inherits SceneView3D {
        rack := Node3D { anchor := Node3D {} }
        copy := Model3D { instance-root <- "rack/an|"; }
    }"#;
    for (source, partial, full, name) in [
        (prototype, "rack/pro|", "rack/prototype", "prototype"),
        (root, "rack/an|", "rack/anchor", "anchor"),
    ] {
        let values = complete_at(source);
        assert_eq!(values.len(), 1, "{source}: {values:?}");
        assert_eq!(values[0]["textEdit"]["newText"], full);
        let reference =
            source.replace(partial, &format!("{partial}{}", &full[partial.len() - 1..]));
        let id = source
            .replace(partial, full)
            .replace(&format!("{name} :="), &format!("|{name} :="));
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &id, name),
        );
    }
    let props = complete_at("component Rig inherits SceneView3D { Model3D { | } }");
    for (label, ty) in [
        ("instance-template", "bool"),
        ("instance-shadow-bounds-min", "vector3d"),
        ("instancing-lod-factor", "float"),
    ] {
        assert!(
            props
                .iter()
                .any(|item| item["label"] == label && item["detail"] == ty),
            "{label}"
        );
    }
    assert!(props.iter().any(|item| item["label"] == "instance-data"));
}

#[test]
fn declared_lod_references_complete_scoped_cameras_and_primary_models() {
    let camera = r#"component Rig inherits SceneView3D {
        rig := Node3D { eye := Camera3D {} }
        detail := Node3D { lod-camera <- "rig/ey|"; lod-switch: true; }
    }"#;
    let model = r#"component Rig inherits SceneView3D {
        rig := Node3D {
            trim := Model3D { mesh: "primitive:box"; }
            trim-far := Model3D { lod-of: "rig/trim"; lod-max-size: 32px; }
        }
        replacement := Model3D { lod-of: "rig/tr|"; }
    }"#;
    for (source, partial, full, declaration) in [
        (camera, "rig/ey|", "rig/eye", "eye"),
        (model, "rig/tr|", "rig/trim", "trim"),
    ] {
        let items = complete_at(source);
        assert_eq!(items.len(), 1, "{source}: {items:?}");
        assert_eq!(items[0]["textEdit"]["newText"], full);
        let reference =
            source.replace(partial, &format!("{partial}{}", &full[partial.len() - 1..]));
        let target = source
            .replace(partial, full)
            .replace(&format!("{declaration} :="), &format!("|{declaration} :="));
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &target, declaration),
        );
    }
    for (kind, property, ty) in [
        ("Node3D", "lod-switch", "bool"),
        ("Model3D", "lod-max-size", "length"),
        ("Camera3D", "camera-lod-bias", "float"),
        ("Camera3D", "frustum-culling", "bool"),
    ] {
        let source = format!("component Rig inherits SceneView3D {{ {kind} {{ | }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == property && item["detail"] == ty),
            "{items:?}"
        );
    }
}

#[test]
fn direct_model3d_completes_variants_camera_nodes_and_light_nodes() {
    let root = workspace_fixture("model3d-imported-overrides");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    std::fs::write(
        root.join("rig.gltf"),
        br#"{
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],
            "nodes":[
                {"name":"RigLens","camera":0},
                {"name":"RigLamp","extensions":{"KHR_lights_punctual":{"light":0}}}
            ],
            "cameras":[{"type":"perspective","perspective":{"yfov":0.8,"znear":0.1}}],
            "extensions":{
                "KHR_lights_punctual":{"lights":[{"type":"point"}]},
                "KHR_materials_variants":{"variants":[{"name":"Copper"}]}
            }
        }"#,
    )
    .unwrap();
    for (mesh_binding, member, expected) in [
        (
            r#"mesh: @mesh-url("rig.gltf");"#,
            r#"material-variant <- "Cop|";"#,
            "Copper",
        ),
        (
            "mesh-asset <- provider.asset;",
            r#"imported-camera-overrides <- [Edit { node: "Rig|" }];"#,
            "RigLens",
        ),
        (
            r#"mesh: @mesh-url("rig.gltf");"#,
            r#"imported-light-overrides: [Edit { node: "Rig|" }];"#,
            "RigLamp",
        ),
    ] {
        let source = format!(
            r#"component App inherits Window {{
                provider := MeshLoader3D {{ source: "rig.gltf"; }}
                SceneView3D {{ Model3D {{ {mesh_binding} {member} }} }}
            }}"#,
        );
        let marker = source.find('|').unwrap();
        let text = source.replace('|', "");
        let (line, column) = analysis::Source::new(&text).coordinates(marker);
        let items = completion::complete(&text, line, column, Some(&workspace));
        assert_eq!(items.len(), 1, "{member}: {items:?}");
        assert_eq!(items[0]["textEdit"]["newText"], expected);
    }
    let choices = complete_at("component App inherits SceneView3D { Model3D { | } }");
    for key in [
        "material-variant",
        "imported-camera-overrides",
        "imported-light-overrides",
    ] {
        assert!(choices.iter().any(|item| item["label"] == key), "{key}");
    }
}

#[test]
fn declared_section_plane_completes_scene_placement_and_properties() {
    let items = complete_at("component Rig inherits SceneView3D { Node3D { SectionPl| } }");
    assert!(items.iter().any(|item| item["label"] == "SectionPlane3D"));
    let scopes =
        complete_at(r#"component Rig inherits SceneView3D { SectionPlane3D { scope: "pa|"; } }"#);
    assert!(
        scopes.iter().any(|item| item["label"] == "parent"),
        "{scopes:?}"
    );
    let items = complete_at("component Rig inherits SceneView3D { SectionPlane3D { | } }");
    for (name, ty) in [
        ("normal", "vector3d"),
        ("cap-color", "color"),
        ("scope", "string"),
        ("position", "point3d"),
        ("layers", "int"),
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
fn reflected_capture_completes_only_planar_anchors() {
    let source = r#"component Demo inherits SceneView3D {
        mirror-surface := Model3D {}
        mirror-plane := PlanarReflection3D {}
        scene-captures: [Feed { name: "reflected", reflection-plane: "mi|rror-plane" }];
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "mirror-plane");
    let expected = location_at(
        URI,
        &source
            .replace('|', "")
            .replace("mirror-plane :=", "|mirror-plane :="),
        "mirror-plane",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        expected
    );
    let options = complete_at(
        "component Demo inherits SceneView3D { PlanarReflection3D { reflection-cl| } }",
    );
    assert!(
        options
            .iter()
            .any(|item| item["label"] == "reflection-clip-bias" && item["detail"] == "float")
    );
}

#[test]
fn decal_target_completes_and_navigates_to_receiving_models() {
    let source = r#"component Demo inherits SceneView3D {
        rack := Light3D {}
        ramp := Model3D {}
        mark := Decal3D { decal-target: "ra|mp"; }
    }"#;
    let targets = complete_at(source);
    assert_eq!(targets.len(), 1, "{targets:?}");
    assert_eq!(targets[0]["label"], "ramp");
    let expected = location_at(
        URI,
        &source.replace('|', "").replace("ramp :=", "|ramp :="),
        "ramp",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        expected
    );
    let items = complete_at("component Demo inherits SceneView3D { Decal3D { | } }");
    for (name, ty) in [
        ("decal-target", "string"),
        ("normal-angle", "float"),
        ("size", "vector3d"),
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
fn camera3d_lenses_complete_properties_and_string_values() {
    for (source, expected) in [
        (
            r#"component App inherits SceneView3D { Camera3D { camera-kind: "fr|ustum"; } }"#,
            "frustum",
        ),
        (
            r#"component App inherits SceneView3D { Camera3D { camera-fov-axis <- "hor|"#,
            "horizontal",
        ),
        (
            r#"component Lens inherits Camera3D { camera-clip-space: "open|"; }"#,
            "opengl",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == expected),
            "{source}: {items:?}"
        );
    }
    let properties = complete_at("component App inherits SceneView3D { Camera3D { | } }");
    for (property, ty) in [
        ("camera-kind", "string"),
        ("camera-reverse-depth", "bool"),
        ("orthographic-width", "float"),
        ("camera-clip-normal", "vector3d"),
    ] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == property && item["detail"] == ty),
            "{property}"
        );
    }
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "camera-projection")
    );
    let unrelated = r#"component App inherits Window { property <string> camera-kind: "fr|"; }"#;
    assert!(complete_at(unrelated).is_empty());
}

#[test]
fn declared_look_at_resolves_paths_only_in_the_local_spatial_tree() {
    let source = r#"export component Demo inherits Window {
        SceneView3D {
            eye := Camera3D {
                look-at <- "|";
                inside := Node3D {}
            }
            rig := Model3D { beacon := Node3D {} }
            dup := Node3D { front := Node3D {} }
            dup := Node3D {}
        }
        SceneView3D { another := Node3D {} }
    }"#;
    let items = complete_at(source);
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["rig", "rig/beacon"],
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("\"|\"", "\"rig/bea|con\""),
            None
        ),
        location_at(
            URI,
            &source
                .replace("\"|\"", "\"rig/beacon\"")
                .replace("beacon :=", "|beacon :="),
            "beacon"
        ),
    );
    let incomplete = "component A inherits SceneView3D { rig := Node3D {} Light3D { look-at: \"ri|";
    assert!(
        complete_at(incomplete)
            .iter()
            .any(|item| item["label"] == "rig")
    );
    let properties = complete_at("component A inherits SceneView3D { Camera3D { look| } }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "look-at" && item["detail"] == "string")
    );
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "look-at-up" && item["detail"] == "vector3d")
    );
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "look-at-point" && item["detail"] == "point3d")
    );
    let point = r#"export component Aim inherits Window {
        SceneView3D { Camera3D { look-at-point: Point3D.new(0, 0, 0); } }
    }"#;
    let diagnostics = analysis::analyze(URI, point, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = point.replace("Point3D.new", "Vector3D.new");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn look_at_references_complete_and_navigate_without_ambiguous_or_self_targets() {
    let source = r#"struct Actor { id: string, look-at: string }
    component Demo inherits Window {
        property <[Actor]> objects: [
            Actor { id: "lamp", look-at: "la|" },
            Actor { id: "landing", look-at: "" },
            Actor { id: "lane", look-at: "" },
            Actor { id: "lane", look-at: "" },
        ];
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "landing");
    let definition = source
        .replace("la|", "landing")
        .replace("id: \"landing\"", "id: \"|landing\"");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("la|", "la|nding"),
            None
        ),
        location_at(URI, &definition, "landing")
    );
}

#[test]
fn model3d_blend_properties_modes_and_sibling_references_complete() {
    let template = r#"
    component Rig inherits SceneView3D {
        rig := Node3D {
            landing := Node3D {}
            release-plane := Node3D {}
            fragment := Model3D {
                mesh: "primitive:box";
                model-blend-mode: "transfer";
                model-blend-order: "activation";
                model-blend-end-node: "landing";
                model-blend-activation-node: "release-plane";
                model-blend-origin: Point3D.new(0, 0, 0);
            }
        }
    }"#;
    let members = complete_at(
        &template
            .replace("model-blend-order: \"activation\";", "")
            .replace(
                "model-blend-origin: Point3D.new(0, 0, 0);",
                "model-blend-or|",
            ),
    );
    for (label, detail) in [
        ("model-blend-origin", "point3d"),
        ("model-blend-order", "string"),
        ("model-blend-orientation", "quaternion3d"),
    ] {
        assert!(
            members
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{members:?}"
        );
    }
    for (value, partial, expected) in [
        ("transfer", "tr|", "transfer"),
        ("activation", "act|", "activation"),
        ("landing", "lan|", "landing"),
        ("landing", "rig/lan|", "rig/landing"),
        ("release-plane", "rel|", "release-plane"),
    ] {
        let source = template.replace(&format!("\"{value}\""), &format!("\"{partial}\""));
        let choices = complete_at(&source);
        assert!(
            choices.iter().any(|item| item["label"] == expected),
            "{choices:?}"
        );
    }
    for (reference, target) in [("\"la|nding\"", "landing"), ("\"rig/la|nding\"", "landing")] {
        assert_eq!(
            request_at(
                "textDocument/definition",
                URI,
                &template.replace("\"landing\"", reference),
                None,
            ),
            location_at(URI, &template.replace("landing :=", "|landing :="), target,),
        );
    }
    let diagnostics = analysis::analyze(URI, template, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = template.replace("Point3D.new(0, 0, 0)", "Vector3D.new(0, 0, 0)");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_random_instances_check_count_and_complete_settings() {
    let source = r#"
        struct Scatter { count: int, position-min: vector3d }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, random-instances: Scatter,
        }
        export component App inherits Window {
            SceneView3D {
                model <- [Actor {
                    id: "cube", mesh: "primitive:box", x: 0, y: 0, z: 0,
                    scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0, color: #fff,
                    random-instances: Scatter { count: 4, position-min: Vector3D.new(0, 0, 0) },
                }];
            }
        }
    "#;
    let items = complete_at(&source.replace(
        "random-instances: Scatter { count: 4, position-min: Vector3D.new(0, 0, 0) }",
        "random-inst|",
    ));
    let completes = items.iter().any(|item| item["label"] == "random-instances");
    assert!(completes, "{items:?}");
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    let bad = source
        .replace("count: int", "count: bool")
        .replace("count: 4", "count: true");
    let invalid = analysis::analyze(URI, &bad, None);
    let rejects = invalid.diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("random-instances")
                && message.contains("`count`")
                && message.contains("int")
        })
    });
    assert!(rejects, "{:?}", invalid.diagnostics);
    let modes = complete_at(
        r#"
        struct Scatter { count: int, color-model: string }
        component App inherits Window {
            property <instancetable3d> table <- Scene3D.random-instance-table(
                Scatter { count: 16, color-model: "h|" });
        }
    "#,
    );
    assert!(modes.iter().any(|item| item["label"] == "hsv"));
    assert!(modes.iter().any(|item| item["label"] == "hsl"));

    let prefix = "component App inherits Window { property <instancetable3d> table: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "random-instance-t|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "random-instance-table")
    );
    let call = prefix.to_owned() + "random-instance-table(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.random-instance-table(settings: record) -> instancetable3d"
    );
    let invalid = analysis::analyze(
        URI,
        r#"
        struct Scatter { count: bool }
        export component App inherits Window {
            out property <instancetable3d> table <- Scene3D.random-instance-table(Scatter { count: true });
        }
    "#,
        None,
    );
    assert!(invalid.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("`count` requires type int"))
    }));
}

#[test]
fn instance_start_index_completes_as_an_integer() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, color: color, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            instance-start-index: int, instance-count-override: int
        }
        component Demo inherits Window {
            property <[Actor]> items: [];
            SceneView3D { model <- root.items; }
            property <Actor> authored-actor: Actor {
                id: "box", mesh: "primitive:box", color: #fff, x: 0, y: 0, z: 0,
                scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
                instance-start-index: 2, instance-count-override: 4
            };
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let candidates = complete_at(&source.replace("instance-start-index: 2", "instance-st|"));
    assert!(
        candidates
            .iter()
            .any(|item| item["label"] == "instance-start-index" && item["detail"] == "int")
    );
    let invalid = source.replace("instance-start-index: int", "instance-start-index: bool");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn scene_instance_data_completes_and_checks_vector_fields() {
    let source = r#"
        struct Channels { x: float, y: float, z: float, w: float }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, instance-data: Channels,
        }
        export component App inherits Window {
            SceneView3D {
                model <- [Actor {
                    id: "panel", mesh: "primitive:box", x: 0, y: 0, z: 0,
                    scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
                    color: #ffffff, instance-data: Channels { x: 1, y: 0, z: 0, w: 0.2 },
                }];
            }
        }
    "#;
    let items = complete_at(&source.replace(
        "instance-data: Channels { x: 1, y: 0, z: 0, w: 0.2 }",
        "instance-da|",
    ));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "instance-data"
                && item["detail"] == r#"record<"Channels">"#),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );

    let invalid = source
        .replace("z: float, w: float }", "z: float, w: bool }")
        .replace("w: 0.2", "w: true");
    let result = analysis::analyze(URI, &invalid, None);
    let rejects_type = result.diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("instance-data")
                && message.contains("`w`")
                && message.contains("float")
        })
    });
    assert!(rejects_type, "{:?}", result.diagnostics);
}

#[test]
fn scene_model_render_fields_complete_and_type_check() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float, instance-root: string,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, depth-bias: float,
            motion-vector-enabled: bool, motion-vector-scale: float, instance-has-transparency: bool,
            instance-depth-sorting: bool,
            instance-shadow-bounds-min: vector3d, instance-shadow-bounds-max: vector3d,
            instancing-lod-min: float, instancing-lod-max: float, instancing-lod-factor: float,
        }
        export component App inherits Window {
            SceneView3D {
                model <- [Actor {
                    id: "panel", mesh: "primitive:box", x: 0, y: 0, z: 0,
                    scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
                    color: #ffffff, depth-bias: -0.5, instance-root: "base",
                    motion-vector-enabled: false, motion-vector-scale: 0.5, instance-has-transparency: true,
                    instance-depth-sorting: false,
                    instance-shadow-bounds-min: Vector3D.new(-1, -1, -1),
                    instance-shadow-bounds-max: Vector3D.new(1, 1, 1),
                    instancing-lod-min: 2, instancing-lod-max: 24, instancing-lod-factor: 0.8,
                }];
            }
        }
    "#;
    let fields = [
        (
            "instance-shadow-bounds-min",
            "Vector3D.new(-1, -1, -1)",
            "vector3d",
            "instance-shadow-bounds-mi|",
            "bool",
            "true",
        ),
        (
            "instance-shadow-bounds-max",
            "Vector3D.new(1, 1, 1)",
            "vector3d",
            "instance-shadow-bounds-ma|",
            "bool",
            "true",
        ),
        (
            "instance-depth-sorting",
            "false",
            "bool",
            "instance-depth-s|",
            "float",
            "1.0",
        ),
        (
            "instance-has-transparency",
            "true",
            "bool",
            "instance-has-t|",
            "float",
            "1.0",
        ),
        ("depth-bias", "-0.5", "float", "depth-b|", "bool", "true"),
        (
            "motion-vector-enabled",
            "false",
            "bool",
            "motion-vector-e|",
            "float",
            "0.3",
        ),
        (
            "motion-vector-scale",
            "0.5",
            "float",
            "motion-vector-s|",
            "bool",
            "true",
        ),
        (
            "instancing-lod-min",
            "2",
            "float",
            "instancing-lod-mi|",
            "bool",
            "false",
        ),
        (
            "instancing-lod-max",
            "24",
            "float",
            "instancing-lod-ma|",
            "bool",
            "true",
        ),
        (
            "instancing-lod-factor",
            "0.8",
            "float",
            "instancing-lod-fa|",
            "bool",
            "true",
        ),
        (
            "instance-root",
            r#""base""#,
            "string",
            "instance-ro|",
            "bool",
            "true",
        ),
    ];
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    for (field, value, ty, prefix, wrong_type, wrong_value) in fields {
        let items = complete_at(&source.replace(&format!("{field}: {value}"), prefix));
        let completes = items
            .iter()
            .any(|item| item["label"] == field && item["detail"] == ty);
        assert!(completes, "{field} {items:?}");

        let invalid = source
            .replace(&format!("{field}: {ty}"), &format!("{field}: {wrong_type}"))
            .replace(
                &format!("{field}: {value}"),
                &format!("{field}: {wrong_value}"),
            );
        let result = analysis::analyze(URI, &invalid, None);
        let rejects_type = result.diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains(field) && message.contains(ty))
        });
        assert!(rejects_type, "{:?}", result.diagnostics);
    }
}

#[test]
fn combine_completes_with_typed_scenes_and_resolves_both_camera_lists() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, camera-kind: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            color: color, lod-switch: bool, lod-camera: string, lod-fade-distance: float,
        }
        component Demo inherits Window {
            property <Actor> defaults: Actor {
                id: "", mesh: "", camera-kind: "", x: 0, y: 0, z: 5,
                scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0, color: #fff,
                lod-switch: false, lod-camera: "", lod-fade-distance: 0,
            };
            property <scenemodel3d> shared: Scene3D.prepare([
                Actor { id: "base-eye", camera-kind: "perspective", ..root.defaults },
            ]);
            property <scenemodel3d> local: Scene3D.prepare([
                Actor { id: "local-eye", camera-kind: "orthographic", ..root.defaults },
                Actor { id: "group", lod-switch: true, lod-camera: "base-eye", ..root.defaults },
            ]);
            property <scenemodel3d> combined: Scene3D.combine(root.shared, root.local);
            SceneView3D { model: root.combined; camera: "local-eye"; }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let candidates = complete_at(&source.replace("Scene3D.combine", "Scene3D.comb|"));
    assert!(candidates.iter().any(|item| item["label"] == "combine"));
    let offset = source.find("combine(").unwrap() + "combine(".len();
    let help = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(offset),
        None,
    );
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.combine(shared: scenemodel3d, local: scenemodel3d) -> scenemodel3d"
    );
    let cameras = complete_at(&source.replace("camera: \"local-eye\"", "camera: \"|\""));
    for camera in ["base-eye", "local-eye"] {
        assert!(
            cameras.iter().any(|item| item["label"] == camera),
            "{cameras:?}"
        );
    }
    let cameras = complete_at(&source.replace("lod-camera: \"base-eye\"", "lod-camera: \"|\""));
    let names: Vec<_> = cameras
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(names, ["base-eye", "local-eye"]);
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("lod-camera: \"base-eye\"", "lod-camera: \"base-|eye\""),
            None
        ),
        location_at(
            URI,
            &source.replace("id: \"base-eye\"", "id: \"|base-eye\""),
            "base-eye"
        )
    );
    let fields = complete_at(&source.replace("lod-camera: \"base-eye\",", "lod-fade-d|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "lod-fade-distance" && item["detail"] == "float")
    );
}

#[test]
fn prepared_scene_uses_a_builtin_type_and_typed_prepare_signature() {
    let items = complete_at("component Demo inherits Window { property <scenem|");
    assert!(
        items.iter().any(|item| item["label"] == "scenemodel3d"),
        "{items:?}"
    );
    let items = complete_at(
        "component Demo inherits Window { property <scenemodel3d> scene: Scene3D.prep|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "prepare"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <scenemodel3d> scene: Scene3D.prepare(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.prepare(objects: [record], world?: physicsworld3d) -> scenemodel3d"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <scenemodel3d> scene;
            property <scenemodel3d> nested <- Scene3D.prepare(root.scene);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message
                    .contains("Scene3D.prepare requires a scene object record list"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn instance_table_windows_complete_and_check_signature() {
    let prefix = "component App inherits Window { property <instancetable3d> table: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "slice-inst|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "slice-instance-table")
    );
    let call = prefix.to_owned() + "slice-instance-table(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.slice-instance-table(table: instancetable3d, start: int, count: int) -> instancetable3d"
    );
    let source = r#"
        export component App inherits Window {
            property <instancetable3d> pool;
            out property <instancetable3d> window <- Scene3D.slice-instance-table(root.pool, 2, -1);
        }
    "#;
    assert!(
        analysis::analyze(URI, source, None)
            .diagnostics
            .values()
            .flatten()
            .next()
            .is_none()
    );
    let invalid = source.replace("root.pool, 2", "root.pool, false");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("int"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn authored_instance_table_signature_and_schema_diagnostics() {
    let prefix = "component App inherits Window { property <instancetable3d> table: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "instance-ta|"));
    assert!(items.iter().any(|item| item["label"] == "instance-table"));
    let call = prefix.to_owned() + "instance-table(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.instance-table(rows: [record]) -> instancetable3d"
    );
    let prefix = "component App inherits Window { property <instance3d> item: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "table-i|"));
    assert!(items.iter().any(|item| item["label"] == "table-instance"));
    let call = prefix.to_owned() + "table-instance(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.table-instance(table: instancetable3d, index: int) -> instance3d"
    );
    let items = complete_at(
        "component App inherits Window { property <instancetable3d> table; property <instance3d> item: Scene3D.table-instance(root.table, 0); property <vector3d> axis: root.item.axis-| }",
    );
    assert!(items.iter().any(|item| item["label"] == "axis-x"));
    let invalid = r#"
        struct Placement { scale: float }
        export component App inherits Window {
            property <[Placement]> rows;
            property <instancetable3d> table <- Scene3D.instance-table(root.rows);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires a vector3d field named `scale`"))
    }));
}

#[test]
fn scene_repeat_rows_signature_and_schema() {
    let prefix = "component App inherits Window { property <scenemodel3d> scene: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "repeat-r|"));
    assert!(items.iter().any(|item| item["label"] == "repeat-rows"));
    let call = prefix.to_owned() + "repeat-rows(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.repeat-rows(fragment: scenemodel3d, rows: [record]) -> scenemodel3d"
    );
    let source = r#"
        struct Placement { position: point3d, active: int }
        export component Demo inherits Window {
            property <scenemodel3d> fragment;
            property <[Placement]> placements;
            property <scenemodel3d> scene <- Scene3D.repeat-rows(root.fragment, root.placements);
        }
    "#;
    let invalid = analysis::analyze(URI, source, None);
    assert!(invalid.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires a bool field named `active`"))
    }));
    let valid = analysis::analyze(URI, &source.replace("active: int", "active: bool"), None);
    assert!(
        valid.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        valid.diagnostics
    );
}
