use super::*;

#[test]
fn particle_shape_asset_completes_cbor_paths_and_links() {
    let root = workspace_fixture("particle-shape-path");
    std::fs::write(root.join("orbits.cbor"), []).unwrap();
    std::fs::write(root.join("orbits.png"), []).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening = "component App inherits Window { property <string> points: @particle-shape-url(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@particle-shape-url(path: string literal) -> string",
    );
    let prefix = opening.to_owned() + r#""orbits."#;
    let items = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    let names: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(names, ["orbits.cbor"]);
    let links = completion::document_links(&(prefix + "cbor\"); }"), &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&root.join("orbits.cbor")).unwrap()
    );
}

#[test]
fn particle_instance_bindings_complete_named_sources_from_their_view() {
    for (links, binding) in [
        ("", r#"[Link { emitter: "sp|", model: root.empty }]"#),
        (
            r#"property <[Link]> links: [Link { emitter: "sp|", model: root.empty }];"#,
            "root.links",
        ),
    ] {
        let source = format!(
            r#"
            struct Emitter {{ emitter-id: string }}
            struct Link {{ emitter: string, model: scenemodel3d }}
            component App inherits Window {{
                property <scenemodel3d> empty;
                property <[Emitter]> emitters: [
                    Emitter {{ emitter-id: "sparks" }},
                    Emitter {{ emitter-id: "spin" }},
                    Emitter {{ emitter-id: "spin" }},
                    Emitter {{ emitter-id: "dust" }},
                ];
                {links}
                SceneView3D {{
                    particle-emitters: root.emitters;
                    particle-instance-models: {binding};
                }}
            }}
        "#
        );
        let items = complete_at(&source);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["label"], "sparks");
        assert_eq!(items[0]["textEdit"]["newText"], "sparks");
        let reference = source.replace("sp|", "sp|arks");
        let target = reference
            .replace("emitter-id: \"sparks\"", "emitter-id: \"|sparks\"")
            .replace("sp|arks", "sparks");
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &target, "sparks")
        );
    }
}

#[test]
fn particle_follow_completes_and_navigates_to_unique_source_emitter() {
    let source = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float,
        emitter-id: string, follow-emitter: string, follow-burst-at: string,
    }
    export component App inherits Window {
        SceneView3D {
            particle-emitters: [
                Emitter { emitter-id: "comet", follow-emitter: "" },
                Emitter { emitter-id: "conflicting", follow-emitter: "" },
                Emitter { emitter-id: "conflicting", follow-emitter: "" },
                Emitter { emitter-id: "companion", follow-emitter: "comet" },
                Emitter { emitter-id: "consumer", follow-emitter: "co|", follow-burst-at: "death" },
            ];
        }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "comet");
    assert_eq!(items[0]["textEdit"]["newText"], "comet");
    let death = source
        .replace("co|", "comet")
        .replace("\"death\"", "\"de|\"");
    assert!(
        complete_at(&death)
            .iter()
            .any(|item| item["label"] == "death")
    );
    let reference = source.replace("co|", "co|met");
    let target = reference
        .replace("emitter-id: \"comet\"", "emitter-id: \"|comet\"")
        .replace("co|met", "comet");
    assert_eq!(
        request_at("textDocument/definition", URI, &reference, None),
        location_at(URI, &target, "comet")
    );
}

#[test]
fn scene_particle_binding_completes_a_user_defined_record_list() {
    let source = "struct Sparks { position: point3d, size: float, lifetime: float, color: color }
        component App inherits Window {
            property <[Sparks]> emitters;
            SceneView3D { particle-em| }
        }";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "particle-emitters")
    );
    let outside = complete_at("component App inherits Window { Rectangle { particle-em| } }");
    assert!(
        !outside
            .iter()
            .any(|item| item["label"] == "particle-emitters")
    );
}

