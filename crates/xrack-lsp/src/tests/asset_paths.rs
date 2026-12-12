use super::*;

#[test]
fn texture_url_completes_the_cubemap_mip_option() {
    let text = r#"component App inherits Window { SceneView3D {
        skybox-texture: @texture-url("sky_%p.png", generate-mip|);
    } }"#;
    let items = complete_at(text);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "generate-mipmaps");
}

#[test]
fn mesh_url_completes_automatic_lod_option() {
    let items = complete_at(
        r#"component App inherits Window { property <string> key: @mesh-url("model.glb", au|); }"#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "auto-lod");
}

#[test]
fn mesh_url_completes_the_chart_option_after_lod() {
    let complete = |tail: &str| {
        complete_at(&format!(
            r#"component App inherits Window {{ property <string> key <- @mesh-url("model.glb", {tail}); }}"#
        ))
    };
    let options = complete("|");
    assert!(options.iter().any(|item| item["label"] == "lightmap-uv"));
    let after_lod = complete("auto-lod, lig|");
    assert_eq!(after_lod.len(), 1);
    assert_eq!(after_lod[0]["textEdit"]["newText"], "lightmap-uv");
    let after_chart = complete("lightmap-uv, |");
    assert_eq!(after_chart.len(), 1);
    assert_eq!(after_chart[0]["textEdit"]["newText"], "auto-lod");
}

#[test]
fn cubemap_face_paths_complete_and_link_independently() {
    let root = workspace_fixture("cubemap-faces");
    let directory = root.join("faces");
    std::fs::create_dir_all(&directory).unwrap();
    let names = xrack_parser::texture_source::CUBE_FACE_NAMES.map(|face| format!("sky_{face}.png"));
    for name in &names {
        std::fs::write(directory.join(name), []).unwrap();
    }
    let entry = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = entry.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let template = r#"component App inherits Window { SceneView3D { skybox-texture: @texture-url("SOURCE"); } }"#;
    let pattern = template.replace("SOURCE", "faces/sky_%p");
    let cursor = pattern.find("%p").unwrap() + 2;
    let items = completion::complete(&pattern, 0, cursor, Some(&workspace));
    assert!(
        items.iter().any(|item| item["label"] == "sky_%p.png"),
        "{items:?}"
    );

    let parts = names.each_ref().map(|name| format!("faces/{name}"));
    let list = template.replace("SOURCE", &parts.join(";"));
    let links = completion::document_links(&list, &workspace);
    assert_eq!(links.as_array().unwrap().len(), 6);
    for (link, name) in links.as_array().unwrap().iter().zip(&names) {
        assert_eq!(
            link["target"],
            workspace.uri(&directory.join(name)).unwrap()
        );
    }
    let cursor = list.find("sky_negx").unwrap() + "sky_neg".len();
    let end = list[cursor..].find(';').unwrap() + cursor;
    let items = completion::complete(&list, 0, cursor, Some(&workspace));
    let face = items
        .iter()
        .find(|item| item["label"] == "sky_negx.png")
        .unwrap();
    assert_eq!(face["textEdit"]["range"]["end"]["character"], end);
    let links =
        completion::document_links(&template.replace("SOURCE", "faces/sky_%p.png"), &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&directory.join(&names[0])).unwrap()
    );
    std::fs::remove_file(directory.join(&names[5])).unwrap();
    let items = completion::complete(
        &pattern,
        0,
        cursor.min(pattern.find("%p").unwrap() + 2),
        Some(&workspace),
    );
    assert!(!items.iter().any(|item| item["label"] == "sky_%p.png"));
}

