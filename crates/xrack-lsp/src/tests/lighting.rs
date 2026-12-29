use super::*;

#[test]
fn reflection_probe_completes_debug_and_capture_background_fields() {
    let declared =
        complete_at("component Rig inherits SceneView3D { ReflectionProbe3D { capture-sec| } }");
    assert!(
        declared
            .iter()
            .any(|item| item["label"] == "capture-sections" && item["detail"] == "bool")
    );
    let text = r#"
        struct Probe {
            position: point3d, box-size: vector3d, debug-view: bool,
            clear-color: color, capture-skybox: bool, capture-sections: bool, capture-size: int, texture: string,
        }
        component App inherits Window {
            SceneView3D { reflection-probes: [Probe { PREFIX| }]; }
        }
        "#;
    for (prefix, field, ty) in [
        ("debug-", "debug-view", "bool"),
        ("tex", "texture", "string"),
        ("clear-c", "clear-color", "color"),
        ("capture-sky", "capture-skybox", "bool"),
        ("capture-sec", "capture-sections", "bool"),
        ("capture-si", "capture-size", "int"),
    ] {
        let items = complete_at(&text.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{items:?}",
        );
    }
}

#[test]
fn fxaa_settings_complete_only_on_a_scene_view() {
    let members = complete_at("component App inherits Window { SceneView3D { fxaa-| } }");
    for setting in [
        "fxaa-strength",
        "fxaa-subpixel",
        "fxaa-edge-threshold",
        "fxaa-min-threshold",
        "fxaa-search-steps",
    ] {
        assert!(
            members.iter().any(|item| item["label"] == setting),
            "{members:?}"
        );
    }
    let nodes = complete_at("component App inherits Window { Rectangle { fxaa-| } }");
    assert!(!nodes.iter().any(|item| item["label"] == "fxaa-strength"));
}

#[test]
fn lens_flare_members_complete_on_a_scene_view() {
    let items = complete_at("component App inherits Window { SceneView3D { lens-flare-| } }");
    for expected in [
        "lens-flare-strength",
        "lens-flare-ghost-count",
        "lens-flare-distortion",
        "lens-flare-halo-width",
        "lens-flare-color-map",
        "lens-flare-dirt-map",
        "lens-flare-starburst-map",
        "lens-flare-aspect-corrected",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}: {items:?}"
        );
    }
    for (name, ty) in [
        ("lens-flare-bloom-bias", "float"),
        ("lens-flare-bloom-scale", "float"),
        ("lens-flare-blur-amount", "float"),
        ("lens-flare-stretch-to-aspect", "float"),
        ("lens-flare-apply-dirt-texture", "bool"),
        ("lens-flare-apply-starburst-texture", "bool"),
        ("lens-flare-camera-direction", "vector3d"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
    let source =
        "export component App inherits Window { SceneView3D { lens-flare-camera-direction: 2; } }";
    assert!(
        analysis::analyze(URI, source, None)
            .diagnostics
            .values()
            .flatten()
            .any(|item| {
                item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("vector3d"))
            })
    );
}

