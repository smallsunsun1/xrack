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
            "chunk_save.xr",
            include_str!("../../../xrack/ui/chunk_save.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
        (
            "game_save.xr",
            include_str!("../../../xrack/ui/game_save.xr"),
        ),
        (
            "inventory.xr",
            include_str!("../../../xrack/ui/inventory.xr"),
        ),
        (
            "objectives.xr",
            include_str!("../../../xrack/ui/objectives.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ChunkWorldSaveC| } from "chunk_save.xr"; component App inherits Window {}"#,
            "ChunkWorldSaveCodec",
        ),
        (
            r#"import { ChunkWorldSave as Save } from "chunk_save.xr"; component App inherits Window { property <Save> state: Save { check| }; }"#,
            "checkpoints",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { ChunkWorldSaveCodec as Archive } from "chunk_save.xr"; component App inherits Window { codec := Archive {} Button { clicked => { codec.encode("#;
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
            "world_save.xr",
            include_str!("../../../xrack/ui/world_save.xr"),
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
import { GameWorld as World, WorldPlacement as Place } from "game_world.xr";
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
        ("area.part-a|", "part-at"),
        ("area.handle-a|", "handle-at"),
        ("area.instant|", "instantiate"),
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
    std::fs::remove_dir_all(root).unwrap();
}
