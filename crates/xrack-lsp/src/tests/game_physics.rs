use super::*;

#[test]
fn jump_release_completes_controls_and_shows_fixed_step_parameters() {
    let root = workspace_fixture("jump-release");
    for (name, library) in [
        ("game2d.xr", include_str!("../../../xrack/ui/game2d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../../xrack/ui/crowd_motion.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(name), library).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let items = complete_in(
        r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { jump-cut-f| } }"#,
        Some(&workspace),
    );
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "jump-cut-factor" && item["detail"] == "float" }),
        "{items:?}"
    );
    let items = complete_in(
        r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { air-jump-sp| } }"#,
        Some(&workspace),
    );
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "air-jump-speed" && item["detail"] == "length" }),
        "{items:?}"
    );
    let source = r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} Button { clicked => { actor.step-input(0.1, 0, 0, true, "#;
    let hint = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(hint["activeParameter"], 4);
    assert_eq!(
        hint["signatures"][0]["parameters"][4]["label"],
        "jump-released: bool"
    );
    let source = "component App inherits Window { callback finish() => { Physics3D.release-character-jump(root.world, 1, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 2);
    assert_eq!(
        hint["signatures"][0]["parameters"][2]["label"],
        "factor: float"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grapples_complete_imported_controls_and_describe_joint_endpoints() {
    let root = workspace_fixture("grapple");
    std::fs::write(
        root.join("grapple.xr"),
        include_str!("../../../xrack/ui/grapple.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label, detail) in [
        (
            r#"import { Grap| } from "grapple.xr"; component App inherits Window {}"#,
            "Grapple3D",
            "",
        ),
        (
            r#"import { Grapple2D as Winch } from "grapple.xr"; component App inherits Window { Winch { reel-| } }"#,
            "reel-speed",
            "length",
        ),
        (
            r#"import { Grapple3D as Winch } from "grapple.xr"; component App inherits Window { cable := Winch {} property <point3d> at <- cable.anchor-pos|; }"#,
            "anchor-position",
            "point3d",
        ),
        (
            "component App inherits Window { property <point3d> at <- Physics3D.joint-an|; }",
            "joint-anchor",
            "",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| {
                item["label"] == label && (detail.is_empty() || item["detail"] == detail)
            }),
            "{items:?}"
        );
    }
    let source = "component App inherits Window { property <point3d> x <- Physics3D.joint-anchor(root.world, 1, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 2);
    assert_eq!(
        hint["signatures"][0]["parameters"][2]["label"],
        "endpoint: int"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_portals_complete_aliases_mouths_and_warp_signatures() {
    let root = workspace_fixture("physics-portals");
    let module = include_str!("../../../xrack/ui/physics_portal.xr");
    std::fs::write(root.join("physics_portal.xr"), module).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsPo| } from "physics_portal.xr"; component App inherits Window {}"#,
            "PhysicsPortal2D",
        ),
        (
            r#"import { CharacterPortal3D as Gate } from "physics_portal.xr"; component App inherits Window { Gate { segment-he| } }"#,
            "segment-height",
        ),
        (
            r#"import { PortalPassage2D as Passage } from "physics_portal.xr"; component App inherits Window { callback choose(p: Passage) -> point2d => { p.dest| } }"#,
            "destination",
        ),
        (
            r#"import { PhysicsPortal3D as Gate } from "physics_portal.xr"; component App inherits Window { Gate { aperture-m| } }"#,
            "aperture-margin",
        ),
        (
            r#"import { PortalMouth3D as Mouth } from "physics_portal.xr"; component App inherits Window { property <Mouth> gate: Mouth { orient| }; }"#,
            "orientation",
        ),
        (
            r#"import { PortalTransit as Transit } from "physics_portal.xr"; component App inherits Window { property <Transit> result: Transit::Rev|; }"#,
            "Reverse",
        ),
        (
            "component App inherits Window { callback start() => { Physics3D.warp-|; } }",
            "warp-body",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let module = analysis::analyze(URI, module, None);
    assert!(module.diagnostics.is_empty(), "{:?}", module.diagnostics);
    let source = r#"import { PhysicsPortal2D as Gate } from "physics_portal.xr"; component App inherits Window { gate := Gate {} callback run() => { gate.observe("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "observe() -> PortalTransit");
    let source = r#"import { CharacterPortal2D as Gate } from "physics_portal.xr"; component App inherits Window { gate := Gate {} callback run() => { gate.observe("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "observe(tick: int) -> PortalTransit"
    );
    let source = "component App inherits Window { callback run() => { Physics3D.warp-body(root.world, 1, Point3D.new(0,0,0), ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 3);
    assert_eq!(
        help["signatures"][0]["parameters"][3]["label"],
        "rotation-delta: quaternion3d"
    );
    assert_eq!(
        help["signatures"][0]["parameters"][4]["label"],
        "arrival?: point3d"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn force_fields_complete_through_aliases_and_diagnose_invalid_records() {
    let root = workspace_fixture("force-fields");
    let module = include_str!("../../../xrack/ui/force_fields.xr");
    std::fs::write(root.join("force_fields.xr"), module).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ForceF| } from "force_fields.xr"; component App inherits Window {}"#,
            "ForceFields2D",
        ),
        (
            r#"import { ForceField3D as Field } from "force_fields.xr"; component App inherits Window { property <Field> zone: Field { replace-gr| }; }"#,
            "replace-gravity",
        ),
        (
            "component App inherits Window { callback start() => { Physics3D.set-force-f|; } }",
            "set-force-fields",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { ForceFields2D as Fields } from "force_fields.xr"; component App inherits Window { fields := Fields {} callback start() => { fields.configure("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "configure(fields: [ForceField2D]) -> bool"
    );
    let source = "component App inherits Window { callback start() => { Physics3D.set-force-fields(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 1);
    assert_eq!(
        help["signatures"][0]["parameters"][1]["label"],
        "fields: [record]"
    );

    let module = analysis::analyze(URI, module, None);
    assert!(module.diagnostics.is_empty(), "{:?}", module.diagnostics);
    let invalid = r#"struct Field {
        center: point3d, size: vector3d, rotation: vector3d, radius: float, acceleration: vector3d,
        attraction: float, drag: float, group-mask: int, priority: int, replace-gravity: int
    }
    component App inherits Window {
        property <physicsworld3d> world;
        property <[Field]> fields;
        callback start() -> bool => { Physics3D.set-force-fields(root.world, root.fields) }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|diagnostic| {
            diagnostic["message"].as_str().is_some_and(|message| {
                message.contains("replace-gravity") && message.contains("bool")
            })
        }),
        "{diagnostics:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_motion_import_and_builtin_completions_check_the_restore_schema() {
    let root = workspace_fixture("physics-motion");
    let module = include_str!("../../../xrack/ui/physics_motion.xr");
    std::fs::write(root.join("physics_motion.xr"), module).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsM| } from "physics_motion.xr"; component App inherits Window {}"#,
            "PhysicsMotion",
        ),
        (
            r#"import { RigidBodyMotion3D as Motion } from "physics_motion.xr"; component App inherits Window { property <Motion> saved: Motion { angular-v| }; }"#,
            "angular-velocity",
        ),
        (
            "component App inherits Window { callback rewind() => { Physics3D.restore-m|; } }",
            "restore-motion",
        ),
        (
            "component App inherits Window { pure function facing() -> quaternion3d { Physics3D.orie| } }",
            "orientation",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component App inherits Window { callback rewind() => { Physics3D.restore-motion(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 1);
    assert_eq!(
        help["signatures"][0]["parameters"][1]["label"],
        "bodies: [record]"
    );
    let module = analysis::analyze(URI, module, None);
    assert!(module.diagnostics.is_empty(), "{:?}", module.diagnostics);
    for (invalid, expected) in [
        (
            r#"struct Motion {
                body: int, position: point3d, orientation: vector3d,
                velocity: vector3d, angular-velocity: vector3d,
            }
            component App inherits Window {
                property <physicsworld3d> world;
                property <[Motion]> saved;
                callback rewind() -> bool => { Physics3D.restore-motion(root.world, root.saved) }
            }"#,
            "quaternion3d",
        ),
        (
            r#"component App inherits Window {
                property <physicsworld3d> world;
                property <[int]> saved;
                pure function rewind() -> bool { Physics3D.restore-motion(root.world, root.saved) }
            }"#,
            "requires an impure callback",
        ),
    ] {
        let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
        assert!(
            diagnostics
                .values()
                .flatten()
                .any(|diagnostic| diagnostic["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(expected))),
            "{diagnostics:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn buoyancy_completes_component_properties_and_verifies_the_sample_schema() {
    let root = workspace_fixture("buoyancy");
    std::fs::write(
        root.join("buoyancy.xr"),
        include_str!("../../../xrack/ui/buoyancy.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { Buoy| } from "buoyancy.xr"; component App inherits Window {}"#,
            "Buoyancy3D",
        ),
        (
            r#"import { Buoyancy2D as Pool } from "buoyancy.xr"; component App inherits Window { Pool { den| } }"#,
            "density",
        ),
        (
            r#"import { Buoyancy3D as Pool } from "buoyancy.xr"; component App inherits Window { pool := Pool {} property <float> ratio <- pool.sub|; }"#,
            "submerged",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let call = "Physics3D.apply-buoyancy(root.world, 1, Point3D.new(0,0,0), Vector3D.new(2,2,2), 1, 2, Vector3D.new(0,0,0), ";
    let source = format!("component App inherits Window {{ callback run() => {{ {call}");
    let hint = completion::signature_help(&source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 7);
    assert_eq!(
        hint["signatures"][0]["parameters"][7]["label"],
        "samples: [record]"
    );
    let source = format!(
        "struct Sample {{ position: point3d, height: float, volume: float }}
         component App inherits Window {{ property <physicsworld3d> world; property <[Sample]> samples;
         callback run() -> float => {{ {call}root.samples) }} }}"
    );
    let valid = analysis::analyze(URI, &source, None).diagnostics;
    assert!(valid.is_empty(), "{valid:?}");
    let invalid = source.replace("volume: float", "volume: string");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics
            .values()
            .flatten()
            .any(|diagnostic| diagnostic["message"]
                .as_str()
                .is_some_and(|message| message.contains("volume") && message.contains("float"))),
        "{diagnostics:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn route_motion_completes_marker_batches_and_2d_sampling() {
    let root = workspace_fixture("route-motion");
    std::fs::write(
        root.join("route_motion.xr"),
        include_str!("../../../xrack/ui/route_motion.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PolylineRou| } from "route_motion.xr"; component App inherits Window {}"#,
            "PolylineRoute2D",
        ),
        (
            r#"import { RouteMotion as Rail } from "route_motion.xr"; component App inherits Window { motion := Rail { path-len| } }"#,
            "path-length",
        ),
        (
            r#"import { RouteMode as Mode } from "route_motion.xr"; component App inherits Window { property <Mode> playback: Mode::Ping|; }"#,
            "PingPong",
        ),
        (
            r#"import { RouteMotion } from "route_motion.xr"; component App inherits Window { RouteMotion { traversed(batch) => { let repeats = batch.repeti|; } } }"#,
            "repetitions",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PolylineRoute2D } from "route_motion.xr"; component App inherits Window { map := PolylineRoute2D {} property <point2d> sample <- map.sample("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "sample(progress: float, direction: int) -> RoutePose2D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn radial_pulse_completes_the_spec_and_hit_fields() {
    let root = workspace_fixture("radial-pulse");
    std::fs::write(
        root.join("radial_pulse.xr"),
        include_str!("../../../xrack/ui/radial_pulse.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsRadial| } from "radial_pulse.xr"; component App inherits Window {}"#,
            "PhysicsRadialPulse",
        ),
        (
            r#"import { RadialFalloff as Falloff } from "radial_pulse.xr"; component App inherits Window { property <Falloff> curve: Falloff::Smo|; }"#,
            "Smooth",
        ),
        (
            r#"import { RadialPulseSpec } from "radial_pulse.xr"; component App inherits Window { property <RadialPulseSpec> spec; property <int> mask <- root.spec.cover-ma|; }"#,
            "cover-mask",
        ),
        (
            r#"import { PhysicsRadialPulse as Pulse } from "radial_pulse.xr"; component App inherits Window { Pulse { reached(hit) => { let scale = hit.stre|; } } }"#,
            "strength",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsRadialPulse as Pulse } from "radial_pulse.xr"; component App inherits Window { emitter := Pulse {} Button { clicked => { emitter.emit("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "emit(pulse: RadialPulseSpec) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_breakable_completes_build_results_and_hit_state() {
    let root = workspace_fixture("physics-breakable");
    std::fs::write(
        root.join("breakable.xr"),
        include_str!("../../../xrack/ui/breakable.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsBreak| } from "breakable.xr"; component App inherits Window {}"#,
            "PhysicsBreakable",
        ),
        (
            r#"import { PhysicsBreakable as Barrier } from "breakable.xr"; component App inherits Window { gate := Barrier { dura| } }"#,
            "durability",
        ),
        (
            r#"import { PhysicsBreakable } from "breakable.xr"; component App inherits Window { gate := PhysicsBreakable {} property <int> remaining <- gate.state.integ|; }"#,
            "integrity",
        ),
        (
            r#"import { BreakableBuild } from "breakable.xr"; component App inherits Window { property <BreakableBuild> result: BreakableBuild::Occ|; }"#,
            "Occupied",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsBreakable } from "breakable.xr"; component App inherits Window { gate := PhysicsBreakable {} Button { clicked => { gate.strike("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "strike(world: physicsworld3d, body: int, amount: int, source: string) -> BreakableHit"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_trigger_zone_completes_schedule_targets_and_event_fields() {
    let root = workspace_fixture("trigger-zone");
    std::fs::write(
        root.join("trigger_zone.xr"),
        include_str!("../../../xrack/ui/trigger_zone.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsTriggerZ| } from "trigger_zone.xr"; component App inherits Window {}"#,
            "PhysicsTriggerZone",
        ),
        (
            r#"import { PhysicsTriggerZone as Zone } from "trigger_zone.xr"; component App inherits Window { watch := Zone { repeat-ti| } }"#,
            "repeat-ticks",
        ),
        (
            r#"import { TriggerZoneEvent } from "trigger_zone.xr"; component App inherits Window { property <TriggerZoneEvent> last; property <int> time <- root.last.occupant.dwell-ti|; }"#,
            "dwell-ticks",
        ),
        (
            r#"import { TriggerZoneEventKind as Kind } from "trigger_zone.xr"; component App inherits Window { property <Kind> change: Kind::Pul|; }"#,
            "Pulse",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsTriggerZone as Zone } from "trigger_zone.xr"; component App inherits Window { zone := Zone {} Button { clicked => { zone.sample("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "sample() -> bool");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn trigger_events_complete_the_shared_component_and_ordered_physics_queries() {
    let root = workspace_fixture("trigger-events");
    std::fs::write(
        root.join("trigger_events.xr"),
        include_str!("../../../xrack/ui/trigger_events.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TriggerEve| } from "trigger_events.xr"; component App inherits Window {}"#,
            "TriggerEvents",
        ),
        (
            r#"import { TriggerEvents as Gate } from "trigger_events.xr"; component App inherits Window { Gate { step-c| } }"#,
            "step-count",
        ),
        (
            r#"component App inherits Window { property <[int]> events <- Physics3D.trigger-eve|; }"#,
            "trigger-events",
        ),
        (
            r#"component App inherits Window { property <int> steps <- Physics3D.step-c|; }"#,
            "step-count",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (source, expected) in [
        (
            r#"import { TriggerEvents as Gate } from "trigger_events.xr"; component App inherits Window { gate := Gate {} Button { clicked => { gate.deliver("#,
            "deliver() -> int",
        ),
        (
            r#"component App inherits Window { property <[int]> changes <- Physics3D.trigger-events("#,
            "Physics3D.trigger-events(world: physicsworld3d, trigger: int) -> [int]",
        ),
    ] {
        let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected, "{source}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game3d_module_completes_with_import_aliases() {
    let root = workspace_fixture("game3d-module-completion");
    std::fs::write(
        root.join("crowd_motion.xr"),
        include_str!("../../../xrack/ui/crowd_motion.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("game3d.xr"),
        include_str!("../../../xrack/ui/game3d.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationGr| } from "game3d.xr"; component App inherits Window {}"#,
            "NavigationGrid3D",
        ),
        (
            r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { Grid { ground-ma| } }"#,
            "ground-mask",
        ),
        (
            r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { mesh := Grid {} Button { clicked => { mesh.bak| } } }"#,
            "bake",
        ),
        (
            r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { mesh := Grid {} property <int> index <- mesh.node-a|; }"#,
            "node-at",
        ),
        (
            r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { mesh := Grid {} Button { clicked => { mesh.pla| } } }"#,
            "plan",
        ),
        (
            r#"import { CrowdSteer| } from "game3d.xr"; component App inherits Window {}"#,
            "CrowdSteering3D",
        ),
        (
            r#"import { CrowdSteering3D as Group } from "game3d.xr"; component App inherits Window { Group { looka| } }"#,
            "lookahead",
        ),
        (
            r#"import { CrowdSteering3D as Group } from "game3d.xr"; component App inherits Window { group := Group {} Button { clicked => { group.pla| } } }"#,
            "plan",
        ),
        (
            r#"import { CrowdMove3D } from "game3d.xr"; component App inherits Window { callback move(); move => { let rover: CrowdMove3D = CrowdMove3D { id: "dock", velocity: Vector3D.new(0, 0, 0), diverted: true }; debug(rover.vel|); } }"#,
            "velocity",
        ),
        (
            r#"import { AcousticOccl| } from "game3d.xr"; component App inherits Window {}"#,
            "AcousticOcclusion3D",
        ),
        (
            r#"import { Projectil| } from "game3d.xr"; component App inherits Window {}"#,
            "Projectile3D",
        ),
        (
            r#"import { Projectile3D as Orb } from "game3d.xr"; component App inherits Window { Orb { impac| } }"#,
            "impacted",
        ),
        (
            r#"import { Projectile3D as Orb } from "game3d.xr"; component App inherits Window { orb := Orb {} Button { clicked => { orb.lau| } } }"#,
            "launch",
        ),
        (
            r#"import { ProjectileState3D as State } from "game3d.xr"; component App inherits Window { property <State> phase: State::Fly|; }"#,
            "Flying",
        ),
        (
            r#"import { AcousticOcclusion3D as Screen } from "game3d.xr"; component App inherits Window { Screen { blocked-cut| } }"#,
            "blocked-cutoff",
        ),
        (
            r#"import { AcousticOcclusion3D as Screen } from "game3d.xr"; component App inherits Window { acoustic := Screen {} effect := SoundEffect { low-pass-cutoff <- acoustic.low-pass-cu|; } }"#,
            "low-pass-cutoff",
        ),
        (
            r#"import { PatrolAg| } from "game3d.xr"; component App inherits Window {}"#,
            "PatrolAgent3D",
        ),
        (
            r#"import { PatrolAgent3D as Guard } from "game3d.xr"; component App inherits Window { Guard { projection-ra| } }"#,
            "projection-radius",
        ),
        (
            r#"import { PatrolAgent3D as Guard } from "game3d.xr"; component App inherits Window { Guard { state-ch| } }"#,
            "state-changed",
        ),
        (
            r#"import { PatrolState3D as State } from "game3d.xr"; component App inherits Window { property <State> behavior: State::Inv|; }"#,
            "Investigating",
        ),
        (
            r#"import { SightSen| } from "game3d.xr"; component App inherits Window {}"#,
            "SightSensor3D",
        ),
        (
            r#"import { SightSensor3D as Eye } from "game3d.xr"; component App inherits Window { Eye { acquire-de| } }"#,
            "acquire-delay",
        ),
        (
            r#"import { SightSensor3D as Eye } from "game3d.xr"; component App inherits Window { Eye { minimum-exp| } }"#,
            "minimum-exposure",
        ),
        (
            r#"import { SightSample| } from "game3d.xr"; component App inherits Window {}"#,
            "SightSample3D",
        ),
        (
            r#"import { SightSensor3D as Eye } from "game3d.xr"; component App inherits Window { Eye { acq| } }"#,
            "acquired",
        ),
        (
            r#"import { SightState3D as State } from "game3d.xr"; component App inherits Window { property <State> scan: State::Rem|; }"#,
            "Remembering",
        ),
        (
            r#"import { SightSensor3D } from "game3d.xr"; component App inherits Window { sight := SightSensor3D {} property <point3d> trace <- sight.last-se|; }"#,
            "last-seen",
        ),
        (
            r#"import { SpringAr| } from "game3d.xr"; component App inherits Window {}"#,
            "SpringArm3D",
        ),
        (
            r#"import { SpringArm3D as Boom } from "game3d.xr"; component App inherits Window { Boom { ignore-b| } }"#,
            "ignore-body",
        ),
        (
            r#"import { SpringArm3D as Boom } from "game3d.xr"; component App inherits Window { arm := Boom {} property <quaternion3d> view <- arm.eye-ori|; }"#,
            "eye-orientation",
        ),
        (
            r#"import { FollowCamera| } from "game3d.xr"; component App inherits Window {}"#,
            "FollowCamera3D",
        ),
        (
            r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig { return-half| } }"#,
            "return-half-life",
        ),
        (
            r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig {} property <vector3d> walk <- arm.planar-for|; }"#,
            "planar-forward",
        ),
        (
            r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig {} property <bool> blocked <- arm.pivot-bl|; }"#,
            "pivot-blocked",
        ),
        (
            r#"import { NavigationAg| } from "game3d.xr"; component App inherits Window {}"#,
            "NavigationAgent3D",
        ),
        (
            r#"import { NavigationAgent3D as Agent } from "game3d.xr"; component App inherits Window { agent := Agent {} property <int> next <- agent.next-no|; }"#,
            "next-node",
        ),
        (
            r#"import { NavigationLink3D } from "game3d.xr"; component App inherits Window { property <NavigationLink3D> gate: NavigationLink3D { two-w| }; }"#,
            "two-way",
        ),
        (
            r#"import { CapsulePathPr| } from "game3d.xr"; component App inherits Window {}"#,
            "CapsulePathProbe3D",
        ),
        (
            r#"import { CapsulePathProbe3D as Probe } from "game3d.xr"; component App inherits Window { Probe { segment-he| } }"#,
            "segment-height",
        ),
        (
            r#"import { NavigationAgent3D } from "game3d.xr"; component App inherits Window { agent := NavigationAgent3D {} step := Button { clicked => { agent.ground-st| } } }"#,
            "ground-steer",
        ),
        (
            r#"import { NavigationAgent3D } from "game3d.xr"; component App inherits Window { agent := NavigationAgent3D {} step := Button { clicked => { agent.observe-gr| } } }"#,
            "observe-ground",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { grid := Grid {} Button { clicked => { let path = grid.plan(Point3D.new(0, 0, 0), "#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(from: point3d, to: point3d) -> [NavigationPoint3D]"
    );
    assert_eq!(help["activeParameter"], 1);
    let complete_source = r#"import { SpringArm3D as Boom } from "game3d.xr"; component App inherits Window { arm := Boom { radius: 0.25; } property <point3d> eye <- arm.eye-position; }"#;
    let diagnostics = analysis::analyze(&uri, complete_source, Some(&workspace)).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let source = r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig {} Button { clicked => { arm.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "advance(seconds: float)");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ladder_motion_completes_regions_climbing_state_and_input() {
    let root = workspace_fixture("ladder-motion");
    std::fs::write(
        root.join("ladder_motion.xr"),
        include_str!("../../../xrack/ui/ladder_motion.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { LadderMot| } from "ladder_motion.xr"; component App inherits Window {}"#,
            "LadderMotion3D",
        ),
        (
            r#"import { LadderRegion3D as Region } from "ladder_motion.xr"; component App inherits Window { property <Region> stop: Region { grab-ra| }; }"#,
            "grab-radius",
        ),
        (
            r#"import { LadderState3D as State } from "ladder_motion.xr"; component App inherits Window { property <State> phase: State::Ali|; }"#,
            "Aligning",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { LadderMotion3D as Motion } from "ladder_motion.xr"; component App inherits Window { climb := Motion {} Button { clicked => { climb.prepare("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "prepare(axis: float, seconds: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn capsule_stance_completes_crouching_and_the_apply_signature() {
    let root = workspace_fixture("capsule-stance");
    std::fs::write(
        root.join("capsule_stance.xr"),
        include_str!("../../../xrack/ui/capsule_stance.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { CapsuleSta| } from "capsule_stance.xr"; component App inherits Window {}"#,
            "CapsuleStance3D",
        ),
        (
            r#"import { CapsuleStance3D as Body } from "capsule_stance.xr"; component App inherits Window { Body { crouched-seg| } }"#,
            "crouched-segment-height",
        ),
        (
            r#"import { CapsuleStanceKind3D as Pose } from "capsule_stance.xr"; component App inherits Window { property <Pose> kind: Pose::Cro|; }"#,
            "Crouched",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { CapsuleStance3D as Body } from "capsule_stance.xr"; component App inherits Window { body := Body {} Button { clicked => { body.apply("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply(center: point3d, kind: CapsuleStanceKind3D, seconds: float) -> CapsuleStanceUpdate3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn capsule_vault_completes_the_profile_state_and_begin_signature() {
    let root = workspace_fixture("capsule-vault");
    std::fs::write(
        root.join("capsule_vault.xr"),
        include_str!("../../../xrack/ui/capsule_vault.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { CapsuleVa| } from "capsule_vault.xr"; component App inherits Window {}"#,
            "CapsuleVault3D",
        ),
        (
            r#"import { CapsuleVault3D as Vault } from "capsule_vault.xr"; component App inherits Window { Vault { landing-dr| } }"#,
            "landing-drop",
        ),
        (
            r#"import { VaultIssue3D as Issue } from "capsule_vault.xr"; component App inherits Window { property <Issue> status: Issue::NoLa|; }"#,
            "NoLanding",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { CapsuleVault3D as Vault } from "capsule_vault.xr"; component App inherits Window { vault := Vault {} Button { clicked => { vault.begin("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin(start: point3d, forward: vector3d) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn character_state_is_read_only_and_scoped_to_character_controllers() {
    let source = r#"
        export component App inherits Window {
            out property <int> mask <- walker.collisions;
            out property <bool> on-ground <- walker.grounded;
            out property <vector3d> deck-motion <- walker.carried-motion;
            SceneView3D {
                walker := CharacterController3D {
                    shape-hit(body, position, impulse, normal) => {
                        let own: int = walker.body-handle;
                        let support: int = walker.support-body;
                        let forward: float = position.x + impulse.x + normal.x;
                    }
                }
            }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = complete_at(&source.replace("walker.collisions", "walker.colli|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "collisions" && item["detail"] == "read-only int"),
        "{items:?}"
    );
    let items = complete_at(&source.replace("walker.carried-motion", "walker.carried-m|"));
    assert!(
        items.iter().any(|item| item["label"] == "carried-motion"
            && item["detail"] == "read-only vector3d"),
        "{items:?}"
    );
    let query = r#"component App inherits Window { property <physicsworld3d> world; property <vector3d> motion <- Physics3D.character-carried-m|; }"#;
    assert!(
        complete_at(query)
            .iter()
            .any(|item| item["label"] == "character-carried-motion")
    );
    for invalid in [
        source.replace(
            "shape-hit(body, position, impulse, normal)",
            "shape-hit(body)",
        ),
        source.replace(
            "walker := CharacterController3D {",
            "walker := CharacterController3D { grounded: true;",
        ),
        source.replace("CharacterController3D", "Model3D"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty()
        );
    }
}

#[test]
fn physics_transition_handlers_complete_with_a_body_handle() {
    for (body, label, detail) in [
        ("Trig|", "Trigger3D", ""),
        ("Trigger3D { Collis| }", "CollisionShape3D", ""),
        (
            "gate := Trigger3D { trigger-ent| }",
            "trigger-entered",
            "trigger-entered(body: int)",
        ),
        (
            "pad := RigidBody3D { contact-ex| }",
            "contact-exited",
            "contact-exited(body: int)",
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
      export component App inherits Window {
          out property <int> seen: 0;
          SceneView3D {
              gate := Trigger3D {
                  CollisionShape3D {}
                  trigger-entered(body) => { root.seen = body; }
                  trigger-exited(body) => { root.seen = 0; }
              }
          }
      }
    "#;
    let report = analysis::analyze(URI, source, None);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let wrong = source.replace("trigger-entered(body)", "contact-entered(body)");
    assert!(!analysis::analyze(URI, &wrong, None).diagnostics.is_empty());
}

#[test]
fn physics_grab_completes_controls_and_typed_planar_advance() {
    let root = workspace_fixture("physics-grab");
    std::fs::write(
        root.join("physics_grab.xr"),
        include_str!("../../../xrack/ui/physics_grab.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsGrab2| } from "physics_grab.xr"; component App inherits Window {}"#,
            "PhysicsGrab2D",
        ),
        (
            r#"import { PhysicsGrab3D as Grip } from "physics_grab.xr"; component App inherits Window { hold := Grip { damp| } }"#,
            "damping-ratio",
        ),
        (
            r#"import { PhysicsGrabResult as Result } from "physics_grab.xr"; component App inherits Window { property <Result> value: Result::AlreadyD|; }"#,
            "AlreadyDriven",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsGrab2D as Grip } from "physics_grab.xr"; component App inherits Window { hold := Grip {} Button { clicked => { hold.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance(ticket: int, target: point2d, seconds: float) -> PhysicsGrabResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn character_air_jump_configuration_completes_spatial_controls_and_state() {
    for (source, label, detail) in [
        (
            "component Demo inherits SceneView3D { CharacterController3D { air-jum| } }",
            "air-jumps",
            "int",
        ),
        (
            "component Demo inherits SceneView3D { CharacterController3D { air-jump-sp| } }",
            "air-jump-speed",
            "float",
        ),
        (
            "component Demo inherits SceneView3D { pilot := CharacterController3D {} out property <int> left <- pilot.air-jumps-l|; }",
            "air-jumps-left",
            "read-only int",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{source}: {items:?}"
        );
    }
    let source = "component App inherits Window { callback config() => { Physics3D.set-character-air-jumps(root.world, 1, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 2);
    assert_eq!(
        hint["signatures"][0]["parameters"][2]["label"],
        "count: int"
    );
    let source =
        "component Demo inherits SceneView3D { CharacterController3D { air-jumps: 1.5; } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|diagnostic| {
            diagnostic["message"]
                .as_str()
                .is_some_and(|message| message.contains("int") && message.contains("float"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn drive_bodies_completes_and_validates_targets_before_play() {
    let items =
        complete_at("component App inherits Window { callback step() => { Physics3D.drive-b|; } }");
    assert!(
        items.iter().any(|item| item["label"] == "drive-bodies"),
        "{items:?}"
    );
    let source =
        "component App inherits Window { callback step() => { Physics3D.drive-bodies(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 1);
    assert_eq!(
        help["signatures"][0]["parameters"][1]["label"],
        "targets: [record]"
    );
    let program = r#"
        struct Target { body: int, kinematic: bool, position: point3d, orientation: quaternion3d }
        component App inherits Window {
            property <physicsworld3d> world;
            property <[Target]> targets;
            callback step() -> bool => { Physics3D.drive-bodies(root.world, root.targets) }
        }
    "#;
    assert!(analysis::analyze(URI, program, None).diagnostics.is_empty());
    for (bad, expected) in [
        (
            program.replace("kinematic: bool", "kinematic: string"),
            "bool",
        ),
        (
            program.replace("orientation: quaternion3d", "orientation: vector3d"),
            "quaternion3d",
        ),
        (
            program.replace("callback step() -> bool =>", "pure function step() -> bool"),
            "impure",
        ),
    ] {
        let errors = analysis::analyze(URI, &bad, None).diagnostics;
        assert!(
            errors.values().flatten().any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains(expected))),
            "{errors:?}"
        );
    }
}

#[test]
fn character_motor_exposes_typed_contacts_states_and_fixed_step_methods() {
    let root = workspace_fixture("character-motor");
    std::fs::write(
        root.join("character_motor.xr"),
        include_str!("../../../xrack/ui/character_motor.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"import { CharacterMotor as Motor, CharacterMotion as Motion, CharacterContact as Contact } from "character_motor.xr"; component App inherits Window { motor := Motor {} "#;
    for (fragment, name) in [
        ("property <Motion> status: Motion::B|;", "Blocked"),
        ("property <Contact> info: Contact { grou| };", "grounded"),
        ("property <bool> ground <- motor.gro|;", "grounded"),
        ("callback tick() => { motor.prep|; }", "prepare-3d"),
        ("callback tick() => { motor.res|; }", "resolve-2d"),
        ("callback tick() => { Physics3D.is-cha|; }", "is-character"),
    ] {
        let items = complete_in(&format!("{prefix}{fragment} }}"), Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{fragment}: {items:?}"
        );
        assert!(!items.iter().any(|item| item["label"] == "commit"));
    }
    for (call, expected) in [
        (
            "motor.prepare-3d(",
            "prepare-3d(tick: int, world: physicsworld3d, body: int, x: float, z: float, sprint: bool) -> bool",
        ),
        ("motor.resolve-3d(", "resolve-3d(tick: int) -> bool"),
    ] {
        let source = format!("{prefix}callback tick() => {{ {call}");
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected);
    }
    let test = "component Test inherits Window { property <physicsworld3d> space; out property <bool> actor <- Physics3D.is-character(root.space, 3); }";
    assert!(analysis::analyze(URI, test, None).diagnostics.is_empty());
    assert!(
        !analysis::analyze(URI, &test.replace(", 3", ", false"), None)
            .diagnostics
            .is_empty()
    );
    std::fs::remove_dir_all(root).unwrap();
}