#[test]
fn scene_tone_map_completes_typed_curves_and_color_adjustments() {
    let members = complete_at("component App inherits Window { SceneView3D { scene-| } }");
    for expected in [
        "scene-tone-map",
        "scene-white-point",
        "scene-auto-exposure",
        "scene-exposure-min",
        "scene-exposure-max",
        "scene-exposure-rate",
        "scene-exposure-target",
        "scene-brightness",
        "scene-contrast",
        "scene-saturation",
        "scene-vignette-strength",
        "scene-vignette-radius",
        "scene-vignette-color",
        "scene-sharpness",
        "scene-dithering",
    ] {
        assert!(
            members.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
    let values = complete_at(
        "component App inherits Window { SceneView3D { scene-tone-map: SceneToneMap.| } }",
    );
    for expected in [
        "none",
        "linear",
        "reinhard",
        "aces",
        "hejl-dawson",
        "filmic",
    ] {
        assert!(
            values.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
}

#[test]
fn fog_volume_shapes_complete_in_record_literals() {
    let items = complete_at(
        r#"struct Mist { fog-shape: string }
        component App inherits Window {
            property <Mist> mist: Mist { fog-shape: "sp|" };
        }"#,
    );
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "sphere");
    assert_eq!(items[0]["textEdit"]["newText"], "sphere");
}

#[test]
fn fog_volume_records_complete_height_orientation_and_attachment_fields() {
    let source = r#"struct Mist {
            position: point3d, size: vector3d, density: float, color: color,
            yaw: float, pitch: float, roll: float,
            parent: string, parent-node: string,
            fog-height-enabled: bool, fog-height-start: float, fog-height-end: float,
        }
        component App inherits Window {
            property <Mist> mist: Mist { PREFIX };
        }"#;
    for (prefix, field, ty) in [
        ("fog-height-st|", "fog-height-start", "float"),
        ("fog-height-e|", "fog-height-enabled", "bool"),
        ("rol|", "roll", "float"),
        ("par|", "parent", "string"),
        ("parent-n|", "parent-node", "string"),
    ] {
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn fog_volume_records_complete_spatial_noise_with_types() {
    let source = r#"struct Mist {
            position: point3d, size: vector3d, density: float, color: color,
            fog-noise-amount: float, fog-noise-scale: float, fog-noise-offset: vector3d,
        }
        component App inherits Window {
            property <Mist> mist: Mist { PREFIX };
        }"#;
    for (prefix, field, ty) in [
        ("fog-noise-a|", "fog-noise-amount", "float"),
        ("fog-noise-s|", "fog-noise-scale", "float"),
        ("fog-noise-o|", "fog-noise-offset", "vector3d"),
    ] {
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn surface_follow_modes_explain_the_inherited_direction() {
    let items = complete_at(
        r#"struct Emitter { follow-emitter: string, velocity-mode: string }
        component App inherits Window {
            property <Emitter> child: Emitter { follow-emitter: "source", velocity-mode: "surface-|"; };
        }"#,
    );
    for (label, description) in [
        ("surface-normal", "source particle's normal"),
        ("surface-reflected", "source birth direction"),
    ] {
        assert!(items.iter().any(|item| {
            item["label"] == label
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(description))
        }));
    }
}

#[test]
fn lightmap_modes_complete_in_model_records() {
    let source = r#"struct Object { lightmap: image, lightmap-mode: string }
        component App inherits Window {
            property <Object> item: Object { lightmap-mode: "ind|"; };
        }"#;
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "indirect"));
    let mixed = complete_at(&source.replace("ind|", "mix|"));
    assert!(mixed.iter().any(|item| item["label"] == "mixed"));
}

#[test]
fn light_bake_modes_complete_in_light_records() {
    let source = r#"
        struct Lamp { bake-mode: string }
        component App inherits Window {
            SceneView3D { lights <- [Lamp { bake-mode: "|" }]; }
        }
    "#;
    let items = complete_at(source);
    for mode in ["all", "indirect", "disabled"] {
        assert!(items.iter().any(|item| item["label"] == mode), "{items:?}");
    }
    assert!(
        complete_at(&source.replace("bake-mode: \"|\"", "bake-m|"))
            .iter()
            .any(|item| item["label"] == "bake-mode" && item["detail"] == "string")
    );
}

#[test]
fn lightmap_roles_complete_in_model_records() {
    let source = r#"
        struct Object { bake-role: string }
        component App inherits Window {
            SceneView3D { model <- [Object { bake-role: "|" }]; }
        }
    "#;
    let items = complete_at(source);
    for role in ["auto", "receiver", "contributor", "excluded"] {
        assert!(items.iter().any(|item| item["label"] == role), "{items:?}");
    }
    assert!(
        complete_at(&source.replace("bake-role: \"|\"", "bake-r|"))
            .iter()
            .any(|item| item["label"] == "bake-role" && item["detail"] == "string")
    );
}

#[test]
fn lightmap_resolution_fields_complete_with_their_numeric_types() {
    let items = complete_at(
        r#"
        struct Actor { lightmap-size: int, lightmap-texels-per-unit: float }
        component App inherits Window {
            SceneView3D { model: [Actor { lightmap-| }]; }
        }
        "#,
    );
    for (name, ty) in [
        ("lightmap-size", "int"),
        ("lightmap-texels-per-unit", "float"),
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
fn bake_quality_properties_complete_in_scene_viewports() {
    let items = complete_at("component App inherits Window { SceneView3D { bake-| } }");
    let outside = complete_at("component App inherits Window { Rectangle { bake-| } }");
    for property in ["bake-denoise-passes", "bake-indirect-factor"] {
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{items:?}"
        );
        assert!(!outside.iter().any(|item| item["label"] == property));
    }
}

#[test]
fn viewport_modes_complete_in_scene_viewport_string_values() {
    for (property, prefix, value) in [
        ("temporal-aa-mode", "motion-", "motion-vectors"),
        ("render-mode", "inl", "inline"),
        ("render-mode", "off", "offscreen"),
        ("render-mode", "und", "underlay"),
        ("render-mode", "ove", "overlay"),
        ("render-format", "rgba1", "rgba16f"),
        ("render-format", "rgba3", "rgba32f"),
        ("render-overrides", "dis", "disable-internal-passes"),
        ("render-overrides", "no", "none"),
    ] {
        let source = |kind| {
            format!("component App inherits Window {{ {kind} {{ {property} <- \"{prefix}|\"; }} }}")
        };
        let items = complete_at(&source("SceneView3D"));
        assert!(items.iter().any(|item| item["label"] == value), "{items:?}");
        let outside = complete_at(&source("Rectangle"));
        assert!(!outside.iter().any(|item| item["label"] == value));
    }
}

#[test]
fn reflection_probe_refresh_modes_complete_inside_record_values() {
    let source = "struct Probe { refresh-mode: string } component App inherits Window {
        property <Probe> probe: Probe { refresh-mode: \"first-f|\" };
    }";
    let items = complete_at(source);
    assert!(items.iter().any(|item| {
        item["label"] == "first-frame"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("capture-revision"))
    }));
    let prefix = source.replace("first-f|", "on-ch|");
    assert!(
        complete_at(&prefix)
            .iter()
            .any(|item| item["label"] == "on-change")
    );
}

#[test]
fn reflection_probe_time_slicing_completes_inside_probe_records() {
    let source = "struct Probe { time-slicing: string } component App inherits Window {
        property <Probe> probe: Probe { time-slicing: \"indiv|\" };
    }";
    assert!(
        complete_at(source)
            .iter()
            .any(|item| item["label"] == "individual-faces")
    );
    assert!(
        complete_at(&source.replace("indiv|", "all-f|"))
            .iter()
            .any(|item| {
                item["label"] == "all-faces-at-once"
                    && item["detail"]
                        .as_str()
                        .is_some_and(|detail| detail.contains("each complete roughness mip"))
            })
    );
}

#[test]
fn transform3d_completes_namespace_fields_and_world_transform() {
    let funcs = complete_at(
        "component App inherits Window { property <transform3d> local <- Transform3D.from-| }",
    );
    for name in ["from-basis", "from-trs"] {
        assert!(funcs.iter().any(|item| item["label"] == name), "{funcs:?}");
    }
    let fields = complete_at(
        "component App inherits Window { property <transform3d> stored; out property <vector3d> axis <- root.stored.basis-| }",
    );
    assert!(
        fields.iter().any(|item| item["label"] == "basis-x"),
        "{fields:?}"
    );
    let world = complete_at(
        "component App inherits Window { SceneView3D { marker := Model3D {} } out property <transform3d> pose <- marker.world-tr| }",
    );
    assert!(
        world
            .iter()
            .any(|item| item["label"] == "world-transform"
                && item["detail"] == "read-only transform3d"),
        "{world:?}"
    );
    let local = r#"component App inherits Window {
        property <transform3d> affine <- Transform3D.from-trs(
            Point3D.new(2, 0, 0), Quaternion3D.identity(), Vector3D.new(1, -2, 1));
        out property <point3d> origin <- root.affine.origin;
    }"#;
    assert!(analysis::analyze(URI, local, None).diagnostics.is_empty());
}

#[test]
fn spatial_coordinate_methods_complete_and_show_optional_fallbacks() {
    let source = "component Marker inherits Model3D {} component Demo inherits Window { \
        SceneView3D { node := Marker {} } \
        out property <point3d> result <- node.map-pos| }";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "map-position-to-world")
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "map-position-from-world")
    );
    let nonspatial = source.replace("inherits Model3D", "inherits Rectangle");
    assert!(
        complete_at(&nonspatial)
            .iter()
            .all(|item| item["label"] != "map-position-to-world")
    );

    let prefix = source.replace("map-pos| }", "map-position-to-world(Point3D.new(0, 0, 0), ");
    let result = completion::signature_help(&prefix, (0, prefix.len()), None);
    assert_eq!(
        result["signatures"][0]["label"],
        "map-position-to-world(point: point3d, fallback?: point3d) -> point3d"
    );
    assert_eq!(result["activeParameter"], 1);
    let call = source.replace("map-pos|", "map-position-to-world(Point3D.new(0, 0, 0));");
    assert!(analysis::analyze(URI, &call, None).diagnostics.is_empty());
    let invalid = call.replace("Point3D.new", "Vector3D.new");
    assert!(
        analysis::analyze(URI, &invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|item| {
                item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("point3d"))
            })
    );
}