#[test]
fn scene_asset_urls_complete_and_link_local_resources() {
    let root = workspace_fixture("mesh-paths");
    let models = root.join("models");
    std::fs::create_dir_all(&models).unwrap();
    for file in [
        "room.glb",
        "roof.gltf",
        "room.bin",
        "room.obj",
        "room.hdr",
        "cube.ktx",
        "cube.ktx2",
        "room.wgsl",
        "room.png",
        "room.svg",
        "tile.webp",
    ] {
        std::fs::write(models.join(file), []).unwrap();
    }
    let uris = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = uris.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let shader =
        r#"component App inherits Window { SceneView3D { scene-effect: @shader-url("models/ro"#;
    let shaders = completion::complete(shader, 0, shader.len(), Some(&workspace));
    assert_eq!(shaders.len(), 1);
    assert_eq!(shaders[0]["textEdit"]["newText"], "room.wgsl");
    let complete_shader = shader.to_owned() + r#"om.wgsl"); } }"#;
    let links = completion::document_links(&complete_shader, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.wgsl")).unwrap()
    );
    let source = r#"component App inherits Window { property <string> mesh: @mesh-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [
            Some("roof.gltf"),
            Some("room.glb"),
            Some("room.obj"),
            Some("room.png")
        ]
    );
    assert_eq!(items[1]["textEdit"]["newText"], "room.glb");
    let emitter = r#"struct Emitter { emitter-mesh: string } component App inherits Window { property <Emitter> emitter: Emitter { emitter-mesh: @mesh-url("models/ro"#;
    let items = completion::complete(emitter, 0, emitter.len(), Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "room.glb"));
    let model = emitter.replace("emitter-mesh", "particle-model");
    let items = completion::complete(&model, 0, model.len(), Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "room.glb"));
    let texture =
        r#"component App inherits Window { property <string> map: @texture-url("models/ro"#;
    let textures = completion::complete(texture, 0, texture.len(), Some(&workspace));
    assert_eq!(textures.len(), 1);
    assert_eq!(textures[0]["textEdit"]["newText"], "room.png");
    let complete_texture = texture.to_owned() + r#"om.png"); }"#;
    let links = completion::document_links(&complete_texture, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.png")).unwrap()
    );
    let webp = texture.replace("models/ro", "models/ti");
    let candidates = completion::complete(&webp, 0, webp.len(), Some(&workspace));
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0]["textEdit"]["newText"], "tile.webp");
    let complete_webp = webp + r#"le.webp"); }"#;
    assert_eq!(
        completion::document_links(&complete_webp, &workspace)[0]["target"],
        workspace.uri(&models.join("tile.webp")).unwrap()
    );
    for field in [
        "specular-map",
        "specular-color-map",
        "thickness-map",
        "anisotropy-map",
    ] {
        let source = format!(
            r#"struct Finish {{ {field}: string }} component App inherits Window {{
                property <Finish> finish: Finish {{ {field}: @texture-url("models/ro"#
        );
        let cursor = source.lines().last().unwrap().len();
        let items = completion::complete(&source, 1, cursor, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == "room.png"),
            "{field}: {items:?}"
        );
    }
    let source =
        r#"component App inherits Window { SceneView3D { environment: @environment-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.hdr");
    let complete = source.to_owned() + r#"om.hdr"); } }"#;
    let links = completion::document_links(&complete, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.hdr")).unwrap()
    );
    let material = r#"struct Finish { light-probe: string } component App inherits Window {
        property <Finish> finish: Finish { light-probe: @environment-url("models/ro"#;
    let cursor = material.lines().last().unwrap().len();
    let items = completion::complete(material, 1, cursor, Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.hdr");
    let files = r#"component App inherits Window { SceneView3D { skybox-source: @environment-url("models/cu"#;
    let cubes = completion::complete(files, 0, files.len(), Some(&workspace));
    assert_eq!(cubes.len(), 2);
    for name in ["cube.ktx", "cube.ktx2"] {
        assert!(cubes.iter().any(|item| item["label"] == name));
        let completed = files.to_owned() + &name[2..] + r#""); } }"#;
        let links = completion::document_links(&completed, &workspace);
        assert_eq!(
            links[0]["target"],
            workspace.uri(&models.join(name)).unwrap()
        );
    }
    let skybox_texture =
        r#"component App inherits Window { SceneView3D { skybox-texture: @texture-url("models/"#;
    let items = completion::complete(skybox_texture, 0, skybox_texture.len(), Some(&workspace));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("cube.ktx"), Some("cube.ktx2")]
    );
    let linked_sky = skybox_texture.to_owned() + r#"cube.ktx2"); } }"#;
    assert_eq!(
        completion::document_links(&linked_sky, &workspace)[0]["target"],
        workspace.uri(&models.join("cube.ktx2")).unwrap()
    );
    let shader_texture = r#"struct Input { texture: string } component App inherits Window { property <Input> input: Input { texture: @texture-url("models/cu"#;
    let items = completion::complete(shader_texture, 0, shader_texture.len(), Some(&workspace));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("cube.ktx"), Some("cube.ktx2")]
    );
    let probe_texture = r#"struct Probe { position: point3d, box-size: vector3d, texture: string } component App inherits Window { SceneView3D { reflection-probes: [Probe { texture: @texture-url("models/"#;
    let probes = completion::complete(probe_texture, 0, probe_texture.len(), Some(&workspace));
    assert_eq!(
        probes
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("cube.ktx"), Some("cube.ktx2")]
    );
    let linked_probe = probe_texture.to_owned() + r#"cube.ktx2") }]; } }"#;
    assert_eq!(
        completion::document_links(&linked_probe, &workspace)[0]["target"],
        workspace.uri(&models.join("cube.ktx2")).unwrap()
    );
    let linked_texture = shader_texture.to_owned() + r#"be.ktx2"); } }"#;
    assert_eq!(
        completion::document_links(&linked_texture, &workspace)[0]["target"],
        workspace.uri(&models.join("cube.ktx2")).unwrap()
    );
    let source =
        r#"component App inherits Window { SceneView3D { scene-lut: @image-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.png");
    let complete = source.to_owned() + r#"om.png"); } }"#;
    let links = completion::document_links(&complete, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.png")).unwrap()
    );
    let members = complete_at("component App inherits Window { SceneView3D { scene-lut| } }");
    for expected in ["scene-lut", "scene-lut-size", "scene-lut-strength"] {
        assert!(
            members.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }

    let source = r#"struct Emitter { sprite: image } component App inherits Window { property <Emitter> effect: Emitter { sprite: @image-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.png");
    let complete = source.to_owned() + r#"om.png") }; }"#;
    let links = completion::document_links(&complete, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.png")).unwrap()
    );
    let source = source.replace("sprite", "color-table");
    let items = completion::complete(&source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.png");
}

#[test]
fn png_mesh_resource_links_and_displays_heightfield_dimensions() {
    let root = workspace_fixture("heightfield-hover");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    header.extend(64u32.to_be_bytes());
    header.extend(32u32.to_be_bytes());
    header.extend([16, 0, 0, 0, 0]);
    let png = root.join("ridge.png");
    std::fs::write(&png, header).unwrap();
    let source = r#"component App inherits Window { title <- @mesh-url("ridge.png"); }"#;
    let offset = source.find("ridge").unwrap();
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        source,
        Some(analysis::Source::new(source).coordinates(offset)),
        Some(&workspace),
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("64 × 32 samples · 16-bit grayscale")
    );
    let links = completion::document_links(source, &workspace);
    assert_eq!(links[0]["target"], workspace.uri(&png).unwrap());
}

