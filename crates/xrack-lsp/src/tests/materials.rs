use super::*;

#[test]
fn material_slot_selector_completion_uses_the_enclosing_mesh() {
    let directory =
        std::env::temp_dir().join(format!("xrack-material-slots-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("sample.gltf"),
        r##"{
        "asset":{"version":"2.0"},
        "materials":[{"name":"Trim"},{"name":"Body finish"},{"name":"#custom"}],
        "meshes":[{"primitives":[{"material":1},{}]}]
    }"##,
    )
    .unwrap();
    let file = directory.join("app.xr");
    let uri = workspace_file_uri(&file);
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"component App inherits Window { property <Actor> model: Actor {
        mesh: @mesh-url("sample.gltf"),
        material-slots: Palette { paint: Style { slot: ""#;
    let options = completion::complete(
        prefix,
        2,
        prefix.lines().last().unwrap().len(),
        Some(&workspace),
    );
    for expected in ["#0", "#1", "#default", "Body finish", "name:#custom"] {
        assert!(
            options.iter().any(|item| item["label"] == expected),
            "{expected}: {options:?}"
        );
    }
    let asset_cursor =
        analysis::Source::new(prefix).coordinates(prefix.find("sample.gltf").unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        prefix,
        Some(asset_cursor),
        Some(&workspace),
    );
    let details = hover["contents"]["value"].as_str().unwrap();
    assert!(details.contains("#1  Body finish") && details.contains("#default  implicit material"));
    let independent = r#"component App inherits Window { property <Style> chosen: Style { slot: ""#;
    assert!(completion::complete(independent, 0, independent.len(), Some(&workspace)).is_empty());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn authored_texture_maps_complete_wrapping_and_sampler_filtering() {
    let source = r#"struct Map { source: string, wrap-u: string, mip-filter: string, uv-set: int }
        struct Material { base-color-map: Map }
        component App inherits Window {
            property <Material> style: Material { base-color-map: Map { PREFIX } };
        }"#;
    for field in [
        "base-color-map",
        "metalness-map",
        "roughness-map",
        "specular-reflection-map",
        "height-map",
        "iridescence-map",
        "iridescence-thickness-map",
        "sheen-color-map",
        "sheen-roughness-map",
    ] {
        let source = source.replace("base-color-map", field);
        let wrapping = complete_at(&source.replace("PREFIX", r#"wrap-u: "mi|""#));
        assert!(
            wrapping.iter().any(|item| item["label"] == "mirror"),
            "{field}"
        );
        let filtering = complete_at(&source.replace("PREFIX", r#"mip-filter: "no|""#));
        assert!(
            filtering.iter().any(|item| item["label"] == "none"),
            "{field}"
        );
        let uv = complete_at(&source.replace("PREFIX", "uv-set: |"));
        assert!(uv.iter().any(|item| item["label"] == "0"), "{field}");
        assert!(uv.iter().any(|item| item["label"] == "1"), "{field}");
    }
    let live = source.replace("base-color-map", "base-item");
    let uv = complete_at(&live.replace("PREFIX", "uv-set: 1|"));
    assert_eq!(uv[0]["textEdit"]["newText"], "1");
    let expression = "component App inherits Window { property <string> map: @texture-url(";
    let help = completion::signature_help(expression, (0, expression.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "@texture-url(path: string literal, generate-mipmaps (optional)) -> string"
    );
}

#[test]
fn authored_scene_material_uses_typed_fields_and_alpha_options() {
    let source = r#"struct SurfaceStyle { roughness: float, alpha-mode: string }
        struct Actor { material: SurfaceStyle }
        component App inherits Window {
            property <Actor> model: Actor { material: SurfaceStyle { PREFIX } };
        }"#;
    let fields = complete_at(&source.replace("PREFIX", "roug|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "roughness" && item["detail"] == "float")
    );
    let modes = complete_at(&source.replace("PREFIX", r#"alpha-mode: "bl|""#));
    assert!(modes.iter().any(|item| item["label"] == "blend"));
    let modes = complete_at(&source.replace("PREFIX", r#"alpha-mode: "def|""#));
    assert!(modes.iter().any(|item| item["label"] == "default"));
}

#[test]
fn material_diagnostics_complete_on_the_viewport() {
    let fields = complete_at("component App inherits Window { SceneView3D { material-d| } }");
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "material-debug" && item["detail"] == "string")
    );
    let values =
        complete_at(r#"component App inherits Window { SceneView3D { material-debug <- "|"; } }"#);
    for (name, _) in xrack_parser::builtins::SCENE_MATERIAL_DEBUG_MODES {
        assert!(
            values.iter().any(|item| item["label"] == *name),
            "{name}: {values:?}"
        );
    }
    let outside =
        complete_at(r#"component App inherits Window { Rectangle { material-debug <- "|"; } }"#);
    assert!(outside.iter().all(|item| item["label"] != "normals"));
}

#[test]
fn authored_mesh_topology_completes_fields_values_and_types() {
    let source = r##"
struct Vertex { position: point3d }
struct MeshData { vertices: [Vertex], topology: string }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, geometry: MeshData,
}
export component App inherits Window {
    property <MeshData> edge: MeshData { vertices: [], FIELD };
    SceneView3D { model <- [
        Actor { id: "edge", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff, geometry: root.edge },
    ]; }
}
"##;
    let fields = complete_at(&source.replace("FIELD", "topo|"));
    assert!(fields.iter().any(|item| item["label"] == "topology"));
    for prefix in ["topology: \"line-|\"", "topology: \"line-|"] {
        let modes = complete_at(&source.replace("FIELD", prefix));
        for label in ["line-strip", "line-loop"] {
            assert!(modes.iter().any(|item| item["label"] == label), "{modes:?}");
        }
    }
    let valid = source.replace("FIELD", "topology: \"line-loop\"");
    assert!(analysis::analyze(URI, &valid, None).diagnostics.is_empty());
    let invalid = source
        .replace("FIELD", "topology: 4")
        .replace("topology: string", "topology: int");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("3D geometry")
                    && message.contains("topology")
                    && message.contains("string")))
    );
}

#[test]
fn authored_mesh_slot_completion_uses_literal_subset_names() {
    let source = r##"
struct Vertex { position: point3d, u1: float, v1: float }
struct Subset { offset: int, count: int, name: string }
struct MeshData { vertices: [Vertex], subsets: [Subset] }
struct Finish { base-color: color, slot: string }
struct Slots { face: Finish }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color,
    geometry: MeshData, material-slots: Slots,
}
export component App inherits Window {
    SceneView3D { model <- [
        Actor { id: "panel", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            geometry: MeshData { vertices: [], subsets: [
                Subset { offset: 0, count: 6, name: "edge" },
                Subset { offset: 6, count: 6, name: "#trim" },
            ] },
            material-slots: Slots { face: Finish { base-color: #fff, slot: SLOT } },
        },
    ]; }
}
"##;
    let items = complete_at(&source.replace("SLOT", "\"|\""));
    for slot in ["edge", "name:#trim", "surface"] {
        assert!(items.iter().any(|item| item["label"] == slot), "{items:?}");
    }
    let items = complete_at(&source.replace("SLOT", "\"ed|\""));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("edge")]
    );
    let valid = source.replace("SLOT", "\"edge\"");
    assert!(analysis::analyze(URI, &valid, None).diagnostics.is_empty());
    let invalid = valid
        .replace("count: int", "count: float")
        .replace("count: 6", "count: 6.0");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("3D subset") && message.contains("count") && message.contains("int")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_node_coordinate_mapping_has_typed_completion_and_signature_help() {
    for (member, input, kind) in [
        ("map-position", "position", "point3d"),
        ("map-direction", "direction", "vector3d"),
    ] {
        let partial =
            format!("component Demo inherits Window {{ property <{kind}> p: Scene3D.map-|");
        assert!(
            complete_at(&partial)
                .iter()
                .any(|item| item["label"] == member)
        );
        let call = format!(
            "component Demo inherits Window {{ property <{kind}> p: Scene3D.{member}(root.nodes, \"rig\", "
        );
        let help = completion::signature_help(&call, (0, call.len()), None);
        assert_eq!(help["activeParameter"], 2);
        assert_eq!(
            help["signatures"][0]["label"],
            format!(
                "Scene3D.{member}(objects: [record] | scenemodel3d, from: string, to: string, {input}: {kind}, fallback: {kind}) -> {kind}"
            )
        );
    }
}

#[test]
fn scene_path_queries_complete_signatures_and_viewport_path_ids() {
    let items =
        complete_at("component Demo inherits Window { property <point3d> p: Scene3D.path-| }");
    for member in ["path-length", "path-position", "path-tangent"] {
        assert!(
            items.iter().any(|item| item["label"] == member),
            "{member}: {items:?}"
        );
    }

    let call = r#"component Demo inherits Window { property <point3d> p: Scene3D.path-position(root.model, "rail", "#;
    let help = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(help["activeParameter"], 2);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.path-position(model: scenemodel3d, path: string, progress: float, fallback: point3d) -> point3d",
    );

    let source = r#"component Demo inherits Window {
        left := SceneView3D {
            bay := Node3D {
                rail := Path3D {}
                rack := Model3D {}
            }
        }
        right := SceneView3D { bay := Node3D { race := Path3D {} } }
        property <float> distance <- Scene3D.path-length(left.prepared-model(), "bay/ra|il");
    }"#;
    let paths = complete_at(source);
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(paths[0]["textEdit"]["newText"], "bay/rail");
    let target = location_at(
        URI,
        &source.replace('|', "").replace("rail :=", "|rail :="),
        "rail",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        target
    );
}

#[test]
fn scene_material_completes_live_texture_sources_in_the_current_component() {
    let property = complete_at("component App inherits Window { Rectangle { texture-so| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "texture-source")
    );
    let mode = complete_at("component App inherits Window { Rectangle { texture-o| } }");
    assert!(mode.iter().any(|item| item["label"] == "texture-only"));
    let mipmaps = complete_at("component App inherits Window { Rectangle { texture-mi| } }");
    assert!(
        mipmaps
            .iter()
            .any(|item| item["label"] == "texture-mipmaps")
    );
    let items = complete_at(
        r#"
struct Finish { base-item: string, }
component Other inherits Window {
    Rectangle { texture-source: "dashboard-other"; }
}
component App inherits Window {
    Rectangle { texture-source: "dashboard"; }
    Rectangle { texture-source: "dial"; }
    property <Finish> finish: Finish { base-item: "dash|"; };
}
"#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "dashboard");
    let property = complete_at("component App inherits Window { SceneView3D { texture-so| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "texture-source")
    );
    let viewport = complete_at(
        r#"
        struct Finish { base-item: string }
        component App inherits Window {
            SceneView3D { texture-source: "security-feed"; }
            property <Finish> finish: Finish { base-item: "secur|"; };
        }
        "#,
    );
    assert_eq!(viewport.len(), 1, "{viewport:?}");
    assert_eq!(viewport[0]["label"], "security-feed");
    let sampler = r#"
        struct PanelMap { source: string, uv-flip-u: bool }
        struct Finish { base-item: PanelMap }
        component Other inherits Window { Rectangle { texture-source <- "dashboard-other"; } }
        component App inherits Window {
            Rectangle { texture-source <- "dashboard"; }
            property <Finish> finish: Finish {
                base-item: PanelMap { source: "dash|", uv-flip-u: true },
            };
        }
        "#;
    for field in ["base-item", "specular-reflection-item"] {
        let mapped = complete_at(&sampler.replace("base-item", field));
        assert_eq!(mapped.len(), 1, "{mapped:?}");
        assert_eq!(mapped[0]["label"], "dashboard");
    }
    let image_names = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { texture-source <- "security-feed"; }
            Image { texture-input <- "secur|"; }
        }
        "#,
    );
    assert_eq!(image_names.len(), 1, "{image_names:?}");
    assert_eq!(image_names[0]["label"], "security-feed");
}

#[test]
fn native_texture_prefix_completes_for_images_and_scene_materials() {
    for source in [
        r#"component App inherits Window { Image { texture-input: "nat|"; } }"#,
        r#"struct Finish { base-item: string }
           component App inherits Window { property <Finish> finish: Finish { base-item: "nat|" }; }"#,
    ] {
        let items = complete_at(source);
        let item = items
            .iter()
            .find(|item| item["label"] == "native:")
            .expect("native texture completion");
        assert_eq!(item["textEdit"]["newText"], "native:");
        assert_eq!(item["detail"], "Host GPU texture source");
    }
}

#[test]
fn capture_texture_completion_follows_the_viewport_capture_and_attachment() {
    let source = r#"
        struct Capture { name: string, enabled: bool }
        component Other inherits Window { SceneView3D { texture-source: "outside"; } }
        component App inherits Window {
            SceneView3D {
                texture-source: "surface-view";
                scene-captures: [Capture { name: "surface", enabled: true }];
            }
            Image { texture-input: "CURSOR"; }
        }
    "#;
    for (typed, expected) in [
        ("cap|", "capture:"),
        ("capture:sur|", "capture:surface-view/"),
        ("capture:surface-view/su|", "capture:surface-view/surface/"),
        (
            "capture:surface-view/surface/no|",
            "capture:surface-view/surface/normal-roughness",
        ),
    ] {
        let items = complete_at(&source.replace("CURSOR", typed));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    assert!(complete_at(&source.replace("CURSOR", "capture:out|")).is_empty());
    let shared = source
        .replace("component App inherits Window {", "component App inherits Window { property <[Capture]> passes: [Capture { name: \"surface\", enabled: true }];")
        .replace("scene-captures: [Capture { name: \"surface\", enabled: true }];", "scene-captures <- root.passes;")
        .replace("CURSOR", "capture:surface-view/surface/de|");
    assert!(
        complete_at(&shared)
            .iter()
            .any(|item| item["label"] == "capture:surface-view/surface/depth")
    );
}

#[test]
fn published_composite_inputs_complete_only_the_required_attachment() {
    let source = r#"
        struct Pass {
            name: string, color-source: string, depth-source: string,
            stencil-source: string, multisample-count: int,
        }
        component App inherits Window {
            SceneView3D {
                texture-source: "producer";
                scene-captures: [Pass { name: "surface", multisample-count: 4 }];
            }
            SceneView3D { texture-source: "consumer"; BODY }
        }
    "#;
    for (binding, attachment) in [
        ("scene-color-capture: VALUE;", "color"),
        ("scene-depth-capture: VALUE;", "depth"),
        (
            "scene-captures: [Pass { name: \"pass\", color-source: VALUE }];",
            "color",
        ),
        (
            "scene-captures: [Pass { name: \"pass\", depth-source: VALUE }];",
            "depth",
        ),
        (
            "scene-captures: [Pass { name: \"pass\", stencil-source: VALUE, multisample-count: 4 }];",
            "stencil",
        ),
    ] {
        let text = source.replace("BODY", binding);
        let complete = |value: &str| complete_at(&text.replace("VALUE", value));
        let prefix = complete("\"cap|\"");
        assert!(prefix.iter().any(|item| item["label"] == "capture:"));
        let producers = complete("\"capture:|\"");
        assert_eq!(producers.len(), 1, "{producers:?}");
        assert_eq!(producers[0]["label"], "capture:producer/");
        let items = complete("\"capture:producer/surface/|\"");
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(
            items[0]["label"],
            format!("capture:producer/surface/{attachment}")
        );
    }
}

#[test]
fn named_capture_effects_complete_local_passes_and_scene_attachments() {
    let source = r#"
        component App inherits Window {
            SceneView3D { scene-captures: [
                Feed { name: "raw-input" },
                Feed { name: "filtered", effects: [
                    Effect { output: "first-filter" },
                    Effect { FIELD },
                    Effect { output: "future-filter" },
                ] },
            ]; }
        }
    "#;
    let prior = complete_at(&source.replace("FIELD", "input: \"first-|\""));
    assert_eq!(prior.len(), 1, "{prior:?}");
    assert_eq!(prior[0]["label"], "first-filter");
    let capture = complete_at(&source.replace("FIELD", "buffers: [Input { capture: \"raw-|\" }]"));
    assert_eq!(capture.len(), 1, "{capture:?}");
    assert_eq!(capture[0]["label"], "raw-input");
}

#[test]
fn imported_override_completion_filters_node_roles_and_preserves_ambiguity() {
    let root = workspace_fixture("imported-light-selectors");
    std::fs::write(
        root.join("lights.gltf"),
        r#"{
            "asset":{"version":"2.0"},"scene":0,
            "scenes":[{"nodes":[0]}],
            "cameras":[{"type":"perspective","perspective":{"yfov":1,"znear":0.1}}],
            "extensions":{"KHR_lights_punctual":{"lights":[{"type":"point"}]}},
            "nodes":[
                {"name":"Rig","children":[1,2,3,4]},
                {"name":"Lamp","extensions":{"KHR_lights_punctual":{"light":0}}},
                {"name":"Lamp"},
                {"name":"Fill","extensions":{"KHR_lights_punctual":{"light":0}}},
                {"name":"Hero","camera":0}
            ]
        }"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"component App inherits Window {
        property <[Actor]> rows: [Actor {
            mesh: @mesh-url("lights.gltf"),
            imported-light-overrides: [Edit { node: "|" }],
        }];
    }"#;
    let offset = source.find('|').unwrap();
    let text = source.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    for expected in ["#1", "#3", "Fill", "/Rig/Fill"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == expected && item["detail"] == "glTF light node"),
            "{expected}: {items:?}"
        );
    }
    for invalid in ["#0", "#2", "#4", "Lamp", "Rig", "/Rig/Lamp"] {
        assert!(
            !items.iter().any(|item| item["label"] == invalid),
            "{invalid}: {items:?}"
        );
    }
    let source = source.replace("imported-light-overrides", "imported-camera-overrides");
    let offset = source.find('|').unwrap();
    let text = source.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert_eq!(items.len(), 3, "{items:?}");
    for expected in ["#4", "Hero", "/Rig/Hero"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == expected && item["detail"] == "glTF camera node")
        );
    }
    let source = r#"component App inherits Window {
        property <scenemodel3d> rig <- Scene3D.prepare([
            Actor { id: "rig", mesh: @mesh-url("lights.gltf") },
        ]);
        property <scenemodel3d> models <- Scene3D.prepare([
            Actor { id: "group", lod-switch: true, lod-camera: "rig/|" },
        ]);
        SceneView3D { model <- Scene3D.combine(root.rig, root.models); }
    }"#;
    let offset = source.find('|').unwrap();
    let text = source.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    let names: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(names, ["rig/#4", "rig/Hero"]);
}

#[test]
fn imported_optical_material_fields_complete() {
    for (prefix, expected) in [
        ("index-of-", "index-of-refraction"),
        ("transm", "transmission"),
        ("attenuation-", "attenuation-distance"),
        ("clearcoat-", "clearcoat-roughness"),
        ("iridescence-thickness-", "iridescence-thickness-maximum"),
    ] {
        let source = format!(
            "component Demo inherits Window {{ in property <meshmaterial3d> glass; property <float> value <- root.glass.{prefix}"
        );
        let items = completion::complete(&source, 0, source.len(), None);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn reusable_material_calls_show_signatures_and_typed_record_fields() {
    let marked = r#"struct Finish { roughness: float, clearcoat: float }
        component App inherits Window {
            property <meshmaterial3d> source <- Scene3D.material(Finish { roughness: 0.4, clearcoat: 0.2 });
            property <meshmaterial3d> edited <- Scene3D.with-material(root.source, Finish { rou| });
        }"#;
    let complete = complete_at(marked);
    assert!(
        complete.iter().any(|item| item["label"] == "roughness"),
        "{complete:?}"
    );
    let prefix = "component App inherits Window { property <meshmaterial3d> edited <- Scene3D.with-material(";
    let help = completion::signature_help(prefix, (0, prefix.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.with-material(material: meshmaterial3d, overrides: record) -> meshmaterial3d"
    );
    let items = complete_at(
        "component App inherits Window { property <meshmaterial3d> created <- Scene3D.mater| }",
    );
    assert!(items.iter().any(|item| item["label"] == "material"));
}

#[test]
fn imported_material_map_roles_and_uv_metadata_complete() {
    for (marked, required) in [
        (
            r#"Scene3D.material-map(root.finish, "clear|")"#,
            &["clearcoat-map", "clearcoat-normal-map"][..],
        ),
        (
            r#"Scene3D.with-material-map(root.finish, "clear|", root.atlas)"#,
            &["clearcoat-map", "clearcoat-normal-map"],
        ),
        (
            r#"Scene3D.without-material-map(root.finish, "diffuse-transmission|")"#,
            &["diffuse-transmission-map", "diffuse-transmission-color-map"],
        ),
        ("root.atlas.uv-|", &["uv-set", "uv-transform"]),
        ("root.atlas.mag-|", &["mag-filter"]),
    ] {
        let text = format!(
            r#"component App inherits Window {{
            in property <meshmaterial3d> finish;
            in property <texturedata2d> atlas;
            property <texturedata2d> output <- {marked};
        }}"#
        );
        let index = text.find('|').unwrap();
        let clean = text.replace('|', "");
        let (line, column) = analysis::Source::new(&clean).coordinates(index);
        let items = completion::complete(&clean, line, column, None);
        for label in required {
            assert!(
                items.iter().any(|item| item["label"] == *label),
                "{marked}: {items:?}"
            );
        }
    }
}

#[test]
fn imported_material_completion_uses_the_selected_layout_and_snapshot_type() {
    let root = workspace_fixture("gltf-material-inspector");
    std::fs::write(root.join("fixture.gltf"), r##"{
        "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0},{"mesh":1}],
        "materials":[{"name":"Body"},{"name":"Copper shell"},{"name":"Twin"},{"name":"Twin"},{"name":"#paint"},{"name":"Unused"}],
        "meshes":[
            {"primitives":[
                {"material":0,"extensions":{"KHR_materials_variants":{"mappings":[{"material":1,"variants":[0]}]}}},
                {"material":2},{"material":3},{"material":4},{}
            ]},
            {"primitives":[{"material":5}]}
        ],
        "extensions":{"KHR_materials_variants":{"variants":[{"name":"Copper"}]}}
    }"##).unwrap();
    std::fs::write(
        root.join("mesh-only.gltf"),
        r#"{"materials":[{"name":"Standalone"}],"meshes":[{"primitives":[{"material":0}]}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let complete = |expression: &str| {
        let text = format!(
            r#"component App inherits Window {{
            importer := MeshLoader3D {{ source: "fixture.gltf"; }}
            property <meshmaterial3d> material <- {expression};
        }}"#
        );
        let index = text.find('|').unwrap();
        let text = text.replace('|', "");
        let (line, column) = analysis::Source::new(&text).coordinates(index);
        completion::complete(&text, line, column, Some(&workspace))
            .into_iter()
            .filter_map(|item| item["label"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let original = complete(r#"Scene3D.mesh-material(@mesh-url("fixture.gltf"), "|")"#);
    for value in ["#default", "Body", "#0", "#2", "#3", "name:#paint"] {
        assert!(original.iter().any(|label| label == value), "{original:?}");
    }
    for value in ["Copper shell", "Twin", "Unused"] {
        assert!(!original.iter().any(|label| label == value), "{original:?}");
    }
    let mesh_only = complete(r#"Scene3D.mesh-material(@mesh-url("mesh-only.gltf"), "Stand|")"#);
    assert_eq!(mesh_only, ["Standalone"]);
    let variant = complete(r#"Scene3D.mesh-material(importer.asset, "|", "Copper")"#);
    assert!(
        variant.iter().any(|label| label == "Copper shell"),
        "{variant:?}"
    );
    assert!(!variant.iter().any(|label| label == "Body"), "{variant:?}");
    let variant_selectors = complete(r##"Scene3D.mesh-material(importer.asset, "#1", "Cop|")"##);
    assert_eq!(variant_selectors, ["Copper"]);
    let fields = complete("root.material.base-|");
    assert!(
        fields.iter().any(|label| label == "base-color-map"),
        "{fields:?}"
    );
    let function = complete("Scene3D.mesh-mat|");
    assert!(
        function.iter().any(|label| label == "mesh-material"),
        "{function:?}"
    );
}

#[test]
fn mesh_node_completion_uses_selected_scene_paths_and_literal_loader_sources() {
    let root = workspace_fixture("gltf-node-selector");
    let path = root.join("fixture.gltf");
    std::fs::write(
        &path,
        r#"{
        "scene":1,
        "scenes":[{"nodes":[5]}, {"nodes":[0]}],
        "animations":[{"name":"Turn"}, {"name":"Slide"}],
        "nodes":[
            {"name":"Room","children":[1,3]},
            {"name":"Door/Leaf","children":[2]},
            {"name":"Pivot"},
            {"name":"Cabinet","children":[4]},
            {"name":"Pivot"},
            {"name":"Unused"}
        ]
    }"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for asset in [
        r#"@mesh-url("fixture.gltf")"#,
        "importer.asset",
        "root.mesh-key",
    ] {
        let source = format!(
            r#"component App inherits Window {{
            property <meshnode3d> queried <- Scene3D.mesh-node({asset}, "/Room|");
            property <string> mesh-key <- @mesh-url("fixture.gltf");
            importer := MeshLoader3D {{ source <- "fixture.gltf"; }}
        }}"#
        );
        let index = source.find('|').unwrap();
        let mut text = source;
        text.remove(index);
        let point = analysis::Source::new(&text).coordinates(index);
        let items = completion::complete(&text, point.0, point.1, Some(&workspace));
        for label in ["/Room/Door~1Leaf/Pivot", "/Room/Cabinet/Pivot"] {
            assert!(
                items.iter().any(|item| item["label"] == label),
                "{asset}: {items:?}"
            );
        }
        assert!(!items.iter().any(|item| item["label"] == "/Unused"));
    }
    for (call, label) in [
        (
            r#"Scene3D.mesh-animation-node(importer.asset, "Sli|", 0.25, "/Room")"#,
            "Slide",
        ),
        (
            r#"Scene3D.mesh-animation-node(importer.asset, "Slide", Math.min(1.0, 0.25), "/Room|")"#,
            "/Room/Cabinet/Pivot",
        ),
    ] {
        let draft = format!(
            r#"component App inherits Window {{
                importer := MeshLoader3D {{ source: "fixture.gltf"; }}
                property <meshnode3d> sampled <- {call};
            }}"#,
        );
        let cursor = draft.find('|').unwrap();
        let source = draft.replace('|', "");
        let point = analysis::Source::new(&source).coordinates(cursor);
        let items = completion::complete(&source, point.0, point.1, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let call = "component App inherits Window { property <meshnode3d> node <- Scene3D.mesh-animation-node(";
    let help = completion::signature_help(call, (0, call.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.mesh-animation-node(asset: meshasset3d | string, clip: string, time: float, selector: string) -> meshnode3d"
    );
    let mount = r#"component App inherits Window {
        property <[Actor]> rows <- [
            Actor { id: "badge", parent: "carrier", parent-node: "/Room|" },
            Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") },
        ];
    }"#;
    let index = mount.find('|').unwrap();
    let mount = mount.replace('|', "");
    let point = analysis::Source::new(&mount).coordinates(index);
    let items = completion::complete(&mount, point.0, point.1, Some(&workspace));
    for label in ["/Room/Door~1Leaf/Pivot", "/Room/Cabinet/Pivot"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let with_loader = mount
        .replace(
            "property <[Actor]> rows <-",
            "importer := MeshLoader3D { source: \"fixture.gltf\"; } property <[Actor]> rows <-",
        )
        .replace(
            r#"mesh: @mesh-url("fixture.gltf")"#,
            "mesh-asset: importer.asset",
        );
    let cursor = with_loader.find("parent-node: \"/Room").unwrap() + "parent-node: \"/Room".len();
    let point_with_loader = analysis::Source::new(&with_loader).coordinates(cursor);
    let items = completion::complete(
        &with_loader,
        point_with_loader.0,
        point_with_loader.1,
        Some(&workspace),
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot")
    );
    let duplicate = mount.replace(
        r#"Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") },"#,
        r#"Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") }, Actor { id: "carrier" },"#,
    );
    let items = completion::complete(&duplicate, point.0, point.1, Some(&workspace));
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot")
    );
    for (selector, expected) in [
        ("clip: \"Tu|\"", "Turn"),
        ("root-node: \"/Room|\"", "/Room/Cabinet/Pivot"),
        ("mode: \"add|\"", "additive"),
    ] {
        let load = format!(
            r#"component App inherits Window {{
                property <[Actor]> rows: [Actor {{
                    mesh: @mesh-url("fixture.gltf"),
                    animation-layers: [Layer {{ {selector} }}],
                }}];
            }}"#
        );
        let offset = load.find('|').unwrap();
        let load = load.replace('|', "");
        let (line, column) = analysis::Source::new(&load).coordinates(offset);
        let items = completion::complete(&load, line, column, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{selector}: {items:?}"
        );
    }
    let edit = r#"component App inherits Window {
        property <[Actor]> rows: [Actor {
            mesh: @mesh-url("fixture.gltf"),
            animation-node-overrides: [PoseEdit { node: "/Room|" }],
        }];
    }"#;
    let offset = edit.find('|').unwrap();
    let edit = edit.replace('|', "");
    let (line, column) = analysis::Source::new(&edit).coordinates(offset);
    let items = completion::complete(&edit, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let particle = r#"component App inherits Window {
        property <[Actor]> rows <- [
            Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") },
            Actor { id: "cart", mesh: "" },
            Actor { id: "cart", mesh: "" },
        ];
        property <scenemodel3d> prepared <- Scene3D.prepare(root.rows);
        SceneView3D {
            model <- root.prepared;
            particle-emitters <- [Emitter { parent: "carrier", parent-node: "/Room|" }];
        }
    }"#;
    let offset = particle.find('|').unwrap();
    let text = particle.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let parent = particle
        .replace("parent: \"carrier\"", "parent: \"ca|\"")
        .replace("/Room|", "");
    let items = complete_at(&parent);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "carrier");
    let uri = "file:///particles.xr";
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &parent.replace("ca|", "ca|rrier"),
            None
        ),
        location_at(
            uri,
            &parent
                .replace("ca|", "carrier")
                .replacen("id: \"carrier", "id: \"|carrier", 1),
            "carrier"
        )
    );
    let mounted_field = particle.replace(
        r#"particle-emitters <- [Emitter { parent: "carrier", parent-node: "/Room|" }];"#,
        r#"particle-emitters: [Emitter { particle-group: "sparks" }, Emitter { particle-group: "dust" }];
           particle-affectors: [Field { parent: "carrier", parent-node: "/Room|", particle-group: "" }];"#,
    );
    let offset = mounted_field.find('|').unwrap();
    let text = mounted_field.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let group = text.replace(r#"particle-group: """#, r#"particle-group: "sp|""#);
    let items = complete_at(&group);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "sparks");
    let fog = particle
        .replace(
            "SceneView3D {",
            r#"property <[Volume]> air <- [Volume { parent: "carrier", parent-node: "/Room|" }];
            SceneView3D { model <- root.prepared; fog-volumes <- root.air; }
            SceneView3D {"#,
        )
        .replace(
            r#"particle-emitters <- [Emitter { parent: "carrier", parent-node: "/Room|" }];"#,
            "fog-volumes <- root.air;",
        );
    let offset = fog.find('|').unwrap();
    let text = fog.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let fog_parent = fog
        .replace(r#"parent: "carrier""#, r#"parent: "ca|""#)
        .replace("/Room|", "");
    let items = complete_at(&fog_parent);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "carrier");
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &fog_parent.replace("ca|", "ca|rrier"),
            None
        ),
        location_at(
            uri,
            &fog_parent
                .replace("ca|", "carrier")
                .replacen("id: \"carrier", "id: \"|carrier", 1),
            "carrier"
        )
    );
    let probe = fog.replace("fog-volumes", "reflection-probes");
    let offset = probe.find('|').unwrap();
    let text = probe.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot")
    );
    let probe_parent = fog_parent.replace("fog-volumes", "reflection-probes");
    assert_eq!(complete_at(&probe_parent)[0]["label"], "carrier");
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &probe_parent.replace("ca|", "ca|rrier"),
            None
        ),
        location_at(
            uri,
            &probe_parent
                .replace("ca|", "carrier")
                .replacen("id: \"carrier", "id: \"|carrier", 1),
            "carrier"
        )
    );
    for (selector, expected) in [
        ("clip: \"Tu|\"", "Turn"),
        ("node: \"/Room|\"", "/Room/Cabinet/Pivot"),
    ] {
        let emitter = format!(
            r#"component App inherits Window {{
              SceneView3D {{
                particle-emitters: [Emitter {{
                   emission-animation: Source {{ mesh: @mesh-url("fixture.gltf"), {selector} }},
                }}];
              }}
            }}"#
        );
        let offset = emitter.find('|').unwrap();
        let emitter = emitter.replace('|', "");
        let (line, column) = analysis::Source::new(&emitter).coordinates(offset);
        let items = completion::complete(&emitter, line, column, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{selector}: {items:?}"
        );
    }
    let kinds = complete_at(
        "component App inherits Window { property <[int]> ids <- Scene3D.mesh-node-indices(\"\", \"li|\"); }",
    );
    assert!(kinds.iter().any(|item| item["label"] == "light"));
}

