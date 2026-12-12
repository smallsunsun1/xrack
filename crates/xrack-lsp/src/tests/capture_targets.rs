use super::*;

#[test]
fn typed_capture_record_completes_attachment_merge_flag() {
    let items = complete_at(
        r#"
        struct Feed { name: string, color-format: string, combine-attachments: bool }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", combine-| }]; }
        }
        "#,
    );
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "combine-attachments" && item["detail"] == "bool" }),
        "{items:?}"
    );
}

#[test]
fn capture_record_completes_render_target_fields() {
    let source = r#"
        struct Feed {
            name: string, preserve-color: bool, preserve-depth-stencil: bool, discard-depth-stencil: bool,
            attachment-reset-revision: int, skybox: bool, multisample-count: int,
            combine-attachments: bool,
        }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", PREFIX| }]; }
        }
    "#;
    for (prefix, field, ty) in [
        ("preserve-c", "preserve-color", "bool"),
        ("preserve-d", "preserve-depth-stencil", "bool"),
        ("discard-d", "discard-depth-stencil", "bool"),
        ("attachment-r", "attachment-reset-revision", "int"),
        ("multisample-c", "multisample-count", "int"),
        ("combine-a", "combine-attachments", "bool"),
        ("sky", "skybox", "bool"),
    ] {
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{items:?}"
        );
    }
}

#[test]
fn capture_completes_the_mipmap_option_and_filter() {
    let record = complete_at(
        r#"struct Feed { name: string, mipmaps: bool }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", mip| }]; }
        }"#,
    );
    assert!(
        record
            .iter()
            .any(|item| item["label"] == "mipmaps" && item["detail"] == "bool")
    );
    let filter = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-effects <- [Pass { buffers: [Input { capture: "feed", mip-filter: "li|" }] }]; }
        }"#,
    );
    assert!(filter.iter().any(|item| item["label"] == "linear"));

    for property in ["min-filter", "mag-filter"] {
        let candidates = complete_at(&format!(
            r#"component App inherits Window {{ SceneView3D {{
                scene-effects <- [Pass {{ buffers: [Input {{ capture: "feed", {property}: "ne|" }}] }}];
            }} }}"#,
        ));
        assert!(candidates.iter().any(|item| item["label"] == "nearest"));
    }

    let anisotropy = complete_at(
        r#"struct Input { capture: string, max-anisotropy: int }
        struct Pass { buffers: [Input], shader: string }
        component App inherits Window {
            SceneView3D { scene-effects: [Pass { buffers: [Input { capture: "feed", max-a| }] }]; }
        }"#,
    );
    assert!(
        anisotropy
            .iter()
            .any(|item| item["label"] == "max-anisotropy" && item["detail"] == "int")
    );
}

#[test]
fn capture_augment_inputs_complete_upstream_names_without_their_own_capture() {
    let prefix = r#"component App inherits Window {
        SceneView3D { scene-captures <- [
            Feed { name: "first" },
            Feed { name: "second", augment-textures: [Input { capture: "|", attachment: "depth" }] },
        ]; }
    }"#;
    let candidates = complete_at(prefix);
    assert!(candidates.iter().any(|item| item["label"] == "first"));
    assert!(candidates.iter().all(|item| item["label"] != "second"));

    let attachments = complete_at(
        &prefix
            .replace(r#"capture: "|""#, r#"capture: "first""#)
            .replace(r#"attachment: "depth""#, r#"attachment: "de|""#),
    );
    assert!(attachments.iter().any(|item| item["label"] == "depth"));
}

#[test]
fn capture_material_data_completes_attachment_and_format() {
    let attachment = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-effects <- [Pass {
                shader: "", buffers: [Input { capture: "surface", attachment: "material-|" }],
            }]; }
        }
        "#,
    );
    assert!(
        attachment
            .iter()
            .any(|item| item["label"] == "material-data"),
        "{attachment:?}"
    );
    let formats = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "surface", material-data-format: "rg16|" }]; }
        }
        "#,
    );
    assert_eq!(formats.len(), 1, "{formats:?}");
    assert_eq!(formats[0]["label"], "rg16f");
    assert!(
        attachment
            .iter()
            .any(|item| item["label"] == "material-data-1")
    );
    assert!(
        attachment
            .iter()
            .any(|item| item["label"] == "material-data-2")
    );
    let indexed = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "surface", material-data-2-format: "rgba32|" }]; }
        }"#,
    );
    assert_eq!(indexed[0]["label"], "rgba32f");

    let augmentation = complete_at(
        r#"struct Tone { gain: float }
        struct Feed { name: string, augment-shader: string, augment-parameters: vector3d, augment-uniforms: Tone }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", augment-| }]; }
        }"#,
    );
    for (name, ty) in [
        ("augment-shader", "string"),
        ("augment-parameters", "vector3d"),
        ("augment-uniforms", r#"record<"Tone">"#),
    ] {
        assert!(
            augmentation
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty)
        );
    }

    let high_precision = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-effects <- [Pass { output-format: "r32|" }]; }
        }"#,
    );
    assert!(high_precision.iter().any(|item| item["label"] == "r32f"));
}