#[test]
fn spatial_bounds_complete_as_read_only_on_model_and_branch_references() {
    let source = r#"
        component Tile inherits Model3D { mesh: "primitive:box"; }
        export component Demo inherits Window {
            out property <bounds3d> local <- tile.bounds;
            out property <bounds3d> world <- branch.world-bounds;
            SceneView3D { branch := Node3D { tile := Tile {} } }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (from, prefix, property) in [
        ("tile.bounds", "tile.bou|", "bounds"),
        ("branch.world-bounds", "branch.world-bou|", "world-bounds"),
    ] {
        let items = complete_at(&source.replace(from, prefix));
        assert!(
            items.iter().any(|item| {
                item["label"] == property && item["detail"] == "read-only bounds3d"
            }),
            "{items:?}"
        );
    }
    let items = complete_at(&source.replace("tile.bounds", "branch.bou|"));
    assert!(items.iter().all(|item| item["label"] != "bounds"));
    let items =
        complete_at("component Demo inherits Window { SceneView3D { Model3D { world-bou| } } }");
    assert!(items.iter().all(|item| item["label"] != "world-bounds"));
}

#[test]
fn spatial_pose_properties_complete_only_for_node_references() {
    let spatial = r#"
        component Demo inherits Window {
            out property <point3d> observed <- marker.world-po|;
            SceneView3D { marker := Node3D {} }
        }
    "#;
    let items = complete_at(spatial);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "world-position" && item["detail"] == "read-only point3d"),
        "{items:?}"
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "world-pose-ready" && item["detail"] == "read-only bool"),
        "{items:?}"
    );
    let direction = complete_at(&spatial.replace("world-po|", "forw|"));
    assert!(
        direction
            .iter()
            .any(|item| item["label"] == "forward" && item["detail"] == "read-only vector3d")
    );
    let binding =
        complete_at("component Demo inherits Window { SceneView3D { Node3D { world-po| } } }");
    assert!(binding.iter().all(|item| item["label"] != "world-position"));
    let nonspatial = complete_at(&spatial.replace(
        "SceneView3D { marker := Node3D {} }",
        "marker := Rectangle {}",
    ));
    assert!(
        nonspatial
            .iter()
            .all(|item| item["label"] != "world-position")
    );

    let local = format!(
        "component Marker inherits Model3D {{}}\n{}",
        spatial.replace("marker := Node3D", "marker := Marker")
    );
    assert!(
        complete_at(&local)
            .iter()
            .any(|item| item["label"] == "world-position")
    );
    let uri = fixture_uri("poses/main.xr");
    let marker = fixture_uri("poses/marker.xr");
    let helper = fixture_uri("poses/base.xr");
    let imported = format!(
        "import {{ Marker }} from \"marker.xr\";\n{}",
        spatial.replace("marker := Node3D", "marker := Marker")
    );
    let workspace = completion::Workspace::new(
        &uri,
        [
            (
                marker.as_str(),
                "import { Base } from \"base.xr\"; export component Marker inherits Base {}",
            ),
            (helper.as_str(), "export component Base inherits Model3D {}"),
        ]
        .into_iter(),
    )
    .unwrap();
    assert!(
        complete_in(&imported, Some(&workspace))
            .iter()
            .any(|item| item["label"] == "world-position" && item["detail"] == "read-only point3d")
    );
}

