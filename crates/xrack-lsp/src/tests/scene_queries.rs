use super::*;

#[test]
fn scene_bounds_completes_fields_loader_output_and_camera_fit() {
    let type_completion = complete_at("component App inherits Window { property <boun|> box; }");
    assert!(
        type_completion
            .iter()
            .any(|item| item["label"] == "bounds3d")
    );

    let members = complete_at(
        "component App inherits Window { loader := MeshLoader3D {} out property <point3d> center: loader.bounds.|; }",
    );
    for name in ["valid", "min", "max", "center", "size"] {
        assert!(
            members.iter().any(|item| item["label"] == name),
            "{members:?}"
        );
    }
    let members = complete_at(
        "component App inherits Window { property <meshasset3d> file; out property <bounds3d> result: root.file.bo|; }",
    );
    assert!(members.iter().any(|item| item["label"] == "bounds"));
    let fields = complete_at(
        "component App inherits Window { SceneView3D { camera: \"eye\"; camera-fi| Camera3D {} } }",
    );
    for name in ["camera-fit", "camera-fit-margin"] {
        assert!(
            fields.iter().any(|item| item["label"] == name),
            "{fields:?}"
        );
    }
    let function =
        complete_at("component App inherits Window { property <bounds3d> box: Scene3D.bou|; }");
    assert!(
        function.iter().any(|item| item["label"] == "bounds"),
        "{function:?}"
    );

    let invalid = r#"component App inherits Window { SceneView3D { camera-fit <- "box"; } }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|text| text.contains("bounds3d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_viewport_options_have_viewport_specific_types() {
    for (prefix, name, ty) in [
        ("multisample-c", "multisample-count", "int"),
        ("supersam", "supersampling", "float"),
        ("progressive-a", "progressive-aa", "int"),
        ("temporal-a", "temporal-aa", "bool"),
        ("temporal-aa-m", "temporal-aa-mode", "string"),
        ("ray-tr", "ray-tracing", "bool"),
        ("screen-space-refl", "screen-space-reflections", "bool"),
        ("ssr-clip", "ssr-clip-depth", "bool"),
        ("ssr-st", "ssr-steps", "int"),
        ("ssr-th", "ssr-thickness", "float"),
        (
            "screen-space-global",
            "screen-space-global-illumination",
            "bool",
        ),
        ("ssgi-ra", "ssgi-radius", "float"),
        ("ssgi-ra", "ssgi-rays", "int"),
        ("ssgi-indirect", "ssgi-indirect-light-enabled", "bool"),
        ("ssgi-simulated", "ssgi-simulated-bounce-enabled", "bool"),
        ("ssgi-simulated", "ssgi-simulated-bounce-factor", "float"),
        ("temporal-aa-s", "temporal-aa-strength", "float"),
        ("auto-c", "auto-camera", "bool"),
        ("texture-w", "texture-width", "int"),
        ("fixed-tex", "fixed-texture-size", "bool"),
        ("texture-h", "texture-height", "int"),
        ("render-sc", "render-scale", "float"),
        ("layer-ma", "layer-mask", "int"),
        ("cache-rend", "cache-rendering", "bool"),
        ("render-fp", "render-fps", "int"),
        ("preload-m", "preload-model", "scenemodel3d"),
        ("lod-fa", "lod-fade-width", "length"),
        ("render-mo", "render-mode", "string"),
        ("render-form", "render-format", "string"),
        ("render-over", "render-overrides", "string"),
        ("render-extensio", "render-extensions", "[string]"),
        ("render-extensio", "render-extension-revision", "int"),
        ("imported-li", "imported-lights", "bool"),
        ("specular-", "specular-aa", "bool"),
        ("particle-t", "particle-time", "float"),
    ] {
        let members = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ {prefix}| }} }}"
        ));
        let member = members
            .iter()
            .find(|item| item["label"] == name)
            .expect("typed SceneView3D property");
        assert_eq!(member["detail"], ty);
        let outside = complete_at(&format!(
            "component App inherits Window {{ Rectangle {{ {prefix}| }} }}"
        ));
        assert!(!outside.iter().any(|item| item["label"] == name));
    }
}

#[test]
fn viewport_render_frequency_is_a_typed_binding() {
    let source = "component App inherits Window { in-out property <int> hz: 10; SceneView3D { render-fps <- root.hz; } }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    for wrong in [
        source.replace("root.hz", "false"),
        source.replace("SceneView3D", "Rectangle"),
    ] {
        assert!(!analysis::analyze(URI, &wrong, None).diagnostics.is_empty());
    }
}