#[test]
fn model_particle_fields_complete_in_typed_emitter_records() {
    let items = complete_at(
        r#"struct Emitter { particle-model: string, particle-angular-velocity: vector3d }
        component App inherits Window {
            property <Emitter> body: Emitter { particle-angular-v| };
        }"#,
    );
    assert!(
        items.iter().any(
            |item| item["label"] == "particle-angular-velocity" && item["detail"] == "vector3d"
        )
    );
}

#[test]
fn particle_reversed_life_completes_and_requires_a_boolean() {
    let source = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float, reversed: bool,
    }
    component Demo inherits Window {
        SceneView3D { particle-emitters: [Emitter { rev| }]; }
    }"#;
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "reversed" && item["detail"] == "bool")
    );

    let bound = source.replace(
        "rev|",
        "position: Point3D.new(0,0,0), color: #ffffff, size: 1, lifetime: 1, reversed: true",
    );
    assert!(
        analysis::analyze(URI, &bound, None)
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );
    let wrong = source
        .replace(
            "component Demo inherits Window {",
            "component Demo inherits Window { property <[Emitter]> rows: [];",
        )
        .replace("[Emitter { rev| }]", "root.rows")
        .replace("reversed: bool", "reversed: int");
    assert!(
        analysis::analyze(URI, &wrong, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("reversed") && message.contains("bool")))
    );
}

#[test]
fn particle_target_direction_fields_complete_and_validate() {
    let template = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float,
        velocity-mode: string, velocity-target-normalized: bool, velocity-target-magnitude: float,
    }
    component App inherits Window {
        SceneView3D { particle-emitters: [Emitter { FIELD }]; }
    }"#;
    let choices = complete_at(&template.replace("FIELD", "velocity-target-|"));
    for (name, ty) in [
        ("velocity-target-normalized", "bool"),
        ("velocity-target-magnitude", "float"),
    ] {
        assert!(
            choices
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty)
        );
    }
    let modes = complete_at(&template.replace("FIELD", r#"velocity-mode: "tar|""#));
    assert!(modes.iter().any(|item| item["label"] == "target"));
    let complete = template.replace(
        "FIELD",
        r#"
        position: Point3D.new(0, 0, 0), color: #ffffff, size: 1, lifetime: 2,
        velocity-mode: "target", velocity-target-normalized: false, velocity-target-magnitude: -2,
    "#,
    );
    assert!(
        analysis::analyze(URI, &complete, None)
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );

    for (field, expected, incorrect) in [
        ("velocity-target-normalized", "bool", "string"),
        ("velocity-target-magnitude", "float", "bool"),
    ] {
        let invalid = template
            .replace("[Emitter { FIELD }]", "root.rows")
            .replace(
                "component App inherits Window {",
                "component App inherits Window { property <[Emitter]> rows: [];",
            )
            .replace(
                &format!("{field}: {expected}"),
                &format!("{field}: {incorrect}"),
            );
        let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
        assert!(
            diagnostics.values().flatten().any(|issue| issue["message"]
                .as_str()
                .is_some_and(|text| text.contains(field) && text.contains(expected))),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn particle_lighting_flags_complete_as_booleans() {
    let items = complete_at(
        r#"struct Emitter {
            particle-casts-shadow: bool, particle-casts-reflections: bool, particle-receives-shadow: bool,
        }
        component App inherits Window {
            property <Emitter> body: Emitter { particle-casts-| };
        }"#,
    );
    for field in ["particle-casts-shadow", "particle-casts-reflections"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == "bool")
        );
    }
    let items = complete_at(
        r#"struct Emitter { particle-receives-shadow: bool }
        component App inherits Window {
            property <Emitter> body: Emitter { particle-receives-s| };
        }"#,
    );
    assert!(
        items.iter().any(|item| {
            item["label"] == "particle-receives-shadow" && item["detail"] == "bool"
        })
    );
    let items = complete_at(
        r#"struct Sprite { sprite: image, trail-segments: int, particle-casts-reflections: bool }
        component App inherits Window {
            property <Sprite> trail: Sprite { trail-segments: 8, particle-casts-ref| };
        }"#,
    );
    assert!(
        items.iter().any(|item| {
            item["label"] == "particle-casts-reflections" && item["detail"] == "bool"
        })
    );
}

#[test]
fn particle_trail_mapping_modes_complete_and_validate_length_units() {
    for (prefix, mode) in [("re", "relative"), ("abs", "absolute"), ("fi", "fill")] {
        let source = format!(
            r#"struct Emitter {{ trail-texcoord-mode: string }}
        component App inherits Window {{ property <Emitter> path: Emitter {{ trail-texcoord-mode: "{prefix}|"; }}; }}"#
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == mode)
        );
    }
    let source = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float, trail-length: length,
    }
    component App inherits Window {
        property <[Emitter]> rows: [];
        SceneView3D { particle-emitters: root.rows; }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("trail-length") && text.contains("float"))
    }));
    for (prefix, field) in [
        ("trail-length-delta-", "trail-length-delta-min"),
        ("trail-scale-m", "trail-scale-multiplier"),
        ("trail-alpha-", "trail-alpha-fade"),
    ] {
        let marked = format!(
            r#"struct Emitter {{ {field}: float }}
        component App inherits Window {{ property <Emitter> path: Emitter {{ {prefix}| }}; }}"#
        );
        assert!(
            complete_at(&marked)
                .iter()
                .any(|item| item["label"] == field && item["detail"] == "float")
        );
    }
    let invalid_spacing = source.replace("trail-length: length", "trail-length-delta-min: length");
    let diagnostics = analysis::analyze(URI, &invalid_spacing, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("trail-length-delta-min") && text.contains("float"))
    }));
}