#[test]
fn host_mesh_asset_type_completes_and_is_checked_as_a_scene_field() {
    let completed = complete_at("component App inherits Window { in property <mesha|> asset; }");
    assert!(completed.iter().any(|item| item["label"] == "meshasset3d"));
    let source = r#"struct Actor {
        id: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, mesh-asset: meshasset3d,
    }
    export component App inherits Window {
        in property <meshasset3d> asset;
        SceneView3D {
            model <- [Actor {
                id: "asset", x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                yaw: 0, pitch: 0, roll: 0, color: #fff, mesh-asset: root.asset,
            }];
        }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source
        .replace("mesh-asset: meshasset3d", "mesh-asset: string")
        .replace("root.asset", r#""""#);
    let errors = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        errors.values().flatten().any(|error| {
            let message = error["message"].as_str().unwrap_or_default();
            message.contains("mesh-asset") && message.contains("meshasset3d")
        }),
        "{errors:?}"
    );
}

#[test]
fn ktx_asset_hover_distinguishes_2d_images_from_cubemaps() {
    let root = workspace_fixture("ktx-asset-hover");
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (name, resource, version, faces, expected) in [
        (
            "card.ktx",
            "@texture-url",
            1,
            1,
            "KTX 2D texture · 16 × 16 · 3 authored mip levels · GPU blocks",
        ),
        (
            "room.ktx2",
            "@environment-url",
            2,
            6,
            "KTX2 cubemap · 16 × 16 · 3 authored mip levels · Zstandard",
        ),
    ] {
        let mut bytes = [0; 64];
        let (signature, offsets) = if version == 1 {
            bytes[12..16].copy_from_slice(&[4, 3, 2, 1]);
            (b"\xABKTX 11\xBB\r\n\x1A\n", [36, 40, 52, 56])
        } else {
            bytes[12..16].copy_from_slice(&37u32.to_le_bytes());
            bytes[44..48].copy_from_slice(&2u32.to_le_bytes());
            (b"\xABKTX 20\xBB\r\n\x1A\n", [20, 24, 36, 40])
        };
        bytes[..12].copy_from_slice(signature);
        for (offset, value) in offsets.into_iter().zip([16u32, 16, faces, 3]) {
            let word = if version == 1 {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            };
            bytes[offset..offset + 4].copy_from_slice(&word);
        }
        std::fs::write(root.join(name), bytes).unwrap();
        let syntax = format!(
            "component App inherits Window {{ property <string> source: {resource}(\"{name}\"); }}"
        );
        let position = analysis::Source::new(&syntax).coordinates(syntax.find(name).unwrap());
        let hover = completion::query(
            "textDocument/hover",
            &uri,
            &syntax,
            Some(position),
            Some(&workspace),
        );
        assert_eq!(hover["contents"]["value"], expected);
    }
}

