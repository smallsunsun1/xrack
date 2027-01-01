use super::*;

#[test]
fn scene_effect_buffer_completion_uses_only_earlier_outputs_in_the_chain() {
    for request in [
        r#"input: "so|", buffers: []"#,
        r#"buffers: [BufferInput { name: "so|" }]"#,
    ] {
        let source = r#"
            component Demo inherits Window {
                SceneView3D { scene-effects: [
                    Effect { output: "soft-unrelated" }
                ]; }
                SceneView3D { scene-effects: [
                    Effect { output: "soft-main", buffers: [BufferInput { output: "soft-nested" }] },
                    Effect { output: "soft-current", CURSOR },
                    Effect { output: "soft-later" }
                ]; }
            }
        "#.replace("CURSOR", request);
        let items = complete_at(&source);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "soft-main");
        assert_eq!(items[0]["textEdit"]["newText"], "soft-main");
    }
}

#[test]
fn previous_frame_effect_inputs_complete_persistent_outputs_including_self() {
    let source = r#"
        component Demo inherits Window {
            SceneView3D { scene-effects <- [
                Effect { output: "trail-temporary", history: false },
                Effect { output: "trail-self", history: true,
                    buffers: [Buffer { previous-frame: true, name: "trail-|" }]
                },
                Effect { output: "trail-later", history: true }
            ]; }
        }
    "#;
    let items = complete_at(source);
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["trail-later", "trail-self"]
    );
    for property in ["scene-effect-history-revision", "scene-effect-animate"] {
        let items =
            complete_at("component Demo inherits Window { SceneView3D { scene-effect-| } }");
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{property}"
        );
    }
}

