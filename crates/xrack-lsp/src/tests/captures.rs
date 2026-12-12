use super::*;

#[test]
fn completes_renderables_in_a_capture_subpass() {
    for (prefix, label) in [
        ("op", "opaque"),
        ("ite", "item2d"),
        ("sky", "skybox"),
        ("all-", "all-3d"),
        ("transparent-", "transparent-3d"),
    ] {
        let source = r#"component Demo inherits Window { SceneView3D { scene-captures: [Feed { subpasses: [Segment { renderables: "PREFIX|" }] }]; } }"#;
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
        let source = r#"component Demo inherits Window { SceneView3D { scene-captures: [Feed { renderables: "PREFIX|" }]; } }"#;
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
}

#[test]
fn completes_material_modes_in_a_capture_subpass() {
    let items = complete_at(
        r#"component Demo inherits Window { SceneView3D { scene-captures: [Feed { subpasses: [Segment { material-mode: "|" }] }]; } }"#,
    );
    for mode in ["inherit", "original", "override", "augment"] {
        assert!(items.iter().any(|item| item["label"] == mode), "{items:?}");
    }
}

#[test]
fn subpass_augment_input_completes_and_navigates_to_a_local_capture() {
    let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [
                    Feed { name: "scene-input" },
                    Feed { name: "scene-disabled", enabled: false },
                    Feed { name: "scene-consumer", subpasses: [Pass {
                        material-mode: "augment", augment-textures: [Input { capture: "scene-in|put" }],
                    }] },
                ];
            }
            SceneView3D { scene-captures: [Feed { name: "scene-other" }]; }
        }
    "#;
    let items = complete_at(&source.replace("scene-in|put", "scene-|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "scene-input");
    let expected = source.replace("scene-in|put", "scene-input").replacen(
        "name: \"scene-input\"",
        "name: \"|scene-input\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "scene-input")
    );
}

#[test]
fn capture_model_references_complete_and_navigate_inside_subpasses() {
    let marker = r#"
        component Demo inherits Window {
            SceneView3D {
                model: [
                    Actor { id: "left-group", mesh: "" }, Actor { id: "right", parent: "left-group" }
                ];
                scene-captures: [Feed {
                    subpasses: [Stage { models: Filter { recursive: true, include: ["le|"] } }],
                }];
            }
            SceneView3D { model: [Actor { id: "left-unrelated" }]; }
        }
    "#;
    let items = complete_at(marker);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "left-group");
    let reference = marker.replace("le|", "le|ft-group");
    let definition = request_at("textDocument/definition", URI, &reference, None);
    assert_eq!(definition["uri"], URI, "{definition:?}");
    assert_eq!(definition["range"]["start"]["line"], 4);
    let excluded = marker.replace("include", "exclude").replace("le|", "ri|");
    assert_eq!(complete_at(&excluded)[0]["label"], "right");
}

#[test]
fn viewport_model_filter_completes_property_and_local_model_references() {
    let items = complete_at("component Demo inherits Window { SceneView3D { render-mo| } }");
    assert!(
        items.iter().any(|item| item["label"] == "render-models"),
        "{items:?}"
    );
    let marker = r#"
        component Demo inherits Window {
            SceneView3D {
                model: [Actor { id: "front" }, Actor { id: "back" }];
                render-models: Filter { exclude: ["fr|"], recursive: true };
            }
            SceneView3D { model: [Actor { id: "frame-of-another-view" }]; }
        }
    "#;
    let items = complete_at(marker);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "front");
    let reference = marker.replace("fr|", "fr|ont");
    let definition = request_at("textDocument/definition", URI, &reference, None);
    assert_eq!(definition["uri"], URI, "{definition:?}");
    assert_eq!(definition["range"]["start"]["line"], 3);
}