#[test]
fn obj_asset_links_hover_and_material_slot_completion() {
    let root = workspace_fixture("obj-hover");
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let obj = root.join("panel.obj");
    std::fs::write(&obj, "\u{feff}v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nusemtl Trim\nf 1 2 3 # comment\nusemtl Unused\n").unwrap();
    let complete =
        r#"component App inherits Window { property <string> mesh <- @mesh-url("panel.obj"); }"#;
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        complete,
        Some(analysis::Source::new(complete).coordinates(complete.find("panel.obj").unwrap())),
        Some(&workspace),
    );
    let description = hover["contents"]["value"].as_str().unwrap();
    assert!(description.contains("3 vertices · 2 faces"));
    assert!(description.contains("#0  Trim"));
    assert!(description.contains("#default  implicit material"));
    assert!(!description.contains("Unused"));
    assert_eq!(
        completion::document_links(complete, &workspace)[0]["target"],
        workspace.uri(&obj).unwrap()
    );

    let partial = r#"component App inherits Window { property <Actor> model: Actor {
        mesh: @mesh-url("panel.obj"), material-slots: Palette { paint: Style { slot: ""#;
    let options = completion::complete(
        partial,
        1,
        partial.lines().last().unwrap().len(),
        Some(&workspace),
    );
    for label in ["#0", "#default", "Trim"] {
        assert!(
            options.iter().any(|item| item["label"] == label),
            "{label}: {options:?}"
        );
    }
    assert!(!options.iter().any(|item| item["label"] == "Unused"));
}

#[test]
fn names_glb_animation_clips_in_record_bindings() {
    let root = workspace_fixture("mesh-clip-values");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let mut json =
        br#"{"animations":[{"name":"Slide"},{"name":"Step"},{},{"name":"Step"},{"name":"Morph","channels":[{"target":{"path":"weights"}}]}]}"#.to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2u32.to_le_bytes());
    bytes.extend((20u32 + json.len() as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(json);
    std::fs::write(root.join("rig.glb"), bytes).unwrap();
    let source = r#"component App inherits Window { property <Actor> mesh <- Actor {
        animation: "S|", mesh: @mesh-url("rig.glb")
    }; }"#;
    let marker = source.find('|').unwrap();
    let source = source.replace('|', "");
    let (line, column) = analysis::Source::new(&source).coordinates(marker);
    let items = completion::complete(&source, line, column, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "Slide");
    let mut source = source;
    source.replace_range(marker - 1..marker, "M");
    let items = completion::complete(&source, line, column, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "Morph");
    source.replace_range(marker - 1..marker, "#");
    let (line, column) = analysis::Source::new(&source).coordinates(marker);
    let items = completion::complete(&source, line, column, Some(&workspace));
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["#1", "#2", "#3"]
    );
    let incomplete = r#"component App inherits Window { property <Actor> mesh: Actor {
        mesh: @mesh-url("rig.glb"), animation-to: "Sl"#;
    let (line, column) = analysis::Source::new(incomplete).coordinates(incomplete.len());
    let items = completion::complete(incomplete, line, column, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "Slide");
}