#[test]
fn scene3d_completes_viewport_properties_and_geometry() {
    for (source, expected) in [
        (
            "component App inherits Window { SceneView3D { scene-effect-st| } }",
            "scene-effect-strength",
        ),
        (
            "component App inherits Window { SceneView3D { scene-effect-d| } }",
            "scene-effect-depth",
        ),
        (
            "component App inherits Window { SceneView3D { scene-effec| } }",
            "scene-effects",
        ),
        (
            "component App inherits Window { SceneView3D { texture-in| } }",
            "texture-input",
        ),
        (
            "component App inherits Window { SceneView3D { scene-ba| } }",
            "scene-background",
        ),
        (
            "component App inherits Window { SceneView3D { camer| } }",
            "camera",
        ),
        (
            "component App inherits Window { property <string> id: Scene3D.pick-ca|; }",
            "pick-camera",
        ),
        (
            "component App inherits Window { SceneView3D { camera-| } }",
            "camera-yaw",
        ),
        (
            "component App inherits Window { SceneView3D { mo| } }",
            "model",
        ),
        (
            "component App inherits Window { SceneView3D { lig| } }",
            "lights",
        ),
        (
            "component App inherits Window { SceneView3D { ambient-| } }",
            "ambient-intensity",
        ),
        (
            "component App inherits Window { SceneView3D { ambient-oc| } }",
            "ambient-occlusion",
        ),
        (
            "component App inherits Window { SceneView3D { ao-s| } }",
            "ao-strength",
        ),
        (
            "component App inherits Window { SceneView3D { ao-d| } }",
            "ao-distance",
        ),
        (
            "component App inherits Window { SceneView3D { ao-b| } }",
            "ao-bias",
        ),
        (
            "component App inherits Window { SceneView3D { ao-di| } }",
            "ao-dither",
        ),
        (
            "component App inherits Window { SceneView3D { ao-sa| } }",
            "ao-sample-rate",
        ),
        (
            "component App inherits Window { SceneView3D { ao-so| } }",
            "ao-softness",
        ),
        (
            "component App inherits Window { SceneView3D { scene-h| } }",
            "scene-hdr",
        ),
        (
            "component App inherits Window { SceneView3D { blo| } }",
            "bloom",
        ),
        (
            "component App inherits Window { SceneView3D { bloom-str| } }",
            "bloom-strength",
        ),
        (
            "component App inherits Window { SceneView3D { bloom-thr| } }",
            "bloom-threshold",
        ),
        (
            "component App inherits Window { SceneView3D { bloom-le| } }",
            "bloom-levels",
        ),
        (
            "component App inherits Window { SceneView3D { depth-of-f| } }",
            "depth-of-field",
        ),
        (
            "component App inherits Window { SceneView3D { dof-blur-| } }",
            "dof-blur-radius",
        ),
        (
            "component App inherits Window { SceneView3D { dof-focus-d| } }",
            "dof-focus-distance",
        ),
        (
            "component App inherits Window { SceneView3D { dof-focus-r| } }",
            "dof-focus-range",
        ),
        (
            "component App inherits Window { SceneView3D { shad| } }",
            "shadows",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-| } }",
            "shadow-map-size",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-cas| } }",
            "shadow-cascades",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-cascade-| } }",
            "shadow-cascade-blend",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-dis| } }",
            "shadow-distance",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-spl| } }",
            "shadow-split-balance",
        ),
        (
            "component App inherits Window { SceneView3D { environment-s| } }",
            "environment-skybox",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-pr| } }",
            "reflection-probes",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-fa| } }",
            "reflection-faces-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-capture-te| } }",
            "reflection-capture-texels-per-frame",
        ),
        (
            "component App inherits ApplicationWindow { reflection-capture-te| }",
            "reflection-capture-texels-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-fil| } }",
            "reflection-filter-passes-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-filter-te| } }",
            "reflection-filter-texels-per-frame",
        ),
        (
            "component App inherits Window { reflection-fa| }",
            "reflection-faces-per-frame",
        ),
        (
            "component App inherits ApplicationWindow { reflection-filter-pa| }",
            "reflection-filter-passes-per-frame",
        ),
        (
            "component App inherits Window { reflection-filter-te| }",
            "reflection-filter-texels-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { fru| } }",
            "frustum-culling",
        ),
        (
            "component App inherits Window { SceneView3D { multi| } }",
            "multisampling",
        ),
        (
            "component App inherits Window { SceneView3D { order-independent-tr| } }",
            "order-independent-transparency",
        ),
        (
            "component App inherits Window { SceneView3D { fog-c| } }",
            "fog-color",
        ),
        (
            "component App inherits Window { SceneView3D { fog-d| } }",
            "fog-density",
        ),
        (
            "component App inherits Window { SceneView3D { fog-f| } }",
            "fog-far",
        ),
        (
            "component App inherits Window { SceneView3D { fog-vol| } }",
            "fog-volumes",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-sc| } }",
            "fog-volume-scattering",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-sa| } }",
            "fog-volume-samples",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-de| } }",
            "fog-volume-density-samples",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-an| } }",
            "fog-volume-anisotropy",
        ),
        (
            "component App inherits Window { SceneView3D { fog-n| } }",
            "fog-near",
        ),
        (
            "component App inherits Window { SceneView3D { fog-depth-c| } }",
            "fog-depth-curve",
        ),
        (
            "component App inherits Window { SceneView3D { fog-depth-e| } }",
            "fog-depth-enabled",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-e| } }",
            "fog-height-enabled",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-en| } }",
            "fog-height-end",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-st| } }",
            "fog-height-start",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-c| } }",
            "fog-height-curve",
        ),
        (
            "component App inherits Window { SceneView3D { fog-transmit-e| } }",
            "fog-transmit-enabled",
        ),
        (
            "component App inherits Window { SceneView3D { fog-transmit-cu| } }",
            "fog-transmit-curve",
        ),
        (
            "component App inherits Window { property <string> id: Scene3D.pi|; }",
            "pick",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected),
            "{source}",
        );
    }
    let source = "component App inherits Window { property <string> item: Scene3D.pick(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.pick(objects: [record] | scenemodel3d, yaw: float, pitch: float, distance: float, viewport: point2d, pointer: point2d, layer-mask?: int) -> string"
    );
    let source = "component App inherits Window { property <string> item: Scene3D.pick-camera(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.pick-camera(objects: [record] | scenemodel3d, camera: string, viewport: point2d, pointer: point2d, layer-mask?: int) -> string"
    );
}

#[test]
fn hit3d_completion_exposes_world_local_and_nested_fields() {
    for (source, expected, detail) in [
        (
            "component App inherits Window { property <hit3d> hit: Scene3D.hit-c|",
            "hit-camera",
            "hit3d",
        ),
        (
            "component App inherits Window { property <hit3d> hit; property <string> id: root.hit.obj|",
            "object-id",
            "string",
        ),
        (
            "component App inherits Window { property <hit3d> hit; property <float> z: root.hit.normal.|",
            "z",
            "float",
        ),
        (
            "component App inherits Window { property <hit3d> hit; property <point3d> position: root.hit.loc|",
            "local-position",
            "point3d",
        ),
        (
            "component App inherits Window { property <vector3d> direction: Vector3D.ne|",
            "new",
            "vector3d",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected
                    && item["detail"]
                        .as_str()
                        .is_some_and(|value| value.contains(detail))),
            "{source}"
        );
    }
    let source = "component App inherits Window { property <hit3d> p: Scene3D.ray-hit(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.ray-hit(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, layer-mask?: int) -> hit3d"
    );
}

#[test]
fn hit_list_completion_and_signature_help_are_typed() {
    let type_template = "component App inherits Window { property <[hit3d]> hits: []; BODY";
    for (use_site, label, detail) in [
        (
            "out property <[hit3d]> picked: Scene3D.hit-all-c|",
            "hit-all-camera",
            "[hit3d]",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.row-|",
            "row-index",
            "int",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.instance-|",
            "instance-index",
            "int",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.mesh-node-|",
            "mesh-node-index",
            "int",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.ent|",
            "entering",
            "bool",
        ),
        (
            "out property <walkresult3d> movement: Scene3D.capsule-walk-r|",
            "capsule-walk-result",
            "walkresult3d",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.normal.|",
            "z",
            "float",
        ),
    ] {
        let items = complete_at(&type_template.replace("BODY", use_site));
        assert!(
            items.iter().any(|item| item["label"] == label
                && item["detail"]
                    .as_str()
                    .is_some_and(|ty| ty.contains(detail))),
            "{items:?}"
        );
    }
    let source = "component App inherits Window { property <[hit3d]> hits: Scene3D.ray-hit-all(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.ray-hit-all(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn hit_touchpoint_completion_and_signature_use_the_hit_value() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        callback probe();
        probe => {
            let hit = view.hit-item(Point2D.new(10px, 12px));
            view.set-hit-touchpoint(hit, 7, true);
        }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let methods = complete_at(&source.replace("view.set-hit-touchpoint", "view.set-hit-t|"));
    assert!(
        methods
            .iter()
            .any(|item| item["label"] == "set-hit-touchpoint")
    );
    let arguments = source.find("set-hit-touchpoint(").unwrap() + "set-hit-touchpoint(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(arguments),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "set-hit-touchpoint(hit: hit3d, id: int, pressed: bool)"
    );
    let invalid = source.replace("set-hit-touchpoint(hit,", "set-hit-touchpoint(42,");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn scene_touchpoint_completion_shows_the_effect_command_signature() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        callback probe();
        probe => { view.set-touchpoint("panel", Point2D.new(1px,2px), 1, true); }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let methods = complete_at(&source.replace("view.set-touchpoint", "view.set-t|"));
    assert!(methods.iter().any(|item| item["label"] == "set-touchpoint"));
    let arguments = source.find("set-touchpoint(").unwrap() + "set-touchpoint(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(arguments),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "set-touchpoint(source: string, position: point2d, id: int, pressed: bool)"
    );
    let documentation = signature["signatures"][0]["documentation"]["value"]
        .as_str()
        .unwrap();
    assert!(documentation.contains("RangeSlider"));
    assert!(documentation.contains("Dial"));
    assert!(documentation.contains("Item2D"));
    for control in ["CheckBox", "RadioButton", "Switch"] {
        assert!(
            documentation.contains(control),
            "{control}: {documentation}"
        );
    }
    let wrong = source.replace("Point2D.new(1px,2px)", "Point3D.new(1,2,0)");
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("point2d"))
    }));
}

