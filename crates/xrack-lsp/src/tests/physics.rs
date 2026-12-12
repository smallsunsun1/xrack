use super::*;

#[test]
fn collision_debug_completes_and_named_shapes_expose_size_literals() {
    let fields = complete_at("component Room inherits SceneView3D { collision-deb| }");
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "collision-debug" && item["detail"] == "bool")
    );
    let source = r#"
    export component Demo inherits Window {
        property <vector3d> proxy-size: Vector3D.new(0.5, 2, 1);
        view := SceneView3D {
            collision-debug: true;
            barrier := Model3D {
                proxy := CollisionShape3D { size: Vector3D.new(0.5, 2, 1); }
            }
        }
    }"#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.values().flatten().next().is_none(), "{valid:?}");
    let bad = source.replace("collision-debug: true", "collision-debug: 1");
    let invalid = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(invalid.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("bool"))
    }));
    let selection = completion::scene_object_source(source, "Demo", Some("view"), "barrier/proxy")
        .expect("named collision shape");
    let fields = selection["fields"].as_array().expect("shape size fields");
    assert_eq!(fields.len(), 3);
    for (field, (name, value)) in
        fields
            .iter()
            .zip([("size-x", 0.5), ("size-y", 2.0), ("size-z", 1.0)])
    {
        assert_eq!(field["name"], name);
        assert_eq!(field["value"], value);
    }
    let offset = source.find("proxy :=").expect("collider declaration");
    let before = &source[..offset];
    let line = before.lines().count();
    let column = before
        .rsplit('\n')
        .next()
        .expect("declaration prefix")
        .chars()
        .count()
        + 1;
    let at_definition = completion::scene_object_source_at(source, line, column, "barrier/proxy")
        .expect("mounted collider definition");
    assert_eq!(at_definition["fields"], selection["fields"]);
    assert!(
        completion::scene_object_source_at(source, line, column + 1, "barrier/proxy").is_none()
    );
    let bound = source.replace("size: Vector3D.new(0.5, 2, 1);", "size <- root.proxy-size;");
    let selection = completion::scene_object_source(&bound, "Demo", Some("view"), "barrier/proxy")
        .expect("bound collision shape");
    assert_eq!(selection["fields"], serde_json::json!([]));
    assert_eq!(selection["bindings"], serde_json::json!(["size"]));
}

#[test]
fn spatial_colliders_complete_in_nodes_and_expose_prepared_scene_queries() {
    for kind in ["Node3D", "Model3D"] {
        let source = format!("component Room inherits SceneView3D {{ {kind} {{ Collis| }} }}");
        let fields = complete_at(&source);
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == "CollisionShape3D"),
            "{fields:?}"
        );
        let settings = complete_at(&source.replace("Collis|", "coll|"));
        assert!(
            settings
                .iter()
                .any(|item| item["label"] == "collidable" && item["detail"] == "bool")
        );
    }
    let options = complete_at(
        r#"component Room inherits SceneView3D {
        wall := Model3D { CollisionShape3D { shape: "sp|here"; } }
    }"#,
    );
    assert!(options.iter().any(|item| item["label"] == "sphere"));
    let prefix = "component App inherits Window { view := SceneView3D {} property <scenemodel3d> scene: view.";
    let methods = complete_at(&(prefix.to_owned() + "prepa|"));
    assert!(methods.iter().any(|item| item["label"] == "prepared-model"));
    let call = prefix.to_owned() + "prepared-model(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "prepared-model() -> scenemodel3d"
    );

    let source = r#"
        export component App inherits Window {
            view := SceneView3D {
                Node3D { trigger: true; CollisionShape3D { shape: "sphere"; } }
                Model3D { collidable: true; CollisionShape3D {} }
            }
            out property <scenemodel3d> scene <- view.prepared-model();
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("Model3D { collidable: true;", "Camera3D {");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"].as_str().is_some_and(|message| {
                message.contains("CollisionShape3D") && message.contains("parent")
            })
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_world_completion_and_mutation_diagnostics() {
    let source =
        "export component Demo inherits Window { property <physicsworld3d> world: Physics3D.ne|; }";
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "new"), "{items:?}");
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.add-b|";
    let items = complete_at(source);
    assert!(
        items.iter().any(|item| item["label"] == "add-box"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.add-sphere(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.add-sphere(world: physicsworld3d, center: point3d, radius: float, mass: float, friction: float, restitution: float) -> int"
    );

    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-kin|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-kinematic-target"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-kinematic-target(root.world, 1, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-kinematic-target(world: physicsworld3d, body: int, center: point3d, rotation: vector3d) -> bool"
    );
    assert_eq!(help["activeParameter"], 2);

    let source = "component Demo inherits Window { property <physicsworld3d> world; property <[int]> entered: Physics3D.trigger-en|";
    let items = complete_at(source);
    assert!(
        items.iter().any(|item| item["label"] == "trigger-entered"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; property <[int]> entered: Physics3D.trigger-entered(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.trigger-entered(world: physicsworld3d, trigger: int) -> [int]"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-coll|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-collision-filter"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-collision-filter(root.world, 1, 2, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-collision-filter(world: physicsworld3d, body: int, group: int, ignore-groups: int) -> bool"
    );
    assert_eq!(help["activeParameter"], 3);

    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.add-revo|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "add-revolute-joint"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; property <float> angle: Physics3D.joint-position(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.joint-position(world: physicsworld3d, joint: int) -> float"
    );
    assert_eq!(help["activeParameter"], 1);

    let rejected = "export component Demo inherits Window { property <physicsworld3d> world; property <bool> invalid <- Physics3D.set-collision-filter(root.world, 1, 2, 0); }";
    let diagnostics = analysis::analyze(URI, rejected, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("impure callback"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_character_options_complete_and_report_parameter_types() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-o|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-character-options"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-options(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-options(world: physicsworld3d, body: int, step-height: float, snap-distance: float, max-slope: float, push-mass: float) -> bool"
    );
    let resized = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-sh| } }",
    );
    assert!(
        resized
            .iter()
            .any(|item| item["label"] == "set-character-shape")
    );
    let source = "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-shape(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-shape(world: physicsworld3d, body: int, radius: float, segment-height: float) -> bool"
    );
    let climbing = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-cli| } }",
    );
    assert!(
        climbing
            .iter()
            .any(|item| item["label"] == "set-character-climbing")
    );
    let source = "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-climbing(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-climbing(world: physicsworld3d, body: int, enabled: bool) -> bool"
    );
}

