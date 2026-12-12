use super::*;

#[test]
fn mesh_catalog_completes_variant_clip_and_texture_selectors() {
    let dir = workspace_fixture("mesh-catalog-selectors");
    std::fs::write(
        dir.join("catalog.gltf"),
        r#"{"asset":{"version":"2.0"},"animations":[{"name":"Slide"}],
        "textures":[{"name":"coat\"Gloss"},{"name":"Repeated"},{"name":"Repeated"}],
        "extensions":{"KHR_materials_variants":{"variants":[{"name":"Blue"}]}}}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&dir.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"component App inherits Window {
            property <[string]> slots: Scene3D.mesh-material-slots(@mesh-url("catalog.gltf"), "Bl|" );
            }"#,
            "Blue",
        ),
        (
            r#"component App inherits Window {
            importer := MeshLoader3D { source: "catalog.gltf"; }
            property <float> duration: Scene3D.mesh-animation-duration(importer.asset, "Sli|");
            }"#,
            "Slide",
        ),
        (
            r#"component App inherits Window {
            importer := MeshLoader3D { source: "catalog.gltf"; }
            property <texturedata2d> map: Scene3D.mesh-texture(importer.asset, "co|");
            }"#,
            "coat\"Gloss",
        ),
        (
            r##"component App inherits Window {
            property <texturedata2d> map: Scene3D.mesh-texture(@mesh-url("catalog.gltf"), "#2|");
            }"##,
            "#2",
        ),
    ] {
        let cursor = source.find('|').unwrap();
        let source = source.replace('|', "");
        let (line, column) = analysis::Source::new(&source).coordinates(cursor);
        let options = completion::complete(&source, line, column, Some(&workspace));
        assert!(
            options.iter().any(|item| item["label"] == label),
            "{options:?}"
        );
    }
    let options =
        complete_at("component App { property <[string]> items: Scene3D.mesh-animation-c|");
    assert!(
        options
            .iter()
            .any(|item| item["label"] == "mesh-animation-clips")
    );
}

#[test]
fn gltf_material_variant_selectors_complete_and_hover_inside_scene_rows() {
    let directory = workspace_fixture("material-variant-selectors");
    std::fs::write(
        directory.join("sample.gltf"),
        r##"{"asset":{"version":"2.0"},"extensions":{"KHR_materials_variants":{"variants":[
            {"name":"Copper"},{"name":"Cool Silver"},{"name":"Repeat"},{"name":"Repeat"},{"name":"#1"}
        ]}}}"##,
    )
    .unwrap();
    let file = directory.join("app.xr");
    let uri = workspace_file_uri(&file);
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"component App inherits Window { property <Actor> model: Actor {
        mesh: @mesh-url("sample.gltf", auto-lod),
        material-variant: ""#;
    let complete = |source: &str, cursor: usize| {
        let (line, column) = analysis::Source::new(source).coordinates(cursor);
        completion::complete(source, line, column, Some(&workspace))
    };
    let candidates = complete(prefix, prefix.len());
    let labels = candidates
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        ["#0", "Copper", "#1", "Cool Silver", "#2", "#3", "#4"]
    );
    let complete_source = format!("{prefix}Co\" }}; }}");
    let candidates = complete(&complete_source, prefix.len() + 2);
    assert_eq!(candidates.len(), 2);
    assert!(
        candidates
            .iter()
            .any(|item| item["textEdit"]["newText"] == "Cool Silver")
    );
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
    assert!(details.contains("glTF material variants (material-variant)"));
    assert!(details.contains("#0  Copper"));
}