#[test]
fn viewport_model_filter_completes_declarative_scene_paths() {
    let source = r#"
        component Demo inherits Window {
            SceneView3D {
                shields := Node3D { cover := Model3D {} }
                card := Item2D {}
                render-models: Selection { exclude: ["shields/co|"], recursive: true };
            }
            SceneView3D { shields := Node3D { unrelated := Model3D {} } }
        }
    "#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "shields/cover");
    let reference = source.replace("/co|", "/co|ver");
    assert_eq!(
        request_at("textDocument/definition", URI, &reference, None),
        location_at(
            URI,
            &reference
                .replace("/co|ver", "/cover")
                .replace("cover :=", "|cover :="),
            "cover"
        )
    );
    let card = complete_at(&source.replace("shields/co|", "ca|"));
    assert!(card.iter().any(|item| item["label"] == "card"), "{card:?}");
    let conditional = source.replace("exclude: [", "exclude: root.hidden ? [] : [");
    let items = complete_at(&conditional);
    assert!(
        items.iter().any(|item| item["label"] == "shields/cover"),
        "{items:?}"
    );
}

#[test]
fn capture_attachment_blends_complete_attachment_names_and_factors() {
    for (field, expected) in [
        (r#"attachment: "base-co|""#, "base-color-metalness"),
        (r#"source-color: "con|""#, "constant"),
        (r#"color-operation: "rev|""#, "reverse-subtract"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ pipeline-state: Pass {{ target-blends: [Blend {{ {field} }}] }} }}]; }} }}"
        ));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let items = complete_at(
        r#"component App inherits Window { SceneView3D { scene-captures: [Feed { pipeline-state: State { target-blends: [Blend { attachment: "dep|" }] } }]; } }"#,
    );
    assert!(items.iter().all(|item| item["label"] != "depth"));
}

#[test]
fn named_target_blends_follow_capture_and_bound_subpass_outputs() {
    let inline = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [Feed {
                    color-attachments: root.swap ? [Output { name: "layer_mask" }, Output { name: "layer_weight" }]
                        : [Output { name: "layer_weight" }, Output { name: "layer_mask" }],
                    pipeline-state: State { target-blends: [Blend { attachment: "layer_|" }] },
                }];
            }
        }
    "#;
    let items = complete_at(inline);
    let labels: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(labels, ["layer_mask", "layer_weight"]);

    let bound = r#"
        component App inherits Window {
            property <State> overlay: State { target-blends: [Blend { attachment: "layer_wei|ght" }] };
            SceneView3D { scene-captures: [
                Feed { name: "left", color-attachments: [Output { name: "layer_weight" }],
                    subpasses: root.staged ? [Subpass { pipeline-state: root.overlay }] : [] },
                Feed { name: "right", color-attachments: [Output { name: "layer_mask" }] },
            ]; }
        }
    "#;
    let items = complete_at(&bound.replace("layer_wei|ght", "layer_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "layer_weight");
    let expected = bound.replace("layer_wei|ght", "layer_weight").replacen(
        "name: \"layer_weight\"",
        "name: \"|layer_weight\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, bound, None),
        location_at(URI, &expected, "layer_weight")
    );
}

#[test]
fn material_shader_files_have_signature_path_completion_and_links() {
    let root = workspace_fixture("material-shader-path");
    std::fs::write(root.join("surface.wgsl"), "").unwrap();
    std::fs::write(root.join("surface.png"), "").unwrap();
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening = "component App inherits Window { property <string> shader: @material-shader-url(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@material-shader-url(path: string literal) -> string"
    );
    let help = hints["signatures"][0]["documentation"].to_string();
    assert!(
        help.contains("scene_vertex")
            && help.contains("shader-displacement")
            && help.contains("scene_light")
            && help.contains("scene_ambient"),
        "{help}"
    );
    assert!(help.contains("material_texture_world_position"), "{help}");
    for field in ["instance_index", "instance_color", "instance_transform"] {
        assert!(help.contains(field), "{help}");
    }
    let prefix = opening.to_owned() + "\"sur";
    let completions = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    assert_eq!(completions.len(), 1, "{completions:?}");
    assert_eq!(completions[0]["textEdit"]["newText"], "surface.wgsl");
    let completed = prefix + "face.wgsl\"); }";
    let links = completion::document_links(&completed, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&root.join("surface.wgsl")).unwrap()
    );
}