#[test]
fn camera_selector_completion_uses_the_rig_in_the_current_component() {
    let root = workspace_fixture("mesh-camera-values");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (file, name) in [("first.gltf", "Hero"), ("second.gltf", "Other")] {
        std::fs::write(
            root.join(file),
            serde_json::json!({
                "nodes": [{"camera":0, "name":name}], "cameras": [{"type":"perspective"}]
            })
            .to_string(),
        )
        .unwrap();
    }
    let marked = r#"
        component Other inherits Window {
            property <[Actor]> scene <- [Actor { id: "rig", mesh: @mesh-url("second.gltf") }];
        }
        component App inherits Window {
            property <[Actor]> scene <- [Actor { id: "rig", mesh: @mesh-url("first.gltf") }];
            SceneView3D { model <- root.scene; camera <- "rig/|"; }
        }
    "#;
    let text = marked.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(marked.find('|').unwrap());
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["rig/#0", "rig/Hero"]
    );
    assert_eq!(items[1]["textEdit"]["newText"], "rig/Hero");
}

#[test]
fn glb_hover_lists_texture_samplers_and_material_metadata_without_binary_data() {
    let root = workspace_fixture("mesh-morph-hover");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();

    let mut json = br#"{"extensionsUsed":["KHR_texture_transform"],"nodes":[{"camera":0,"name":"Hero"},{"camera":1},{"camera":1}],"cameras":[{"type":"perspective"},{"type":"orthographic","name":"Duplicate"}],"extensions":{"KHR_lights_punctual":{"lights":[{"type":"point","name":"Fill"},{"type":"spot"}]}},"materials":[
        {"extensions":{"KHR_materials_clearcoat":{},"KHR_materials_unknown":{}}},
        {"extensions":{"KHR_materials_clearcoat":{},"KHR_materials_emissive_strength":{},"KHR_materials_ior":{},"KHR_materials_specular":{},"KHR_materials_transmission":{},"KHR_materials_volume":{},"KHR_materials_dispersion":{},"KHR_materials_iridescence":{},"KHR_materials_sheen":{}}}
    ],"meshes":[
        {"primitives":[{"targets":[{},{}]}],"extras":{"targetNames":["extend","retract"]}},
        {"primitives":[{"targets":[{},{}]}],"extras":{"targetNames":["blink","blink"]}},
        {"primitives":[{"targets":[{}]}],"extras":[123]}
    ],"textures":[{"sampler":0},{"sampler":1},{}],
    "samplers":[{"minFilter":9985},{"minFilter":9728}]}"#
        .to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let size: u32 = 24 * 1024 * 1024;
    let mesh = root.join("face.glb");
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2u32.to_le_bytes());
    bytes.extend(size.to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(json);
    std::fs::write(&mesh, bytes).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(mesh)
        .unwrap()
        .set_len(size.into())
        .unwrap();

    let marked = r#"component App inherits Window { title <- @mesh-url("fac|e.glb"); }"#;
    let text = marked.replace('|', "");
    let cursor = analysis::Source::new(&text).coordinates(marked.find('|').unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        &text,
        Some(cursor),
        Some(&workspace),
    );
    assert_eq!(hover["contents"]["kind"], "plaintext");
    assert_eq!(
        hover["contents"]["value"],
        "glTF morph targets for morph-weights\n\nMesh #0\ntarget-0  extend\ntarget-1  retract\n\nMesh #1\ntarget-0\ntarget-1\n\nMesh #2\ntarget-0\n\nglTF material extensions\nKHR_materials_clearcoat\nKHR_materials_emissive_strength\nKHR_materials_ior\nKHR_materials_specular\nKHR_materials_transmission\nKHR_materials_volume\nKHR_materials_dispersion\nKHR_materials_iridescence\nKHR_materials_sheen\n\nglTF texture coordinates\nKHR_texture_transform (offset, rotation, scale, UV set)\n\nglTF camera nodes (use row-id/selector)\n#0  perspective  Hero\n#1  orthographic\n#2  orthographic\n\nglTF punctual lights\nLight #0  point  Fill\nLight #1  spot\n\nglTF texture minification\nTexture #0  LINEAR_MIPMAP_NEAREST\nTexture #1  NEAREST\nTexture #2  LINEAR_MIPMAP_LINEAR (XRack default)"
    );
}