#[test]
fn particle_affectors_complete_list_and_typed_record_kinds() {
    let members = complete_at("component App inherits Window { SceneView3D { particle-af| } }");
    assert!(
        members
            .iter()
            .any(|item| item["label"] == "particle-affectors")
    );
    let outside = complete_at("component App inherits Window { Rectangle { particle-af| } }");
    assert!(
        !outside
            .iter()
            .any(|item| item["label"] == "particle-affectors")
    );
    let kinds = complete_at(
        r#"struct Field { affector-kind: string }
           component App inherits Window {
               property <Field> effect: Field { affector-kind: "point-|"; };
           }"#,
    );
    assert!(kinds.iter().any(|item| item["label"] == "point-rotator"));
}

#[test]
fn particle_wave_modes_complete_and_report_field_types() {
    for (field, prefix, expected) in [
        ("affector-kind", "wan", "wander"),
        ("affector-kind", "sca", "scale"),
        ("scale-mode", "abs", "abs-sine"),
        ("scale-easing", "ease-in-", "ease-in-out"),
    ] {
        let source = format!(
            "struct Field {{ {field}: string }} component App inherits Window {{
                property <Field> effect: Field {{ {field}: \"{prefix}|\"; }};
            }}"
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == expected)
        );
    }
    let source = r#"
        struct Field { affector-kind: string, global-pace: float }
        component App inherits Window {
            property <[Field]> fields: [];
            SceneView3D { particle-affectors <- root.fields; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|text| text.contains("global-pace") && text.contains("vector3d"))
    }));
}

#[test]
fn particle_depth_sorting_completes_and_validates_depth_bias() {
    let modes = complete_at(
        r#"struct Emitter { particle-sort-mode: string }
        component App inherits Window {
            property <Emitter> row: Emitter { particle-sort-mode: "dist|"; };
        }
    "#,
    );
    assert!(modes.iter().any(|item| item["label"] == "distance"));
    let invalid = r#"struct Emitter {
            position: point3d, color: color, size: float, lifetime: float, depth-bias: color,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("depth-bias") && text.contains("float"))
    }));
}

