use crate::*;

#[test]
fn named_capture_subpasses_require_typed_fields_and_inherit_the_projection() {
    let source = r#"
        struct Region { x: float, y: float, width: float, height: float }
        struct State { depth-write: bool }
        struct Segment { renderables: string, pipeline-state: State }
        struct Feed { name: string, subpasses: [Segment] }
        export component Demo inherits Window {
            in property <[Feed]> feeds;
            SceneView3D { scene-captures <- root.feeds; }
        }
    "#;
    compile(source, "capture-stages.xr").expect("valid subpass schema");
    let invalid = source.replace("subpasses: [Segment]", "subpasses: int");
    assert!(
        compile(&invalid, "capture-stages.xr")
            .err()
            .expect("invalid capture stage")
            .contains("record")
    );
    let invalid = source.replace("depth-write: bool", "viewport: Region");
    assert!(
        compile(&invalid, "capture-stages.xr")
            .err()
            .expect("invalid capture stage")
            .contains("use the parent viewport and scissor")
    );
}

#[test]
fn named_capture_attachment_blends_require_typed_rows_and_one_constant() {
    let source = r#"
        struct Blend { attachment: string, write-mask: int }
        struct State { target-blends: [Blend], blend-constant: color }
        struct Feed { name: string, pipeline-state: State }
        export component Demo inherits Window {
            in property <[Feed]> feeds;
            SceneView3D { scene-captures <- root.feeds; }
        }
    "#;
    compile(source, "capture-attachment-blends.xr").expect("valid attachment blend schema");
    for (field, replacement, expected) in [
        (
            "target-blends: [Blend]",
            "target-blends: int",
            "requires a record list",
        ),
        ("attachment: string", "attachment: int", "attachment"),
        ("write-mask: int", "write-mask: float", "write-mask"),
        (
            "blend-constant: color",
            "blend-constant: float",
            "blend-constant",
        ),
        (
            "write-mask: int",
            "write-mask: int, constant: color",
            "uses a shared pipeline blend-constant",
        ),
    ] {
        let invalid = source.replace(field, replacement);
        let error = compile(&invalid, "capture-attachment-blends.xr")
            .err()
            .expect("invalid attachment blend schema");
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn capture_effects_require_a_typed_effect_list() {
    let scalar = r#"
        struct Feed { name: string, effects: int }
        component App inherits Window { SceneView3D { scene-captures: [Feed { name: "pass", effects: 1 }]; } }
    "#;
    assert!(
        analyze(scalar)
            .unwrap_err()
            .contains("3D capture effects requires a record list")
    );
    let bad_shader = r#"
        struct Effect { shader: int }
        struct Feed { name: string, effects: [Effect] }
        component App inherits Window { SceneView3D { scene-captures: [Feed { name: "pass", effects: [Effect { shader: 1 }] }]; } }
    "#;
    assert!(
        analyze(bad_shader)
            .unwrap_err()
            .contains("requires a string field named `shader`")
    );

    let raw = lower(
        r#"
        struct Effect { shader: string }
        struct Feed { name: string, effects: [Effect] }
        component App inherits Window { SceneView3D { scene-captures: [Feed { name: "pass", effects: [Effect { shader: "" }] }]; } }
        "#,
        "named-effect-schema.xr",
    );
    let renamed = raw.replacen(r"\22name\22:\22shader\22", r"\22name\22:\22source\22", 1);
    assert_ne!(raw, renamed);
    let error = mlir::Module::parse(&renamed).unwrap_err();
    assert!(
        error.contains("3D effect passes requires a string field named shader"),
        "{error}"
    );
}

#[test]
fn capture_native_extensions_require_strings_and_an_integer_revision() {
    let valid = r#"
        struct Feed { name: string, render-extensions: [string], render-extension-revision: int }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed {
                name: "native", render-extensions: ["app/sample"], render-extension-revision: 0,
            }]; }
        }
    "#;
    analyze(valid).unwrap();
    let wrong_list = valid
        .replace("render-extensions: [string]", "render-extensions: string")
        .replace(
            r#"render-extensions: ["app/sample"]"#,
            r#"render-extensions: "app/sample""#,
        );
    assert!(
        analyze(&wrong_list)
            .unwrap_err()
            .contains("render-extensions")
    );
    let wrong_revision = valid
        .replace(
            "render-extension-revision: int",
            "render-extension-revision: string",
        )
        .replace(
            "render-extension-revision: 0",
            r#"render-extension-revision: "0""#,
        );
    assert!(
        analyze(&wrong_revision)
            .unwrap_err()
            .contains("render-extension-revision")
    );

    let raw = lower(
        &wrong_list.replace("render-extensions", "custom-renderer"),
        "capture-extension-schema.xr",
    );
    let broken = raw.replace("custom-renderer", "render-extensions");
    assert_ne!(raw, broken);
    let error = mlir::Module::parse(&broken).unwrap_err();
    assert!(
        error.contains("3D scene captures") && error.contains("render-extensions"),
        "{error}"
    );
}

#[test]
fn system_tray_icon_is_a_windowless_root_with_typed_native_menu_inputs() {
    let source = r#"export component Tray inherits SystemTrayIcon {
        in property <image> artwork;
        icon <- root.artwork;
        tooltip <- "XRack tray";
        icon-template <- true;
        visible <- true;
        clicked() => { }
        open := Action { text <- "Open"; }
        Menu {
            MenuItem { action <- open; }
            Menu { title <- "Details"; MenuItem { text <- "Status"; enabled <- false; } }
        }
    }"#;
    let output = compile(source, "system-tray.xr").unwrap();
    assert!(output.mlir.contains("SystemTrayIcon"));
    assert!(output.mlir.contains("\"xr.action_ref\""));
    compile(
        "export component ClickTray inherits SystemTrayIcon { clicked() => { } }",
        "click-tray.xr",
    )
    .unwrap();
    for (from, to, expected) in [
        ("icon-template <- true", "icon-template: 1", "type mismatch"),
        ("Menu {\n", "Menu {} Menu {\n", "at most one Menu"),
        ("Menu {\n", "if true : Menu {\n", "optional static Menu"),
        ("Menu {\n", "Rectangle {} Menu {\n", "optional static Menu"),
    ] {
        let error = compile(&source.replacen(from, to, 1), "system-tray.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let nested = format!("{source}\ncomponent Host inherits Window {{ Tray {{}} }}");
    assert!(
        compile(&nested, "embedded-tray.xr")
            .err()
            .unwrap()
            .contains("top-level component")
    );
}

#[test]
fn combine_accepts_only_prepared_scenes_and_lowers_to_the_shared_cache() {
    let source = r#"component Demo inherits Window {
        in property <scenemodel3d> shared;
        in property <scenemodel3d> local;
        out property <scenemodel3d> result: Scene3D.combine(root.shared, root.local);
        SceneView3D { model: root.result; }
    }"#;
    let compiled = compile(source, "combine.xr").unwrap();
    assert!(compiled.mlir.contains("combine-3d"));
    assert!(compiled.rust.to_string().contains("combine_scenes"));
    let invalid = source.replace("root.shared, root.local", "root.shared, 42");
    assert!(analyze(&invalid).unwrap_err().contains("scenemodel3d"));

    let raw = lower(source, "combine.xr");
    let empty_local = raw.replace(
        r#""xr.read"() <{owner = "root", value = "local"}> : () -> !xr.scenemodel3d"#,
        r#""xr.literal"() <{value = ""}> : () -> !xr.scenemodel3d"#,
    );
    assert_ne!(raw, empty_local);
    let optimized = mlir::process(&empty_local).unwrap().to_mlir();
    assert!(!optimized.contains("combine-3d"));
}