#[test]
fn viewport_ray_item_hit_completes_with_world_arguments() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        property <hit3d> hit: view.ray-hit-item(Point3D.new(0,0,5), Vector3D.new(0,0,-1), 6);
        property <point2d> local: root.hit.item-position;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let methods = complete_at(&source.replace("view.ray-hit-item", "view.ray-hit-i|"));
    assert!(methods.iter().any(|item| item["label"] == "ray-hit-item"));
    let arguments = source.find("ray-hit-item(").unwrap() + "ray-hit-item(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(arguments),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "ray-hit-item(origin: point3d, direction: vector3d, max-distance: float) -> hit3d"
    );
    let wrong = source.replace("Point3D.new(0,0,5)", "Point2D.new(0px,0px)");
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("point3d"))
    }));
}

#[test]
fn viewport_world_query_signatures_reject_pixel_coordinates() {
    let source = r#"component App inherits Window {
        view := SceneView3D {}
        out property <hit3d> hit <- view.ray-hit(Point3D.new(0, 1, 2), Vector3D.new(0, -1, 0), 10);
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let position = analysis::Source::new(source)
        .coordinates(source.find("ray-hit(").unwrap() + "ray-hit(".len());
    let responses = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp","params":{
            "textDocument":{"uri":URI},"position":{"line":position.0,"character":position.1}
        }}),
    ]);
    let signatures = &responses
        .iter()
        .find(|response| response["id"] == 2)
        .unwrap()["result"]["signatures"];
    assert_eq!(
        signatures[0]["label"],
        "ray-hit(origin: point3d, direction: vector3d, max-distance: float) -> hit3d"
    );
    let wrong = source.replace("Vector3D.new(0, -1, 0)", "Point2D.new(0px, 0px)");
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|text| text.contains("vector3d"))
    }));
}

#[test]
fn instance_picking_completion_and_signature_expose_the_full_address() {
    let partial =
        "component App inherits Window { property <hit3d> result: Scene3D.hit-instance-c|";
    let items = complete_at(partial);
    assert!(items.iter().any(|item| {
        item["label"] == "hit-instance-camera"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("-> hit3d"))
    }));

    let call = "component App inherits Window { property <hit3d> result: Scene3D.ray-hit-instance(";
    let help = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.ray-hit-instance(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, row-index: int, mesh-node-index: int, instance-index: int, layer-mask?: int) -> hit3d"
    );
}

#[test]
fn named_camera_frustum_culling_requires_a_boolean() {
    let source = "component View inherits SceneView3D { Camera3D { frustum-culling: false; } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let wrong = analysis::analyze(URI, &source.replace("false", "12"), None).diagnostics;
    assert!(
        wrong.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("bool"))
        }),
        "{wrong:?}",
    );
}

#[test]
fn unified_scene_hit_completes_and_classifies_results() {
    let source = r#"export component App inherits Window {
        view := SceneView3D {}
        property <hit3d> sample <- view.hit-scene(Point2D.new(0px, 0px));
        out property <string> kind <- root.sample.hit-kind;
    }"#;
    let method = complete_at(&source.replace("hit-scene(Point2D.new(0px, 0px))", "hit-s|"));
    assert!(
        method.iter().any(|item| item["label"] == "hit-scene"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.ends_with("-> hit3d"))),
        "{method:?}",
    );
    let field = complete_at(&source.replace("sample.hit-kind", "sample.hit-k|"));
    assert!(
        field.iter().any(|item| item["label"] == "hit-kind"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("string"))),
        "{field:?}",
    );
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_hit_lists_complete_for_screen_and_world_rays() {
    for (prefix, method, call) in [
        (
            "hit-scene-a",
            "hit-scene-all",
            "hit-scene-all(Point2D.new(0px, 0px))",
        ),
        (
            "ray-hit-scene-a",
            "ray-hit-scene-all",
            "ray-hit-scene-all(Point3D.new(0, 0, 5), Vector3D.new(0, 0, -1), 10)",
        ),
    ] {
        let source = format!(
            "export component App inherits Window {{ view := SceneView3D {{}}
               out property <[hit3d]> layers <- view.{call}; }}"
        );
        let incomplete = source.replace(call, &format!("{prefix}|"));
        let items = complete_at(&incomplete);
        assert!(
            items.iter().any(|item| item["label"] == method
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.ends_with("-> [hit3d]"))),
            "{items:?}"
        );
        let diagnostics = analysis::analyze(URI, &source, None).diagnostics;
        assert!(
            diagnostics.values().flatten().next().is_none(),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn stable_instance_queries_complete_and_accept_references_from_both_pickers() {
    let source = r#"export component App inherits Window {
        view := SceneView3D {}
        property <point2d> pixel: Point2D.new(10px, 10px);
        out property <instance3d> target <- view.resolve-instance-reference(view.pick-instance-reference(root.pixel));
        out property <hit3d> hit <- view.hit-instance-reference(root.pixel,
            view.ray-pick-instance-reference(Point3D.new(0, 0, 5), Vector3D.new(0, 0, -1), 10));
    }"#;
    let options = complete_at(&source.replace(
        "view.resolve-instance-reference(view.pick-instance-reference(root.pixel))",
        "view.resolve-instance-|",
    ));
    assert!(
        options.iter().any(|item| {
            item["label"] == "resolve-instance-reference"
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.ends_with("-> instance3d"))
        }),
        "{options:?}"
    );
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
}