#[test]
fn soft_particles_complete_and_validate_depth_fade_distance() {
    let completions = complete_at(
        r#"struct Emitter { depth-fade-distance: float }
        component App inherits Window {
            property <Emitter> row: Emitter { depth-fade-| };
        }"#,
    );
    assert!(
        completions
            .iter()
            .any(|item| { item["label"] == "depth-fade-distance" && item["detail"] == "float" })
    );
    let invalid = r#"struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            depth-fade-distance: length,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }"#;
    for name in [
        "depth-fade-distance",
        "depth-collision-radius",
        "depth-restitution",
        "depth-friction",
        "depth-bounces",
        "smoke-density",
        "light-anisotropy",
    ] {
        let field_type = if name == "depth-bounces" {
            "int"
        } else {
            "float"
        };
        let source = invalid.replace("depth-fade-distance", name);
        let diagnostics = analysis::analyze(URI, &source, None).diagnostics;
        assert!(
            diagnostics.values().flatten().any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|text| text.contains(name) && text.contains(field_type))
            }),
            "{name}"
        );
        let source = format!(
            "struct Emitter {{ {name}: {field_type} }} component App inherits Window {{ property <Emitter> row: Emitter {{ {}| }}; }}",
            &name[..name.len() - 1]
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == name && item["detail"] == field_type)
        );
    }
}

#[test]
fn particle_fade_completes_effects_and_validates_color_channels() {
    let items = complete_at(
        r#"struct Emitter { fade-out-effect: string }
        component App inherits Window {
            property <Emitter> row: Emitter { fade-out-effect: "sc|"; };
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "scale"));
    let fields = complete_at(
        r#"struct Variation { red: float, alpha: float }
        component App inherits Window {
            property <Variation> variance: Variation { al| };
        }
    "#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "alpha" && item["detail"] == "float")
    );
    let invalid = r#"
        struct Spread { alpha: string }
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float, color-variation: Spread,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|text| {
            text.contains("color-variation") && text.contains("alpha") && text.contains("float")
        })
    }));
}

#[test]
fn particle_alignment_modes_complete_and_validate_world_target() {
    let items = complete_at(
        r#"struct Emitter { particle-align-mode: string }
        component App inherits Window {
            property <Emitter> row: Emitter { particle-align-mode: "start-v|"; };
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "start-velocity"));
    let items = complete_at(
        r#"struct Emitter { particle-align-mode: string }
        component App inherits Window {
            property <Emitter> row: Emitter { particle-align-mode: "velo|"; };
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "velocity"));
    let invalid = r#"
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            particle-align-target: vector3d,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("particle-align-target") && text.contains("point3d"))
    }));
}

#[test]
fn particle_candidate_limit_completes_and_requires_an_integer() {
    let source = r#"
        struct Emitter { position: point3d, color: color, size: float, lifetime: float, max-particles: int }
        component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                    max-particles: 32
                }];
            }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let items = complete_at(&source.replace("max-particles: 32", "max-part|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "max-particles" && item["detail"] == "int")
    );
    let invalid = source.replace("max-particles: int", "max-particles: float");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("max-particles") && message.contains("int"))
    }));
}

#[test]
fn particle_birth_variations_complete_and_require_typed_fields() {
    let items = complete_at(
        r#"
        struct Emitter {
            lifetime-variation: float, size-variation: float, end-size-variation: float,
            particle-angular-velocity-variation: vector3d,
        }
        component App inherits Window {
            property <Emitter> sample: Emitter { particle-angular-velocity-var| };
        }
    "#,
    );
    assert!(items.iter().any(
        |item| item["label"] == "particle-angular-velocity-variation"
            && item["detail"] == "vector3d"
    ));
    let source = r#"
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            lifetime-variation: string,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters <- root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("lifetime-variation") && message.contains("float")
        })
    }));
}

#[test]
fn particle_blend_values_complete_in_emitter_records() {
    let items = complete_at(
        r#"struct Emitter { particle-blend-mode: string }
           component App inherits Window {
               property <Emitter> effect: Emitter { particle-blend-mode: "mu|"; };
           }"#,
    );
    assert!(items.iter().any(|item| item["label"] == "multiply"));
}

