use super::*;

#[test]
fn projectile_module_completes_tracking_and_impact_callbacks() {
    let root = workspace_fixture("game-projectiles-completion");
    for (name, source) in [
        (
            "projectiles.xr",
            include_str!("../../../xrack/ui/projectiles.xr"),
        ),
        ("health.xr", include_str!("../../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameProje| } from "projectiles.xr"; component App inherits Window {}"#,
            "GameProjectiles",
        ),
        (
            r#"import { GameProjectiles as Flight } from "projectiles.xr"; component App inherits Window { Flight { target-sta| } }"#,
            "target-state",
        ),
        (
            r#"import { GameProjectiles as Flight } from "projectiles.xr"; component App inherits Window { Flight { impacted(shot) => { debug(shot.launch.tar|); } } }"#,
            "target",
        ),
        (
            r#"import { ProjectileEnd } from "projectiles.xr"; component App inherits Window { property <ProjectileEnd> reason: ProjectileEnd::Bloc|; }"#,
            "Blocked",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameProjectiles as Flight } from "projectiles.xr"; component App inherits Window { flight := Flight {} Button { clicked => { flight.launch("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "launch(spec: ProjectileLaunch) -> string"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn turret_module_completes_selectors_shot_fields_and_configuration() {
    let root = workspace_fixture("game-turrets-completion");
    for (name, source) in [
        ("turret.xr", include_str!("../../../xrack/ui/turret.xr")),
        ("health.xr", include_str!("../../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTur| } from "turret.xr"; component App inherits Window {}"#,
            "GameTurrets",
        ),
        (
            r#"import { GameTurrets as Battery } from "turret.xr"; component App inherits Window { Battery { fired(shot) => { debug(shot.tar|); } } }"#,
            "target",
        ),
        (
            r#"import { TurretPriority } from "turret.xr"; component App inherits Window { property <TurretPriority> priority: TurretPriority::Front|; }"#,
            "Frontmost",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTurrets as Battery } from "turret.xr"; component App inherits Window { battery := Battery {} Button { clicked => { battery.configure("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "configure(spec: TurretSpec) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn audio_zones_complete_spatial_shapes_and_zone_configuration() {
    let root = workspace_fixture("audio-zones");
    std::fs::write(
        root.join("audio_zones.xr"),
        include_str!("../../../xrack/ui/audio_zones.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAudioZo| } from "audio_zones.xr"; component App inherits Window {}"#,
            "GameAudioZones",
        ),
        (
            r#"import { AudioZoneShape } from "audio_zones.xr"; component App inherits Window { property <AudioZoneShape> shape: AudioZoneShape::Cir|; }"#,
            "Circle",
        ),
        (
            r#"import { AudioZone } from "audio_zones.xr"; component App inherits Window { property <AudioZone> zone: AudioZone { low-pass-cu| }; }"#,
            "low-pass-cutoff",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAudioZones as Zones } from "audio_zones.xr"; component App inherits Window { zones := Zones {} Button { clicked => { zones.configure("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "configure(zones: [AudioZone]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_world_save_completes_archive_bindings_and_encode_signature() {
    let root = workspace_fixture("chunk-save");
    for (name, source) in [
        (
            "chunk_stream.xr",
            include_str!("../../../xrack/ui/chunk_stream.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ChunkWorldSaveC| } from "chunk_stream.xr"; component App inherits Window {}"#,
            "ChunkWorldSaveCodec",
        ),
        (
            r#"import { ChunkWorldSave as Save } from "chunk_stream.xr"; component App inherits Window { property <Save> state: Save { check| }; }"#,
            "checkpoints",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { ChunkWorldSaveCodec as Archive } from "chunk_stream.xr"; component App inherits Window { codec := Archive {} Button { clicked => { codec.encode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "encode(world: string, spawn: CheckpointSpawn, checkpoints: [CheckpointSnapshot]) -> [string]"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn scene_navigation_completes_imported_planner_and_route_fields() {
    let root = workspace_fixture("scene-navigation");
    for (name, source) in [
        (
            "scene_navigation.xr",
            include_str!("../../../xrack/ui/scene_navigation.xr"),
        ),
        ("game3d.xr", include_str!("../../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { SceneNav| } from "scene_navigation.xr"; component App inherits Window {}"#,
            "SceneNavigationGrid3D",
        ),
        (
            r#"import { SceneNavigationGrid3D as Grid } from "scene_navigation.xr"; component App inherits Window { grid := Grid { probe-| } }"#,
            "probe-depth",
        ),
        (
            r#"import { SceneNavigationGrid3D as Grid } from "scene_navigation.xr"; component App inherits Window { grid := Grid { max-fl| } }"#,
            "max-floors",
        ),
        (
            r#"import { SceneRoute3D as Route } from "scene_navigation.xr"; component App inherits Window { property <Route> route; property <bool> ready <- root.route.com|; }"#,
            "complete",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { SceneNavigationGrid3D as Grid } from "scene_navigation.xr"; component App inherits Window { grid := Grid {} Button { clicked => { grid.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(from: point3d, to: point3d, allow-partial: bool) -> SceneRoute3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_walker_completes_terrain_and_boundary_state() {
    let root = workspace_fixture("chunk-walker");
    for (name, source) in [
        (
            "chunk_walker.xr",
            include_str!("../../../xrack/ui/chunk_walker.xr"),
        ),
        (
            "chunk_stream.xr",
            include_str!("../../../xrack/ui/chunk_stream.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ChunkWalk| } from "chunk_walker.xr"; component App inherits Window {}"#,
            "ChunkWalker3D",
        ),
        (
            r#"import { ChunkWalker3D as Walker } from "chunk_walker.xr"; component App inherits Window { rider := Walker { terr| } }"#,
            "terrain",
        ),
        (
            r#"import { ChunkWalker3D as Walker } from "chunk_walker.xr"; component App inherits Window { rider := Walker {} property <bool> delayed <- rider.wait|; }"#,
            "waiting",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { ChunkWalker3D as Walker } from "chunk_walker.xr"; component App inherits Window { rider := Walker {} Button { clicked => { rider.walk("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "walk(dx: float, dz: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_mesh_completes_reader_bindings_revision_and_result_variants() {
    let root = workspace_fixture("chunk-mesh");
    for (name, source) in [
        (
            "chunk_mesh.xr",
            include_str!("../../../xrack/ui/chunk_mesh.xr"),
        ),
        (
            "chunk_stream.xr",
            include_str!("../../../xrack/ui/chunk_stream.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ChunkMeshSl| } from "chunk_mesh.xr"; component App inherits Window {}"#,
            "ChunkMeshSlot3D",
        ),
        (
            r#"import { ChunkMeshResult as Result } from "chunk_mesh.xr"; component App inherits Window { property <Result> outcome: Result::Re|; }"#,
            "Ready",
        ),
        (
            r#"component App inherits Window { importer := MeshLoader3D {} property <int> token <- importer.request-rev|; }"#,
            "request-revision",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { ChunkMeshSlot3D as Slot } from "chunk_mesh.xr"; component App inherits Window { loader := Slot {} Button { clicked => { loader.start("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "start(request: ChunkTicket, source: string) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_stream_completes_focus_settings_and_ticketed_plan() {
    let root = workspace_fixture("chunk-stream");
    for (name, source) in [
        (
            "chunk_stream.xr",
            include_str!("../../../xrack/ui/chunk_stream.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameChunkSt| } from "chunk_stream.xr"; component App inherits Window {}"#,
            "GameChunkStream",
        ),
        (
            r#"import { ChunkFocus as Focus } from "chunk_stream.xr"; component App inherits Window { property <Focus> target: Focus::Spa|; }"#,
            "Spatial",
        ),
        (
            r#"import { ChunkTicket } from "chunk_stream.xr"; component App inherits Window { property <ChunkTicket> request: ChunkTicket { coord| }; }"#,
            "coordinate",
        ),
        (
            r#"import { GameChunkStream as Stream } from "chunk_stream.xr"; component App inherits Window { sectors := Stream { retain-r| } }"#,
            "retain-radius",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameChunkStream as Stream } from "chunk_stream.xr"; component App inherits Window { sectors := Stream {} Button { clicked => { sectors.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(focus: ChunkFocus) -> ChunkPlan"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_circuit_completes_rules_pressure_thresholds_and_step_signature() {
    let root = workspace_fixture("game-circuit");
    std::fs::write(
        root.join("game_circuit.xr"),
        include_str!("../../../xrack/ui/game_circuit.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCir| } from "game_circuit.xr"; component App inherits Window {}"#,
            "GameCircuit",
        ),
        (
            r#"import { CircuitRule as Rule } from "game_circuit.xr"; component App inherits Window { property <Rule> mode: Rule::AtL|; }"#,
            "AtLeast",
        ),
        (
            r#"import { CircuitNode } from "game_circuit.xr"; component App inherits Window { property <CircuitNode> node: CircuitNode { inp| }; }"#,
            "inputs",
        ),
        (
            r#"import { PhysicsPressurePlate as Plate } from "game_circuit.xr"; component App inherits Window { plate := Plate { release-a| } }"#,
            "release-at",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameCircuit as Circuit } from "game_circuit.xr"; component App inherits Window { relay := Circuit {} Button { clicked => { relay.step("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(inputs: [CircuitSignal]) -> CircuitStep"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn world_completion_resolves_imported_prefabs_and_filters_parts_by_placement() {
    let root = workspace_fixture("world-placement");
    for (file, source) in [
        (
            "game_world.xr",
            include_str!("../../../xrack/ui/game_world.xr"),
        ),
        (
            "spawn_pool.xr",
            include_str!("../../../xrack/ui/spawn_pool.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("scene.xr"));
    let library = workspace_file_uri(&root.join("kit.xr"));
    let kit = r#"import { GamePrefab as Template, PrefabPart as Piece } from "game_world.xr";
export component PortKit inherits Object {
    out property <[Template]> assets: [
        Template { id:"Battery",parts:[Piece {id:"case", parent:""},Piece {id:"cell", parent:"case"}] },
        Template { id:"Lights",parts:[Piece {id:"beam",parent:""}] },
    ];
}"#;
    std::fs::write(root.join("kit.xr"), kit.replace("Battery", "Saved")).unwrap();
    let workspace =
        completion::Workspace::new(&uri, std::iter::once((library.as_str(), kit))).unwrap();
    let text = r#"import { PortKit as Kit } from "kit.xr";
import { GameWorld as World, WorldPlacement as Place, WorldTransform as Form } from "game_world.xr";
export component Demo inherits Window {
    deck := Kit {}
    area := World {
        rooms: ["dock", "ridge"];
        prefabs <- deck.assets;
        placements:[Place { id:"box", prefab:"Battery",room:"dock" },Place {id:"lamp",prefab:"Lights",room:"ridge"}];
    }
    public function go() { area.find("box","cell"); }
}"#;
    let ask = |draft: &str| {
        complete_in(draft, Some(&workspace))
            .iter()
            .map(|entry| entry["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let edit = |call: &str| text.replace(r#"area.find("box","cell")"#, call);
    for (prefix, expected) in [
        ("area.rev|", "revision"),
        ("area.col|", "colliders"),
        ("area.map-ov|", "map-overlaps"),
        ("area.scene-ov|", "scene-overlaps"),
        ("area.overl|", "overlaps"),
        ("area.rigid-|", "rigid-bodies"),
        ("area.step-p|", "step-physics"),
        ("area.apply-i|", "apply-impulse"),
        ("area.motion-o|", "motion-of"),
        ("area.cont|", "contacts"),
        ("area.contact-o|", "contact-of"),
        ("area.joint-o|", "joint-of"),
        ("area.joint-a|", "joint-active"),
        ("area.joint-s|", "joint-states"),
        ("area.drive-j|", "drive-joint"),
        ("area.touch|", "touching"),
        ("area.report-c|", "report-contacts"),
        ("area.part-a|", "part-at"),
        ("area.handle-a|", "handle-at"),
        ("area.instant|", "instantiate"),
        ("area.set-local-p|", "set-local-position"),
        ("area.set-tr|", "set-transform"),
        ("area.apply-e|", "apply-edits"),
        ("area.edit-o|", "edit-of"),
        ("area.transform-o|", "transform-of"),
        ("area.matrix-o|", "matrix-of"),
        ("area.repar|", "reparent"),
        ("area.can-re|", "can-reparent"),
        ("area.relative-p|", "relative-pose"),
    ] {
        let labels = ask(&edit(prefix));
        assert!(
            labels.iter().any(|name| name == expected),
            "{prefix}: {labels:?}"
        );
    }
    assert_eq!(ask(&edit(r#"area.find("|","cell")"#)), ["box", "lamp"]);
    assert_eq!(ask(&edit(r#"area.respawn("b|")"#)), ["box"]);
    assert_eq!(ask(&edit(r#"area.removed("l|")"#)), ["lamp"]);
    assert_eq!(ask(&edit(r#"area.find("box","|")"#)), ["case", "cell"]);
    assert_eq!(ask(&edit(r#"area.find("lamp","|")"#)), ["beam"]);
    assert_eq!(ask(&edit(r#"area.enter("|")"#)), ["dock", "ridge"]);
    let physics = text
        .replace("WorldTransform as Form", "WorldCollider as Cuboid")
        .replace(
            "area := World {",
            r#"area := World {
        colliders: [Cuboid {id:"box", part:"cell", sensor:true, layer:8, mask:4294967295,
            map-size:Vector2D.new(15px,20px), map-offset:Vector2D.new(-2px,0px),
            size:Vector3D.new(1, 2.75, 3), offset:Vector3D.new(0,0,0)}];"#,
        );
    assert_eq!(
        ask(&physics.replacen(r#"id:"box""#, r#"id:"|""#, 1)),
        ["box", "lamp"]
    );
    assert_eq!(
        ask(&physics.replace(r#"part:"cell""#, r#"part:"|""#)),
        ["case", "cell"]
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &physics.replace(r#"part:"cell""#, r#"part:"ce|ll""#),
            Some(&workspace)
        ),
        location_at(&library, &kit.replacen("cell", "|cell", 1), "cell")
    );
    let report = workspace.game_worlds(&physics, 3);
    let table = &report["worlds"][0]["colliders"];
    assert_eq!(table["kind"], "Cuboid");
    let fields = &table["rows"][0]["fields"];
    assert_eq!(fields["sensor"]["value"], true);
    assert_eq!(fields["mask"]["value"], 4294967295_u32);
    assert_eq!(table["legacy"], true);
    assert_eq!(table["import"]["text"], "WorldShape, WorldShapeKind, ");
    let compound = physics
        .replace("WorldCollider as Cuboid","WorldCollider as Cuboid, WorldShape as Form, WorldShapeKind as Geometry")
        .replace("map-size:Vector2D","shapes:[Form {kind:Geometry::Box, map-size:Vector2D")
        .replace("offset:Vector3D.new(0,0,0)}];",r#"offset:Vector3D.new(0,0,0)},
            Form {kind:Geometry::Capsule,map-size:Vector2D.new(10px,15px),map-offset:Vector2D.new(2px,0px),
            size:Vector3D.new(1,2,1),offset:Vector3D.new(0,-0.25,0)}]}];"#);
    let report = workspace.game_worlds(&compound, 5);
    let nested = &report["worlds"][0]["colliders"];
    assert_eq!(nested["shape"], "Form");
    assert_eq!(nested["variant"], "Geometry");
    assert!(nested["import"].is_null());
    let shapes = &nested["rows"][0]["fields"]["shapes"]["value"]["rows"];
    assert_eq!(shapes[0]["fields"]["kind"]["value"], "Box");
    assert_eq!(
        shapes[0]["fields"]["map-offset"]["value"][0]["expected"],
        "-2px"
    );
    assert_eq!(shapes[1]["fields"]["offset"]["value"][1]["value"], -0.25);
    assert!(
        ask(&compound.replace("Geometry::Capsule", "Geometry::Ca|"))
            .iter()
            .any(|n| n == "Capsule")
    );
    let simulation = text
        .replace(
            "WorldTransform as Form",
            "WorldRigidBody as RB, WorldBodyMode as Mode",
        )
        .replace(
            "area := World {",
            r#"area := World {
            rigid-bodies: [RB {id:"box", mode:Mode::Planar, mass:1.25,gravity-scale:-0.5,
                friction:0.4,restitution:0.2,lock-rotation:true,
                velocity:Vector3D.new(-3,0,0),angular-velocity:Vector3D.new(0,0,0)}];"#,
        );
    let body = &workspace.game_worlds(&simulation, 6)["worlds"][0]["bodies"];
    assert_eq!(body["kind"], "RB");
    assert_eq!(body["variant"], "Mode");
    let props = &body["rows"][0]["fields"];
    assert_eq!(props["mode"]["value"], "Planar");
    assert_eq!(props["mass"]["value"], 1.25);
    assert_eq!(props["gravity-scale"]["value"], -0.5);
    assert_eq!(props["velocity"]["value"][0]["expected"], "-3");
    assert_eq!(props["lock-rotation"]["value"], true);
    assert_eq!(
        ask(&simulation.replacen(r#"id:"box""#, r#"id:"|""#, 1)),
        ["box", "lamp"]
    );
    assert!(
        ask(&simulation.replace("Mode::Planar", "Mode::Sp|"))
            .iter()
            .any(|n| n == "Spatial")
    );
    let rig=simulation
        .replace("WorldRigidBody as RB", "WorldJoint as Link, WorldJointKind as Joint, WorldJointMotor as Motor, WorldRigidBody as RB")
        .replace("rigid-bodies: [RB {", r#"joints:[Link {id:"rail",kind:Joint::Prismatic,first:"lamp",second:"box",
            first-anchor:Point3D.new(-2,0,0),second-anchor:Point3D.new(0,0,0),
            first-rotation:Vector3D.new(0,0,90),second-rotation:Vector3D.new(0,0,90),min:0,max:1.5}];
        motors:[Motor {id:"rail",target:1,stiffness:80,damping:16,max-force:200}];
        rigid-bodies: [RB {id:"lamp",mode:Mode::Fixed},RB {"#);
    let report = workspace.game_worlds(&rig, 7);
    let j = &report["worlds"][0]["joints"];
    assert_eq!(j["kind"], "Link");
    assert_eq!(j["variant"], "Joint");
    let fields = &j["rows"][0]["fields"];
    assert_eq!(fields["kind"]["value"], "Prismatic");
    assert_eq!(fields["first-anchor"]["value"][0]["expected"], "-2");
    assert_eq!(fields["second-rotation"]["value"][2]["value"], 90.);
    assert_eq!(
        report["worlds"][0]["motors"]["rows"][0]["fields"]["max-force"]["value"],
        200.
    );
    assert_eq!(
        ask(&rig.replace(r#"first:"lamp""#, r#"first:"|""#)),
        ["lamp"]
    );
    assert_eq!(
        ask(&rig.replace(r#"second:"box""#, r#"second:"|""#)),
        ["box"]
    );
    assert_eq!(
        ask(&rig.replace(r#"Motor {id:"rail""#, r#"Motor {id:"r|""#)),
        ["rail"]
    );
    assert!(
        ask(&rig.replace("Joint::Prismatic", "Joint::Pr|"))
            .iter()
            .any(|s| s == "Prismatic")
    );
    let query = |call: &str| rig.replace(r#"area.find("box","cell")"#, call);
    assert_eq!(ask(&query(r#"area.drive-joint("|",0)"#)), ["rail"]);
    assert_eq!(ask(&query(r#"area.joint-of("|")"#)), ["rail"]);
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &query(r#"area.joint-active("r|ail")"#),
            Some(&workspace)
        ),
        location_at(
            &uri,
            &rig.replace(r#"Link {id:"rail""#, r#"Link {id:"|rail""#),
            "rail"
        )
    );
    let auto = workspace.game_worlds(text, 4);
    assert_eq!(
        auto["worlds"][0]["joints"]["import"]["text"],
        "WorldJoint, WorldJointKind, "
    );
    assert_eq!(
        auto["worlds"][0]["motors"]["import"]["text"],
        "WorldJointMotor, "
    );
    assert_eq!(
        auto["worlds"][0]["bodies"]["import"]["text"],
        "WorldRigidBody, WorldBodyMode, "
    );
    assert_eq!(
        auto["worlds"][0]["colliders"]["import"]["text"],
        "WorldCollider, WorldShape, WorldShapeKind, "
    );
    let computed = workspace.game_worlds(
        &physics.replace("colliders: [", "colliders <- factory(["),
        5,
    );
    assert!(computed["worlds"][0]["colliders"].is_null());
    let shaped = text.replace("area := World {", r#"area := World { transforms:[Form {id:"box", rotation: Vector3D.new(0,0,0),scale:Vector3D.new(1,1,1)}];"#);
    assert_eq!(
        ask(&shaped.replacen(r#"id:"box""#, r#"id:"|""#, 1)),
        ["box", "lamp"]
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &shaped.replacen(r#"id:"box""#, r#"id:"b|ox""#, 1),
            Some(&workspace)
        ),
        location_at(
            &uri,
            &shaped.replace(r#"Place { id:"box""#, r#"Place { id:"|box""#),
            "box"
        )
    );
    assert_eq!(
        ask(&edit(
            r#"area.instantiate(Place { room:"|", prefab:"Battery" })"#
        )),
        ["dock", "ridge"]
    );
    assert_eq!(
        ask(&edit(
            r#"area.instantiate(Place { room:"dock", prefab:"L|" })"#
        )),
        ["Lights"]
    );
    let kit_workspace = completion::Workspace::new(&library, std::iter::empty()).unwrap();
    let parents = complete_in(
        &kit.replace(r#"parent:"case""#, r#"parent:"|""#),
        Some(&kit_workspace),
    );
    assert_eq!(parents.len(), 1, "{parents:?}");
    assert_eq!(parents[0]["label"], "case");
    let nested=kit.replace(r#"Piece {id:"cell", parent:"case"}"#,r#"Piece {id:"cell",parent:"arm"},Piece {id:"cover",parent:"cell"},Piece {id:"cap",parent:"cover"},Piece {id:"arm",parent:"case"}"#);
    let candidates = complete_in(
        &nested.replace(r#"parent:"arm""#, r#"parent:"|""#),
        Some(&kit_workspace),
    );
    assert_eq!(
        candidates
            .iter()
            .map(|v| v["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["case", "arm"]
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &library,
            &nested.replace(r#"parent:"arm""#, r#"parent:"ar|m""#),
            Some(&kit_workspace)
        ),
        location_at(
            &library,
            &nested.replace(r#"id:"arm""#, r#"id:"|arm""#),
            "arm"
        )
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &library,
            &kit.replace(r#"parent:"case""#, r#"parent:"ca|se""#),
            Some(&kit_workspace),
        ),
        location_at(&library, &kit.replacen("case", "|case", 1), "case")
    );
    assert_eq!(
        ask(&text.replace(r#"room:"dock""#, r#"room:"ri|""#)),
        ["ridge"]
    );
    assert_eq!(ask(&text.replace("Battery", "B|")), ["Battery"]);
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &text.replace("Battery", "Bat|tery"),
            Some(&workspace)
        ),
        location_at(&library, &kit.replace("Battery", "|Battery"), "Battery")
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &edit(r#"area.find("box","ce|ll")"#),
            Some(&workspace)
        ),
        location_at(&library, &kit.replace("cell", "|cell"), "cell")
    );
    let auto = edit(r#"area.find("lamp","")"#);
    let at = auto.rfind("\"\"").unwrap() + 1;
    let list = completion_items(
        &auto,
        &json!({"context":{"triggerKind":2,"triggerCharacter":"\""}}),
        analysis::Source::new(&auto).coordinates(at),
        Some(&workspace),
        |_, _| vec![],
    );
    assert_eq!(list[0]["label"], "beam");
    let query = |id, version| json!({"jsonrpc":"2.0","id":id,"method":"xrack/gameWorlds","params":{"textDocument":{"uri":uri,"version":version}}});
    let answers = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":library,"version":1,"languageId":"xrack","text":kit}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":3,"languageId":"xrack","text":text}}}),
        query(2, 2),
        query(3, 3),
    ]);
    let reply = |id| &answers.iter().find(|m| m["id"] == id).unwrap()["result"];
    assert!(reply(2).is_null());
    let model = &reply(3)["worlds"][0];
    assert_eq!(model["id"], "area");
    assert_eq!(model["library"], library);
    assert_eq!(model["placements"][0]["prefab"], "Battery");
    assert_eq!(model["prefabs"][0]["parts"][1]["name"], "cell");
    assert_eq!(
        model["prefabs"][0]["parts"][1]["parent"]["expected"],
        r#""case""#
    );
    assert!(
        model["prefabs"][0]["source"]["expected"]
            .as_str()
            .unwrap()
            .contains("Battery")
    );
    let literal=kit.replace("export component PortKit",r#"import { GameSpawnPose as Pose } from "spawn_pool.xr";
export component PortKit"#).replace(r#"parent:"case""#,r#"parent:"case",offset:Pose {center:Point2D.new(-2px,3px),position:Point3D.new(1,2,-3),orientation:Quaternion3D.identity()}"#);
    let edges = |input: &str| {
        completion::Workspace::new(&uri, std::iter::once((library.as_str(), input)))
            .unwrap()
            .game_worlds(text, 3)["worlds"][0]["prefabs"][0]["parts"][1]["offset"]
            .clone()
    };
    let offset = edges(&literal);
    assert_eq!(offset["center"][0]["expected"], "-2px");
    assert_eq!(offset["position"][2]["value"], -3.);
    assert_eq!(offset["orientation"]["value"], json!([0., 0., 0., 1.]));
    assert!(edges(&literal.replace("-2px", "root.left")).is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn placement_edits_use_typed_aliases_exact_literals_and_their_own_views() {
    let root = workspace_fixture("world-layout");
    std::fs::write(
        root.join("game_world.xr"),
        include_str!("../../../xrack/ui/game_world.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("spawn_pool.xr"),
        include_str!("../../../xrack/ui/spawn_pool.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("scene.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let src = r#"import { GameWorld as Level, WorldPlacement as Put, GameWorldSpace as Grid, WorldLifetime as Life, WorldTransform as Shape } from "game_world.xr";
import { GameSpawnPose as Pose } from "spawn_pool.xr";
export component Playground inherits Window {
    grid := Grid {}
    level := Level {
        rooms: ["gate","hall"];
        placements: [
            Put { id:"高台🌙", room:"gate", lifetime:Life::Room, prefab:"A", pose:grid.pose(-2.50, /* height */ 1, 0) },
            Put { id:"lamp", room:"hall", prefab:"A", lifetime:Life::Room, pose:Pose {center:Point2D.new(-4px,10px),position:Point3D.new(5,0,-4),orientation:root.spin} },
            Put { id:"bound",room:"",lifetime:Life::World,prefab:"A",pose:grid.pose(root.value, 0, 0) },
        ];
    }
    map := Rectangle { for part in level.entities : Rectangle {} }
    view := SceneView3D { for piece in level.entities : Model3D {} }
    other := Level { rooms: ["gate"]; }
    unrelated := SceneView3D { for piece in other.entities : Model3D {} }
}"#;
    let inspect = |text: &str| workspace.game_worlds(text, 42)["worlds"][0].clone();
    let result = inspect(src);
    assert_eq!(result["views"], json!({"map":"map","scene":"view"}));
    assert_eq!(result["rooms"][1]["name"], "hall");
    assert_eq!(result["transforms"]["kind"], "Shape");
    assert_eq!(result["edit"]["import"]["text"], "WorldEdit, ");
    let aliased = inspect(&src.replace(
        "GameWorld as Level",
        "GameWorld as Level, WorldEdit as Delta",
    ));
    assert_eq!(aliased["edit"]["kind"], "Delta");
    assert!(aliased["edit"].get("import").is_none());
    let shadowed = inspect(&src.replace(
        "export component Playground",
        "struct WorldEdit { value:int } export component Playground",
    ));
    assert_eq!(
        shadowed["edit"]["import"]["text"],
        "WorldEdit as WorldEdit2, "
    );
    let plain = src.replace(", WorldTransform as Shape", "");
    let added = inspect(&plain);
    assert_eq!(added["transforms"]["kind"], "WorldTransform");
    assert_eq!(added["transforms"]["import"]["text"], "WorldTransform, ");
    let conflict = plain.replace(
        "export component Playground",
        "struct WorldTransform { tag:string } export component Playground",
    );
    assert_eq!(
        inspect(&conflict)["transforms"]["import"]["text"],
        "WorldTransform as WorldTransform2, "
    );
    assert!(result["transforms"]["insert"].is_object());
    let variant = |expr: &str| {
        inspect(&src.replace(
            "level := Level {",
            &format!("level := Level {{ transforms: {expr};"),
        ))
    };
    let shapes = variant(
        r#"[Shape {id:"lamp", rotation:Vector3D.new(0,-31.5,0), scale:Vector3D.new(1,2,3)}]"#,
    );
    let fields = &shapes["transforms"]["rows"][0]["fields"];
    assert_eq!(fields["rotation"]["value"][1]["expected"], "-31.5");
    assert_eq!(fields["scale"]["value"][2]["value"], 3.);
    assert_eq!(variant("[]")["transforms"]["kind"], "Shape");
    assert!(variant("root.transforms")["transforms"].is_null());
    let driven = variant(r#"[Shape {id:"lamp", rotation:root.spin, scale:Vector3D.new(1,1,1)}]"#);
    assert!(driven["transforms"]["rows"][0]["fields"]["rotation"]["value"].is_null());
    let rows = &result["table"]["rows"];
    let pose = &rows[0]["fields"]["pose"]["value"];
    assert_eq!(pose["space"], "grid");
    assert_eq!(pose["position"][0]["expected"], "-2.50");
    assert_eq!(
        pose["position"][0]["range"],
        location_at(&uri, &src.replace("-2.50", "|-2.50"), "-2.50")["range"]
    );
    assert_eq!(pose["position"][1]["expected"], "1");
    assert_eq!(
        rows[1]["fields"]["pose"]["value"]["center"][0]["value"],
        -4.0
    );
    assert_eq!(
        rows[1]["fields"]["pose"]["value"]["position"][2]["value"],
        -4.0
    );
    assert!(rows[2]["fields"]["pose"]["value"].is_null());
    for locked in [
        src.replace("grid := Grid", "grid := Rectangle"),
        src.replace("-2.50", "- /*keep*/ 2.50"),
    ] {
        assert!(inspect(&locked)["table"]["rows"][0]["fields"]["pose"]["value"].is_null());
    }
    let ambiguous = inspect(&src.replace("in other.entities", "in level.entities"));
    assert!(ambiguous["views"]["scene"].is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn world_runtime_completes_and_checks_renamed_save_records() {
    let items = complete_at(
        "component Demo inherits Window { public function save() -> [string] { WorldRuntime.pa|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "pack"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { public function save() -> [string] { WorldRuntime.pack(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|s| s.contains("GameSaveBundle")),
        "{help:?}"
    );
    let valid = r#"
        struct Section { id: string, tokens: [string] }
        struct Archive { valid: bool, sections: [Section] }
        component Demo inherits Window {
            private property <Archive> empty;
            public function save() -> [string] { WorldRuntime.pack(root.empty) }
            public function read(t: [string]) -> Archive { WorldRuntime.unpack(t, root.empty) }
        }
    "#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let invalid = valid.replace("tokens: [string]", "tokens: [int]");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn pooled_bindings_offer_runtime_calls_and_reject_wrong_record_layouts() {
    for name in ["spawn", "inspect-pool", "bodies", "sensors"] {
        let items = complete_at(&format!(
            "component Demo inherits Window {{ public function setup() {{ WorldRuntime.{}|",
            &name[..3]
        ));
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
    }
    let source = "component Demo inherits Window { public function setup() { WorldRuntime.spawn(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|s| s.contains("PoolRequest") && s.contains("PoolUpdate")),
        "{help:?}"
    );
    let invalid = "struct Wrong {slot:int} component Demo inherits Window { property <Wrong> payload; public function issue() -> Wrong { WorldRuntime.spawn(root.payload,root.payload) } }";
    let errors = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(!errors.is_empty());
}

#[test]
fn shared_native_calls_complete_and_validate_aliased_payload_enums() {
    let items = complete_at(
        "component Demo inherits Window { public pure function seed() -> int { Native.se|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "seed"),
        "{items:?}"
    );
    let prefix = "component Demo inherits Window { public function record() { Native.commands(";
    let help = completion::signature_help(prefix, (0, prefix.len()), None);
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|s| s.contains("CommandInput") && s.contains("CommandOutput")),
        "{help:?}"
    );
    let source = r#"
        enum Value { None, Index(int), Text(string), At2D(point2d), At3D(point3d) }
        struct Cmd { name: string, value: Value }
        component Demo inherits Window {
            public pure function accept(cmd: Cmd) -> bool { Native.valid-command(cmd) }
        }
    "#;
    let errors = analysis::analyze(URI, source, None).diagnostics;
    assert!(errors.is_empty(), "{errors:?}");
    for wrong in ["Index(string)", "Index", "Index { index: int }"] {
        let text = source.replace("Index(int)", wrong);
        assert!(
            !analysis::analyze(URI, &text, None).diagnostics.is_empty(),
            "{text}"
        );
    }
}

#[test]
fn replay_mutations_are_rejected_in_pure_functions() {
    let source = include_str!("../../../xrack/ui/command_replay.xr");
    let original = analysis::analyze(URI, source, None).diagnostics;
    assert!(original.is_empty(), "{original:?}");
    let invalid = source.replace(
        "private function dispatch(",
        "private pure function dispatch(",
    );
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics[URI]
            .iter()
            .any(|diagnostic| diagnostic["message"]
                .as_str()
                .is_some_and(|msg| msg.contains("Native.commands requires an effectful callback"))),
        "{diagnostics:?}"
    );
}

#[test]
fn loot_outcomes_check_every_payload_field_before_lowering() {
    let source = r#"
        enum Reward { Nothing, Item(string, int, int) }
        enum Mode { WithReplacement, WithoutReplacement }
        enum Result { InvalidTable, InvalidDraws, Overflow, Rolled }
        struct Entry { weight: int, outcome: Reward }
        struct Stack { id: string, count: int }
        struct Roll { result: Result, rewards: [Stack], draws: int, empty: int }
        struct Request { entries: [Entry], mode: Mode, draws: int, state: int }
        struct Update { roll: Roll, state: int }
        component Sample inherits Window {
            public pure function roll(request: Request, empty: Update) -> Update {
                Native.loot-roll(request, empty)
            }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for wrong in [
        "Item(string, int)",
        "Item(int, string, int)",
        "Item(string, int, bool)",
        "Item(string, int, int, int)",
    ] {
        let text = source.replace("Item(string, int, int)", wrong);
        assert!(
            !analysis::analyze(URI, &text, None).diagnostics.is_empty(),
            "{text}"
        );
    }
}

#[test]
fn planner_calls_expose_callbacks_and_contact_types() {
    let tiles =
        complete_at("component App inherits Window { public function tick() { Native.light-r|");
    assert!(
        tiles.iter().any(|item| item["label"] == "light-rows"),
        "{tiles:?}"
    );
    let items =
        complete_at("component App inherits Window { public function tick() { Native.circuit-|");
    assert!(
        items.iter().any(|item| item["label"] == "circuit-tick"),
        "{items:?}"
    );
    for (member, ty) in [
        ("light-rows", "ShadowWindow"),
        ("zone-contacts", "physicsworld3d"),
        ("impact-valid", "physicscontact3d"),
        ("schedule-clips", "ClipLibrary"),
        ("crowd-next", "CrowdProbe"),
    ] {
        let prefix =
            format!("component Demo inherits Window {{ public function call() {{ Native.{member}(");
        let signature = completion::signature_help(&prefix, (0, prefix.len()), None);
        assert!(
            signature["signatures"][0]["label"]
                .as_str()
                .is_some_and(|s| s.contains(ty)),
            "{member}: {signature:?}"
        );
    }
    let invalid = "component Demo inherits Window { public pure function tick() -> bool { Native.clear-zone() } }";
    assert!(!analysis::analyze(URI, invalid, None).diagnostics.is_empty());
}

#[test]
fn unsaved_actor_callbacks_expose_named_axes_and_the_fourth_direction() {
    let header = concat!(
        "export component ActorLogic inherits Object { ",
        "callback action-vector(left: string, right: string, up: string, down: string) -> vector3d; ",
        "callback queue-clip(name: string); ",
        "public function tick(frame: int, hp: int) { ",
    );
    let list = complete_at(&format!("{header}root.queue-c| }} }}"));
    assert!(
        list.iter().any(|item| item["label"] == "queue-clip"),
        "{list:?}"
    );
    let source = format!(r#"{header}let v = root.action-vector("left", "right", "up", "#);
    let hints = completion::signature_help(&source, (0, source.len()), None);
    assert_eq!(hints["activeParameter"], 3, "{hints}");
    assert_eq!(
        hints["signatures"][0]["parameters"][3]["label"],
        "down: string"
    );
}