#[test]
fn imported_node_overrides_have_verified_light_and_camera_schemas() {
    let source = r#"
        struct Edit { node: string, enabled: bool, intensity-multiplier: float, tint: color, casts-shadow: bool }
        struct Lens { node: string, camera-fov: float, camera-far: float, camera-reverse-depth: bool }
        struct Actor {
            id: string, mesh: string, color: color, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            imported-light-overrides: [Edit], imported-camera-overrides: [Lens]
        }
        export component Demo inherits Window {
            in property <[Actor]> rows;
            SceneView3D { model <- root.rows; }
        }
    "#;
    let compiled = compile(source, "imported-lights.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("prepare_imported_node_overrides")
    );
    assert!(compiled.rust.to_string().contains("ImportedCameraOverride"));
    let invalid_clip = source.replace("camera-far: float", "camera-far: length");
    assert!(analyze(&invalid_clip).unwrap_err().contains("camera-far"));
    let wrong = source.replace(
        "intensity-multiplier: float",
        "intensity-multiplier: length",
    );
    assert!(
        analyze(&wrong)
            .unwrap_err()
            .contains("intensity-multiplier")
    );
    let raw = lower(source, "imported-lights.xr");
    let wrong = raw.replace(
        r#"\22tint\22,\22ty\22:\22color\22"#,
        r#"\22tint\22,\22ty\22:\22int\22"#,
    );
    assert_ne!(raw, wrong);
    assert!(
        mlir::process(&wrong)
            .unwrap_err()
            .contains("imported-light-overrides")
    );
    let wrong_clip = raw.replace(
        r#"\22camera-far\22,\22ty\22:\22float\22"#,
        r#"\22camera-far\22,\22ty\22:\22length\22"#,
    );
    assert_ne!(raw, wrong_clip);
    assert!(
        mlir::process(&wrong_clip)
            .unwrap_err()
            .contains("imported-camera-overrides")
    );
}

#[test]
fn scene_instance_ranges_validate_and_reach_the_rust_backend() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, color: color,
            x: float, y: float, z: float, scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float,
            instance-start-index: int, instance-count-override: int,
        }
        export component Demo inherits Window {
            in property <[Actor]> rows;
            SceneView3D { model <- root.rows; }
        }
    "#;
    let compiled = compile(source, "instance-range.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("instance_start_index : object . instance_start_index")
    );
    let wrong = source.replace("instance-start-index: int", "instance-start-index: float");
    assert!(
        analyze(&wrong)
            .unwrap_err()
            .contains("instance-start-index")
    );
    let raw = lower(source, "instance-range.xr");
    let wrong = raw.replace(
        r#"\22instance-start-index\22,\22ty\22:\22int\22"#,
        r#"\22instance-start-index\22,\22ty\22:\22float\22"#,
    );
    assert_ne!(raw, wrong);
    assert!(
        mlir::process(&wrong)
            .unwrap_err()
            .contains("instance-start-index")
    );
}

#[test]
fn world_distance_lod_settings_validate_and_lower_to_paint() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, color: color,
            x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float,
            lod-of: string, lod-min-distance: float
        }
        export component Demo inherits Window {
            in property <[Actor]> rows;
            in property <float> fade: 2;
            SceneView3D { model <- root.rows; lod-fade-distance <- root.fade; }
        }
    "#;
    let compiled = compile(source, "distance-lod.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("lod_min_distance : object . lod_min_distance")
    );
    assert!(compiled.mlir.lines().any(|line| {
        line.contains("lod-fade-distance") && line.contains("xr.update_effect = \"paint\"")
    }));
    let invalid = source.replace("lod-min-distance: float", "lod-min-distance: length");
    assert!(analyze(&invalid).unwrap_err().contains("lod-min-distance"));
    let raw = lower(source, "distance-lod.xr");
    let invalid = raw.replace(
        r#"\22lod-min-distance\22,\22ty\22:\22float\22"#,
        r#"\22lod-min-distance\22,\22ty\22:\22length\22"#,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("lod-min-distance")
    );
}

#[test]
fn static_texture_preloads_validate_and_keep_the_paint_only_plan() {
    let source = r#"
        struct Texture { texture: string, data: texturedata2d, volume-data: texturedata3d }
        export component Demo inherits Window {
            in property <[Texture]> pending;
            preload-textures <- root.pending;
            SceneView3D { preload-textures <- root.pending; }
        }
    "#;
    let compiled = compile(source, "preload-textures.xr").unwrap();
    assert_eq!(
        compiled
            .mlir
            .lines()
            .filter(|line| {
                line.contains("preload-textures") && line.contains("xr.update_effect = \"paint\"")
            })
            .count(),
        2
    );
    assert!(compiled.rust.to_string().contains("PreloadTextures :: new"));
    let invalid = source.replace("texture: string", "texture: int");
    assert!(analyze(&invalid).unwrap_err().contains("texture preload"));
    let raw = lower(source, "preload-textures.xr");
    let invalid = raw.replace(
        r#"\22volume-data\22,\22ty\22:\22texturedata3d\22"#,
        r#"\22volume-data\22,\22ty\22:\22int\22"#,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("preload-textures")
    );
}

#[test]
fn scene_look_at_fields_keep_types_on_the_prepared_scene_path() {
    let source = r#"struct Actor {
        id: string, mesh: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, look-at: string, look-at-up: vector3d,
    }
    component Demo inherits Window {
        in property <[Actor]> actors;
        SceneView3D { model: Scene3D.prepare(root.actors); }
    }"#;
    let compiled = compile(source, "scene-look-at.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("aim_target : & object . look_at")
    );
    let invalid = source.replace("look-at-up: vector3d", "look-at-up: point3d");
    let error = analyze(&invalid).unwrap_err();
    assert!(
        error.contains("look-at-up") && error.contains("vector3d"),
        "{error}"
    );
    let raw = lower(source, "scene-look-at.xr");
    let invalid = raw.replace(
        r#"\22look-at\22,\22ty\22:\22string\22"#,
        r#"\22look-at\22,\22ty\22:\22int\22"#,
    );
    assert_ne!(raw, invalid);
    let error = mlir::process(&invalid).unwrap_err();
    assert!(
        error.contains("look-at") && error.contains("string"),
        "{error}"
    );
}