#[test]
fn punctual_falloff_completes_for_spatial_and_record_lights() {
    let spatial = "component App inherits Window { SceneView3D { Light3D { FIELD| } } }";
    let record = r#"
        struct Lamp { constant-fade: float, linear-fade: float, quadratic-fade: float }
        component App inherits Window {
            SceneView3D { lights: [Lamp { FIELD| }]; }
        }
    "#;
    let imported = r#"
        struct Lamp { node: string, constant-fade: float, linear-fade: float, quadratic-fade: float }
        component App inherits Window {
            SceneView3D { Model3D { imported-light-overrides: [Lamp { FIELD| }]; } }
        }
    "#;
    for source in [spatial, record, imported] {
        for (prefix, field) in [
            ("constant-f", "constant-fade"),
            ("linear-f", "linear-fade"),
            ("quadratic-f", "quadratic-fade"),
        ] {
            let items = complete_at(&source.replace("FIELD", prefix));
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == field && item["detail"] == "float"),
                "{source}: {items:?}"
            );
        }
    }
}

#[test]
fn shadow_filter_completes_in_scene_light_records() {
    let source = r#"
        struct Lamp { ambient-color: color, shadow-filter: string, shadow-sampling: string, shadow-radius: float, shadow-strength: float, shadow-world-radius: float }
        component App inherits Window {
            SceneView3D { lights <- [Lamp { shadow-filter: "pcf|" }]; }
        }
    "#;
    let items = complete_at(source);
    for name in ["pcf4", "pcf8", "pcf16", "pcf32", "pcf64"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let contact = complete_at(&source.replace("pcf|", "pcs|"));
    assert!(
        contact.iter().any(|item| item["label"] == "pcss"),
        "{contact:?}"
    );
    let ambient = complete_at(&source.replace("shadow-filter: \"pcf|\"", "ambient-c|"));
    assert!(
        ambient
            .iter()
            .any(|item| item["label"] == "ambient-color" && item["detail"] == "color"),
        "{ambient:?}"
    );
    let fields = complete_at(&source.replace("shadow-filter: \"pcf|\"", "shadow-r|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "shadow-radius" && item["detail"] == "float"),
        "{fields:?}"
    );
    let sampling =
        complete_at(&source.replace("shadow-filter: \"pcf|\"", "shadow-sampling: \"blu|\""));
    assert!(
        sampling.iter().any(|item| item["label"] == "blue-noise"),
        "{sampling:?}"
    );
    let fields = complete_at(&source.replace("shadow-filter: \"pcf|\"", "shadow-w|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "shadow-world-radius" && item["detail"] == "float"),
        "{fields:?}",
    );
}

#[test]
fn shadow_debug_flags_complete_as_viewport_booleans() {
    let items = complete_at("component App inherits Window { SceneView3D { shadow-| } }");
    for suffix in [
        "debug-cascades",
        "debug-light-volumes",
        "debug-casters",
        "debug-receivers",
        "debug-intersections",
        "freeze-camera",
    ] {
        let name = format!("shadow-{suffix}");
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "bool"),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn viewport_scissor_completes_property_and_rect_fields() {
    let items = complete_at("component App inherits Window { SceneView3D { scissor-r| } }");
    assert!(
        items.iter().any(|item| item["label"] == "scissor-rect"
            && item["detail"] == r#"record<"SceneScissorRect">"#),
        "{items:?}"
    );
    let fields = complete_at(
        r#"
        struct Region { x: length, y: length, width: length, height: length }
        component App inherits Window { SceneView3D { scissor-rect: Region { x: 0px, wid| }; } }
    "#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "width" && item["detail"] == "length"),
        "{fields:?}"
    );
}

#[test]
fn depth_controls_complete_as_viewport_booleans() {
    let items = complete_at("component App inherits Window { SceneView3D { depth-| } }");
    let outside = complete_at("component App inherits Window { Rectangle { depth-| } }");
    for name in ["depth-test", "depth-prepass"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "bool"),
            "{items:?}"
        );
        assert!(outside.iter().all(|item| item["label"] != name));
    }
}

#[test]
fn wireframe_completes_as_a_viewport_boolean() {
    let items = complete_at("component App inherits Window { SceneView3D { debug-w| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "debug-wireframe" && item["detail"] == "bool"),
        "{items:?}"
    );
    let outside = complete_at("component App inherits Window { Rectangle { debug-w| } }");
    assert!(
        outside
            .iter()
            .all(|item| item["label"] != "debug-wireframe")
    );
}

#[test]
fn transparency_methods_complete_on_the_viewport() {
    let fields = complete_at("component App inherits Window { SceneView3D { oit-m| } }");
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "oit-method" && item["detail"] == "string"),
        "{fields:?}"
    );
    let items =
        complete_at(r#"component App inherits Window { SceneView3D { oit-method <- "|"; } }"#);
    for (name, _) in xrack_parser::builtins::SCENE_OIT_METHODS {
        assert!(
            items.iter().any(|item| item["label"] == *name),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn bloom_control_properties_and_modes_complete_on_the_viewport() {
    let fields = complete_at("component App inherits Window { SceneView3D { bloom-| } }");
    for (field, ty) in [
        ("bloom-blend-mode", "string"),
        ("bloom-level-mask", "int"),
        ("bloom-soft-knee", "float"),
        ("bloom-hdr-scale", "float"),
        ("bloom-hdr-max", "float"),
        ("bloom-bleed", "float"),
        ("bloom-high-quality", "bool"),
        ("bloom-bicubic-upscale", "bool"),
    ] {
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{field}: {fields:?}"
        );
    }
    let items =
        complete_at(r#"component App inherits Window { SceneView3D { bloom-blend-mode <- "| } }"#);
    for (name, _) in xrack_parser::builtins::SCENE_BLOOM_BLEND_MODES {
        assert!(
            items.iter().any(|item| item["label"] == *name),
            "{name}: {items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        SceneView3D { bloom: true; bloom-blend-mode: "soft-light"; bloom-level-mask: 17; }
    }"#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.get(URI).is_none_or(Vec::is_empty),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn shadow_atlas_precision_completes_as_a_property_and_string_value() {
    let property = complete_at("component App inherits Window { SceneView3D { shadow-map-p| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "shadow-map-precision")
    );
    let values = complete_at(
        r#"component App inherits Window { SceneView3D { shadow-map-precision <- "dep|"; } }"#,
    );
    for value in ["depth16", "depth32"] {
        assert!(
            values.iter().any(|item| item["label"] == value),
            "{values:?}"
        );
    }
    let light = complete_at(
        r#"
        struct Lamp { shadow-map-precision: string }
        component App inherits Window { SceneView3D { lights <- [Lamp { shadow-map-precision: "|"}]; } }
    "#,
    );
    for value in ["depth16", "depth32", "inherit"] {
        assert!(light.iter().any(|item| item["label"] == value), "{light:?}");
    }
}

#[test]
fn shadow_projection_fields_complete_inside_typed_light_rows() {
    let source = r#"
        struct Lamp {
            shadow-map-far: float, shadow-map-size: int, shadow-cascades: int, shadow-lock-texels: bool,
            shadow-split-1: float, shadow-split-2: float, shadow-split-3: float,
            shadow-split-balance: float, shadow-cascade-blend: float,
        }
        component App inherits Window { SceneView3D { lights: [Lamp { shadow-| }]; } }
    "#;
    let items = complete_at(source);
    for (name, ty) in [
        ("shadow-map-far", "float"),
        ("shadow-map-size", "int"),
        ("shadow-cascades", "int"),
        ("shadow-lock-texels", "bool"),
        ("shadow-split-1", "float"),
        ("shadow-split-2", "float"),
        ("shadow-split-3", "float"),
        ("shadow-split-balance", "float"),
        ("shadow-cascade-blend", "float"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
    let viewport = complete_at("component App inherits Window { SceneView3D { shadow-map-| } }");
    assert!(
        viewport
            .iter()
            .all(|item| item["label"] != "shadow-map-far")
    );
}

#[test]
fn light_scope_completes_and_navigates_unique_model_nodes() {
    const SOURCE: &str = r#"
        struct Actor { id: string, mesh: string, lod-of: string }
        struct Light { scope: string }
        component App inherits Window {
            property <[Actor]> models: [
                Actor { id: "left-wing", mesh: "", lod-of: "" },
                Actor { id: "left-dupe", mesh: "", lod-of: "" },
                Actor { id: "left-dupe", mesh: "", lod-of: "" },
                Actor { id: "left-lod", mesh: "", lod-of: "left-wing" },
                Actor { id: "right-wing", mesh: "", lod-of: "" },
            ];
            SceneView3D {
                model <- root.models;
                lights <- [Light { scope: "le|" }];
            }
            SceneView3D {
                model <- [Actor { id: "left-other", mesh: "", lod-of: "" }];
            }
        }
    "#;
    let items = complete_at(SOURCE);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "left-wing");
    assert_eq!(items[0]["textEdit"]["newText"], "left-wing");
    let uri = "file:///light-scope.xr";
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &SOURCE.replace("le|", "le|ft-wing"),
            None
        ),
        location_at(
            uri,
            &SOURCE
                .replace("le|", "left-wing")
                .replacen("id: \"left-wing", "id: \"|left-wing", 1),
            "left-wing"
        ),
    );
    assert!(
        request_at(
            "textDocument/definition",
            uri,
            &SOURCE.replace("le|", "le|ft-dupe"),
            None
        )
        .is_null()
    );
    let fields = complete_at(&SOURCE.replace("scope: \"le|\"", "sc|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "scope" && item["detail"] == "string")
    );
}

#[test]
fn environment_orientation_and_probe_rotation_complete() {
    let properties = complete_at("component App inherits Window { SceneView3D { environment-| } }");
    for property in [
        "environment-pitch",
        "environment-roll",
        "environment-horizon",
    ] {
        assert!(
            properties.iter().any(|item| item["label"] == property),
            "{properties:?}"
        );
    }
    let record = complete_at(
        r#"
        struct Probe { position: point3d, box-size: vector3d, pitch: float, roll: float }
        component App inherits Window {
            SceneView3D { reflection-probes: [Probe { position: Point3D.new(0, 0, 0), pi| }]; }
        }
    "#,
    );
    assert!(
        record
            .iter()
            .any(|item| item["label"] == "pitch" && item["detail"] == "float"),
        "{record:?}"
    );
}

#[test]
fn independent_skybox_completes_resource_and_transform_properties() {
    let items = complete_at("component App inherits Window { SceneView3D { skybox-| } }");
    for name in [
        "skybox-source",
        "skybox-texture",
        "skybox-sky",
        "skybox-yaw",
        "skybox-pitch",
        "skybox-roll",
        "skybox-intensity",
        "skybox-blur",
    ] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn procedural_sky_completes_property_and_structural_fields() {
    let items = complete_at("component App inherits Window { SceneView3D { environment-s| } }");
    assert!(items.iter().any(|item| item["label"] == "environment-sky"));
    let fields = complete_at(
        r#"
        struct Sky { sky-top-color: color, sun-latitude: float, sun-longitude: float }
        component App inherits Window {
            SceneView3D { environment-sky: Sky { sky-top-color: #acf, sun-la| }; }
        }
    "#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "sun-latitude" && item["detail"] == "float"),
        "{fields:?}"
    );
    let fields = complete_at(
        "struct Sky { shader: string, shader-parameters: vector3d } component App inherits Window {
           SceneView3D { skybox-sky: Sky { shader-pa| } }
        }",
    );
    assert!(
        fields
            .iter()
            .any(|item| { item["label"] == "shader-parameters" && item["detail"] == "vector3d" })
    );
    let invalid = r#"struct Sky { shader: int } component App inherits Window {
        SceneView3D { environment-sky: Sky { shader: 1 }; }
    }"#;
    assert!(
        analysis::analyze(URI, invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("shader") && message.contains("string"))
            })
    );
    let frames = complete_at(
        "struct Sky { ibl-render-frames: int } component App inherits Window {
            SceneView3D { environment-sky: Sky { ibl-render-f| } }
        }",
    );
    assert!(
        frames
            .iter()
            .any(|item| { item["label"] == "ibl-render-frames" && item["detail"] == "int" })
    );
    let modes = complete_at(
        r#"struct Sky { skybox-mode: string } component App inherits Window {
            SceneView3D { skybox-sky: Sky { skybox-mode: "screen-space-|" }; }
        }"#,
    );
    for mode in [
        "screen-space-full",
        "screen-space-half",
        "screen-space-quarter",
    ] {
        assert!(modes.iter().any(|item| item["label"] == mode), "{modes:?}");
    }
    let textures = complete_at(
        "struct Input { texture: string } struct Sky { shader-textures: [Input] }
        component App inherits Window { SceneView3D { environment-sky: Sky { shader-tex| }; } }",
    );
    assert!(
        textures
            .iter()
            .any(|item| item["label"] == "shader-textures")
    );
    let uniforms = complete_at(
        "struct Uniforms { sky-gain: float } struct Sky { shader-uniforms: Uniforms }
        component App inherits Window { SceneView3D { skybox-sky: Sky { shader-uni| }; } }",
    );
    assert!(
        uniforms
            .iter()
            .any(|item| item["label"] == "shader-uniforms")
    );
    let invalid_uniform = r#"struct Uniforms { gain: string }
        struct Sky { shader-uniforms: Uniforms }
        component App inherits Window {
            SceneView3D { environment-sky: Sky { shader-uniforms: Uniforms { gain: "" } }; }
        }"#;
    assert!(
        analysis::analyze(URI, invalid_uniform, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"].as_str().is_some_and(|message| {
                    message.contains("sky uniform `gain`") && message.contains("string")
                })
            })
    );
    let invalid_texture = r#"struct Input { data: string }
        struct Sky { shader-textures: [Input] }
        component App inherits Window {
            SceneView3D { environment-sky: Sky { shader-textures: [Input { data: "" }] }; }
        }"#;
    assert!(
        analysis::analyze(URI, invalid_texture, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"].as_str().is_some_and(|message| {
                    message.contains("sky shader texture") && message.contains("texturedata3d")
                })
            })
    );
}