#[test]
fn named_scene_capture_completion_stays_within_the_view_and_offers_cameras() {
    let source = r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "detail-other" }]; }
            SceneView3D {
                model <- [
                    Object { id: "side-eye", camera-kind: "orthographic" },
                    Object { id: "side-mesh", mesh: "primitive:box" }
                ];
                scene-captures <- [
                    Feed { name: "detail-main", camera: "CAMERA" },
                    Feed { name: "detail-disabled", enabled: false }
                ];
                scene-effects <- [Pass { buffers: [Input { capture: "CAPTURE" }] }];
            }
        }
    "#;
    for (text, expected) in [
        (source.replace("CAPTURE", "detail-|"), "detail-main"),
        (source.replace("CAMERA", "side-|"), "side-eye"),
    ] {
        let items = complete_at(&text);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn shader_texture_capture_completion_uses_the_owning_viewport() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "source-other" }]; }
            SceneView3D {
                scene-captures <- [
                    Feed { name: "source-main" },
                    Feed { name: "source-off", enabled: false }
                ];
                model <- [Object { material-slots: Slots {
                    body: Style { shader-textures: [Input { capture: "source-|" }] }
                } }];
            }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "source-main");
    let items = complete_at(
        r#"
        component App inherits Window {
            property <Style> screen: Style { shader-textures: [Input { capture: "source-|" }] };
            SceneView3D { scene-captures <- [Feed { name: "source-main" }]; }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "source-main");
}

#[test]
fn capture_shader_constants_complete_and_navigate_in_unsaved_wgsl() {
    let uri = fixture_uri("capture/main.xr");
    let shader_uri = fixture_uri("capture/passes.wgsl");
    let material_uri = fixture_uri("capture/material.wgsl");
    let shader = "@id(17) override PASS_GAIN: f32 = 1.0;\n// override PASS_COMMENT: f32 = 0.0;";
    let material = "override MATERIAL_SHIFT: f32 = 0.0;";
    let workspace = completion::Workspace::new(
        &uri,
        [
            (shader_uri.as_str(), shader),
            (material_uri.as_str(), material),
        ]
        .into_iter(),
    )
    .unwrap();
    let source = r#"
        component Demo inherits Window {
            property <Material> paint: Material { material-shader: @material-shader-url("material.wgsl") };
            SceneView3D {
                Node3D { Model3D { material <- root.paint; } }
                scene-captures: [Feed {
                augment-shader: @material-shader-url("passes.wgsl"),
                subpasses: [Part { shader-constants: [Constant { name: "PASS_|GAIN", value: 2 }] }],
            }]; }
        }
    "#;
    let items = complete_in(source, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "PASS_GAIN");
    assert_eq!(
        request_at("textDocument/definition", &uri, source, Some(&workspace)),
        location_at(
            &shader_uri,
            &shader.replacen("PASS_GAIN", "|PASS_GAIN", 1),
            "PASS_GAIN"
        )
    );
    let source = source.replace("PASS_|GAIN", "MATERIAL_|SHIFT");
    let items = complete_in(&source, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "MATERIAL_SHIFT");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &material_uri,
            &material.replacen("MATERIAL_SHIFT", "|MATERIAL_SHIFT", 1),
            "MATERIAL_SHIFT"
        )
    );
}