#[test]
fn material_light_probe_is_a_typed_environment_resource_key() {
    let source = r#"struct Style { light-probe: string }
    struct Actor {
        id: string, mesh: string, material: Style, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float,
        yaw: float, pitch: float, roll: float, color: color,
    }
    component Demo inherits Window {
        in property <[Actor]> actors;
        SceneView3D { model <- Scene3D.prepare(root.actors); }
    }"#;
    let compiled = compile(source, "material-light-probe.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("__xr_environment (& __style . light_probe)")
    );
    let error = analyze(&source.replace("light-probe: string", "light-probe: bool")).unwrap_err();
    assert!(
        error.contains("light-probe") && error.contains("string"),
        "{error}"
    );
    let raw = lower(source, "material-light-probe.xr");
    let invalid = raw.replace(
        r"\22light-probe\22,\22ty\22:\22string\22",
        r"\22light-probe\22,\22ty\22:\22bool\22",
    );
    assert_ne!(raw, invalid);
    let error = mlir::process(&invalid).unwrap_err();
    assert!(
        error.contains("light-probe") && error.contains("string"),
        "{error}"
    );
}

#[test]
fn lod_switch_is_preserved_and_type_checked_in_prepared_scenes() {
    let source = r#"struct DetailRow {
        id: string, mesh: string, parent: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float,
        roll: float, color: color, lod-switch: bool, lod-min-distance: float,
    }
    component Demo inherits Window {
        in property <[DetailRow]> rows;
        SceneView3D { model <- Scene3D.prepare(root.rows); }
    }"#;
    let result = compile(source, "subtree-lod.xr").unwrap();
    assert!(
        result
            .rust
            .to_string()
            .contains("lod_switch : object . lod_switch")
    );
    let error = analyze(&source.replace("lod-switch: bool", "lod-switch: float")).unwrap_err();
    assert!(
        error.contains("lod-switch") && error.contains("bool"),
        "{error}"
    );
    let raw = lower(source, "subtree-lod.xr");
    let invalid = raw.replace(
        r"\22lod-switch\22,\22ty\22:\22bool\22",
        r"\22lod-switch\22,\22ty\22:\22float\22",
    );
    assert_ne!(raw, invalid);
    let error = mlir::process(&invalid).unwrap_err();
    assert!(
        error.contains("lod-switch") && error.contains("bool"),
        "{error}"
    );
}

#[test]
fn axis_grid_fields_are_typed_on_the_scene_prepare_path() {
    let source = r#"struct Guide {
        shape: string, radius: float, segments: int,
        axis-lines: bool, grid-xy: bool, grid-xz: bool, grid-yz: bool,
    }
    struct Actor {
        id: string, geometry: Guide, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float,
        yaw: float, pitch: float, roll: float, color: color,
    }
    component Demo inherits Window {
        in property <[Actor]> actors;
        SceneView3D { model <- Scene3D.prepare(root.actors); }
    }"#;
    let compiled = compile(source, "axis-grid.xr").unwrap();
    let generated = compiled.rust.to_string();
    let raw = lower(source, "axis-grid.xr");
    for field in ["axis-lines", "grid-xy", "grid-xz", "grid-yz"] {
        assert!(generated.contains(&format!("object . geometry . {}", field.replace('-', "_"))));
        let error = analyze(&source.replace(&format!("{field}: bool"), &format!("{field}: int")))
            .unwrap_err();
        assert!(error.contains(field) && error.contains("bool"), "{error}");
        let invalid = raw.replace(
            &format!(r"\22{field}\22,\22ty\22:\22bool\22"),
            &format!(r"\22{field}\22,\22ty\22:\22int\22"),
        );
        assert_ne!(raw, invalid);
        let error = mlir::process(&invalid).unwrap_err();
        assert!(error.contains(field) && error.contains("bool"), "{error}");
    }
}

#[test]
fn scene_grid_bindings_are_typed_paint_updates() {
    let source = r#"component Demo inherits Window {
        in property <bool> enabled-grid: true;
        SceneView3D {
            scene-grid: root.enabled-grid;
            scene-grid-spacing: 2;
            scene-grid-height: -0.5;
            scene-grid-color: #9db8dcaa;
            scene-grid-axes: false;
        }
    }"#;
    let compiled = compile(source, "ground-grid.xr").unwrap();
    assert!(compiled.mlir.lines().any(|line| {
        line.contains("name = \"scene-grid\"") && line.contains("xr.update_effect = \"paint\"")
    }));
    let invalid = source.replace("scene-grid-axes: false", "scene-grid-axes: 1");
    assert!(analyze(&invalid).is_err());
    let raw = lower(source, "ground-grid.xr");
    let invalid = raw
        .replace("name = \"scene-grid-color\"", "name = \"ambient-color\"")
        .replace("name = \"scene-grid-axes\"", "name = \"scene-grid-color\"");
    assert_ne!(raw, invalid);
    assert!(mlir::process(&invalid).is_err());
}

#[test]
fn perspective_fov_axis_is_a_typed_scene_field() {
    let source = r#"struct Actor {
        id: string, mesh: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, camera-kind: string, camera-fov-axis: string,
    }
    component Demo inherits Window {
        in property <[Actor]> actors;
        SceneView3D { model: Scene3D.prepare(root.actors); }
    }"#;
    let compiled = compile(source, "fov-axis.xr").unwrap();
    assert!(compiled.rust.to_string().contains("with_fov_axis"));
    let invalid = source.replace("camera-fov-axis: string", "camera-fov-axis: int");
    let error = analyze(&invalid).unwrap_err();
    assert!(
        error.contains("camera-fov-axis") && error.contains("string"),
        "{error}"
    );
    let raw = lower(source, "fov-axis.xr");
    let invalid = raw.replace(
        r#"\22camera-fov-axis\22,\22ty\22:\22string\22"#,
        r#"\22camera-fov-axis\22,\22ty\22:\22int\22"#,
    );
    assert_ne!(raw, invalid);
    let error = mlir::process(&invalid).unwrap_err();
    assert!(
        error.contains("camera-fov-axis") && error.contains("string"),
        "{error}"
    );
}

#[test]
fn scene_view_active_camera_reads_are_typed_and_layout_observed() {
    let source = r#"component Demo inherits Window {
        view := SceneView3D { auto-camera: true; }
        out property <string> selected: view.active-camera();
        out property <int> selected-row: view.active-camera-row();
        out property <int> selected-node: view.active-camera-node();
        out property <bool> ready: view.has-active-camera();
    }"#;
    let compiled = compile(source, "active-camera.xr").unwrap();
    for (name, ty) in [
        ("active-camera", "string"),
        ("active-camera-row", "int"),
        ("active-camera-node", "int"),
        ("has-active-camera", "bool"),
    ] {
        assert!(
            compiled.mlir.lines().any(|line| {
                line.contains("xr.scene_view_query")
                    && line.contains(&format!("value = \"{name}\""))
                    && line.contains(&format!("-> !xr.{ty}"))
            }),
            "{name}"
        );
    }
    let invalid = source.replace("view.active-camera()", "view.active-camera(0)");
    assert!(
        analyze(&invalid)
            .unwrap_err()
            .contains("expected active-camera() -> string")
    );
    let raw = lower(source, "active-camera.xr")
        .replace("value = \"active-camera-row\"", "value = \"active-camera\"");
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("incorrect SceneView3D query signature")
    );
}