#[test]
fn particle_shape_and_direction_complete_in_emitter_records() {
    for (field, prefix, expected) in [
        ("emitter-shape", "cy", "cylinder"),
        ("emitter-shape", "me", "mesh"),
        ("velocity-mode", "ta", "target"),
        ("velocity-mode", "norm", "normalized-vector"),
        ("velocity-mode", "sur", "surface-normal"),
        ("velocity-mode", "surface-r", "surface-reflected"),
    ] {
        let source = format!(
            "struct Emitter {{ {field}: string }} component App inherits Window {{
                property <Emitter> effect: Emitter {{ {field}: \"{prefix}|\"; }};
            }}"
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == expected)
        );
    }
}

#[test]
fn particle_emission_loop_uses_boolean_binding_and_completion() {
    let editable = r#"
        struct Emitter { position: point3d, color: color, lifetime: float, size: float, emission-loop: bool }
        export component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                    emission-l|,
                }];
            }
        }
    "#;
    let items = complete_at(editable);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "emission-loop" && item["detail"] == "bool"),
        "{items:?}"
    );
    let invalid = editable
        .replace("emission-loop: bool", "emission-loop: int")
        .replace("emission-l|", "emission-loop: 1");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires a bool field named `emission-loop`"))
    }));
}

#[test]
fn particle_emission_track_validates_its_nested_keys_and_completes_fields() {
    let source = r#"
        struct BirthKey { time: string, position: point3d, orientation: quaternion3d }
        struct Emitter { emission-track: [BirthKey], position: point3d, color: color, lifetime: float, size: float }
        export component App inherits Window {
            property <[Emitter]> emitters: [];
            SceneView3D { particle-emitters <- root.emitters; }
        }
    "#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("emission-track requires a float field named `time`")
        })
    }));
    let editable = r#"
        struct BirthKey { time: float, position: point3d, orientation: quaternion3d }
        struct Emitter { emission-track: [BirthKey], position: point3d, color: color, lifetime: float, size: float }
        export component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    emission-track: [BirthKey { time: 0, position: Point3D.new(0, 0, 0), ori| }],
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                }];
            }
        }
    "#;
    let items = complete_at(editable);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "orientation" && item["detail"] == "quaternion3d"),
        "{items:?}"
    );
}

#[test]
fn spatial_birth_tracks_complete_and_validate_the_same_keys_as_record_emitters() {
    let source = r#"
        struct Key { time: float, position: point3d }
        struct Shot { mesh: string, node: string, clip: string }
        export component App inherits Window {
            in property <[Key]> points;
            in property <Shot> shot;
            SceneView3D {
                ParticleSystem3D {
                    ParticleEmitter3D { emission-track <- root.points; emission-animation <- root.shot;
                        distance-step: 1.5; inherit-velocity: 0.25; teleport-limit: 5; }
                }
            }
        }
    "#;
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    for (from, to, expected) in [
        (
            "time: float",
            "time: int",
            "emission-track requires a float field named `time`",
        ),
        (
            "position: point3d",
            "position: point2d",
            "emission-track requires a point3d field named `position`",
        ),
        (
            "clip: string",
            "clip: bool",
            "emission-animation requires a string field named `clip`",
        ),
    ] {
        let result = analysis::analyze(URI, &source.replace(from, to), None);
        assert!(
            result
                .diagnostics
                .values()
                .flatten()
                .any(|issue| issue["message"]
                    .as_str()
                    .is_some_and(|text| text.contains(expected))),
            "{expected}: {:?}",
            result.diagnostics
        );
    }
    let properties = complete_at("component App inherits Window { SceneView3D { path-accum| } }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "path-accumulation-frames")
    );
    for field in [
        "emission-track",
        "emission-animation",
        "distance-step",
        "inherit-velocity",
        "teleport-limit",
    ] {
        let snippet = format!(
            "component App inherits Window {{ SceneView3D {{ ParticleSystem3D {{ ParticleEmitter3D {{ {}| }} }} }} }}",
            &field[..field.len() - 1]
        );
        let items = complete_at(&snippet);
        assert!(
            items.iter().any(|item| item["label"] == field),
            "{field} {items:?}"
        );
    }
}