#[test]
fn stable_node_picking_completes_reference_properties_and_query_signatures() {
    let source = r#"export component Test inherits Window {
        view := SceneView3D { target := Model3D { mesh: "primitive:box"; } }
        property <point2d> pixel: Point2D.new(10px, 10px);
        out property <[hit3d]> result <- view.hit-node-subset(root.pixel, [target.node-reference]);
    }"#;
    let incomplete = source.replace(
        "hit-node-subset(root.pixel, [target.node-reference])",
        "hit-no|",
    );
    let options = complete_at(&incomplete);
    for name in ["hit-node", "hit-node-subset"] {
        assert!(
            options.iter().any(|item| item["label"] == name),
            "{options:?}"
        );
    }
    let property = complete_at(&source.replace("target.node-reference", "target.node-r|"));
    assert!(
        property.iter().any(|item| {
            item["label"] == "node-reference" && item["detail"] == "read-only string"
        }),
        "{property:?}"
    );
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("[target.node-reference]", "[1]");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("string"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn viewport_mapping_methods_are_only_offered_for_cameras_and_their_subclasses() {
    let source = r#"
    component Lens inherits Camera3D {}
    export component Main inherits Window {
        SceneView3D {
            eye := Lens {}
            group := Node3D {}
        }
        out property <point3d> position <- eye.map-to-viewport(Point3D.new(0, 0, 0));
    }"#;
    let partial = source.replace("map-to-viewport(Point3D.new(0, 0, 0))", "map-|");
    let matches = complete_at(&partial);
    for name in ["map-to-viewport", "map-from-viewport"] {
        assert!(
            matches.iter().any(|item| {
                item["label"] == name
                    && item["detail"]
                        .as_str()
                        .is_some_and(|detail| detail.ends_with("-> point3d"))
            }),
            "{matches:?}"
        );
        assert!(
            !complete_at(&partial.replace("eye.map-|", "group.map-|"))
                .iter()
                .any(|item| item["label"] == name)
        );
    }
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("eye.map-to-viewport", "group.map-to-viewport");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires a Camera3D"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_projection_types_fields_and_functions_complete_in_incomplete_source() {
    for (source, expected, detail) in [
        (
            "component App inherits Window { property <point3d> aim: Point3D.ne|",
            "new",
            "point3d",
        ),
        (
            "component App inherits Window { property <point3d> aim; property <float> z: root.aim.|",
            "z",
            "float",
        ),
        (
            "component App inherits Window { property <projectedpoint3d> aim; property <length> x: root.aim.point.|",
            "x",
            "length",
        ),
        (
            "component App inherits Window { property <projectedpoint3d> aim; property <bool> visible: root.aim.in|",
            "inside",
            "bool",
        ),
        (
            "component App inherits Window { property <projectedpoint3d> aim: Scene3D.project-c|",
            "project-camera",
            "projectedpoint3d",
        ),
        (
            "component App inherits Window { property <point3d> aim: Scene3D.unpr|",
            "unproject",
            "point3d",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected
                    && item["detail"]
                        .as_str()
                        .is_some_and(|value| value.contains(detail))),
            "{source}"
        );
    }

    let source = "component App inherits Window { property <point3d> p: Scene3D.unproject-camera(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.unproject-camera(objects: [record] | scenemodel3d, camera: string, viewport: point2d, pointer: point2d, depth: float, fallback: point3d) -> point3d"
    );
}

#[test]
fn quaternion_types_members_and_signatures_complete() {
    let types = complete_at("component App inherits Window { property <quater| ");
    assert!(types.iter().any(|item| item["label"] == "quaternion3d"));
    let functions = complete_at(
        "component App inherits Window { property <quaternion3d> rotation: Quaternion3D.from-a|",
    );
    assert!(
        functions
            .iter()
            .any(|item| item["label"] == "from-axis-angle")
    );
    let fields = complete_at(
        "component App inherits Window { property <quaternion3d> rotation; property <float> scalar: root.rotation.w| }",
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "w" && item["detail"] == "float")
    );
    let text = "component App inherits Window { property <quaternion3d> q: Quaternion3D.slerp(";
    let help = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Quaternion3D.slerp(from: quaternion3d, to: quaternion3d, progress: float) -> quaternion3d"
    );
}

#[test]
fn ground_grid_properties_complete_and_validate_in_scene_viewports() {
    let items = complete_at(r#"component App inherits Window { SceneView3D { scene-gri| } }"#);
    for name in [
        "scene-grid",
        "scene-grid-axes",
        "scene-grid-color",
        "scene-grid-height",
        "scene-grid-spacing",
    ] {
        assert!(items.iter().any(|item| item["label"] == name), "{name}");
    }
    let source = r#"component App inherits Window {
        SceneView3D { scene-grid: true; scene-grid-spacing: 0.5; scene-grid-color: #9db8dcac; }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("scene-grid-spacing: 0.5", "scene-grid-spacing: 20px");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn custom_camera_completes_projection_modes_and_validates_the_matrix_schema() {
    for (source, label) in [
        (
            r#"struct Lens { camera-kind: string }
           component App inherits Window { property <Lens> lens: Lens { camera-kind: "cus|" }; }"#,
            "custom",
        ),
        (
            r#"struct Lens { camera-clip-space: string }
           component App inherits Window { property <Lens> lens: Lens { camera-clip-space: "op|" }; }"#,
            "opengl",
        ),
        (
            r#"struct Lens { camera-fov-axis: string }
           component App inherits Window { property <Lens> lens: Lens { camera-fov-axis: "hor| }; }"#,
            "horizontal",
        ),
        (
            r#"struct Lens { camera-fov-axis: string }
           component App inherits Window { property <Lens> lens: Lens { camera-fov-axis: "ver|tical" }; }"#,
            "vertical",
        ),
        (
            "struct Matrix { m11: float } struct Lens { camera-projection: Matrix }
           component App inherits Window { property <Lens> lens: Lens { camera-pro| }; }",
            "camera-projection",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label),
            "{label}"
        );
    }
    let source = r#"
        struct Matrix { m11: float }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            color: color, camera-kind: string, camera-projection: Matrix,
        }
        export component App inherits Window {
            property <[Actor]> actors;
            out property <scenemodel3d> scene <- Scene3D.prepare(root.actors);
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(analysis.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|text| {
            text.contains("camera-projection requires a float field named `m12`")
        })
    }));
}