#[test]
fn scene_view_automatic_camera_is_a_boolean_paint_binding() {
    let source = r#"component App inherits Window {
        in property <bool> automatic: true;
        SceneView3D { auto-camera: root.automatic; }
    }"#;
    let compiled = compile(source, "auto-camera.xr").unwrap();
    assert!(compiled.mlir.lines().any(|line| {
        line.contains("name = \"auto-camera\"")
            && line.contains("xr.update_effect = \"paint\"")
            && line.contains("!xr.bool")
    }));
    let invalid = source.replace("auto-camera: root.automatic", "auto-camera: 1");
    assert!(analyze(&invalid).unwrap_err().contains("bool"));
    let other = source.replace("SceneView3D", "Rectangle");
    assert!(analyze(&other).unwrap_err().contains("auto-camera"));
}

#[test]
fn scene_view_texture_size_is_read_only_and_cannot_drive_its_allocation() {
    let source = r#"component Demo inherits Window {
        view := SceneView3D { width: 120px; texture-width: 64; }
        other := Rectangle { }
        out property <int> physical-width: view.effective-texture-width;
        out property <int> physical-height: view.effective-texture-height;
        callback sample() -> int;
        sample => { view.effective-texture-height }
    }"#;
    let compiled = compile(source, "texture-metrics.xr").unwrap();
    let rust = compiled.rust.to_string();
    assert!(rust.contains("with_scene_texture_size"));
    assert!(rust.contains(". scene_texture_size (0usize)"));
    assert!(rust.contains(". scene_texture_size (1usize)"));
    for (invalid, expected) in [
        (
            source.replace("texture-width: 64", "effective-texture-width: 64"),
            "read-only",
        ),
        (
            source.replace("texture-width: 64", "texture-width: root.physical-width"),
            "layout feedback",
        ),
        (
            source.replace(
                "texture-width: 64",
                "fixed-texture-size: root.physical-width > 0",
            ),
            "layout feedback",
        ),
        (
            source.replace(
                "view.effective-texture-width",
                "other.effective-texture-width",
            ),
            "effective-texture-width",
        ),
    ] {
        let error = analyze(&invalid).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "texture-metrics.xr");
    let malformed = raw.replace(
        "owner = \"view\", value = \"effective-texture-width\"",
        "owner = \"other\", value = \"effective-texture-width\"",
    );
    assert_ne!(raw, malformed);
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("requires a SceneView3D")
    );
}

#[test]
fn rectangle_shadows_keep_typed_brush_geometry_and_state_overrides() {
    let source = r#"export component Card inherits Window {
        in property <bool> lifted: false;
        panel := Rectangle {
            background <- #fff;
            drop-shadow-color <- #3154;
            drop-shadow-offset-x <- -4px;
            drop-shadow-offset-y <- 8px;
            drop-shadow-spread <- 2px;
            drop-shadow-blur <- 10px;
            inner-shadow-color <- #0008;
            inner-shadow-offset-x <- 2px;
            inner-shadow-offset-y <- 1px;
            inner-shadow-spread <- -1px;
            inner-shadow-blur <- 6px;
            animate drop-shadow-offset-y { duration: 80ms; }
        }
        states [ lift when root.lifted: { panel.drop-shadow-offset-y: 12px; } ]
    }"#;
    let compiled = compile(source, "shadows.xr").unwrap();
    for line in compiled.mlir.lines().filter(|line| {
        (line.contains("name = \"drop-shadow") || line.contains("name = \"inner-shadow"))
            && (line.contains("xr.bind") || line.contains("xr.state_set"))
    }) {
        let ty = if line.contains("shadow-color") {
            "!xr.color"
        } else {
            "!xr.length"
        };
        assert!(line.contains(ty), "{line}");
    }
    assert!(
        compiled
            .mlir
            .lines()
            .any(|line| line.contains("xr.state_set") && line.contains("drop-shadow-offset-y"))
    );
    let invalid = source.replace("inner-shadow-blur <- 6px", "inner-shadow-blur: true");
    assert!(
        compile(&invalid, "shadows.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source.replace("panel := Rectangle", "panel := Image");
    assert!(compile(&invalid, "shadows.xr").is_err());
    let invalid = lower(source, "shadows.xr").replace(
        "name = \"inner-shadow-color\"",
        "name = \"inner-shadow-spread\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect Rectangle shadow property type")
    );
}

#[test]
fn sound_effect_spatial_bindings_are_typed_and_lazy_in_aot() {
    let source = r#"
        export component App inherits Window {
            in property <bool> space: false;
            in property <point3d> emitter;
            chime := SoundEffect {
                source: "click.wav"; spatial <- root.space;
                position <- root.emitter; listener-position: Point3D.new(0, 0, 0);
                listener-right: Vector3D.new(1, 0, 0); distance-model: "linear";
                distance-cutoff: 10; directivity: 0.5;
            }
        }
    "#;
    let result = compile(source, "spatial-sound.xr").unwrap();
    let rust = result.rust.to_string();
    assert!(rust.contains("with_sound_spatial") && rust.contains(". then (||"));
    assert!(rust.contains("SoundDistanceModel :: named") && rust.contains("stereo_gains"));
    assert!(
        analyze(&source.replace("listener-right: Vector3D", "listener-right: Point3D")).is_err()
    );
    let wrong = result.mlir.replace(
        r#"name = "listener-position""#,
        r#"name = "emitter-forward""#,
    );
    assert_ne!(wrong, result.mlir);
    let error = mlir::process(&wrong).unwrap_err();
    assert!(
        error.contains("incorrect SoundEffect property or type"),
        "{error}"
    );
}

#[test]
fn calendar_ranges_expose_typed_highlight_bindings_and_day_cell_inputs() {
    let source = r#"
        export component App inherits Window {
            MonthGrid {
                highlight-start <- Date { year: 2024, month: 2, day: 27 };
                highlight-end <- Date { year: 2024, month: 3, day: 1 };
                DayCell { visible <- cell-in-range || cell-range-start || cell-range-end; }
            }
        }
    "#;
    let compiled = compile(source, "highlights.xr").unwrap();
    for name in [
        "highlight-start",
        "highlight-end",
        "cell-in-range",
        "cell-range-start",
        "cell-range-end",
    ] {
        assert!(compiled.mlir.contains(name), "{name}");
    }
    assert!(
        compile(
            &source.replace(
                "year: 2024, month: 2, day: 27",
                "year: true, month: 2, day: 27"
            ),
            "highlights.xr"
        )
        .is_err()
    );
    let raw = lower(
        r#"export component App inherits Window { MonthGrid { week-start <- 5; } }"#,
        "highlights.xr",
    );
    let raw = raw.replace(r#"name = "week-start""#, r#"name = "highlight-end""#);
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("calendar highlight endpoints require a Date")
    );
}