#[test]
fn scene_effect_buffers_complete_formats_and_sampling_options() {
    for (field, expected) in [
        (r#"output-format: "rg1|""#, "rg16f"),
        (r#"buffers: [Read { filter: "nea|" }]"#, "nearest"),
        (r#"buffers: [Read { wrap-u: "mir|" }]"#, "mirror"),
    ] {
        let source = r#"
            struct Read { name: string, filter: string, wrap-u: string }
            struct Pass { shader: string, output-format: string, buffers: [Read] }
            component App inherits Window { SceneView3D { scene-effects: [Pass { FIELD }]; } }
        "#
        .replace("FIELD", field);
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn scene_effect_texture_inputs_complete_panel_names_and_color_space() {
    let layout = r#"
        struct TextureInput { item: string, texture: string, color-space: string }
        struct Effect { shader: string, buffers: [TextureInput] }
        component App inherits Window {
            Rectangle { texture-source: "live-swatch"; }
            SceneView3D { scene-effects: [Effect { buffers: [TextureInput { FIELD }] }]; }
        }
    "#;
    for (field, expected) in [
        (r#"item: "live-|""#, "live-swatch"),
        (r#"color-space: "sr|""#, "srgb"),
    ] {
        let items = complete_at(&layout.replace("FIELD", field));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn scene_effect_named_uniform_property_completes() {
    let completions =
        complete_at("component Demo inherits Window { SceneView3D { scene-effect-uni| } }");
    assert!(
        completions
            .iter()
            .any(|item| item["label"] == "scene-effect-uniforms"),
        "{completions:?}"
    );
}

#[test]
fn effect_shader_uniform_diagnostics_cover_single_chain_and_capture_bindings() {
    let root = tempfile::tempdir().unwrap();
    let entry = root.path().join("effect.xr");
    let shader = root.path().join("typed.wgsl");
    std::fs::write(
        &shader,
        "struct EffectUniforms { tone_gain: f32 }\nfn scene_effect(uv: vec2<f32>) -> vec4<f32> { return vec4(effect_uniforms().tone_gain); }",
    )
    .unwrap();
    let uri = workspace_file_uri(&entry);
    for layout in [
        "scene-effect <- root.program; scene-effect-uniforms: Settings { tone-gain: true };",
        "scene-effects <- root.passes;",
        r#"scene-color-capture: "feed";
           scene-captures: [Capture { name: "feed", effects: root.passes }];"#,
    ] {
        let text = format!(
            r#"struct Settings {{ tone-gain: bool }}
               struct Pass {{ shader: string, uniforms: Settings }}
               struct Capture {{ name: string, effects: [Pass] }}
               export component Demo inherits Window {{
                   property <string> program <- @shader-url("typed.wgsl");
                   property <[Pass]> passes <- [Pass {{
                       shader: root.program, uniforms: Settings {{ tone-gain: true }}
                   }}];
                   SceneView3D {{ {layout} }}
               }}"#
        );
        let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
        let report = analysis::analyze(&uri, &text, Some(&workspace));
        let messages = &report.diagnostics[&uri];
        assert_eq!(messages.len(), 1, "{layout}: {messages:?}");
        let error = &messages[0];
        assert_eq!(error["code"], "shader-uniform");
        assert_eq!(
            error["message"],
            r#"3D shader uniform "tone-gain" expects Float, got bool"#
        );
        let value = text.rfind("true").unwrap();
        let (line, column) = analysis::Source::new(&text).coordinates(value);
        assert_eq!(
            error["range"]["start"],
            json!({"line": line, "character": column})
        );
        assert!(report.inputs.contains_key(&shader.canonicalize().unwrap()));
    }
}

#[test]
fn effect_shader_uniform_diagnostics_follow_imports_and_refresh_after_shader_changes() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let entry = base.join("main.xr");
    let panel = base.join("fx/panel.xr");
    let shader = base.join("fx/typed.wgsl");
    std::fs::create_dir_all(panel.parent().unwrap()).unwrap();

    let bad = r#"struct Settings { gain: bool }
        export component Panel inherits Window {
            SceneView3D {
                scene-effect: @shader-url("typed.wgsl");
                scene-effect-uniforms: Settings { gain: true };
            }
        }"#;
    let stale_disk = bad
        .replace("gain: bool", "gain: float")
        .replace("gain: true", "gain: 1.0");
    std::fs::write(&panel, stale_disk).unwrap();
    let wgsl = "struct EffectUniforms { gain: f32 }\nfn scene_effect(uv: vec2<f32>) -> vec4<f32> { return vec4(1.0); }";
    std::fs::write(&shader, wgsl).unwrap();

    let uri = workspace_file_uri(&entry);
    let panel_uri = workspace_file_uri(&panel);
    let workspace =
        completion::Workspace::new(&uri, [(panel_uri.as_str(), bad)].into_iter()).unwrap();
    let source = r#"import { Panel } from "fx/panel.xr"; export component Demo inherits Panel {}"#;
    let before = analysis::analyze(&uri, source, Some(&workspace));
    assert!(
        before.diagnostics[&panel_uri][0]["message"]
            .as_str()
            .unwrap()
            .contains(r#"shader uniform "gain" expects Float, got bool"#)
    );
    assert_eq!(
        before.diagnostics[&uri][0]["relatedInformation"][0]["location"]["uri"],
        panel_uri
    );

    let key = shader.canonicalize().unwrap();
    let original_shader = before.shaders[&key].clone();
    let unchanged = analysis::reanalyze(&uri, source, Some(&workspace), before);
    assert!(std::sync::Arc::ptr_eq(
        &original_shader,
        &unchanged.shaders[&key]
    ));
    std::fs::write(&shader, wgsl.replace("gain: f32", "gain: bool")).unwrap();
    let corrected = analysis::reanalyze(&uri, source, Some(&workspace), unchanged);
    assert!(
        corrected.diagnostics.is_empty(),
        "{:?}",
        corrected.diagnostics
    );
    assert!(corrected.inputs.contains_key(&key));
}

#[test]
fn material_shader_inputs_complete_panel_names_and_sampling() {
    let layout = r#"
        struct TextureInput { item: string, texture: string, filter: string, color-space: string }
        struct Style { shader-textures: [TextureInput] }
        component App inherits Window {
            Rectangle { texture-source: "live-swatch"; }
            property <Style> style: Style { shader-textures: [TextureInput { FIELD }] };
        }
    "#;
    for (field, expected) in [
        (r#"item: "live-|""#, "live-swatch"),
        (r#"color-space: "sr|""#, "srgb"),
        (r#"filter: "nea|""#, "nearest"),
    ] {
        let items = complete_at(&layout.replace("FIELD", field));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}