#[test]
fn named_depth_and_stencil_completions_respect_attachment_type() {
    let source = r#"
        component App inherits Window {
            property <Names> outputs: Names {
                depth-name: root.renamed ? "hidden_depth" : "surface_depth", stencil-name: "surface_stencil",
            };
            SceneView3D {
                texture-source: "render/source";
                scene-captures: [Feed { name: "shape", multisample-count: 4, depth-stencil-attachment: root.outputs },
                    Feed { name: "paint", FIELD: "REF" }];
            }
            SceneView3D {
                scene-depth-capture: "capture:render/source/shape/surface_depth";
                scene-captures: [Feed { name: "remote", stencil-source: "REMOTE" }];
            }
        }
    "#;
    for (field, reference, expected) in [
        ("depth-source", "shape/surface_|", "shape/surface_depth"),
        ("stencil-source", "shape/surface_|", "shape/surface_stencil"),
    ] {
        let items = complete_at(&source.replace("FIELD", field).replace("REF", reference));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
    let remote = source
        .replace("FIELD", "depth-source")
        .replace("REF", "shape")
        .replace("REMOTE", "capture:render/source/shape/surface_|");
    let items = complete_at(&remote);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(
        items[0]["label"],
        "capture:render/source/shape/surface_stencil"
    );
    let local = source
        .replace("FIELD", "stencil-source")
        .replace("REF", "shape/surface_st|encil");
    let declaration = local
        .replace("surface_st|encil", "surface_stencil")
        .replacen(
            "stencil-name: \"surface_stencil\"",
            "stencil-name: \"|surface_stencil\"",
            1,
        );
    assert_eq!(
        request_at("textDocument/definition", URI, &local, None),
        location_at(URI, &declaration, "surface_stencil")
    );

    let depth = source
        .replace("FIELD", "depth-source")
        .replace("REF", "shape")
        .replace(
            "capture:render/source/shape/surface_depth",
            "capture:render/source/shape/surface_|",
        );
    let items = complete_at(&depth);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(
        items[0]["label"],
        "capture:render/source/shape/surface_depth"
    );
    let usage = depth.replace("surface_|", "surface_de|pth");
    let declaration = usage
        .replacen("surface_de|pth", "surface_depth", 1)
        .replacen(
            r#""hidden_depth" : "surface_depth""#,
            r#""hidden_depth" : "|surface_depth""#,
            1,
        );
    assert_eq!(
        request_at("textDocument/definition", URI, &usage, None),
        location_at(URI, &declaration, "surface_depth")
    );
}

#[test]
fn published_primary_color_alias_completes_in_color_only_inputs() {
    let source = r#"
        component App inherits Window {
            SceneView3D { scene-color-capture: "capture:feed/paint/out_|lit"; }
            SceneView3D {
                texture-source: "feed";
                scene-captures: [Capture { name: "paint", color-attachments: [
                    Output { name: "out_lit", main: true },
                    Output { name: "out_mask", main: false },
                ] }];
            }
        }
    "#;
    let items = complete_at(&source.replace("out_|lit", "out_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "capture:feed/paint/out_lit");
    let expected = source.replace("out_|lit", "out_lit").replacen(
        "name: \"out_lit\"",
        "name: \"|out_lit\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "out_lit")
    );
}

#[test]
fn published_color_attachment_paths_complete_and_navigate_to_the_producer() {
    let source = r#"
        component App inherits Window {
            Image { texture-input: "capture:studio/source/main/edge_|mask"; }
            SceneView3D {
                scene-effects: [Effect { buffers: [Input {
                    capture: "capture:studio/source/main/edge_mask", attachment: "edge_mask",
                }] }];
            }
            SceneView3D {
                texture-source: "studio/source";
                scene-captures: [Feed { name: "main", color-attachments: [Target { name: "edge_mask", format: "r16f" }] }];
            }
            SceneView3D {
                texture-source: "studio/other";
                scene-captures: [Feed { name: "main", color-attachments: [Target { name: "edge_other", format: "r16f" }] }];
            }
        }
    "#;
    let items = complete_at(&source.replace("edge_|mask", "edge_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "capture:studio/source/main/edge_mask");
    let expected = source.replace("edge_|mask", "edge_mask").replacen(
        "name: \"edge_mask\"",
        "name: \"|edge_mask\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "edge_mask")
    );

    let typed_path = source.replace("edge_|mask", "edge_mask").replace(
        "capture: \"capture:studio/source/main/edge_mask\"",
        "capture: \"capture:studio/source/main/edge_|mask\"",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, &typed_path, None),
        location_at(URI, &expected, "edge_mask")
    );
    let attachment = source
        .replace("edge_|mask", "edge_mask")
        .replace("attachment: \"edge_mask\"", "attachment: \"edge_|\"");
    let items = complete_at(&attachment);
    assert!(
        items.iter().any(|item| item["label"] == "edge_mask"),
        "{items:?}"
    );
}

#[test]
fn named_color_attachment_completes_and_navigates_inside_its_capture() {
    let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [
                    Feed {
                        name: "main", multisample-count: 4, combine-attachments: true,
                        color-attachments: [Target { name: "edge_mask", format: "r16f" }],
                    },
                    Feed { name: "other", color-attachments: [Target { name: "edge_depth", format: "r16f" }] },
                ];
                scene-effects: [Effect { buffers: [Input { capture: "main", attachment: "edge_|mask" }] }];
            }
        }
    "#;
    let items = complete_at(&source.replace("edge_|mask", "edge_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "edge_mask");
    let expected = source.replace("edge_|mask", "edge_mask").replacen(
        "name: \"edge_mask\"",
        "name: \"|edge_mask\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "edge_mask")
    );
    let formats = complete_at(&source.replace("edge_|mask", "edge_mask").replacen(
        "format: \"r16f\"",
        "format: \"rg16|\"",
        1,
    ));
    assert!(
        formats.iter().any(|item| item["label"] == "rg16f"),
        "{formats:?}"
    );
}

#[test]
fn named_capture_attachment_completion_works_in_effects_and_materials() {
    let source = r#"
        component App inherits Window {
            SceneView3D { FIELD }
        }
    "#;
    for (field, expected) in [
        (
            r#"scene-effects: [Pass { buffers: [Input { capture: "data", attachment: "dep|" }] }];"#,
            "depth",
        ),
        (
            r#"model: [Actor { material: Style { shader-textures: [Input { capture: "data", attachment: "norm|" }] } }];"#,
            "normal-roughness",
        ),
        (
            r#"scene-effects: [Pass { buffers: [Input { capture: "data", attachment: "base-col|" }] }];"#,
            "base-color-metalness",
        ),
        (
            r#"model: [Actor { material: Style { shader-textures: [Input { capture: "data", attachment: "emiss|" }] } }];"#,
            "emissive-occlusion",
        ),
    ] {
        let items = complete_at(&source.replace("FIELD", field));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn scene_capture_sources_complete_active_captures_from_the_same_view() {
    for (prefix, property) in [
        ("scene-color-cap", "scene-color-capture"),
        ("scene-depth-cap", "scene-depth-capture"),
        ("input-cap", "input-capture"),
    ] {
        let properties = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ {prefix}| }} }}"
        ));
        assert!(properties.iter().any(|item| item["label"] == property));
        let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures <- [
                    Feed { name: "stage-live", enabled: true },
                    Feed { name: "stage-disabled", enabled: false },
                ];
                FIELD <- "stage-|";
            }
            SceneView3D { scene-captures <- [Feed { name: "stage-other" }]; }
        }
    "#;
        let items = complete_at(&source.replace("FIELD", property));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "stage-live");
    }
}