#[test]
fn positioned_particle_bursts_complete_rotation_and_require_a_world_position() {
    let source = r#"
        struct Burst { time: float, count: int, position: point3d, orientation: quaternion3d, seed: int }
        struct Emitter { bursts: [Burst], position: point3d, color: color, lifetime: float, size: float }
        component App inherits Window {
            property <[Emitter]> emitters: [];
            SceneView3D { particle-emitters: root.emitters; }
            property <Burst> sample: Burst { time: 0, count: 1, ori| };
        }
    "#;
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "orientation" && item["detail"] == "quaternion3d")
    );
    let invalid = source
        .replace(", position: point3d, orientation:", ", orientation:")
        .replace("ori|", "orientation: Quaternion3D.identity(), seed: 0");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|text| text.contains("burst orientation requires a world position"))
    }));
}

#[test]
fn particle_bursts_validate_event_types_and_complete_record_fields() {
    let editable = r#"
        struct Burst { time: float, count: int, duration: float }
        struct Emitter { bursts: [Burst], position: point3d, color: color, lifetime: float, size: float }
        export component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    bursts: [Burst { time: 0.25, count: 2, dur| }],
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                }];
            }
        }
    "#;
    let items = complete_at(editable);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "duration" && item["detail"] == "float"),
        "{items:?}"
    );
    let source = editable
        .replace("count: int", "count: bool")
        .replace("count: 2, dur|", "count: true, duration: 0.25");
    let result = analysis::analyze(URI, &source, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("bursts requires a int field named `count`"))
    }));
}

#[test]
fn spatial_particle_members_complete_properties_and_local_follow_targets() {
    for (body, label, detail) in [
        ("ParticleSys|", "ParticleSystem3D", ""),
        (
            "ParticleSystem3D { ParticleEmit| }",
            "ParticleEmitter3D",
            "",
        ),
        (
            "ParticleSystem3D { ParticleAff| }",
            "ParticleAffector3D",
            "",
        ),
        ("ParticleSystem3D { ti| }", "time", "float"),
        (
            "ParticleSystem3D { ParticleEmitter3D { velocity-sp| } }",
            "velocity-spread",
            "vector3d",
        ),
        (
            r#"ParticleSystem3D { ParticleAffector3D { affector-kind: "grav|" } }"#,
            "gravity",
            "",
        ),
    ] {
        let source = format!("component App inherits Window {{ SceneView3D {{ {body} }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && (detail.is_empty() || item["detail"] == detail)),
            "{body}: {items:?}"
        );
    }
    let source = r#"
       component Demo inherits Window {
           SceneView3D {
               ParticleSystem3D {
                   plasma := ParticleEmitter3D { rate: 8; }
                   trail := ParticleEmitter3D { follow-emitter <- "pla|sma"; }
               }
               ParticleSystem3D { plasma-other := ParticleEmitter3D { rate: 8; } }
           }
       }
    "#;
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "plasma"));
    assert!(!items.iter().any(|item| item["label"] == "plasma-other"));
    let destination = location_at(
        URI,
        &source.replace('|', "").replace("plasma :=", "|plasma :="),
        "plasma",
    );
    let definition = request_at("textDocument/definition", URI, source, None);
    assert_eq!(definition, destination);
}