#[test]
fn declared_lightmaps_complete_typed_fields_and_bake_values() {
    let fields = complete_at("component Room inherits SceneView3D { Model3D { | } }");
    for (name, ty) in [
        ("lightmap", "image"),
        ("lightmap-mode", "string"),
        ("bake-role", "string"),
        ("lightmap-size", "int"),
        ("lightmap-texels-per-unit", "float"),
        ("lightmap-u", "float"),
        ("lightmap-v", "float"),
        ("lightmap-width", "float"),
        ("lightmap-height", "float"),
        ("lightmap-intensity", "float"),
    ] {
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}"
        );
    }
    for (part, value) in [
        (r#"lightmap-mode: "mi|xed";"#, "mixed"),
        (r#"bake-role: "rece|iver";"#, "receiver"),
        (r#"bake-role: "con|tributor";"#, "contributor"),
    ] {
        let items = complete_at(&format!(
            "component Room inherits SceneView3D {{ Model3D {{ {part} }} }}"
        ));
        assert!(items.iter().any(|item| item["label"] == value), "{items:?}");
    }
    let source = r#"
        export component Room inherits Window {
            property <image> atlas;
            SceneView3D { Model3D {
                bake-role: "receiver"; lightmap-size: 24;
                lightmap <- root.atlas; lightmap-mode: "mixed"; lightmap-width: 0.25;
            } }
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
    let invalid = source.replace("lightmap-size: 24", "lightmap-size: true");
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
fn declared_fog_volume_completes_component_and_volume_settings() {
    let items = complete_at("component Rig inherits SceneView3D { FogVol| }");
    assert!(
        items.iter().any(|item| item["label"] == "FogVolume3D"),
        "{items:?}"
    );
    for source in [
        r#"component Rig inherits SceneView3D { FogVolume3D { fog-shape: "sp|here"; } }"#,
        r#"component Fog inherits FogVolume3D { fog-shape <- "sp|"#,
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == "sphere"),
            "{source}: {items:?}"
        );
    }
    let items = complete_at("component Rig inherits SceneView3D { FogVolume3D { | } }");
    for (name, ty) in [
        ("size", "vector3d"),
        ("density", "float"),
        ("fog-height-enabled", "bool"),
        ("fog-noise-offset", "vector3d"),
    ] {
        let exists = items
            .iter()
            .any(|item| item["label"] == name && item["detail"] == ty);
        assert!(exists, "{name}: {items:?}");
    }
    assert!(!items.iter().any(|item| item["label"] == "parent-node"));
    let attached =
        complete_at("component Rig inherits SceneView3D { Model3D { FogVolume3D { par| } } }");
    assert!(attached.iter().any(|item| item["label"] == "parent-node"));
}

#[test]
fn reflection_probe3d_completes_capture_settings_on_direct_nodes() {
    for (source, expected) in [
        (
            r#"component Rig inherits SceneView3D {
            ReflectionProbe3D { refresh-mode: "first-f|rame"; }
        }"#,
            "first-frame",
        ),
        (
            r#"component Rig inherits SceneView3D { ReflectionProbe3D { time-slicing <- "indi|"#,
            "individual-faces",
        ),
        (
            r#"component Probe inherits ReflectionProbe3D { time-slicing: "all-|"; }"#,
            "all-faces-at-once",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == expected),
            "{items:?}"
        );
    }
    let properties =
        complete_at("component Rig inherits SceneView3D { ReflectionProbe3D { capture-| } }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "capture-revision" && item["detail"] == "int")
    );
}