#[test]
fn custom_scene_effect_validates_and_embeds_imported_shader_assets() {
    let dir = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-scene-effect-{}", std::process::id()));
    let assets = dir.join("panels");
    std::fs::create_dir_all(&assets).unwrap();
    let entry = dir.join("app.xr");
    let panel = assets.join("panel.xr");
    let shader = assets.join("warm.wgsl");
    let source = r#"
        import { Panel } from "panels/panel.xr";
        export component Demo inherits Window { Panel {} }
    "#;
    std::fs::write(
        &panel,
        r#"export component Panel inherits SceneView3D {
            scene-effect <- @shader-url("warm.wgsl");
            scene-effect-strength <- 0.5;
        }"#,
    )
    .unwrap();
    let valid_shader = "fn scene_effect(uv: vec2<f32>) -> vec4<f32> { return scene_color(uv); }";
    std::fs::write(&shader, valid_shader).unwrap();
    let (rust, inputs) = xrack_compiler::compile_with_inputs(
        source,
        entry.to_str().unwrap(),
        None,
        Some(std::slice::from_ref(&shader)),
    )
    .unwrap();
    assert!(rust.to_string().contains(valid_shader));
    assert!(inputs.contains(&shader.canonicalize().unwrap()));
    for (shader_source, captures_surface) in [
        (
            "fn read(uv: vec2<f32>) -> vec4<f32> { return vec4(scene_surface(uv).normal, 1.0); } fn scene_effect(uv: vec2<f32>) -> vec4<f32> { return read(uv); }",
            true,
        ),
        (
            "fn unused(uv: vec2<f32>) -> vec4<f32> { return vec4(scene_surface(uv).normal, 1.0); } fn scene_effect(uv: vec2<f32>) -> vec4<f32> { return scene_color(uv); }",
            false,
        ),
    ] {
        std::fs::write(&shader, shader_source).unwrap();
        let result = compile(source, entry.to_str().unwrap()).unwrap();
        assert_eq!(
            result
                .rust
                .to_string()
                .contains("XRack effect needs opaque surfaces"),
            captures_surface,
        );
    }
    for (wgsl, uses_position) in [
        (
            "fn read(uv: vec2<f32>) -> vec4<f32> { let p = scene_buffer_world_position(0u, uv); return vec4(p.position, 1.0); } fn scene_effect(uv: vec2<f32>) -> vec4<f32> { return read(uv); }",
            true,
        ),
        (
            "fn unused(uv: vec2<f32>) -> vec4<f32> { return vec4(scene_buffer_world_position(0u, uv).position, 1.0); } fn scene_effect(uv: vec2<f32>) -> vec4<f32> { return scene_color(uv); }",
            false,
        ),
    ] {
        std::fs::write(&shader, wgsl).unwrap();
        let result = compile(source, entry.to_str().unwrap()).unwrap();
        assert_eq!(
            result
                .rust
                .to_string()
                .contains("XRack effect needs capture projection"),
            uses_position,
            "{wgsl}",
        );
    }
    let missing =
        xrack_compiler::compile_with_inputs(source, entry.to_str().unwrap(), None, Some(&[]))
            .unwrap_err()
            .to_string();
    assert!(
        missing.contains("not declared in xr_ui_library"),
        "{missing}"
    );
    std::fs::write(
        &shader,
        "fn scene_effect(uv: vec2<f32>) -> f32 { return scene_depth(uv); }",
    )
    .unwrap();
    let failed = compile(source, entry.to_str().unwrap())
        .err()
        .expect("invalid shader")
        .to_string();
    assert!(
        failed.contains("panel.xr") && failed.contains("warm.wgsl"),
        "{failed}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scene_effect_output_format_and_sampling_fields_have_string_types() {
    for (pass_format_type, fmt, filter_type, filter, diagnostic) in [
        (
            "bool",
            "false",
            "string",
            "\"nearest\"",
            "requires a string field named `output-format`",
        ),
        (
            "string",
            "\"rg16f\"",
            "int",
            "1",
            "optional string fields including `filter`, `wrap-u`, `wrap-v` and `wrap-w`",
        ),
    ] {
        let source = format!(
            r#"
            struct Buffer {{ name: string, filter: {filter_type} }}
            struct Pass {{ shader: string, output-format: {pass_format_type}, buffers: [Buffer] }}
            export component App inherits Window {{ SceneView3D {{
                scene-effects <- [Pass {{ shader: "", output-format: {fmt},
                    buffers: [Buffer {{ name: "field", filter: {filter} }}] }}];
            }} }}
        "#
        );
        let error = compile(&source, "formats.xr")
            .err()
            .expect("invalid effect record");
        assert!(error.contains(diagnostic), "{error}");
    }

    let source = r#"
        struct Buffer { name: string, max-anisotropy: float }
        struct Pass { shader: string, buffers: [Buffer] }
        export component App inherits Window { SceneView3D {
            scene-effects <- [Pass { shader: "", buffers: [Buffer { name: "field", max-anisotropy: 1.5 }] }];
        } }
    "#;
    let error = compile(source, "anisotropy.xr")
        .err()
        .expect("anisotropy must be an integer");
    assert!(
        error.contains("optional int field `max-anisotropy`"),
        "{error}"
    );
}