#[test]
fn particle_light_lists_complete_and_validate_the_nested_schema() {
    let completions = complete_at(
        r#"
        struct Lamp { kind: string }
        struct Emitter { particle-lights: [Lamp] }
        component App inherits Window {
            SceneView3D { particle-emitters: [Emitter { particle-lights: [Lamp { kind: "sp|" }] }]; }
        }"#,
    );
    assert!(completions.iter().any(|item| item["label"] == "spot"));
    let completions = complete_at(
        r#"
        struct Lamp { kind: string }
        struct Emitter { particle-lights: [Lamp] }
        component App inherits Window { property <Emitter> source: Emitter { particle-lig| }; }
    "#,
    );
    assert!(
        completions
            .iter()
            .any(|item| item["label"] == "particle-lights"
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("Lamp"))),
        "{completions:?}"
    );
    let invalid = r#"
        struct Lamp { kind: string }
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            particle-lights: [Lamp],
        }
        component App inherits Window {
            property <[Emitter]> sources: [];
            SceneView3D { particle-emitters: root.sources; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("3D particle-lights")
                && text.contains("float field named `x`")))
    );
}

#[test]
fn particle_atlas_grid_bindings_complete_and_check_record_types() {
    let source = "component Demo inherits Window { SceneView3D { ParticleSystem3D { ParticleEmitter3D { sprite-| } } } }";
    let items = complete_at(source);
    for label in ["sprite-rows", "sprite-columns", "sprite-first-frame"] {
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{label}: {items:?}"
        );
        let invalid = format!("struct Emitter {{ position: point3d, color: color, size: float, lifetime: float, {label}: string }}
            component Demo inherits Window {{ property <[Emitter]> rows: []; SceneView3D {{ particle-emitters: root.rows; }} }}");
        let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
        assert!(
            diagnostics.values().flatten().any(|issue| issue["message"]
                .as_str()
                .is_some_and(|text| text.contains(label) && text.contains("int"))),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn particle_trail_fields_complete_in_typed_emitter_records() {
    let items = complete_at(
        r#"struct Emitter {
            trail-segments: int, trail-duration: float, trail-end-scale: float,
        }
        component App inherits Window {
            property <Emitter> tail: Emitter { trail-seg| };
        }"#,
    );
    let segment = items.iter().find(|item| item["label"] == "trail-segments");
    let segment = segment.expect("typed segment count completion");
    assert_eq!(segment["detail"], "int");
}

#[test]
fn particle_attractor_shape_completes_and_checks_typed_records() {
    let source = r#"struct Field { affector-kind: string, attractor-shape: string }
    component Demo inherits Window {
        property <Field> field: Field { affector-kind: "attractor", attractor-shape: "cy|" };
    }"#;
    assert!(
        complete_at(source)
            .iter()
            .any(|item| item["label"] == "cylinder")
    );
    let mesh = source
        .replace("attractor-shape", "attractor-mesh")
        .replace("cy|", "primitive:rec|");
    assert!(
        complete_at(&mesh)
            .iter()
            .any(|item| item["label"] == "primitive:rectangle")
    );
    let invalid = r#"struct Field { affector-kind: string, attractor-extents: point3d }
    component Demo inherits Window {
        property <[Field]> fields: [];
        SceneView3D { particle-affectors: root.fields; }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("attractor-extents") && text.contains("vector3d"))
    }));
}

#[test]
fn scene_particle_shape_completes_and_resolves_root_and_exclusions() {
    let template = r#"struct Actor { id: string }
    struct Emitter { emitter-shape: string, emitter-scene-root: string, emitter-scene-exclude: [string] }
    component Demo inherits Window {
        property <[Actor]> objects: [Actor { id: "rig" }, Actor { id: "unrelated" }];
        SceneView3D {
            model: root.objects;
            particle-emitters: [Emitter { FIELD }];
        }
    }"#;
    let shape = template.replace("FIELD", "emitter-shape: \"sc|\"");
    assert!(
        complete_at(&shape)
            .iter()
            .any(|item| item["label"] == "scene")
    );
    for field in [
        "emitter-scene-root: \"ri|\"",
        "emitter-scene-exclude: [\"ri|\"]",
    ] {
        let source = template.replace("FIELD", field);
        let choices = complete_at(&source);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["label"], "rig");
        let reference = source.replace("ri|", "ri|g");
        let definition = source
            .replace("ri|", "rig")
            .replace("id: \"rig\"", "id: \"|rig\"");
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &definition, "rig"),
        );
    }
}