#[test]
fn input_capture_navigates_to_the_local_capture_definition() {
    let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [Feed { name: "feed" }];
                input-capture <- root.active ? "fe|ed" : "";
            }
            SceneView3D { scene-captures: [Feed { name: "feed" }]; }
        }
    "#;
    let expected = source
        .replace("fe|ed", "feed")
        .replacen("name: \"feed\"", "name: \"|feed\"", 1);
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "feed")
    );
    let items = complete_at(&source.replace("fe|ed", "fe|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "feed");
}

#[test]
fn capture_input_names_complete_other_enabled_feeds_in_the_owning_view() {
    let source = r#"
        struct Feed { name: string, color-source: string, depth-source: string, enabled: bool }
        component App inherits Window {
            SceneView3D {
                scene-captures <- [
                    Feed { name: "stage-output", FIELD: "stage-|" },
                    Feed { name: "stage-lighting", enabled: true },
                    Feed { name: "stage-depth", enabled: true },
                    Feed { name: "stage-disabled", enabled: false },
                ];
            }
            SceneView3D { scene-captures <- [Feed { name: "stage-other" }]; }
        }
    "#;
    for field in ["color-source", "depth-source"] {
        let items = complete_at(&source.replace("FIELD", field));
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0]["label"], "stage-depth");
        assert_eq!(items[1]["label"], "stage-lighting");
    }
}

#[test]
fn capture_renderables_completes_transparent_mode() {
    let items = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "glass", renderables: "tran|" }]; }
        }"#,
    );
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("transparent"), Some("transparent-3d")],
    );
}