#[test]
fn material_shader_files_are_embedded_and_reject_fragment_discard() {
    let dir = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-material-shader-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let asset = dir.join("surface.wgsl");
    let source = r#"export component App inherits Window {
        out property <string> shader <- @material-shader-url("surface.wgsl");
    }"#;
    let filename = dir.join("app.xr");
    let valid = "fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface { return surface; }";
    std::fs::write(&asset, valid).unwrap();
    let (code, inputs) = xrack_compiler::compile_with_inputs(
        source,
        filename.to_str().unwrap(),
        None,
        Some(std::slice::from_ref(&asset)),
    )
    .unwrap();
    assert!(code.to_string().contains(valid));
    assert!(inputs.contains(&asset.canonicalize().unwrap()));
    let invalid = r#"
        fn helper(value: f32) { if value < 0.5 { discard; } }
        fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
            helper(input.uv0.x);
            return surface;
        }
    "#;
    std::fs::write(&asset, invalid).unwrap();
    let error = compile(source, filename.to_str().unwrap())
        .err()
        .expect("discard must be rejected");
    assert!(
        error.contains("surface.wgsl") && error.contains("cannot discard fragments"),
        "{error}"
    );
    let vertex_only =
        "fn scene_vertex(input: XrVertexInput) -> vec3<f32> { return input.parameters; }";
    std::fs::write(&asset, vertex_only).unwrap();
    let result = compile(source, filename.to_str().unwrap()).unwrap();
    assert!(result.rust.to_string().contains(vertex_only));
    let light_only = "fn scene_light(input: XrLightInput, response: XrLightResponse) -> XrLightResponse { return response; }";
    std::fs::write(&asset, light_only).unwrap();
    let result = compile(source, filename.to_str().unwrap()).unwrap();
    assert!(result.rust.to_string().contains(light_only));
    let data_only = "fn scene_material_data(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> { return vec4(surface.base_color, surface.metallic); }";
    std::fs::write(&asset, data_only).unwrap();
    let result = compile(source, filename.to_str().unwrap()).unwrap();
    assert!(result.rust.to_string().contains(data_only));
    for (program, message) in [
        (
            "fn scene_vertex(input: XrVertexInput) -> f32 { return 0.0; }",
            "scene_vertex",
        ),
        (
            "fn helper() -> vec3<f32> { return material_texture(0u, vec2(0.0)).rgb; } fn scene_vertex(input: XrVertexInput) -> vec3<f32> { return helper(); }",
            "scene_vertex cannot sample fragment material textures",
        ),
        (
            "fn scene_light(input: XrLightInput, response: XrLightResponse) -> vec3<f32> { return response.diffuse; }",
            "scene_light",
        ),
        (
            "fn scene_ambient(input: XrAmbientInput, diffuse: vec3<f32>) -> f32 { return diffuse.x; }",
            "scene_ambient",
        ),
        (
            "fn scene_material_data(input: XrMaterialInput, surface: XrMaterialSurface) -> vec3<f32> { return surface.base_color; }",
            "scene_material_data",
        ),
        (
            "fn scene_vertex(input: XrVertexInput) -> vec3<f32> { return material_texture_world_position(0u, input.position.xy).position; }",
            "scene_vertex cannot sample fragment material textures",
        ),
        (
            "fn scene_vertex(input: XrVertexInput) -> vec3<f32> { return material_texture_grad(0u, input.position.xy, vec2(0.5), vec2(0.0)).rgb; }",
            "scene_vertex cannot sample fragment material textures",
        ),
    ] {
        std::fs::write(&asset, program).unwrap();
        let Err(error) = compile(source, filename.to_str().unwrap()) else {
            panic!("accepted an invalid material hook: {program}");
        };
        assert!(
            error.contains("surface.wgsl") && error.contains(message),
            "{error}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scene_capture_sources_require_string_names_in_dsl_and_mlir() {
    for property in ["scene-color-capture", "scene-depth-capture"] {
        let source = format!(
            "export component App inherits Window {{ SceneView3D {{ {property} <- 50; }} }}"
        );
        assert!(compile(&source, "capture-source.xr").is_err());
        let raw = lower(
            "export component App inherits Window { SceneView3D { camera-yaw <- 50; } }",
            "capture-source.xr",
        );
        let malformed = raw.replace("name = \"camera-yaw\"", &format!("name = \"{property}\""));
        assert_ne!(malformed, raw);
        let error = mlir::process(&malformed).expect_err("capture name must be a string");
        assert!(error.contains("SceneView3D"), "{error}");
    }
}

#[test]
fn named_color_capture_inputs_require_strings_in_dsl_and_mlir() {
    let source = r#"
        struct Feed { name: string, spare-source: int }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "stage", spare-source: 42 }]; }
        }
    "#;
    let raw = lower(source, "capture-inputs.xr");
    for field in ["color-source", "depth-source", "renderables"] {
        let source = source.replace("spare-source", field);
        let diagnostic = compile(&source, "capture-inputs.xr")
            .err()
            .expect("invalid capture input field");
        assert!(diagnostic.contains(field), "{diagnostic}");
        let broken = raw.replace("spare-source", field);
        let diagnostic = mlir::process(&broken).expect_err("verify capture input type");
        assert!(diagnostic.contains(field), "{diagnostic}");
    }
}

#[test]
fn capture_override_material_uses_scene_material_type_rules() {
    let source = r#"
        struct Paint { marker: int }
        struct Feed { name: string, override-material: Paint }
        export component App inherits Window {
            SceneView3D {
                scene-captures <- [Feed { name: "mask", override-material: Paint { marker: 1 } }];
            }
        }
    "#;
    let invalid = source.replace("marker", "base-color");
    let diagnostic = compile(&invalid, "capture-override.xr")
        .err()
        .expect("invalid material field");
    assert!(diagnostic.contains("base-color"), "{diagnostic}");
    let raw = lower(source, "capture-override.xr").replace("marker", "base-color");
    let diagnostic = mlir::process(&raw).expect_err("verify override material fields");
    assert!(diagnostic.contains("base-color"), "{diagnostic}");
}

#[test]
fn capture_raster_rectangles_require_float_coordinates_in_source_and_mlir() {
    let source = r#"
        struct Bounds { x: float, y: float, width: int, height: float }
        struct Pipeline { margin: Bounds }
        struct Feed { name: string, pipeline-state: Pipeline }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "window", pipeline-state: Pipeline {
                margin: Bounds { x: 0.0, y: 0.0, width: 1, height: 1.0 },
            } }]; }
        }
    "#;
    let raw = lower(source, "capture-region.xr");
    for field in ["viewport", "scissor"] {
        let invalid = source.replace("margin", field);
        let diagnostic = compile(&invalid, "capture-region.xr")
            .err()
            .expect("invalid capture rectangle");
        assert!(
            diagnostic.contains(field) && diagnostic.contains("width"),
            "{diagnostic}"
        );
        let invalid = raw.replace("margin", field);
        let diagnostic = mlir::process(&invalid).expect_err("verify capture rectangle");
        assert!(
            diagnostic.contains(field) && diagnostic.contains("width"),
            "{diagnostic}"
        );
    }
}

#[test]
fn named_capture_depth_clear_requires_a_float_in_source_and_mlir() {
    let source = r#"
        struct Feed { name: string, marker: int }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "scene", marker: 1 }]; }
        }
    "#;
    let invalid = source.replace("marker", "depth-clear");
    let diagnostic = compile(&invalid, "capture-clear.xr")
        .err()
        .expect("invalid clear value type");
    assert!(diagnostic.contains("depth-clear"), "{diagnostic}");
    let invalid = lower(source, "capture-clear.xr").replace("marker", "depth-clear");
    let diagnostic = mlir::process(&invalid).expect_err("verify clear value type");
    assert!(diagnostic.contains("depth-clear"), "{diagnostic}");
}

#[test]
fn named_capture_stencil_validates_reference_and_masks_in_source_and_mlir() {
    let source = r#"
        struct Mask { marker: float }
        struct Pipeline { stencil: Mask }
        struct Feed { name: string, pipeline-state: Pipeline }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "mask", pipeline-state: Pipeline {
                stencil: Mask { marker: 0.5 },
            } }]; }
        }
    "#;
    let raw = lower(source, "capture-stencil.xr");
    for field in [
        "reference",
        "read-mask",
        "write-mask",
        "compare",
        "depth-fail",
    ] {
        let invalid = source.replace("marker", field);
        let diagnostic = compile(&invalid, "capture-stencil.xr")
            .err()
            .expect("invalid stencil state type");
        assert!(diagnostic.contains(field), "{diagnostic}");
        let invalid = raw.replace("marker", field);
        let diagnostic = mlir::process(&invalid).expect_err("verify stencil state type");
        assert!(diagnostic.contains(field), "{diagnostic}");
    }
}