#[test]
fn kinematic_contact_modes_have_typed_completions_and_require_callbacks() {
    let items = complete_at(
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-kinematic-contact-|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-kinematic-contact-reports"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-kinematic-contact-reports(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-kinematic-contact-reports(world: physicsworld3d, static-kinematic: bool, kinematic-kinematic: bool) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-kinematic-contact-reports(root.world, true, false);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_body_declarations_offer_completions_and_check_record_shapes() {
    let items = complete_at(
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.sync-|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "sync-bodies"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.sync-bodies(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.sync-bodies(world: physicsworld3d, bodies: [record], group?: string) -> bool"
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "sync-owned-bodies"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback edit() => { Physics3D.sync-owned-bodies(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.sync-owned-bodies(world: physicsworld3d, bodies: [record], group: string) -> bool"
    );
    let kinds = complete_at(
        r#"struct Body { body-kind: string } component Demo inherits Window { property <Body> body: Body { body-kind: "kin|" } }"#,
    );
    assert!(
        kinds.iter().any(|item| item["label"] == "kinematic"),
        "{kinds:?}"
    );
    let invalid = r#"
        struct Shape { shape: bool }
        struct Body { id: string, body-kind: string, position: point3d, shapes: [Shape] }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <[Body]> bodies;
            callback sync();
            sync() => { Physics3D.sync-bodies(root.world, root.bodies); }
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message
                    .contains("collision-shapes field `shape` requires type string"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_joint_break_limits_expose_thresholds_and_report_queries() {
    let items = complete_at(
        "component Demo inherits Window { callback arm(); arm() => { Physics3D.set-joint-br|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-joint-break-impulse"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback arm(); arm() => { Physics3D.set-joint-break-impulse(root.world, 1, 0.5, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-joint-break-impulse(world: physicsworld3d, joint: int, linear-limit: float, angular-limit: float) -> bool"
    );
    assert_eq!(help["activeParameter"], 3);
    let source = "component Demo inherits Window { property <physicsworld3d> world; out property <[int]> broken <- Physics3D.broken-joints(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.broken-joints(world: physicsworld3d) -> [int]"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> accepted <- Physics3D.set-joint-break-impulse(root.world, 1, 0.5, 0);
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| item["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires an impure callback"))),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_position_motor_completes_and_requires_a_mutating_callback() {
    let items = complete_at(
        "component Demo inherits Window { callback drive(); drive() => { Physics3D.set-joint-pos|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-joint-position-motor"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback drive(); drive() => { Physics3D.set-joint-position-motor(root.world, 1, 62, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-joint-position-motor(world: physicsworld3d, joint: int, target: float, stiffness: float, damping: float, max-force: float) -> bool"
    );
    assert_eq!(help["activeParameter"], 3);

    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> accepted <- Physics3D.set-joint-position-motor(root.world, 1, 62, 100, 18, 55);
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| item["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires an impure callback"))),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_world_settings_have_typed_completions_and_runtime_effects() {
    let items = complete_at(
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-ccd|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "set-ccd-substeps"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-soft-ccd(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-soft-ccd(world: physicsworld3d, body: int, distance: float) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-gravity(root.world, Vector3D.new(0, -10, 0));
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn scene_physics_debug_properties_complete_and_type_check() {
    let items = complete_at("component Demo inherits Window { SceneView3D { physics-|");
    for label in ["physics-world", "physics-debug", "physics-debug-body"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let valid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            SceneView3D { physics-world <- root.world; physics-debug <- true; physics-debug-body <- 3; }
        }
    "#;
    let result = analysis::analyze(URI, valid, None);
    assert!(
        result.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        result.diagnostics
    );
    let invalid = valid.replace(
        "physics-world <- root.world",
        "physics-world: \"not a world\"",
    );
    let result = analysis::analyze(URI, &invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("physicsworld3d"))),
        "{:?}",
        result.diagnostics,
    );
}