#[test]
fn texture_map_completes_sampling_and_transform_fields() {
    let template = r#"struct Map {
            source: string, max-anisotropy: int, uv-pivot-u: float, uv-pivot-v: float,
            uv-flip-u: bool, uv-flip-v: bool,
        }
        struct Material { base-color-map: Map }
        component App inherits Window {
            property <Material> structure: Material {
                base-color-map: Map { source: "", PREFIX| },
            };
        }"#;
    for (prefix, expected) in [
        ("max-an", &[("max-anisotropy", "int")][..]),
        ("uv-pi", &[("uv-pivot-u", "float"), ("uv-pivot-v", "float")]),
        ("uv-fl", &[("uv-flip-u", "bool"), ("uv-flip-v", "bool")]),
    ] {
        let items = complete_at(&template.replace("PREFIX", prefix));
        for (name, ty) in expected {
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == *name && item["detail"] == *ty),
                "{items:?}"
            );
        }
    }
}

#[test]
fn text_file_completes_stage_paths_and_links_to_the_asset() {
    let root = workspace_fixture("text-file-path");
    let asset = root.join("courtyard.xrstage");
    std::fs::write(&asset, "S . G\n").unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening = "component App inherits Window { property <string> stage: @text-file(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@text-file(path: string literal) -> string",
    );
    let prefix = opening.to_owned() + r#""courty"#;
    let items = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "courtyard.xrstage")
    );
    let links = completion::document_links(&(prefix + "ard.xrstage\"); }"), &workspace);
    assert_eq!(links[0]["target"], workspace.uri(&asset).unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn instance_table_assets_complete_paths_and_typed_metadata() {
    let root = workspace_fixture("instance-table-path");
    std::fs::write(root.join("rows.xml"), "<InstanceTable/>").unwrap();
    std::fs::write(root.join("rows.bin"), "").unwrap();
    std::fs::write(root.join("rows.png"), "").unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening =
        "component App inherits Window { property <instancetable3d> table: @instance-table-url(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@instance-table-url(path: string literal) -> instancetable3d"
    );
    assert!(
        hints["signatures"][0]["documentation"]["value"]
            .as_str()
            .is_some_and(|help| help.contains("Negative scale can mirror an instance"))
    );
    let prefix = opening.to_owned() + r#""rows."#;
    let results = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    let names = results
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["rows.bin", "rows.xml"]);
    let items = complete_at(
        "component App inherits Window { property <instancetable3d> table; property <int> n: root.table.co|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "count" && item["detail"] == "int")
    );
    let completed = prefix + "xml\"); }";
    let links = completion::document_links(&completed, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&root.join("rows.xml")).unwrap()
    );
}

#[test]
fn mesh_preload_completes_for_window_and_viewport_only() {
    for source in [
        "component App inherits Window { preload-me| }",
        "component App inherits ApplicationWindow { preload-me| }",
        "component App inherits Window { SceneView3D { preload-me| } }",
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| { item["label"] == "preload-meshes" && item["detail"] == "[string]" })
        );
    }
    assert!(
        complete_at("component App inherits Window { Rectangle { preload-me| } }")
            .iter()
            .all(|item| item["label"] != "preload-meshes")
    );
    let source = r#"component App inherits Window {
        in-out property <[string]> meshes: ["primitive:box"];
        preload-meshes <- root.meshes;
        out property <bool> ready <- root.preload-ready;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("preload-meshes <- root.meshes", "preload-meshes: [3]");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn texture_preload_completes_on_viewports_and_window_roots() {
    for source in [
        "component App inherits Window { preload-t| }",
        "component App inherits ApplicationWindow { preload-t| }",
        "component App inherits Window { SceneView3D { preload-t| } }",
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == "preload-textures"),
            "{items:?}"
        );
    }
    assert!(
        !complete_at("component App inherits Window { Rectangle { preload-t| } }")
            .iter()
            .any(|item| item["label"] == "preload-textures")
    );
    let source = r#"
        struct Texture { volume-data: texturedata3d }
        component App inherits Window {
            property <[Texture]> textures: [];
            preload-textures <- root.textures;
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("volume-data: texturedata3d", "volume-data: color");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|msg| msg.contains("volume-data") && msg.contains("texturedata3d"))
    }));
}