#[test]
fn capture_polygon_mode_requires_a_string_in_source_and_mlir() {
    let source = r#"
        struct Pipeline { marker: int }
        struct Feed { name: string, pipeline-state: Pipeline }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "overlay", pipeline-state: Pipeline {
                marker: 1,
            } }]; }
        }
    "#;
    let invalid = source.replace("marker", "polygon-mode");
    let diagnostic = compile(&invalid, "capture-wireframe.xr")
        .err()
        .expect("invalid polygon mode type");
    assert!(diagnostic.contains("polygon-mode"), "{diagnostic}");
    let raw = lower(source, "capture-wireframe.xr").replace("marker", "polygon-mode");
    let diagnostic = mlir::process(&raw).expect_err("verify polygon mode type");
    assert!(diagnostic.contains("polygon-mode"), "{diagnostic}");
}

#[test]
fn capture_color_format_requires_a_string_in_source_and_mlir() {
    let source = r#"
        struct Feed { name: string, marker: int }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "data", marker: 1 }]; }
        }
    "#;
    let raw = lower(source, "capture-format.xr");
    for field in ["color-format", "material-data-format"] {
        let invalid = source.replace("marker", field);
        let diagnostic = compile(&invalid, "capture-format.xr")
            .err()
            .expect("invalid capture attachment format type");
        assert!(diagnostic.contains(field), "{diagnostic}");
        let mlir = raw.replace("marker", field);
        let diagnostic = mlir::process(&mlir).expect_err("verify capture format type");
        assert!(diagnostic.contains(field), "{diagnostic}");
    }
}

#[test]
fn combined_capture_requires_a_boolean_in_source_and_mlir() {
    let source = r#"
        struct Feed { name: string, marker: string }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "surface", marker: "true" }]; }
        }
    "#;
    let invalid = source.replace("marker", "combine-attachments");
    let diagnostic = compile(&invalid, "capture-mrt.xr")
        .err()
        .expect("invalid combined capture flag");
    assert!(diagnostic.contains("combine-attachments"), "{diagnostic}");
    let raw = lower(source, "capture-mrt.xr").replace("marker", "combine-attachments");
    let diagnostic = mlir::process(&raw).expect_err("verify combined capture flag type");
    assert!(diagnostic.contains("combine-attachments"), "{diagnostic}");
}

#[test]
fn reflection_work_budgets_require_integers_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            SceneView3D { scene-exposure <- 1.25; }
        }
    "#;
    let raw = lower(source, "reflection-budget.xr");
    for property in [
        "reflection-faces-per-frame",
        "reflection-filter-passes-per-frame",
        "reflection-filter-texels-per-frame",
    ] {
        let invalid = source.replace("scene-exposure", property);
        let diagnostic = compile(&invalid, "reflection-budget.xr")
            .err()
            .expect("reflection budget type");
        assert!(
            diagnostic.contains("expected int, found float"),
            "{diagnostic}"
        );
        let mlir = raw.replace("scene-exposure", property);
        assert!(mlir::process(&mlir).is_err());
    }
}

#[test]
fn cubemap_texture_url_rejects_incomplete_face_lists_in_source_and_mlir() {
    let valid = r#"
        export component App inherits Window {
            SceneView3D { skybox-texture: @texture-url("r.png;l.png;t.png;b.png;f.png;k.png"); }
        }
    "#;
    let raw = lower(valid, "cubemap-faces.xr");
    assert!(mlir::process(&raw).is_ok());
    let invalid = valid.replace(";k.png", "");
    let error = compile(&invalid, "cubemap-faces.xr")
        .err()
        .expect("expected incomplete cubemap reference");
    assert!(error.contains("exactly six image paths"), "{error}");
    let error = mlir::process(&raw.replace(";k.png", ""))
        .expect_err("expected incomplete cubemap reference in MLIR");
    assert!(error.contains("exactly six image paths"), "{error}");
}

#[test]
fn skybox_texture_requires_a_string_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            SceneView3D { scene-exposure: 1.0; }
        }
    "#;
    let error = compile(
        &source.replace("scene-exposure", "skybox-texture"),
        "skybox-texture.xr",
    )
    .err()
    .expect("expected invalid skybox texture");
    assert!(error.contains("expected string, found float"), "{error}");
    let raw = lower(source, "skybox-texture.xr").replace("scene-exposure", "skybox-texture");
    assert!(mlir::process(&raw).is_err());
}

#[test]
fn reflection_probe_texture_requires_a_string_in_source_and_mlir() {
    let source = r#"
        struct Probe { position: point3d, box-size: vector3d, marker: bool }
        export component App inherits Window {
            SceneView3D {
                reflection-probes <- [Probe {
                    position: Point3D.new(0, 0, 0), box-size: Vector3D.new(4, 4, 4), marker: true,
                }];
            }
        }
    "#;
    let error = compile(&source.replace("marker", "texture"), "probe-texture.xr")
        .err()
        .expect("invalid reflection probe texture record");
    assert!(
        error.contains("texture") && error.contains("string"),
        "{error}"
    );
    let raw = lower(source, "probe-texture.xr").replace("marker", "texture");
    let error = mlir::process(&raw).expect_err("invalid reflection probe texture in MLIR");
    assert!(
        error.contains("texture") && error.contains("string"),
        "{error}"
    );
}

#[test]
fn reflection_probe_debug_view_requires_a_boolean_in_source_and_mlir() {
    let source = r#"
        struct Probe { position: point3d, box-size: vector3d, marker: string }
        export component App inherits Window {
            SceneView3D {
                reflection-probes <- [Probe {
                    position: Point3D.new(0, 0, 0), box-size: Vector3D.new(4, 4, 4), marker: "on",
                }];
            }
        }
    "#;
    let invalid = source.replace("marker", "debug-view");
    let diagnostic = compile(&invalid, "probe-debug.xr")
        .err()
        .expect("debug view type");
    assert!(diagnostic.contains("debug-view"), "{diagnostic}");
    let raw = lower(source, "probe-debug.xr").replace("marker", "debug-view");
    let diagnostic = mlir::process(&raw).expect_err("debug view MLIR type");
    assert!(diagnostic.contains("debug-view"), "{diagnostic}");
}

#[test]
fn light_sampling_and_bake_fields_are_typed_in_source_and_mlir() {
    let source = r#"
        struct Lamp {
            kind: string, x: float, y: float, z: float, yaw: float, elevation: float,
            intensity: float, color: color, range: float, inner-angle: float, outer-angle: float,
            marker: bool,
        }
        export component App inherits Window {
            SceneView3D {
                lights <- [Lamp {
                    kind: "spot", x: 0, y: 1, z: 2, yaw: 0, elevation: 0, intensity: 1,
                    color: #ffffff, range: 4, inner-angle: 15, outer-angle: 30, marker: true,
                }];
            }
        }
    "#;
    let raw = lower(source, "shadow-options.xr");
    for field in [
        "shadow-filter",
        "shadow-strength",
        "shadow-radius",
        "shadow-world-radius",
        "shadow-bias",
        "bake-mode",
    ] {
        let invalid = source.replace("marker", field);
        let diagnostic = compile(&invalid, "shadow-options.xr")
            .err()
            .expect("light shadow field type");
        assert!(diagnostic.contains(field), "{diagnostic}");
        let diagnostic =
            mlir::process(&raw.replace("marker", field)).expect_err("light shadow MLIR field type");
        assert!(diagnostic.contains(field), "{diagnostic}");
    }
}