#[test]
fn aim_functions_complete_and_check_camera_up_type() {
    let items = complete_at(
        "component App inherits Window { property <quaternion3d> pose: Quaternion3D.look-|",
    );
    for member in ["look-at", "look-rotation"] {
        assert!(items.iter().any(|item| item["label"] == member));
    }
    let text =
        "component App inherits Window { property <quaternion3d> pose: Quaternion3D.look-at(";
    let signature = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Quaternion3D.look-at(from: point3d, target: point3d, up?: vector3d) -> quaternion3d"
    );
    let bad = r#"
        struct Actor {
            id: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            color: color, camera-up: point3d,
        }
        export component App inherits Window {
            property <[Actor]> actors;
            out property <scenemodel3d> scene <- Scene3D.prepare(root.actors);
        }
    "#;
    let analysis = analysis::analyze(URI, bad, None);
    assert!(analysis.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("requires a vector3d field named `camera-up`"))
    }));
}

#[test]
fn scene_instance_completions_include_the_address_and_affine_fields() {
    for (source, label, detail) in [
        (
            "component App inherits Window { property <instance3d> selection: Scene3D.instance-c|",
            "instance-camera",
            "instance3d",
        ),
        (
            "component App inherits Window { property <instance3d> selection; property <point3d> p: root.selection.o|",
            "origin",
            "point3d",
        ),
        (
            "component App inherits Window { property <instance3d> selection; property <vector3d> p: root.selection.axis-|",
            "axis-x",
            "vector3d",
        ),
        (
            "component App inherits Window { property <instance3d> selection; property <float> w: root.selection.data-|",
            "data-w",
            "float",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label
                && item["detail"]
                    .as_str()
                    .is_some_and(|value| value.contains(detail))),
            "{items:?}"
        );
    }
    let call = "component App inherits Window { property <instance3d> i: Scene3D.instance(";
    let hints = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        hints["signatures"][0]["label"],
        "Scene3D.instance(objects: [record] | scenemodel3d, row-index: int, mesh-node-index: int, instance-index: int) -> instance3d"
    );
}

#[test]
fn filtered_picking_completes_row_and_subset_signatures() {
    let items =
        complete_at("component App inherits Window { property <hit3d> hit: Scene3D.hit-|; }");
    for name in [
        "hit-row",
        "hit-row-camera",
        "hit-subset",
        "hit-subset-camera",
    ] {
        assert!(items.iter().any(|item| item["label"] == name));
    }
    let source = "component App inherits Window { property <[hit3d]> hits: Scene3D.ray-hit-subset(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.ray-hit-subset(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, rows: [int], layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn rectangle_picking_completes_both_camera_variants() {
    let items =
        complete_at("component App inherits Window { property <[int]> rows: Scene3D.pick-in-|; }");
    for name in ["pick-in-rect", "pick-in-rect-camera"] {
        assert!(items.iter().any(|item| item["label"] == name));
    }
    let source =
        "component App inherits Window { property <[int]> rows: Scene3D.pick-in-rect-camera(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.pick-in-rect-camera(objects: [record] | scenemodel3d, camera: string, viewport: point2d, start: point2d, end: point2d, layer-mask?: int) -> [int]"
    );
}

#[test]
fn closest_point_queries_offer_signatures_with_target_and_radius() {
    let items =
        complete_at("component App inherits Window { property <hit3d> hit: Scene3D.closest-|; }");
    for (member, target) in [
        ("closest-point", ""),
        ("closest-point-on", "object-id: string, "),
    ] {
        assert!(items.iter().any(|item| item["label"] == member));
        let source =
            format!("component App inherits Window {{ property <hit3d> hit: Scene3D.{member}(");
        let signature = completion::signature_help(&source, (0, source.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!(
                "Scene3D.{member}(objects: [record] | scenemodel3d, {target}origin: point3d, radius: float, layer-mask?: int) -> hit3d"
            )
        );
    }
}

#[test]
fn sphere_queries_complete_and_show_radius_and_layer_signatures() {
    let items =
        complete_at("component App inherits Window { property <hit3d> hit: Scene3D.sphere-|; }");
    for expected in ["sphere-cast", "sphere-overlap"] {
        assert!(items.iter().any(|item| item["label"] == expected));
    }
    let source = "component App inherits Window { property <hit3d> hit: Scene3D.sphere-cast(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.sphere-cast(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, radius: float, layer-mask?: int) -> hit3d"
    );
}

#[test]
fn sphere_slide_completion_describes_displacement_and_returned_center() {
    let items = complete_at(
        "component App inherits Window { property <point3d> moved: Scene3D.sphere-s|; }",
    );
    assert!(items.iter().any(|item| item["label"] == "sphere-slide"));
    let source = "component App inherits Window { property <point3d> moved: Scene3D.sphere-slide(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.sphere-slide(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, layer-mask?: int) -> point3d"
    );
}

#[test]
fn sphere_walk_completion_describes_step_snap_and_slope() {
    let items = complete_at(
        "component App inherits Window { property <point3d> moved: Scene3D.sphere-w|; }",
    );
    assert!(items.iter().any(|item| item["label"] == "sphere-walk"));
    let source = "component App inherits Window { property <point3d> moved: Scene3D.sphere-walk(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.sphere-walk(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, step-height: float, snap-distance: float, max-slope: float, layer-mask?: int) -> point3d"
    );
}

#[test]
fn capsule_completion_offers_queries_and_segment_height() {
    let items = complete_at(
        "component App inherits Window { property <point3d> moved: Scene3D.capsule-|; }",
    );
    for name in [
        "capsule-cast",
        "capsule-overlap",
        "capsule-slide",
        "capsule-walk",
    ] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let source = "component App inherits Window { property <point3d> moved: Scene3D.capsule-walk(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.capsule-walk(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, segment-height: float, step-height: float, snap-distance: float, max-slope: float, layer-mask?: int) -> point3d"
    );
}

#[test]
fn walk_result_completion_exposes_position_crossings_and_contacts() {
    for (source, name, detail) in [
        (
            "component App inherits Window { property <walkres|",
            "walkresult3d",
            "",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <float> z: root.movement.position.|",
            "z",
            "float",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <[hit3d]> events: root.movement.cr|",
            "crossings",
            "[hit3d]",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <bool> on-floor: root.movement.gro|",
            "grounded",
            "bool",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <bool> wall: root.movement.hit-w|",
            "hit-wall",
            "bool",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <bool> ceiling: root.movement.hit-c|",
            "hit-ceiling",
            "bool",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <[hit3d]> hits: root.movement.cont|",
            "contacts",
            "[hit3d]",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <hit3d> ground: root.movement.sup|",
            "support",
            "hit3d",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <vector3d> up: root.movement.support.no|",
            "normal",
            "vector3d",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement: Scene3D.capsule-walk-w|",
            "capsule-walk-with-contacts",
            "walkresult3d",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == name
                && (detail.is_empty()
                    || item["detail"]
                        .as_str()
                        .is_some_and(|ty| ty.contains(detail)))),
            "{items:?}"
        );
    }
    for name in ["capsule-walk-result", "capsule-walk-with-contacts"] {
        let source = format!(
            "component App inherits Window {{ property <walkresult3d> movement: Scene3D.{name}("
        );
        let signature = completion::signature_help(&source, (0, source.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!(
                "Scene3D.{name}(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, segment-height: float, step-height: float, snap-distance: float, max-slope: float, layer-mask?: int) -> walkresult3d"
            )
        );
    }
}