#[test]
fn capture_depth_attachment_completes_hardware_formats() {
    let items = complete_at(
        r#"struct Attachment { format: string }
        struct Feed { name: string, depth-stencil-attachment: Attachment }
        component Demo inherits Window {
            SceneView3D { scene-captures: [Feed {
                name: "paint", depth-stencil-attachment: Attachment { format: "depth2|" },
            }]; }
        }"#,
    );
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("depth24"), Some("depth24-stencil8")],
    );
}

#[test]
fn capture_subpass_completes_named_uniform_record() {
    let source = r#"
        struct Tone { gain: float, tint: color }
        struct Pass { augment-uniforms: Tone }
        struct Feed { name: string, subpasses: [Pass] }
        component Demo inherits Window {
            SceneView3D { scene-captures: [Feed {
                name: "paint", subpasses: [Pass { POSITION }],
            }]; }
        }
    "#;
    let field = complete_at(&source.replace("POSITION", "augment-u|"));
    assert!(
        field.iter().any(
            |item| item["label"] == "augment-uniforms" && item["detail"] == r#"record<"Tone">"#
        )
    );
    let member = complete_at(&source.replace("POSITION", "augment-uniforms: Tone { ga| }"));
    assert!(
        member
            .iter()
            .any(|item| item["label"] == "gain" && item["detail"] == "float")
    );
}

#[test]
fn scene_section_source_resolves_literal_rows_and_checks_the_live_plane() {
    let text = r#"
struct Plane { point: point3d, normal: vector3d }
export component App inherits Window {
    in-out property <[Plane]> cuts: [
        Plane { point: Point3D.new(0, 0, 0), normal: Vector3D.new(0, 0, 0) },
        Plane { point: Point3D.new(- 0.2, 3, 0), normal: Vector3D.new(5, 0, 0) },
    ];
    view := SceneView3D {
        section-point: Point3D.new(0, 0, 0.4);
        section-normal: Vector3D.new(0, 0, -1);
        section-planes <- root.cuts;
    }
}
"#;
    let side = [1.0, 0.0, 0.0, f64::from(0.2_f32)];
    let result =
        completion::scene_section_source(text, Some("App"), Some("view"), None, Some(1), side)
            .expect("authored side row");
    assert_eq!(result["normal"], json!([1.0, 0.0, 0.0]));
    assert_eq!(result["offset"], -0.2);
    assert_eq!(result["fields"][0]["literal"], "- 0.2");
    assert_eq!(result["fields"][1]["value"], 3.0);

    let front = [0.0, 0.0, -1.0, f64::from(0.4_f32)];
    let legacy =
        completion::scene_section_source(text, Some("App"), Some("view"), None, None, front)
            .expect("authored legacy plane");
    assert_eq!(legacy["offset"], -0.4);
    assert_eq!(legacy["fields"][2]["literal"], "0.4");

    let location =
        analysis::Source::new(text).coordinates(text.find("view :=").expect("viewport id"));
    let foreign = completion::scene_section_source(
        text,
        Some("UnrelatedRoot"),
        Some("view"),
        Some((location.0 + 1, location.1 + 1)),
        Some(1),
        side,
    )
    .expect("source location selects the definition");
    assert_eq!(foreign, result);

    let changed = text.replace("- 0.2, 3, 0", "0.5, 3, 0");
    let stale =
        completion::scene_section_source(&changed, Some("App"), Some("view"), None, Some(1), side)
            .expect("stale live value can still navigate");
    assert_eq!(stale["fields"], json!([]));
    assert!(stale.get("offset").is_none());

    let computed = text.replace("- 0.2, 3, 0", "root.offset, 3, 0");
    let read_only =
        completion::scene_section_source(&computed, Some("App"), Some("view"), None, Some(1), side)
            .expect("computed point can still navigate");
    assert_eq!(read_only["fields"], json!([]));
    assert!(
        completion::scene_section_source(text, Some("App"), Some("view"), None, Some(0), side,)
            .expect("zero normal declaration")
            .get("offset")
            .is_none()
    );

    let inline = text.replace(
        "section-planes <- root.cuts;",
        "section-planes: [Plane { point: Point3D.new(-0.2, 3, 0), normal: Vector3D.new(1, 0, 0) }];",
    );
    let inline_row =
        completion::scene_section_source(&inline, Some("App"), Some("view"), None, Some(0), side)
            .expect("inline plane");
    assert_eq!(inline_row["fields"][0]["value"], -0.2);
    let mixed = inline.replace(
        "section-planes: [Plane",
        "section-planes: [root.computed-plane, Plane",
    );
    assert!(
        completion::scene_section_source(&mixed, Some("App"), Some("view"), None, Some(0), side,)
            .is_none()
    );
}
