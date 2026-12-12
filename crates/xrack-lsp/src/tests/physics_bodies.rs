use super::*;

#[test]
fn authored_physics_scene_completes_local_joint_declarations() {
    let source =
        "component App inherits Window { callback install(); install() => { Physics3D.sync-scene(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.sync-scene(world: physicsworld3d, bodies: [record], joints: [record], group?: string) -> bool"
    );
    let items = complete_at(
        "component App inherits Window { callback install() => { Physics3D.sync-owned-s|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "sync-owned-scene"),
        "{items:?}"
    );
    let source =
        "component App inherits Window { callback install() => { Physics3D.sync-owned-scene(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.sync-owned-scene(world: physicsworld3d, bodies: [record], joints: [record], group: string) -> bool"
    );
    let items = complete_at(
        "component App inherits Window { callback save() => { Physics3D.capture-group-m|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "capture-group-motion"),
        "{items:?}"
    );
    let source =
        "component App inherits Window { callback load() => { Physics3D.restore-group-motion(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.restore-group-motion(world: physicsworld3d, group: string, tokens: [string]) -> bool"
    );
    let kinds = complete_at(
        r#"struct Joint { joint-kind: string } component App inherits Window { property <Joint> hinge: Joint { joint-kind: "revo|" } }"#,
    );
    assert!(
        kinds.iter().any(|item| item["label"] == "revolute"),
        "{kinds:?}"
    );
    let invalid = r#"
        struct Shape { shape: string }
        struct Body { id: string, body-kind: string, position: point3d, shapes: [Shape] }
        struct Joint {
            id: string, joint-kind: string, first: string, second: string,
            first-anchor: float, second-anchor: point3d,
        }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <[Body]> bodies;
            property <[Joint]> joints;
            callback install();
            install() => { Physics3D.sync-scene(root.world, root.bodies, root.joints); }
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d field named `first-anchor`"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn solid_contact_event_commands_expose_typed_list_reads() {
    let items =
        complete_at("component App inherits Window { property <[int]> hits: Physics3D.contact-en|");
    assert!(
        items.iter().any(|item| item["label"] == "contact-entered"),
        "{items:?}"
    );
    let call = "component App inherits Window { property <[int]> hits: Physics3D.contact-entered(";
    let help = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.contact-entered(world: physicsworld3d, body: int) -> [int]"
    );
    let call = "component App inherits Window { property <[int]> hits: Physics3D.contact-events(";
    let help = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.contact-events(world: physicsworld3d, body: int) -> [int]"
    );
    let impure = r#"
        export component App inherits Window {
            property <physicsworld3d> world;
            property <bool> track <- Physics3D.set-contact-events(root.world, 1, true);
        }
    "#;
    let result = analysis::analyze(URI, impure, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn scene_model_body_attachment_completes_and_checks_its_type() {
    let source = r#"
        struct BodyVisual {
            id: string, mesh: string, x: float, y: float, z: float, scale-x: float, scale-y: float,
            scale-z: float, yaw: float, pitch: float, roll: float, color: color,
            physics-body: string,
        }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            SceneView3D {
                physics-world <- root.world;
                model <- [BodyVisual {
                    id: "visual", mesh: "primitive:box", x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                    yaw: 0, pitch: 0, roll: 0, color: #ffffff, physics-body: "mover",
                }];
            }
        }
    "#;
    let items = complete_at(&source.replace("physics-body: \"mover\"", "physics-b|"));
    assert!(
        items.iter().any(|item| item["label"] == "physics-body"),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    let invalid = source
        .replace("physics-body: string", "physics-body: int")
        .replace("physics-body: \"mover\"", "physics-body: 3");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"].as_str().is_some_and(
                |message| message.contains("requires a string field named `physics-body`")
            )),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_clock_exposes_typed_commands_and_interpolated_reads() {
    let items = complete_at(
        "component Demo inherits Window { callback tick(); tick() => { Physics3D.advan|",
    );
    for label in ["advance", "advance-realtime"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { callback seek(); seek() => { Physics3D.advance(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.advance(world: physicsworld3d, elapsed: float, max-steps: int) -> int"
    );
    let valid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <point3d> drawn <- Physics3D.interpolated-position(root.world, 1);
        }
    "#;
    let result = analysis::analyze(URI, valid, None);
    assert!(
        result.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn physics_kinematic_handoff_and_pivot_target_have_typed_signatures() {
    let items = complete_at(
        "component Demo inherits Window { callback change(); change() => { Physics3D.set-kinematic|",
    );
    for label in [
        "set-kinematic",
        "set-kinematic-target",
        "set-kinematic-target-with-pivot",
    ] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-kinematic-target-with-pivot(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-kinematic-target-with-pivot(world: physicsworld3d, body: int, position: point3d, rotation: vector3d, pivot: vector3d) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> changed <- Physics3D.set-kinematic(root.world, 1, true);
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
fn physics_mass_properties_share_completion_signatures_and_effects() {
    let items = complete_at(
        "component Demo inherits Window { callback change(); change() => { Physics3D.set-mass|",
    );
    for label in ["set-mass", "set-mass-properties"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-inertia-matrix(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-inertia-matrix(world: physicsworld3d, body: int, mass: float, local-center: point3d, column-x: vector3d, column-y: vector3d, column-z: vector3d) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-default-density(root.world, 2);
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
fn physics_character_jump_request_exposes_both_windows_and_requires_a_callback() {
    let items = complete_at(
        "component Demo inherits Window { callback jump(); jump() => { Physics3D.request-character-j|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "request-character-jump"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback jump(); jump() => { Physics3D.request-character-jump(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.request-character-jump(world: physicsworld3d, body: int, speed: float, buffer-seconds: float, coyote-seconds: float) -> bool"
    );
    let count = complete_at(
        "component Demo inherits Window { out property <int> count <- Physics3D.character-jump-c|",
    );
    assert!(
        count
            .iter()
            .any(|item| item["label"] == "character-jump-count"),
        "{count:?}"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> jumped <- Physics3D.request-character-jump(root.world, 1, 4, 0.1, 0.1);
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
fn physics_materials_expose_signatures_and_require_mutable_callbacks() {
    let items = complete_at(
        "component Demo inherits Window { callback change(); change() => { Physics3D.set-mat|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "set-material"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-material(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-material(world: physicsworld3d, body: int, static-friction: float, dynamic-friction: float, restitution: float) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-material(root.world, 1, 0.9, 0.3, 0);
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
fn physics_shape_queries_complete_and_share_collider_record_types() {
    let items = complete_at(
        "component Demo inherits Window { out property <physicshit3d> hit: Physics3D.shape-|",
    );
    for label in ["shape-cast", "shape-cast-all", "shape-overlap"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source =
        "component Demo inherits Window { out property <[int]> bodies: Physics3D.shape-overlap(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.shape-overlap(world: physicsworld3d, center: point3d, rotation: vector3d, shapes: [record], group-mask?: int, ignore-body?: int, include-sensors?: bool) -> [int]"
    );
    let source = r#"
        struct BadShape { shape: float }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <[BadShape]> shapes;
            property <[int]> inside <-
                Physics3D.shape-overlap(root.world, Point3D.new(0, 0, 0), Vector3D.new(0, 0, 0), root.shapes);
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("shape") && message.contains("string"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_ray_queries_complete_with_filters_and_hit_fields() {
    let items = complete_at(
        "component Demo inherits Window { out property <physicshit3d> hit: Physics3D.ray-c|",
    );
    for label in ["ray-cast", "ray-cast-all"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { out property <[physicshit3d]> hits: Physics3D.ray-cast-all(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.ray-cast-all(world: physicsworld3d, origin: point3d, direction: vector3d, max-distance: float, group-mask?: int, ignore-body?: int, include-sensors?: bool) -> [physicshit3d]"
    );
    let items = complete_at(
        "component Demo inherits Window { property <physicshit3d> result; out property <float> distance: root.result.dis|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "distance"),
        "{items:?}"
    );
}

#[test]
fn physics_character_hit_reports_complete_and_return_typed_contacts() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-hit-r|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-character-hit-reports"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <[physicscontact3d]> hits: Physics3D.character-hits(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.character-hits(world: physicsworld3d, body: int) -> [physicscontact3d]"
    );
}

#[test]
fn physics_body_control_completion_shows_world_space_point() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.apply-force-a|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "apply-force-at"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback run(); run() => { Physics3D.apply-force-at(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.apply-force-at(world: physicsworld3d, body: int, force: vector3d, point: point3d) -> bool"
    );
    let rejected = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <bool> invalid <- Physics3D.set-gravity-scale(root.world, 1, 0);
        }
    "#;
    let diagnostics = analysis::analyze(URI, rejected, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_contact_type_completion_exposes_report_fields() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-contact-r|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-contact-reports"),
        "{items:?}"
    );
    let source = r#"
        export component Demo inherits Window {
            property <physicscontact3d> latest;
            property <float> strength: root.latest.normal-i|;
        }
    "#;
    let items = complete_at(source);
    assert!(
        items.iter().any(|item| item["label"] == "normal-impulse"),
        "{items:?}"
    );
    let source = "export component Demo inherits Window { property <[physicscontact3d]> recent: Physics3D.contacts(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.contacts(world: physicsworld3d, body: int) -> [physicscontact3d]"
    );
}

#[test]
fn physics_shape_records_complete_and_validate() {
    let source =
        "component Demo inherits Window { callback run(); run() => { Physics3D.add-kinematic-b|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "add-kinematic-body"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback run(); run() => { Physics3D.add-trigger(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.add-trigger(world: physicsworld3d, center: point3d, rotation: vector3d, shapes: [record]) -> int"
    );
    let inline = r#"
        struct Collider { shape: string }
        component Demo inherits Window {
            property <physicsworld3d> world;
            callback run();
            run() => {
                Physics3D.add-body(root.world, Point3D.new(0, 0, 0), Vector3D.new(0, 0, 0),
                    [Collider { shape: "|" }], 0, 0, 0);
            }
        }
    "#;
    let items = complete_at(inline);
    assert!(
        items.iter().any(|item| item["label"] == "plane"),
        "{items:?}"
    );
    assert!(
        items.iter().any(|item| item["label"] == "capsule"),
        "{items:?}"
    );
    for name in ["mesh", "convex-mesh", "heightfield"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let trigger = inline
        .replace("Physics3D.add-body", "Physics3D.add-trigger")
        .replace("}], 0, 0, 0);", "}]);");
    let items = complete_at(&trigger);
    assert!(
        items.iter().any(|item| item["label"] == "convex-mesh"),
        "{items:?}"
    );
    for name in ["mesh", "heightfield", "plane"] {
        assert!(!items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let source = r#"
        struct Collider { shape: string, size: float }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            callback run();
            run() => {
                Physics3D.add-trigger(root.world, Point3D.new(0, 0, 0), Vector3D.new(0, 0, 0),
                    [Collider { shape: "box", size: 1 }]);
            }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"].as_str().is_some_and(|message| {
                message.contains("collision-shapes field `size` requires type vector3d")
            })
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn compound_collision_shapes_complete_and_validate_without_a_visual_mesh() {
    let template = r##"
struct Shape { shape: string, position: point3d, size: vector3d }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, collision-shapes: [Shape],
}
export component Demo inherits Window {
    SceneView3D {
        model <- [Actor { id: "body", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            collision-shapes: [Shape { shape: KIND, position: Point3D.new(1, 0, 0), size: Vector3D.new(1, 2, 3) }],
        }];
    }
}
"##;
    let items = complete_at(&template.replace("KIND", r#""cy|""#));
    assert!(
        items.iter().any(|item| item["label"] == "cylinder"),
        "{items:?}"
    );
    for (prefix, name) in [("ca", "capsule"), ("me", "mesh")] {
        let items = complete_at(&template.replace("KIND", &format!(r#""{prefix}|""#)));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let options = complete_at(&template.replace("KIND", r#""|""#));
    assert!(
        !options.iter().any(|item| item["label"] == "torus"),
        "{options:?}"
    );
    let good = template.replace("KIND", r#""box""#);
    assert!(analysis::analyze(URI, &good, None).diagnostics.is_empty());
    let bad = good
        .replace("size: vector3d", "size: float")
        .replace("size: Vector3D.new(1, 2, 3)", "size: 2");
    let diagnostics = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("collision-shapes")
                && message.contains("size")
                && message.contains("vector3d")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn triangle_mesh_records_complete_nested_fields_and_validate_vertex_types() {
    let source = r##"
struct Vertex { position: point3d, normal: vector3d, u: float, v: float }
struct MeshData { vertices: [Vertex], indices: [int] }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, geometry: MeshData,
}
export component App inherits Window {
    in property <[Vertex]> points: [];
    SceneView3D { model: [
        Actor { id: "panel", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            geometry: MeshData { FIELD },
        },
    ]; }
}
"##;
    let items = complete_at(&source.replace("FIELD", "ver|"));
    assert!(
        items.iter().any(|item| item["label"] == "vertices"),
        "{items:?}"
    );
    let good = source.replace("FIELD", "vertices: root.points, indices: [0, 1, 2]");
    assert!(analysis::analyze(URI, &good, None).diagnostics.is_empty());
    let bad = good.replace("position: point3d", "position: vector3d");
    let diagnostics = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("3D vertex")
                && message.contains("position")
                && message.contains("point3d")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn spatial_physics_completes_parented_items_and_typed_bindings() {
    for (body, label, detail) in [
        ("SceneView3D { Rig| }", "RigidBody3D", ""),
        ("SceneView3D { tether := Phys| }", "PhysicsJoint3D", ""),
        (
            "SceneView3D { RigidBody3D { Coll| } }",
            "CollisionShape3D",
            "",
        ),
        (
            "SceneView3D { RigidBody3D { restitu| } }",
            "restitution",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { gravity-e| } }",
            "gravity-enabled",
            "bool",
        ),
        (
            "SceneView3D { RigidBody3D { gravity-s| } }",
            "gravity-scale",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { linear-d| } }",
            "linear-damping",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { angular-d| } }",
            "angular-damping",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { linear-a| } }",
            "linear-axis-lock",
            "int",
        ),
        (
            "SceneView3D { RigidBody3D { angular-a| } }",
            "angular-axis-lock",
            "int",
        ),
        (
            "SceneView3D { PhysicsJoint3D { first-an| } }",
            "first-anchor",
            "point3d",
        ),
        (
            r#"SceneView3D { RigidBody3D { CollisionShape3D { shape: "sphere|"; } } }"#,
            "sphere",
            "",
        ),
    ] {
        let source = format!("component App inherits Window {{ {body} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && (detail.is_empty() || item["detail"] == detail)),
            "{body}: {items:?}"
        );
    }
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D {
                anchor := RigidBody3D {}
                PhysicsJoint3D { first: "an|"; }
            }
            SceneView3D { another-view := RigidBody3D {} }
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "anchor"));
    assert!(!items.iter().any(|item| item["label"] == "another-view"));
    let items = complete_at("component App inherits Window { Coll| }");
    assert!(!items.iter().any(|item| item["label"] == "CollisionShape3D"));
    let valid = "component App inherits Window { SceneView3D { RigidBody3D { gravity-enabled: false; gravity-scale: -0.5; linear-axis-lock: 3; angular-axis-lock: 2; linear-damping: 4; angular-damping: 0.5; CollisionShape3D {} } } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    let invalid = valid.replace("linear-axis-lock: 3", "linear-axis-lock: false");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn authored_rigid_body_mass_modes_complete_and_validate_inertia_columns() {
    let source = r#"
        struct BodyInertia { column-x: vector3d, column-y: vector3d, column-z: vector3d }
        component App inherits Window {
            SceneView3D { RigidBody3D {
                mass-mode: "inertia-matrix";
                inertia-matrix: BodyInertia {
                    column-x: Vector3D.new(2, 0, 0),
                    column-y: Vector3D.new(0, 3, 0),
                    column-z: Vector3D.new(0, 0, 4),
                };
                CollisionShape3D {}
            } }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let mode_items =
        complete_at(&source.replace("mass-mode: \"inertia-matrix\"", "mass-mode: \"inertia-|\""));
    for mode in ["inertia-matrix", "inertia-tensor"] {
        assert!(mode_items.iter().any(|item| item["label"] == mode));
    }
    let field_items =
        complete_at(&source.replace("mass-mode: \"inertia-matrix\";", "center-of-mass-or|"));
    assert!(field_items.iter().any(|item| {
        item["label"] == "center-of-mass-orientation" && item["detail"] == "quaternion3d"
    }));
    let invalid = source
        .replace("column-z: vector3d", "column-z: float")
        .replace("column-z: Vector3D.new(0, 0, 4)", "column-z: 4");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("inertia-matrix") && message.contains("column-z")
        })
    }));
    let invalid = source.replace("mass-mode: \"inertia-matrix\"", "mass-mode: \"unknown\"");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn authored_physics_body_settings_complete_and_validate_materials() {
    for (body, prefix, property, ty) in [
        ("RigidBody3D", "physics-ma", "physics-material", ""),
        ("RigidBody3D", "filter-ig", "filter-ignore-groups", "int"),
        ("Trigger3D", "filter-gr", "filter-group", "int"),
        (
            "CharacterController3D",
            "simulation-en",
            "simulation-enabled",
            "bool",
        ),
    ] {
        let source =
            format!("component App inherits Window {{ SceneView3D {{ {body} {{ {prefix}| }} }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == property && (ty.is_empty() || item["detail"] == ty)),
            "{items:?}"
        );
    }
    let source = r#"
        struct Surface { dynamic-friction: float }
        component App inherits Window { SceneView3D {
            RigidBody3D { filter-group: 1; physics-material: Surface { dynamic-friction: 0.4 }; CollisionShape3D {} }
            Trigger3D { filter-ignore-groups: 2; simulation-enabled: false; CollisionShape3D {} }
            CharacterController3D { physics-material: Surface { dynamic-friction: 0.5 }; }
        } }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source
        .replace("dynamic-friction: float", "dynamic-friction: bool")
        .replace("dynamic-friction: 0.4", "dynamic-friction: true")
        .replace("dynamic-friction: 0.5", "dynamic-friction: true");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("physics-material") && message.contains("dynamic-friction")
        })
    }));
}

#[test]
fn character_controls_and_kinematic_targets_complete_with_spatial_types() {
    for (body, label, ty) in [
        ("CharacterCon|", "CharacterController3D", ""),
        ("CharacterController3D { move| }", "movement", "vector3d"),
        (
            "CharacterController3D { segment-| }",
            "segment-height",
            "float",
        ),
        (
            "CharacterController3D { mid-air-| }",
            "mid-air-control",
            "bool",
        ),
        (
            "CharacterController3D { inherit-platform-| }",
            "inherit-platform-velocity",
            "bool",
        ),
        (
            "CharacterController3D { wall-slide-sp| }",
            "wall-slide-speed",
            "float",
        ),
        (
            "CharacterController3D { wall-jump-lock| }",
            "wall-jump-lock-seconds",
            "float",
        ),
        ("RigidBody3D { target-pos| }", "target-position", "point3d"),
        (
            "RigidBody3D { target-orien| }",
            "target-orientation",
            "quaternion3d",
        ),
        ("RigidBody3D { target-piv| }", "target-pivot", "vector3d"),
        ("RigidBody3D { is-kin| }", "is-kinematic", "bool"),
    ] {
        let source = format!("component App inherits Window {{ SceneView3D {{ {body} }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && (ty.is_empty() || item["detail"] == ty)),
            "{body}: {items:?}"
        );
    }
    let invalid = "export component App inherits Window { CharacterController3D {} }";
    let report = analysis::analyze(URI, invalid, None);
    assert!(
        report.diagnostics[URI][0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("3D nodes require")
                || message.contains("direct SceneView3D"))
    );
    let valid = "component App inherits Window { SceneView3D { RigidBody3D { is-kinematic: true; target-pivot: Vector3D.new(1, 0, 0); CollisionShape3D {} } } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    let bad_pivot = valid.replace("Vector3D.new(1, 0, 0)", "Point3D.new(1, 0, 0)");
    assert!(
        !analysis::analyze(URI, &bad_pivot, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn platform_velocity_inheritance_completes_in_physics_callbacks() {
    let source = "component Demo inherits Window { callback enable() => { Physics3D.set-character-inherit-plat|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-character-inherit-platform-velocity"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback enable() => { Physics3D.set-character-inherit-platform-velocity(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-inherit-platform-velocity(world: physicsworld3d, body: int, enabled: bool) -> bool"
    );
}

#[test]
fn character_wall_options_expose_typed_configuration_and_wall_normal() {
    let source = "component App inherits Window { callback configure() => { Physics3D.set-character-wall-options(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-wall-options(world: physicsworld3d, body: int, slide-speed: float, jump-speed: float, lock-seconds: float) -> bool"
    );
    let items = complete_at(
        "component App inherits Window { property <vector3d> normal <- Physics3D.character-wall-nor|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "character-wall-normal"),
        "{items:?}"
    );
}

#[test]
fn declarative_physics_reports_complete_with_typed_payloads() {
    for (prefix, label, detail) in [
        ("send-contact-re|", "send-contact-reports", "bool"),
        ("receive-trigger-re|", "receive-trigger-reports", "bool"),
        (
            "entered-trigger-bo|",
            "entered-trigger-body",
            "entered-trigger-body(body: int)",
        ),
        (
            "body-cont|",
            "body-contact",
            "body-contact(body: int, contacts: [physicscontact3d])",
        ),
        (
            "shape-hi|",
            "shape-hit",
            "shape-hit(body: int, position: point3d, impulse: vector3d, normal: vector3d)",
        ),
    ] {
        let source = format!(
            "component App inherits Window {{ SceneView3D {{ CharacterController3D {{ {prefix} }} }} }}"
        );
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{items:?}"
        );
    }
    let source = r#"
        component App inherits Window {
            out property <int> count: 0;
            SceneView3D { actor := RigidBody3D {
                receive-contact-reports: true;
                receive-trigger-reports: true;
                CollisionShape3D {}
                body-contact(body, points) => { root.count += Model.count(points); }
                entered-trigger-body(trigger) => { root.count += trigger; }
            } }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let invalid = source.replace("body-contact(body, points)", "body-contact(body)");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}