#[test]
fn mesh_asset_hover_reports_point_line_and_triangle_modes() {
    let directory = workspace_fixture("gltf-primitive-topology-hover");
    std::fs::write(
        directory.join("modes.gltf"),
        r#"{"asset":{"version":"2.0"},"extensionsRequired":["KHR_mesh_quantization","EXT_meshopt_compression"],
            "extensionsUsed":["KHR_meshopt_compression","KHR_draco_mesh_compression","EXT_texture_webp","KHR_texture_basisu"],"meshes":[{"primitives":[
            {"mode":0},{"mode":1},
            {"mode":2,"attributes":{"NORMAL":8}},
            {"mode":3,"attributes":{"NORMAL":8,"TANGENT":9}},
            {},{"mode":4},{"mode":5},{"mode":6}
        ]}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&directory.join("main.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source =
        r#"component App inherits Window { property <string> mesh <- @mesh-url("modes.gltf"); }"#;
    let cursor = analysis::Source::new(source).coordinates(source.find("modes.gltf").unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        source,
        Some(cursor),
        Some(&workspace),
    );
    let details = hover["contents"]["value"].as_str().unwrap();
    assert!(details.contains("glTF quantized mesh attributes (KHR_mesh_quantization)"));
    assert!(details.contains("glTF meshopt-compressed buffer views (EXT_meshopt_compression)"));
    assert!(details.contains("glTF meshopt-compressed buffer views (KHR_meshopt_compression)"));
    assert!(details.contains("glTF Draco-compressed primitives (KHR_draco_mesh_compression)"));
    assert!(details.contains("glTF WebP material textures (EXT_texture_webp)"));
    assert!(details.contains("glTF Basis Universal material textures (KHR_texture_basisu)"));
    assert!(details.contains("glTF primitive topology"));
    for label in [
        "POINTS",
        "LINES",
        "LINE_LOOP",
        "LINE_STRIP",
        "TRIANGLE_STRIP",
        "TRIANGLE_FAN",
    ] {
        assert!(details.contains(&format!("{label}  1")));
    }
    assert!(details.contains("Viewport picking uses point size and line width."));
    assert!(details.contains("TRIANGLES  2"));
    assert!(details.contains("Base color + emission (no NORMAL)  2"));
    assert!(details.contains("Vertex lighting (NORMAL only)  1"));
    assert!(details.contains("Authored tangent frame (NORMAL + TANGENT)  1"));
}

#[test]
fn mesh_asset_hover_reports_gpu_instance_groups_and_accessors() {
    let directory = workspace_fixture("gltf-instanced-asset-hover");
    std::fs::write(
        directory.join("forest.gltf"),
        r#"{"asset":{"version":"2.0"},"nodes":[{},{
        "name":"Forest","extensions":{"EXT_mesh_gpu_instancing":{"attributes":{"TRANSLATION":0,"ROTATION":1,"_COLOR_0":2,"_INSTANCE_DATA":3}}}
        }],"accessors":[{"count":128},{"count":128},{"count":128},{"count":128}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&directory.join("main.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"component App inherits Window { property <string> forest <- @mesh-url("forest.gltf"); }"#;
    let cursor = analysis::Source::new(source).coordinates(source.find("forest.gltf").unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        source,
        Some(cursor),
        Some(&workspace),
    );
    let details = hover["contents"]["value"].as_str().unwrap();
    assert!(details.contains("EXT_mesh_gpu_instancing"));
    assert!(details.contains("Node #1  Forest  128 instances"));
    assert!(details.contains("_COLOR_0 → instance tint"));
    assert!(details.contains("_INSTANCE_DATA → WGSL input.instance_data"));
}

#[test]
fn authored_instance_prototypes_complete_from_the_same_table() {
    let source = r#"struct Actor { id: string, mesh: string, instance-of: string, instance-template: bool }
        component App inherits Window {
            property <[Actor]> other: [Actor { id: "sh-outside", mesh: "primitive:box" }];
            property <[Actor]> world <- [
                Actor { id: "sh-duplicate", mesh: "primitive:box" },
                Actor { id: "shape", mesh: "primitive:box", instance-template: true },
                Actor { id: "sh-duplicate", mesh: "primitive:sphere" },
                Actor { id: "sh-empty", mesh: "" },
                Actor { id: "sh-copy", mesh: "primitive:sphere", instance-of: "shape" },
                Actor { id: "sh-self", mesh: "primitive:box", instance-of: "sh|" },
                Actor { id: "sh-asset", mesh: @mesh-url("house.glb") }
            ];
        }"#;
    let items = complete_at(source);
    let candidates = items
        .iter()
        .map(|item| item["label"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(candidates, ["sh-asset", "shape"]);
    assert_eq!(items[1]["textEdit"]["newText"], "shape");
    let partial = r#"component App inherits Window {
        property <[Actor]> rows: [Actor { id: "prototype", mesh: "primitive:box" }, Actor { instance-of: "pr|"#;
    assert!(
        complete_at(partial)
            .iter()
            .any(|item| item["label"] == "prototype")
    );
}

#[test]
fn instance_root_completes_unique_coordinate_nodes_in_its_table() {
    let source = r#"struct Actor {
        id: string, parent: string, mesh: string,
        instance-root: string, instance-of: string, lod-of: string,
    }
    component App inherits Window {
        property <[Actor]> outside: [Actor { id: "stage-outside", mesh: "" }];
        property <[Actor]> world: [
            Actor { id: "stage-reference", mesh: "" },
            Actor { id: "stage-duplicate", mesh: "" },
            Actor { id: "stage-duplicate", mesh: "" },
            Actor { id: "stage-alternative", lod-of: "stage-reference", mesh: "primitive:box" },
            Actor { id: "stage-prototype", mesh: "primitive:sphere" },
            Actor { id: "stage-self", instance-of: "stage-prototype", instance-root: "stage-|" },
        ];
    }"#;
    let items = complete_at(source);
    let labels = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(labels, ["stage-prototype", "stage-reference"]);
    assert_eq!(items[1]["detail"], "Scene instance coordinate root");
    assert_eq!(items[1]["textEdit"]["newText"], "stage-reference");
}