#[test]
fn material_blend_modes_complete_in_record_values() {
    let template = r#"struct Finish { blend-mode: string }
        component App inherits Window { property <Finish> finish: Finish { blend-mode: VALUE } }"#;
    for (prefix, expected) in [("sc", "screen"), ("mul", "multiply"), ("so", "source-over")] {
        let text = template.replace("VALUE", &format!("\"{prefix}|\""));
        let items = complete_at(&text);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn material_depth_modes_complete_in_record_values() {
    let template = r#"struct Finish { depth-draw-mode: string }
        component App inherits Window { property <Finish> finish: Finish { depth-draw-mode: VALUE } }"#;
    for (prefix, expected) in [
        ("opaque-o", "opaque-only"),
        ("opaque-p", "opaque-prepass"),
        ("al", "always"),
        ("ne", "never"),
    ] {
        let text = template.replace("VALUE", &format!("\"{prefix}|\""));
        let items = complete_at(&text);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn material_cull_modes_complete_in_record_values() {
    let template = r#"struct Finish { cull-mode: string }
        component App inherits Window { property <Finish> finish: Finish { cull-mode: VALUE } }"#;
    for (prefix, expected) in [("ba", "back"), ("fr", "front"), ("no", "none")] {
        let text = template.replace("VALUE", &format!("\"{prefix}|\""));
        let items = complete_at(&text);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn material_texture_channels_complete_for_color_and_scalar_maps() {
    let template = r#"struct Finish { FIELD: string }
        component App inherits Window { property <Finish> finish: Finish { FIELD: "|"} }"#;
    for (field, rgb) in xrack_parser::builtins::SCENE_MATERIAL_CHANNEL_FIELDS {
        let items = complete_at(&template.replace("FIELD", field));
        for channel in ["r", "g", "b", "a"] {
            assert!(
                items.iter().any(|item| item["label"] == channel),
                "{field}: {items:?}"
            );
        }
        assert_eq!(
            items.iter().any(|item| item["label"] == "rgb"),
            *rgb,
            "{field}: {items:?}"
        );
    }
}

#[test]
fn vertex_color_mask_options_complete_for_full_and_partial_values() {
    let template = r#"struct Finish { FIELD: string }
        component App inherits Window { property <Finish> finish: Finish { FIELD: "VALUE"} }"#;
    for field in xrack_parser::builtins::SCENE_VERTEX_MASK_FIELDS {
        let source = template.replace("FIELD", field);
        let items = complete_at(&source.replace("VALUE", "|"));
        for channel in ["none", "r", "g", "b", "a"] {
            assert!(
                items.iter().any(|item| item["label"] == channel),
                "{field}: {items:?}"
            );
        }
        let partial = source.replace("VALUE\"", "no|");
        let items = complete_at(&partial);
        assert!(
            items.iter().any(|item| item["label"] == "none"),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn fresnel_fields_offer_record_completion_hover_and_types() {
    let fields = r##"
struct Finish {
    fresnel-power: float, fresnel-bias: float,
    clearcoat-fresnel-power: float, clearcoat-fresnel-scale-bias-enabled: bool,
}
struct Actor {
    id: string, mesh: string, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
    color: color, material: Finish,
}
export component FresnelScene inherits Window {
    property <Finish> finish: Finish { FIELD };
    SceneView3D { model: [
        Actor {
            id: "panel", mesh: "primitive:rectangle", x: 0, y: 0, z: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
            color: #fff, material: root.finish,
        }
    ]; }
}
"##;
    let items = complete_at(&fields.replace("FIELD", "clearcoat-fresnel-sc|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "clearcoat-fresnel-scale-bias-enabled"),
        "{items:?}"
    );
    let valid = fields.replace("FIELD",
        "fresnel-power: 5.0, fresnel-bias: 0.15, clearcoat-fresnel-power: 3.0, clearcoat-fresnel-scale-bias-enabled: true");
    let diagnostics = analysis::analyze(URI, &valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let source = analysis::Source::new(&valid);
    let cursor = source.coordinates(valid.rfind("clearcoat-fresnel-power").unwrap());
    let hover = completion::query("textDocument/hover", URI, &valid, Some(cursor), None);
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|value| value.contains("clearcoat-fresnel-power: float")),
        "{hover:?}"
    );
    let invalid = valid
        .replace(
            "clearcoat-fresnel-power: float",
            "clearcoat-fresnel-power: string",
        )
        .replace(
            "clearcoat-fresnel-power: 3.0",
            "clearcoat-fresnel-power: \"wrong\"",
        );
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("clearcoat-fresnel-power") && message.contains("float")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn material_light_probe_fields_are_completed_and_type_checked() {
    let source = r#"
        struct Surface { light-probe: string }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, material: Surface,
        }
        export component App inherits Window {
            property <Surface> finish: Surface { light-probe: "" };
            property <[Actor]> actors;
            SceneView3D { model <- root.actors; }
        }
    "#;
    let items = complete_at(&source.replace("light-probe: \"\"", "light-pr|"));
    assert!(
        items.iter().any(|item| item["label"] == "light-probe"),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(valid.diagnostics.is_empty(), "{:?}", valid.diagnostics);
    let invalid = source
        .replace("light-probe: string", "light-probe: bool")
        .replace("light-probe: \"\"", "light-probe: true");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("light-probe") && message.contains("string"))
    }));
}

#[test]
fn material_workflow_and_glossiness_channel_complete_and_type_check() {
    let items = complete_at(
        r#"struct Finish { material-workflow: string } component App inherits Window {
            property <Finish> finish: Finish { material-workflow: "spec|" }
        }"#,
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "specular-glossiness"),
        "{items:?}"
    );
    let items = complete_at(
        r#"struct Finish { glossiness-channel: string } component App inherits Window {
            property <Finish> finish: Finish { glossiness-channel: "|" }
        }"#,
    );
    assert!(items.iter().any(|item| item["label"] == "a"));
    assert!(!items.iter().any(|item| item["label"] == "rgb"));
    let items = complete_at(
        r#"struct Finish { opacity-channel: string } component App inherits Window {
            property <Finish> finish: Finish { opacity-channel: "|" }
        }"#,
    );
    for channel in ["r", "g", "b", "a"] {
        assert!(
            items.iter().any(|item| item["label"] == channel),
            "{items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "rgb"));
    let fields = complete_at(
        r#"struct Finish { invert-opacity-map-value: bool } component App inherits Window {
            property <Finish> finish: Finish { invert-op| }
        }"#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "invert-opacity-map-value" && item["detail"] == "bool")
    );
    let source = r#"
        struct Finish { glossiness: string }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, material: Finish,
        }
        export component App inherits Window {
            property <[Actor]> actors;
            SceneView3D { model <- root.actors; }
        }
    "#;
    let result = analysis::analyze(URI, source, None);
    let invalid_glossiness = result.diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("glossiness") && message.contains("float"))
    });
    assert!(invalid_glossiness, "{:?}", result.diagnostics);
    let invalid = source.replace("glossiness: string", "opacity: bool");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("opacity") && message.contains("float"))
    }));
    for field in [
        "opacity-map",
        "metalness-map",
        "roughness-map",
        "specular-reflection-map",
        "height-map",
    ] {
        let invalid = source.replace("glossiness: string", &format!("{field}: bool"));
        let result = analysis::analyze(URI, &invalid, None);
        assert!(result.diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains(field))
        }));
    }
    let valid = source.replace("glossiness: string", "invert-opacity-map-value: bool");
    let result = analysis::analyze(URI, &valid, None);
    assert!(
        result.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        result.diagnostics
    );
    let invalid = valid.replace(
        "invert-opacity-map-value: bool",
        "invert-opacity-map-value: float",
    );
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("invert-opacity-map-value") && message.contains("bool")
        })
    }));
    let hints = complete_at(
        r#"struct Finish { height-channel: string } component App inherits Window {
            property <Finish> finish: Finish { height-channel: "|" }
        }"#,
    );
    assert!(hints.iter().any(|item| item["label"] == "r"));
    assert!(!hints.iter().any(|item| item["label"] == "rgb"));
    let invalid = source.replace("glossiness: string", "max-height-map-samples: float");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("max-height-map-samples") && message.contains("int")
        })
    }));
    for (member, expected, wrong) in [
        ("specular-tint", "float", "color"),
        ("emissive-factor", "vector3d", "color"),
        ("iridescence-factor", "float", "bool"),
        ("iridescence-index-of-refraction", "float", "bool"),
        ("iridescence-thickness-minimum", "float", "bool"),
        ("iridescence-thickness-maximum", "float", "bool"),
        ("iridescence-channel", "string", "bool"),
        ("iridescence-thickness-channel", "string", "bool"),
        ("sheen-color", "color", "string"),
        ("sheen-roughness", "float", "bool"),
        ("subsurface", "float", "bool"),
        ("subsurface-radius", "float", "length"),
        ("hair-strength", "float", "bool"),
        ("hair-tangent", "vector3d", "color"),
        ("sheen-roughness-channel", "string", "bool"),
    ] {
        let complete = format!(
            r#"struct Finish {{ {member}: {expected} }} component App inherits Window {{
            property <Finish> finish: Finish {{ {}| }}
        }}"#,
            &member[..member.len() - 2]
        );
        assert!(
            complete_at(&complete)
                .iter()
                .any(|item| item["label"] == member && item["detail"] == expected)
        );
        let invalid = source.replace("glossiness: string", &format!("{member}: {wrong}"));
        let result = analysis::analyze(URI, &invalid, None);
        assert!(result.diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains(member) && message.contains(expected))
        }));
    }
}