#[test]
fn scene_light_settings_are_typed_in_source_and_mlir() {
    let source = r#"
        struct Lamp {
            kind: string, x: float, y: float, z: float, yaw: float, elevation: float,
            intensity: float, color: color, range: float, inner-angle: float, outer-angle: float,
            marker: bool,
        }
        export component App inherits Window {
            SceneView3D { lights <- [Lamp {
                kind: "directional", x: 0, y: 0, z: 0, yaw: 0, elevation: 0,
                intensity: 1, color: #fff, range: 0, inner-angle: 20, outer-angle: 35,
                marker: true,
            }]; }
        }
    "#;
    let raw = lower(source, "scene-light-settings.xr");
    for (field, ty) in [
        ("scope", "string"),
        ("ambient-color", "color"),
        ("shadow-map-far", "float"),
        ("shadow-map-size", "int"),
        ("shadow-map-precision", "string"),
        ("shadow-cascades", "int"),
        ("shadow-split-1", "float"),
        ("shadow-cascade-blend", "float"),
    ] {
        let invalid = source.replace("marker", field);
        let diagnostic = compile(&invalid, "scene-light-settings.xr")
            .err()
            .expect("invalid light field");
        assert!(
            diagnostic.contains(field) && diagnostic.contains(ty),
            "{diagnostic}"
        );
        let diagnostic =
            mlir::process(&raw.replace("marker", field)).expect_err("verify light field");
        assert!(
            diagnostic.contains(field) && diagnostic.contains(ty),
            "{diagnostic}"
        );
    }
    let text = source
        .replace("marker: bool", "marker: string")
        .replace("marker: true", "marker: \"x\"");
    let raw = lower(&text, "scene-light-settings.xr").replace("marker", "shadow-lock-texels");
    let diagnostic = mlir::process(&raw).expect_err("verify shadow texel lock type");
    assert!(
        diagnostic.contains("shadow-lock-texels") && diagnostic.contains("bool"),
        "{diagnostic}"
    );
}

#[test]
fn viewport_material_debug_is_typed_and_only_affects_paint() {
    let input = r#"
        export component App inherits Window {
            in-out property <string> mode: "normals";
            SceneView3D { material-debug <- root.mode; }
        }
    "#;
    let mlir = mlir::process(&lower(input, "material-debug.xr"))
        .expect("verify material debug")
        .to_mlir();
    assert!(mlir.lines().any(
        |line| line.contains("material-debug") && line.contains("xr.update_effect = \"paint\"")
    ));
    let invalid = input.replace("<string> mode: \"normals\"", "<float> mode: 1.0");
    assert!(compile(&invalid, "material-debug.xr").is_err());
    let raw = lower(
        &invalid.replace("material-debug", "camera-yaw"),
        "material-debug.xr",
    )
    .replace("camera-yaw", "material-debug");
    assert!(mlir::process(&raw).is_err());
}

#[test]
fn viewport_shadow_precision_is_typed_and_only_affects_paint() {
    let text = r#"
        export component App inherits Window {
            in-out property <string> precision: "depth16";
            SceneView3D { shadow-map-precision <- root.precision; }
        }
    "#;
    let raw = lower(text, "shadow-precision.xr");
    let optimized = mlir::process(&raw)
        .expect("verify the shadow precision binding")
        .to_mlir();
    assert!(
        optimized
            .lines()
            .any(|line| line.contains("shadow-map-precision")
                && line.contains("xr.update_effect = \"paint\""))
    );
    let invalid = text.replace("<string> precision: \"depth16\"", "<float> precision: 1.0");
    let diagnostic = compile(&invalid, "shadow-precision.xr")
        .err()
        .expect("invalid precision type");
    assert!(
        diagnostic.contains("string") && diagnostic.contains("float"),
        "{diagnostic}"
    );
    let invalid = lower(
        &invalid.replace("shadow-map-precision", "camera-yaw"),
        "shadow-precision.xr",
    )
    .replace("camera-yaw", "shadow-map-precision");
    let diagnostic = mlir::process(&invalid).expect_err("verify the invalid precision type");
    assert!(diagnostic.contains("SceneView3D property type"));
}

#[test]
fn physics_drive_batches_require_typed_targets_and_effectful_calls() -> Result<(), String> {
    let source = r#"
        struct Target { body: int, kinematic: bool, position: point3d, orientation: quaternion3d }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            in property <[Target]> targets;
            callback submit() -> bool => {
                Physics3D.drive-bodies(root.world, root.targets);
                Physics3D.drive-bodies(root.world, root.targets)
            }
        }
    "#;
    let output = compile(source, "drive.xr")?;
    // Neither a discarded result nor identical operands allow a write to be elided.
    assert_eq!(output.mlir.matches(r#"value = "drive-bodies""#).count(), 2);
    mlir::Module::parse(&output.mlir)?;
    for (field, ty, wrong) in [
        ("kinematic", "bool", "int"),
        ("position", "point3d", "vector3d"),
        ("orientation", "quaternion3d", "vector3d"),
        ("body", "int", "float"),
    ] {
        let bad = source.replace(&format!("{field}: {ty}"), &format!("{field}: {wrong}"));
        assert!(compile(&bad, "drive.xr").is_err(), "{field}");
        let needle = format!(r#"\22{field}\22,\22ty\22:\22{ty}\22"#);
        let replacement = format!(r#"\22{field}\22,\22ty\22:\22{wrong}\22"#);
        let broken = output.mlir.replace(&needle, &replacement);
        assert_ne!(output.mlir, broken);
        assert!(mlir::Module::parse(&broken).is_err(), "{field}");
    }
    let pure = source.replace(
        "callback submit() -> bool =>",
        "pure function submit() -> bool",
    );
    let err = compile(&pure, "drive.xr")
        .err()
        .ok_or("accepted pure call")?;
    assert!(err.contains("impure"), "{err}");
    Ok(())
}

#[test]
fn world_payload_adapters_are_selected_by_fields_and_do_not_box_rows() {
    let source = r#"
        struct Item { count: int, id: string }
        struct Bag { stacks: [Item], valid: bool }
        export component Example inherits Window {
            private property <Bag> empty;
            public function roundtrip(bag: Bag) -> Bag {
                WorldRuntime.unpack(WorldRuntime.pack(bag), root.empty)
            }
        }
    "#;
    let text = compile(source, "typed-save.xr")
        .unwrap()
        .rust
        .to_string()
        .replace(' ', "");
    assert!(text.contains("::world::InventorySavePayload"));
    assert!(text.contains("::world::InventoryStack"));
    assert!(!text.contains("::world::bridge::evaluate"));
    assert!(!text.contains("__xr_into_record"));
    assert!(compile(&source.replace("count: int", "count: bool"), "bad-save.xr").is_err());
}