#[test]
fn capsule_supports_completes_the_column_probe_signature() {
    let items = complete_at(
        "component App inherits Window { property <[hit3d]> floors: Scene3D.capsule-sup|; }",
    );
    assert!(items.iter().any(|item| item["label"] == "capsule-supports"));
    let source =
        "component App inherits Window { property <[hit3d]> floors: Scene3D.capsule-supports(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.capsule-supports(objects: [record] | scenemodel3d, origin: point3d, depth: float, radius: float, segment-height: float, max-slope: float, limit: int, layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn capsule_trigger_completion_describes_a_continuous_segment() {
    let items = complete_at(
        "component App inherits Window { property <[hit3d]> hits: Scene3D.capsule-trigger-|; }",
    );
    for name in ["capsule-trigger-overlap", "capsule-trigger-crossings"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let source = "component App inherits Window { property <[hit3d]> hits: Scene3D.capsule-trigger-crossings(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.capsule-trigger-crossings(objects: [record] | scenemodel3d, from: point3d, to: point3d, radius: float, segment-height: float, layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn trigger_3d_completes_reported_occupancy_and_world_query() {
    for (source, label) in [
        (
            "component App inherits Window { SceneView3D { gate := Trigger3D {} } property <[int]> ids <- gate.overlap-ha|; }",
            "overlap-handles",
        ),
        (
            "component App inherits Window { SceneView3D { gate := Trigger3D {} } property <int> count <- gate.overlap-co|; }",
            "overlap-count",
        ),
        (
            "component App inherits Window { property <[int]> ids <- Physics3D.trigger-bo|; }",
            "trigger-bodies",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source =
        "component App inherits Window { property <[int]> ids <- Physics3D.trigger-bodies(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Physics3D.trigger-bodies(world: physicsworld3d, trigger: int) -> [int]"
    );
    let source = r#"export component App inherits Window {
        property <physicsworld3d> world: Physics3D.new(Vector3D.new(0, 0, 0), 0.01);
        out property <[int]> occupied <- gate.overlap-handles;
        out property <int> count <- gate.overlap-count;
        out property <[int]> raw <- Physics3D.trigger-bodies(root.world, Physics3D.body-by-id(root.world, "gate"));
        SceneView3D { physics-world <- root.world; gate := Trigger3D { CollisionShape3D {} } }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let invalid = source.replace(
        "gate := Trigger3D {",
        "gate := Trigger3D { overlap-count: 2;",
    );
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn scene_section_properties_complete_and_validate_their_types() {
    let items = complete_at("component App inherits Window { SceneView3D { section-| } }");
    for (name, detail) in [
        ("section-point", "point3d"),
        ("section-normal", "vector3d"),
        ("section-cap-color", "color"),
        ("section-planes", r#"recordlist<"SectionPlane3D">"#),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == detail),
            "{items:?}"
        );
    }
    let valid = r#"
struct ClipPlane { point: point3d, normal: vector3d, cap-color: color }
export component App inherits Window {
    property <float> offset: 0;
    SceneView3D {
        section-point <- Point3D.new(root.offset, 0, 0);
        section-normal: Vector3D.new(0, 1, 0);
        section-cap-color: #ffa550;
        section-planes: [ClipPlane { point: Point3D.new(0, 1, 0), normal: Vector3D.new(0, -1, 0), cap-color: #64c9ef }];
    }
}
"#;
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    let fields = complete_at(&valid.replace("cap-color: #64c9ef", "cap-co|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "cap-color" && item["detail"] == "color")
    );
    let hits = complete_at(
        "component App inherits Window { in property <hit3d> sample; out property <int> plane: root.sample.section-plane-|; }",
    );
    assert!(
        hits.iter()
            .any(|item| item["label"] == "section-plane-index" && item["detail"] == "int")
    );
    let wrong_row = valid
        .replace("normal: vector3d,", "normal: point3d,")
        .replace(
            "normal: Vector3D.new(0, -1, 0)",
            "normal: Point3D.new(0, -1, 0)",
        );
    let diagnostics = analysis::analyze(URI, &wrong_row, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"].as_str().is_some_and(|message| {
                message.contains("section planes")
                    && message.contains("normal")
                    && message.contains("vector3d")
            })
        }),
        "{diagnostics:?}"
    );
    for (source, field, expected) in [
        (
            valid.replace("#ffa550", "true"),
            "section-cap-color",
            "color",
        ),
        (
            valid.replace("Point3D.new", "Vector3D.new"),
            "section-point",
            "point3d",
        ),
        (
            valid.replace("Vector3D.new", "Point3D.new"),
            "section-normal",
            "vector3d",
        ),
    ] {
        let diagnostics = analysis::analyze(URI, &source, None).diagnostics;
        let line = source.lines().position(|line| line.contains(field));
        assert!(
            diagnostics.values().flatten().any(|item| {
                let message = item["message"].as_str().unwrap_or_default();
                let reported = item["range"]["start"]["line"]
                    .as_u64()
                    .map(|line| line as usize);
                reported == line && message.contains(expected)
            }),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn scene_camera_pixel_scale_exposes_typed_signatures() {
    for method in ["world-units-per-pixel", "input-world-units-per-pixel"] {
        let source = format!(
            "component App inherits Window {{ view := SceneView3D {{}} out property <float> units <- view.{method}(Point3D.new(0,0,0)); }}"
        );
        assert!(analysis::analyze(URI, &source, None).diagnostics.is_empty());
        let at = source.find("Point3D.new").unwrap();
        let signature = completion::signature_help(&source, (0, at), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!("{method}(world: point3d) -> float")
        );
        let invalid = source.replace("Point3D.new(0,0,0)", "Point2D.new(0px, 0px)");
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty()
        );
    }
}

#[test]
fn scene_view_queries_complete_and_report_argument_types() {
    let items = complete_at(
        "component App inherits Window { view := SceneView3D {} out property <hit3d> result: view.|; }",
    );
    for method in [
        "project",
        "project-bounds",
        "point-visible",
        "screen-ray",
        "input-ray",
        "world-units-per-pixel",
        "input-world-units-per-pixel",
        "unproject",
        "pick",
        "hit",
        "hit-all",
        "hit-row",
        "hit-subset",
        "hit-instance",
        "ray-hit",
        "ray-hit-all",
        "ray-hit-row",
        "ray-hit-subset",
        "ray-hit-instance",
        "closest-point",
        "closest-point-row",
        "pick-in-rect",
        "pick-nodes-in-rect",
        "pick-visible-in-rect",
        "pick-visible-nodes-in-rect",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == method),
            "{method}: {items:?}"
        );
    }
    let source = r#"component App inherits Window {
        view := SceneView3D {}
        out property <point3d> result <- view.unproject(Point2D.new(0px, 0px), 2, Point3D.new(0, 0, 0));
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let position = analysis::Source::new(source)
        .coordinates(source.find("unproject(").unwrap() + "unproject(".len());
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp","params":{
            "textDocument":{"uri":URI},"position":{"line":position.0,"character":position.1}
        }}),
    ]);
    let result = &messages.iter().find(|result| result["id"] == 2).unwrap()["result"];
    assert_eq!(
        result["signatures"][0]["label"],
        "unproject(point: point2d, depth: float, fallback: point3d) -> point3d"
    );
    for (method, parameters) in [
        ("closest-point", "origin: point3d, radius: float"),
        (
            "closest-point-row",
            "origin: point3d, radius: float, row: int",
        ),
    ] {
        let partial = format!(
            "component App inherits Window {{ view := SceneView3D {{}} out property <hit3d> result: view.{method}("
        );
        let signature = completion::signature_help(&partial, (0, partial.len()), None);
        let signature = &signature["signatures"][0];
        assert_eq!(
            signature["label"],
            format!("{method}({parameters}) -> hit3d")
        );
        assert!(
            signature["documentation"]["value"]
                .as_str()
                .is_some_and(|text| text.contains("section plane")),
            "{signature:?}"
        );
    }
    for (method, result) in [
        ("pick-visible-in-rect", "[int]"),
        ("pick-visible-nodes-in-rect", "[string]"),
    ] {
        let partial = format!(
            "component App inherits Window {{ view := SceneView3D {{}} out property <{result}> selected: view.{method}("
        );
        let signature = completion::signature_help(&partial, (0, partial.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!("{method}(start: point2d, end: point2d) -> {result}")
        );
    }
    let wrong = source.replace("Point2D.new(0px, 0px)", r#""bad""#);
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("point2d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn world_transform_queries_complete_and_show_their_geometry_types() {
    for (method, result, parameters) in [
        (
            "node-position",
            "point3d",
            "node: string, fallback: point3d",
        ),
        (
            "node-orientation",
            "quaternion3d",
            "node: string, fallback: quaternion3d",
        ),
        ("node-scale", "vector3d", "node: string, fallback: vector3d"),
        (
            "map-vector",
            "vector3d",
            "from: string, to: string, vector: vector3d, fallback: vector3d",
        ),
    ] {
        let before =
            format!("component App inherits Window {{ property <{result}> value: Scene3D.");
        let completion = complete_at(&format!("{before}|; }}"));
        assert!(
            completion.iter().any(|item| item["label"] == method),
            "{method}"
        );
        let call = format!("{before}{method}(");
        let signature = completion::signature_help(&call, (0, call.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!("Scene3D.{method}(objects: [record] | scenemodel3d, {parameters}) -> {result}")
        );
    }
}

#[test]
fn point_visibility_query_has_a_typed_editor_signature() {
    let source = "component App inherits Window { view := SceneView3D {} out property <bool> lit <- view.point-visible(Point3D.new(0,0,0), 0.01); }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let (start, _) = source.split_once(", 0.01").unwrap();
    let partial = format!("{start}, ");
    let signature = completion::signature_help(&partial, (0, partial.len()), None);
    assert_eq!(signature["activeParameter"], 1);
    assert_eq!(
        signature["signatures"][0]["label"],
        "point-visible(world: point3d, bias: float) -> bool"
    );
    let wrong = source.replace("0.01", "5px");
    assert!(
        analysis::analyze(URI, &wrong, None)
            .diagnostics
            .values()
            .flatten()
            .any(|d| {
                d["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("float"))
            })
    );
}

#[test]
fn projected_bounds_expose_typed_fields_and_signature() {
    let code = "component App inherits Window { view := SceneView3D {} property <bounds3d> box; out property <bounds2d> overlay <- view.project-bounds(root.box); out property <length> width-px <- root.overlay.width; }";
    assert!(analysis::analyze(URI, code, None).diagnostics.is_empty());
    let opening = code.find("view.project-bounds(").unwrap() + "view.project-bounds(".len();
    let signature = completion::signature_help(code, (0, opening), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "project-bounds(bounds: bounds3d) -> bounds2d"
    );
    let bounds_type = complete_at("component App inherits Window { property <bounds2|> overlay; }");
    assert!(bounds_type.iter().any(|item| item["label"] == "bounds2d"));
    let fields = complete_at(
        "component App inherits Window { property <bounds2d> overlay; property <length> width-px <- root.overlay.wid|; }",
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "width" && item["detail"] == "length")
    );
    let feedback = code.replace(
        "SceneView3D {}",
        "SceneView3D { width <- root.overlay.width; }",
    );
    assert!(
        analysis::analyze(URI, &feedback, None)
            .diagnostics
            .values()
            .flatten()
            .any(|d| {
                d["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("layout feedback"))
            })
    );
}

#[test]
fn view_rays_expose_fields_and_an_analytic_plane_hit_signature() {
    let code = "component App inherits Window { view := SceneView3D {} property <viewray3d> ray <- view.input-ray(Point2D.new(10px, 20px)); out property <hit3d> ground <- Scene3D.plane-hit(root.ray, Point3D.new(0,0,0), Vector3D.new(0,1,0)); }";
    assert!(analysis::analyze(URI, code, None).diagnostics.is_empty());
    let start = code.find("root.ray,").unwrap();
    let signature = completion::signature_help(code, (0, start), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.plane-hit(ray: viewray3d, plane-point: point3d, normal: vector3d) -> hit3d"
    );
    let fields = complete_at(
        "component App inherits Window { property <viewray3d> ray; property <float> far <- root.ray.far-dis|; }",
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "far-distance" && item["detail"] == "float")
    );
    let ty = complete_at("component App inherits Window { property <viewray|> ray; }");
    assert!(ty.iter().any(|item| item["label"] == "viewray3d"));
}

#[test]
fn subtree_bounds_completes_and_reports_scene_target_types() {
    let partial = "component App inherits Window { property <scenemodel3d> model; property <bounds3d> output <- Scene3D.subtree-bo|; }";
    let items = complete_at(partial);
    assert!(items.iter().any(|item| item["label"] == "subtree-bounds"));
    let code = "component App inherits Window { property <scenemodel3d> model; property <bounds3d> output <- Scene3D.subtree-bounds(root.model, \"rig\", 3); }";
    assert!(analysis::analyze(URI, code, None).diagnostics.is_empty());
    let start = code.find("\"rig\"").unwrap();
    let signature = completion::signature_help(code, (0, start), None);
    assert_eq!(signature["activeParameter"], 1);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.subtree-bounds(objects: [record] | scenemodel3d, target: string, layer-mask?: int) -> bounds3d"
    );
    let wrong = code.replace("\"rig\"", "8px");
    assert!(
        analysis::analyze(URI, &wrong, None)
            .diagnostics
            .values()
            .flatten()
            .any(|d| {
                d["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("string"))
            })
    );
}

#[test]
fn effective_texture_dimensions_complete_as_read_only_viewport_integers() {
    let source = r#"component App inherits Window {
        view := SceneView3D {}
        other := Rectangle {}
        out property <int> extent: view.effective-texture-width;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let candidates = complete_at(&source.replace("effective-texture-width", "effective-texture-|"));
    for property in ["effective-texture-width", "effective-texture-height"] {
        assert!(
            candidates.iter().any(|item| {
                item["label"] == property
                    && item["detail"]
                        .as_str()
                        .is_some_and(|detail| detail.contains("read-only int"))
            }),
            "{candidates:?}"
        );
    }
    let unrelated =
        complete_at(&source.replace("view.effective-texture-width", "other.effective-|"));
    assert!(
        !unrelated
            .iter()
            .any(|item| item["label"] == "effective-texture-width")
    );
    let bindings = complete_at(&source.replace("SceneView3D {}", "SceneView3D { effective-| }"));
    assert!(
        !bindings
            .iter()
            .any(|item| item["label"] == "effective-texture-width")
    );
}

#[test]
fn scene_render_stats_type_and_readout_fields_complete() {
    let source = r#"component Demo inherits Window {
        view := SceneView3D { render-stats-revision: 1; particle-budget: 80; }
        property <renderstats3d> sample: view.render-stats();
        out property <int> draws: root.sample.mesh-draws;
        out property <int> calls: root.sample.draw-calls;
        out property <bool> counted: root.sample.commands-complete;
        out property <int> texture-bytes: root.sample.cached-texture-bytes;
        out property <string> backend: root.sample.graphics-backend;
        out property <int> cadence: root.sample.frames-per-second;
        out property <bool> presented: root.sample.presentation-timing-valid;
        out property <int> particle-count: root.sample.particle-candidates;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    for (input, label) in [
        (
            source.replace("view.render-stats()", "view.render-s|"),
            "render-stats",
        ),
        (
            source.replace("root.sample.mesh-draws", "root.sample.mesh-|"),
            "mesh-draws",
        ),
        (
            source.replace("root.sample.draw-calls", "root.sample.draw-|"),
            "draw-vertex-references",
        ),
        (
            source.replace("root.sample.commands-complete", "root.sample.commands-|"),
            "commands-complete",
        ),
        (
            source.replace(
                "root.sample.cached-texture-bytes",
                "root.sample.cached-tex|",
            ),
            "cached-texture-bytes",
        ),
        (
            source.replace("root.sample.graphics-backend", "root.sample.graphics-|"),
            "graphics-backend",
        ),
        (
            source.replace("root.sample.frames-per-second", "root.sample.frames-per-|"),
            "frames-per-second",
        ),
        (
            source.replace(
                "root.sample.presentation-timing-valid",
                "root.sample.presentation-timing-|",
            ),
            "presentation-timing-valid",
        ),
        (
            source.replace("render-stats-revision: 1;", "render-stats-r|"),
            "render-stats-revision",
        ),
        (
            source.replace("particle-budget: 80;", "particle-bu|"),
            "particle-budget",
        ),
        (
            source.replace("root.sample.particle-candidates", "root.sample.particle-c|"),
            "particle-candidates",
        ),
    ] {
        let candidates = complete_at(&input);
        assert!(
            candidates.iter().any(|item| item["label"] == label),
            "{candidates:?}"
        );
    }
}

#[test]
fn view_camera_queries_offer_zero_argument_signatures() {
    let source = r#"component Demo inherits Window {
        view := SceneView3D { auto-camera: true; }
        out property <string> selected: view.active-camera();
        out property <int> selected-row: view.active-camera-row();
        out property <bool> ready: view.has-active-camera();
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let completion = complete_at(&source.replace("view.active-camera()", "view.active-c|"));
    for method in ["active-camera", "active-camera-row", "active-camera-node"] {
        assert!(
            completion.iter().any(|item| item["label"] == method),
            "{completion:?}"
        );
    }
    let argument = source.find("active-camera-row(").unwrap() + "active-camera-row(".len();
    let help = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(argument),
        None,
    );
    assert_eq!(help["signatures"][0]["label"], "active-camera-row() -> int");
}

#[test]
fn scene_rectangle_selection_has_typed_editor_methods() {
    for method in [
        "pick-scene-nodes-in-rect",
        "pick-visible-scene-nodes-in-rect",
    ] {
        let call = format!("{method}(Point2D.new(0px, 0px), Point2D.new(3px, 5px))");
        let source = format!(
            "export component App inherits Window {{ view := SceneView3D {{}}
               out property <[string]> picked <- view.{call}; }}"
        );
        let prefix = &method[..method.len() - 3];
        let items = complete_at(&source.replace(&call, &format!("{prefix}|")));
        assert!(
            items.iter().any(|item| item["label"] == method
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.ends_with("-> [string]"))),
            "{items:?}"
        );
        let argument = source.find(&call).unwrap() + method.len() + 1;
        let help = completion::signature_help(
            &source,
            analysis::Source::new(&source).coordinates(argument),
            None,
        );
        assert_eq!(
            help["signatures"][0]["label"],
            format!("{method}(start: point2d, end: point2d) -> [string]")
        );
        assert!(analysis::analyze(URI, &source, None).diagnostics.is_empty());
    }
}

#[test]
fn viewport_item_hit_completes_and_exposes_typed_results() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        property <hit3d> hit: view.hit-item(Point2D.new(1px, 2px));
        property <point2d> local: root.hit.item-position;
        property <string> panel: root.hit.item-source;
        property <bool> accepts-touch: root.hit.item-input;
        property <string> child-id: root.hit.item-child-id;
        property <string> child-kind: root.hit.item-child-kind;
        property <point2d> child-position: root.hit.item-child-position;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let method = complete_at(&source.replace("view.hit-item", "view.hit-i|"));
    assert!(method.iter().any(|item| item["label"] == "hit-item"));
    for (name, ty) in [
        ("item-source", "string"),
        ("item-position", "point2d"),
        ("item-input", "bool"),
        ("item-child-id", "string"),
        ("item-child-kind", "string"),
        ("item-child-position", "point2d"),
    ] {
        let fields = complete_at(&source.replace(&format!("root.hit.{name}"), "root.hit.item-|"));
        assert!(fields.iter().any(|item| {
            item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(ty))
        }));
    }
    let call = source.find("hit-item(").unwrap() + "hit-item(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(call),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "hit-item(point: point2d) -> hit3d"
    );
}