#[test]
fn light3d_completes_lighting_settings_and_scoped_paths() {
    for (member, expected) in [
        (r#"kind: "sp|";"#, "spot"),
        (r#"shadow-filter <- "pcf1|";"#, "pcf16"),
        (r#"shadow-filter <- "pcs|";"#, "pcss"),
        (r#"shadow-sampling: "blu|";"#, "blue-noise"),
        (r#"shadow-map-precision: "in|";"#, "inherit"),
        (r#"bake-mode: "ind|"#, "indirect"),
    ] {
        let source = format!("component Scene inherits SceneView3D {{ Light3D {{ {member} }} }}");
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{source}: {items:?}"
        );
    }
    let properties = complete_at("component Scene inherits SceneView3D { Light3D { | } }");
    for (property, ty) in [
        ("scope", "string"),
        ("ambient-color", "color"),
        ("shadow-strength", "float"),
        ("shadow-map-size", "int"),
        ("shadow-lock-texels", "bool"),
        ("shadow-split-3", "float"),
        ("bake-mode", "string"),
    ] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == property && item["detail"] == ty),
            "{property}"
        );
    }
    let source = r#"component Scene inherits Window {
        SceneView3D {
            rig := Node3D { ground := Model3D {} }
            Light3D { scope <- "rig/gr|"; }
        }
        SceneView3D { rig := Node3D { group := Node3D {} } }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "rig/ground");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("gr|", "gr|ound"),
            None
        ),
        location_at(
            URI,
            &source
                .replace("gr|", "ground")
                .replace("ground :=", "|ground :="),
            "ground"
        ),
    );
}
