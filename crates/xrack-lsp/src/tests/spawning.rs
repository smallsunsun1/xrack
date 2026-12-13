use super::*;

#[test]
fn game_maze_completes_typed_options_and_cross_module_generation() {
    let root = workspace_fixture("game-maze");
    for (name, source) in [
        (
            "game_maze.xr",
            include_str!("../../../xrack/ui/game_maze.xr"),
        ),
        (
            "game_random.xr",
            include_str!("../../../xrack/ui/game_random.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../../xrack/ui/tile_level.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameMa| } from "game_maze.xr"; component App inherits Window {}"#,
            "GameMaze",
        ),
        (
            r#"import { MazeOptions as Options } from "game_maze.xr"; component App inherits Window { property <Options> options: Options { rooms-w| }; }"#,
            "rooms-wide",
        ),
        (
            r#"import { MazeIssue } from "game_maze.xr"; component App inherits Window { property <MazeIssue> issue: MazeIssue::Dim|; }"#,
            "Dimensions",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameMaze as Maze } from "game_maze.xr"; component App inherits Window { maze := Maze {} Button { clicked => { maze.generate("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "generate(options: MazeOptions) -> MazeResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn spawn_pool_completes_requests_lifetimes_and_aliased_spawns() {
    let root = workspace_fixture("spawn-pool");
    std::fs::write(
        root.join("spawn_pool.xr"),
        include_str!("../../../xrack/ui/spawn_pool.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { SpawnExitRe| } from "spawn_pool.xr"; component App inherits Window {}"#,
            "SpawnExitReason",
        ),
        (
            r#"import { SpawnExitReason as Exit } from "spawn_pool.xr"; component App inherits Window { property <Exit> reason: Exit::Que|; }"#,
            "Queued",
        ),
        (
            r#"import { GameSpawnSnapshot as State } from "spawn_pool.xr"; component App inherits Window { property <State> saved: State { que| }; }"#,
            "queued",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { Pool { despawned(entity, reason) => { let key = entity.tic|; } } }"#,
            "ticket",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { Pool { spawned(entity) => { let point = entity.posi|; } } }"#,
            "position",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { Pool { rest| } }"#,
            "restored",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} property <int> count <- pool.queued-c|; }"#,
            "queued-count",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} callback start() => { pool.spawn-b|; } }"#,
            "spawn-batch",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} callback start() => { pool.flush-r|; } }"#,
            "flush-releases",
        ),
        (
            r#"import { GameSpawnPo| } from "spawn_pool.xr"; component App inherits Window {}"#,
            "GameSpawnPool",
        ),
        (
            r#"import { GameSpawnRequest as Request } from "spawn_pool.xr"; component App inherits Window { property <Request> note: Request { lif| }; }"#,
            "lifetime",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} property <int> count <- pool.active-co|; }"#,
            "active-count",
        ),
        (
            r#"import { GameSpawnSn| } from "spawn_pool.xr"; component App inherits Window {}"#,
            "GameSpawnSnapshot",
        ),
        (
            r#"import { GameSpawnSe| } from "spawn_pool.xr"; component App inherits Window {}"#,
            "GameSpawnSensors",
        ),
        (
            r#"import { GameSpawnSensorE| } from "spawn_pool.xr"; component App inherits Window {}"#,
            "GameSpawnSensorEvent",
        ),
        (
            r#"import { GameSpawnSensorV| } from "spawn_pool.xr"; component App inherits Window {}"#,
            "GameSpawnSensorVolume",
        ),
        (
            r#"import { GameSpawnSensorVolume as Volume } from "spawn_pool.xr"; component App inherits Window { property <Volume> box: Volume { collision-m| }; }"#,
            "collision-mask",
        ),
        (
            r#"import { GameSpawnSensors as Sensors } from "spawn_pool.xr"; component App inherits Window { sensors := Sensors { gr| } }"#,
            "group",
        ),
        (
            r#"import { GameSpawnSensors as Sensors } from "spawn_pool.xr"; component App inherits Window { sensors := Sensors { changed(event) => { let chosen = event.entity.ti|; } } }"#,
            "ticket",
        ),
        (
            r#"component App inherits Window { property <int> latest <- Physics3D.step-ba|; }"#,
            "step-batch-id",
        ),
        (
            r#"import { GameSpawnSnapshot as Checkpoint } from "spawn_pool.xr"; component App inherits Window { property <Checkpoint> saved: Checkpoint { par| }; }"#,
            "parents",
        ),
        (
            r#"import { GameSpawnSnapshot as Checkpoint } from "spawn_pool.xr"; component App inherits Window { property <Checkpoint> saved: Checkpoint { fr| }; }"#,
            "free",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} callback save() => { pool.snap|; } }"#,
            "snapshot",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (method, signature) in [
        (
            "spawn-batch",
            "spawn-batch(requests: [GameSpawnRequest]) -> [GameSpawnHandle]",
        ),
        (
            "queue-release",
            "queue-release(handle: GameSpawnHandle) -> bool",
        ),
        (
            "cancel-release",
            "cancel-release(handle: GameSpawnHandle) -> bool",
        ),
        ("is-queued", "is-queued(handle: GameSpawnHandle) -> bool"),
        ("flush-releases", "flush-releases() -> int"),
    ] {
        let source = format!(
            r#"import {{ GameSpawnPool as Pool }} from "spawn_pool.xr"; component App inherits Window {{ pool := Pool {{}} callback run() => {{ pool.{method}("#
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], signature);
    }
    let source = r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} Button { clicked => { pool.spawn("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "spawn(request: GameSpawnRequest) -> GameSpawnHandle"
    );
    let source = r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} callback load() => { pool.restore("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "restore(state: GameSpawnSnapshot) -> bool"
    );
    let source = r#"import { GameSpawnSensors as Sensors } from "spawn_pool.xr"; component App inherits Window { sensors := Sensors {} callback sample() => { sensors.deliver("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "deliver() -> int");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn spawn_bodies_exposes_pose_models_and_typed_motion_restore() {
    let root = workspace_fixture("spawn-bodies");
    for (name, text) in [
        (
            "spawn_bodies.xr",
            include_str!("../../../xrack/ui/spawn_bodies.xr"),
        ),
        (
            "spawn_pool.xr",
            include_str!("../../../xrack/ui/spawn_pool.xr"),
        ),
        (
            "physics_motion.xr",
            include_str!("../../../xrack/ui/physics_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { Bodies { kine| } }"#,
            "kinematic-for",
        ),
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { Bodies { pixels-per-| } }"#,
            "pixels-per-unit",
        ),
        (
            r#"import { GameSpawnSensors as Sensors } from "spawn_pool.xr"; component App inherits Window { Sensors { pixels-per-| } }"#,
            "pixels-per-unit",
        ),
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { Bodies { kinematic-for(entry) => { entry.tic| } } }"#,
            "ticket",
        ),
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { bodies := Bodies {} callback go() => { bodies.sync-r|; } }"#,
            "sync-rig",
        ),
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { bodies := Bodies {} callback go() => { bodies.dri|; } }"#,
            "drive",
        ),
        (
            r#"import { GameSpawnBo| } from "spawn_bodies.xr"; component App inherits Window {}"#,
            "GameSpawnBodies",
        ),
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { bodies := Bodies { plan| } }"#,
            "planar",
        ),
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { bodies := Bodies {} callback sample() => { bodies.sam|; } }"#,
            "sample",
        ),
        (
            r#"import { GameSpawnContactE| } from "spawn_bodies.xr"; component App inherits Window {}"#,
            "GameSpawnContactEvent",
        ),
        (
            r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { bodies := Bodies { contact-changed(event) => { let hit = event.other-b|; } } }"#,
            "other-body",
        ),
        (
            r#"import { GameSpawnBodyProfile as Profile } from "spawn_bodies.xr"; component App inherits Window { property <Profile> puck: Profile { resti| }; }"#,
            "restitution",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameSpawnBodies as Bodies } from "spawn_bodies.xr"; component App inherits Window { bodies := Bodies {} callback load() => { bodies.restore("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "restore(states: [GameSpawnBodyMotion]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn spawn_save_offers_typed_scene_archive_signatures() {
    let root = workspace_fixture("spawn-save");
    for (name, source) in [
        (
            "spawn_save.xr",
            include_str!("../../../xrack/ui/spawn_save.xr"),
        ),
        (
            "spawn_pool.xr",
            include_str!("../../../xrack/ui/spawn_pool.xr"),
        ),
        (
            "spawn_bodies.xr",
            include_str!("../../../xrack/ui/spawn_bodies.xr"),
        ),
        (
            "physics_motion.xr",
            include_str!("../../../xrack/ui/physics_motion.xr"),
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
            r#"import { GameSpawnSaveC| } from "spawn_save.xr"; component App inherits Window {}"#,
            "GameSpawnSaveCodec",
        ),
        (
            r#"import { GameSpawnSave as Save } from "spawn_save.xr"; component App inherits Window { property <Save> saved: Save { wor| }; }"#,
            "worlds",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameSpawnSaveCodec as Codec } from "spawn_save.xr"; component App inherits Window { archive := Codec {} callback load() => { archive.decode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode(key: string, tokens: [string]) -> GameSpawnSave"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn live_prefab_rows_and_picked_handles_keep_their_imported_types() {
    let root = workspace_fixture("live-prefabs");
    std::fs::write(
        root.join("spawn_pool.xr"),
        include_str!("../../../xrack/ui/spawn_pool.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("pieces.xr"),
        r#"import { GameSpawnHandle, GameSpawnSlot } from "spawn_pool.xr";
           export component Tile inherits Rectangle {
               in property <GameSpawnSlot> entity;
               callback picked(handle: GameSpawnHandle, taps: int);
           }
           export component Piece inherits SceneView3D {
               in property <GameSpawnSlot> entity;
               in property <bool> marked;
           }"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("board.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; import { Tile, Piece as Gem } from "pieces.xr"; component Board inherits Window { pool := Pool {} "#;
    for (fragment, label) in [
        ("for handle in pool.inst| : Tile {}", "instances"),
        ("callback act() => { pool.move-l|; }", "move-local"),
        ("callback act() => { pool.repa|; }", "reparent"),
        ("callback act() => { pool.queue-su|; }", "queue-subtree"),
        ("out property <int> amount <- pool.link-c|;", "link-count"),
        ("for handle in pool.instances : Tile { ent| }", "entity"),
        (
            "for handle in pool.instances : Tile { picked(item, taps) => { let x = item.tic|; } }",
            "ticket",
        ),
        (
            "group := Repeater3D { for handle in pool.instances : Gem { mar| } }",
            "marked",
        ),
        (
            "group := Repeater3D { for handle in pool.instances : Gem { marked <- handle.tic|; } }",
            "ticket",
        ),
        (
            "callback select() => { for handle in pool.instances { let x = handle.slo|; } }",
            "slot",
        ),
    ] {
        let items = complete_in(&format!("{prefix}{fragment} }}"), Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{fragment} expected {label}: {items:?}"
        );
    }
    let methods = complete_in(
        &format!("{prefix}callback act() => {{ pool.| }} }}"),
        Some(&workspace),
    );
    for hidden in [
        "write-pose",
        "connect",
        "unlink",
        "resolve-rows",
        "release-links",
        "valid-rows",
    ] {
        assert!(
            !methods.iter().any(|item| item["label"] == hidden),
            "exposed pool helper {hidden}"
        );
    }
    for (method, expected) in [
        (
            "parent-of",
            "parent-of(handle: GameSpawnHandle) -> GameSpawnHandle",
        ),
        (
            "local-pose",
            "local-pose(handle: GameSpawnHandle) -> GameSpawnPose",
        ),
        (
            "attach",
            "attach(child: GameSpawnHandle, owner: GameSpawnHandle, offset: GameSpawnPose) -> bool",
        ),
        (
            "reparent",
            "reparent(child: GameSpawnHandle, owner: GameSpawnHandle) -> bool",
        ),
        ("detach", "detach(child: GameSpawnHandle) -> bool"),
        (
            "move-local",
            "move-local(handle: GameSpawnHandle, pose: GameSpawnPose) -> bool",
        ),
        (
            "queue-subtree",
            "queue-subtree(handle: GameSpawnHandle) -> int",
        ),
        ("kind-of", "kind-of(handle: GameSpawnHandle) -> string"),
        ("instance-at", "instance-at(index: int) -> GameSpawnHandle"),
        (
            "instance-index",
            "instance-index(handle: GameSpawnHandle) -> int",
        ),
    ] {
        let source = format!("{prefix}callback choose() => {{ pool.{method}(");
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected);
    }
    std::fs::remove_dir_all(root).unwrap();
}