#[test]
fn capture_override_shader_textures_use_the_owning_view() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D {
                scene-captures <- [
                    Feed { name: "scene-color" },
                    Feed { name: "mask", override-material: Mat { shader-textures: [Input { capture: "scene-|" }] } },
                ];
            }
            SceneView3D { scene-captures <- [Feed { name: "scene-other" }]; }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "scene-color");
}

#[test]
fn capture_pipeline_state_completes_depth_comparison_and_blend() {
    for (field, expected) in [
        (r#"depth-compare: "greater-e|""#, "greater-equal"),
        (r#"blend-mode: "add|""#, "additive"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ name: \"glass\", pipeline-state: State {{ {field} }} }}]; }} }}"
        ));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn viewport_and_scissor_complete_typed_rectangle_fields() {
    for field in ["viewport", "scissor"] {
        let source = format!(
            r#"
            struct Bounds {{ x: float, y: float, width: float, height: float }}
            struct State {{ {field}: Bounds }}
            struct Feed {{ name: string, pipeline-state: State }}
            component App inherits Window {{
                SceneView3D {{ scene-captures: [Feed {{ name: "window", pipeline-state: State {{
                    {field}: Bounds {{ wid| }}
                }} }}]; }}
            }}
        "#
        );
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == "width"),
            "{items:?}"
        );
    }
}

#[test]
fn capture_record_completes_native_extension_fields() {
    let items = complete_at(
        r#"struct Feed { name: string, render-extensions: [string], render-extension-revision: int }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "scene", render-ex| }]; }
        }"#,
    );
    for (name, ty) in [
        ("render-extensions", "[string]"),
        ("render-extension-revision", "int"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{items:?}"
        );
    }
}

#[test]
fn capture_record_completes_depth_clear_field() {
    let items = complete_at(
        r#"
        struct Feed { name: string, depth-clear: float }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "scene", depth-cl| }]; }
        }
    "#,
    );
    assert!(
        items.iter().any(|item| item["label"] == "depth-clear"),
        "{items:?}"
    );
}

#[test]
fn stencil_source_and_operations_complete_inside_named_captures() {
    let sources = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [
                Feed { name: "mask-inner" },
                Feed { name: "panel", stencil-source: "mask-|" },
            ]; }
            SceneView3D { scene-captures <- [Feed { name: "mask-other" }]; }
        }
    "#,
    );
    assert_eq!(sources.len(), 1, "{sources:?}");
    assert_eq!(sources[0]["label"], "mask-inner");
    for (field, expected) in [
        (r#"depth-fail: "increment-w|""#, "increment-wrap"),
        (r#"compare: "less-e|""#, "less-equal"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ pipeline-state: Pass {{ stencil: Mask {{ {field} }} }} }}]; }} }}"
        ));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn capture_polygon_mode_completes_wireframe_values() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "edges", pipeline-state: State {
                polygon-mode: "li|"
            } }]; }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "line");
}

#[test]
fn capture_target_blend_completes_operations_and_factors() {
    for (field, expected) in [
        (r#"destination-color: "one-minus-d|" "#, "one-minus-dst"),
        (r#"source-alpha: "cons|" "#, "constant"),
        (r#"alpha-operation: "rev|" "#, "reverse-subtract"),
        (r#"color-operation: "ma|" "#, "max"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ pipeline-state: Pass {{ target-blend: Blend {{ {field} }} }} }}]; }} }}"
        ));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let items = complete_at(
        r#"component App inherits Window { property <Style> style: Style { alpha-operation: "r|" }; }"#,
    );
    assert!(items.iter().all(|item| item["label"] != "reverse-subtract"));
}

#[test]
fn capture_color_format_completes_linear_attachment_formats() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "mask", color-format: "rg|" }]; }
        }
        "#,
    );
    let labels: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    for format in ["rg8", "rg16f", "rg32f", "rgba8", "rgba16f", "rgba32f"] {
        assert!(labels.contains(&format), "{labels:?}");
    }
    assert!(!labels.contains(&"r16f"), "{labels:?}");
}
