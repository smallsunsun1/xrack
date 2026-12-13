use super::*;

#[test]
fn grid_turn_stage_completes_decoded_layout_fields_and_signature() {
    let root = workspace_fixture("grid-turn-stage");
    for (name, contents) in [
        (
            "grid_turn_game.xr",
            include_str!("../../../xrack/ui/grid_turn_game.xr"),
        ),
        (
            "grid_turn_stage.xr",
            include_str!("../../../xrack/ui/grid_turn_stage.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), contents).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridTurnStageCo| } from "grid_turn_stage.xr"; component App inherits Window {}"#,
            "GridTurnStageCodec",
        ),
        (
            r#"import { GridTurnStage } from "grid_turn_stage.xr"; component App inherits Window { property <GridTurnStage> layout; property <int> control <- root.layout.switch-ce|; }"#,
            "switch-cell",
        ),
        (
            r#"import { GridTurnGame as Match } from "grid_turn_game.xr"; component App inherits Match { Button { clicked => { root.rel| } } }"#,
            "reload-stage",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridTurnStageCodec } from "grid_turn_stage.xr"; component App inherits Window { decoder := GridTurnStageCodec {} Button { clicked => { decoder.decode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode(text: string) -> GridTurnStage"
    );
    let source = r#"import { GridTurnGame } from "grid_turn_game.xr"; component App inherits GridTurnGame { Button { clicked => { root.reload-stage("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "reload-stage(contents: string) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_turn_planner_completes_plan_fields_and_goal_types() {
    let root = workspace_fixture("grid-turn-planner");
    std::fs::write(
        root.join("grid_turn_planner.xr"),
        include_str!("../../../xrack/ui/grid_turn_planner.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridTurnPlan| } from "grid_turn_planner.xr"; component App inherits Window {}"#,
            "GridTurnPlanner",
        ),
        (
            r#"import { GridTurnPlan } from "grid_turn_planner.xr"; component App inherits Window { property <GridTurnPlan> route; property <bool> usable <- root.route.ready-to-|; }"#,
            "ready-to-act",
        ),
        (
            r#"import { GridTurnPlanKind as Kind } from "grid_turn_planner.xr"; component App inherits Window { property <Kind> status: Kind::AtG|; }"#,
            "AtGoal",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridTurnPlanner } from "grid_turn_planner.xr"; component App inherits Window { scout := GridTurnPlanner {} Button { clicked => { scout.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(start: int, points: int, goals: [GridTurnGoal]) -> GridTurnPlan"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_terrain_completes_change_fields_and_edit_result_types() {
    let root = workspace_fixture("grid-terrain");
    std::fs::write(
        root.join("grid_terrain.xr"),
        include_str!("../../../xrack/ui/grid_terrain.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridTerrai| } from "grid_terrain.xr"; component App inherits Window {}"#,
            "GridTerrain",
        ),
        (
            r#"import { GridTerrain as Map } from "grid_terrain.xr"; component App inherits Window { Map { can-change(edit, current) => { edit.ce| >= 0 } } }"#,
            "cell",
        ),
        (
            r#"import { GridTerrainEdit as Result } from "grid_terrain.xr"; component App inherits Window { property <Result> result: Result::Deni|; }"#,
            "Denied",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridTerrain } from "grid_terrain.xr"; component App inherits Window { terrain := GridTerrain {} Button { clicked => { terrain.apply("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply(changes: [GridTerrainChange]) -> GridTerrainEdit"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_route_motion_completes_pose_and_end_outcomes() {
    let root = workspace_fixture("grid-route-motion");
    std::fs::write(
        root.join("grid_route.xr"),
        include_str!("../../../xrack/ui/grid_route.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridRouteMo| } from "grid_route.xr"; component App inherits Window {}"#,
            "GridRouteMotion",
        ),
        (
            r#"import { GridRouteMotion as Motion } from "grid_route.xr"; component App inherits Window { mover := Motion {} property <float> phase <- mover.pose.progr|; }"#,
            "progress",
        ),
        (
            r#"import { GridRouteEnd as Outcome } from "grid_route.xr"; component App inherits Window { property <Outcome> outcome: Outcome::Block|; }"#,
            "Blocked",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridRouteMotion } from "grid_route.xr"; component App inherits Window { mover := GridRouteMotion {} Button { clicked => { mover.follow("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "follow(path: [int], columns: int) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_board3d_completes_its_frame_and_picking_methods() {
    let root = workspace_fixture("grid-board3d");
    std::fs::write(
        root.join("grid_board3d.xr"),
        include_str!("../../../xrack/ui/grid_board3d.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridBoard3| } from "grid_board3d.xr"; component App inherits Window {}"#,
            "GridBoard3D",
        ),
        (
            r#"import { GridBoard3D as Board } from "grid_board3d.xr"; component App inherits Window { Board { fra| } }"#,
            "frame",
        ),
        (
            r#"import { GridBoard3D } from "grid_board3d.xr"; component App inherits Window { board := GridBoard3D {} property <int> cell <- board.hit-ce|; }"#,
            "hit-cell",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridBoard3D } from "grid_board3d.xr"; component App inherits Window { board := GridBoard3D {} property <point3d> center <- board.center("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "center(cell: int, height: float, fallback: point3d) -> point3d"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_targeting_completes_aim_results_and_occlusion_states() {
    let root = workspace_fixture("grid-targeting");
    std::fs::write(
        root.join("grid_targeting.xr"),
        include_str!("../../../xrack/ui/grid_targeting.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridTarge| } from "grid_targeting.xr"; component App inherits Window {}"#,
            "GridTargeting",
        ),
        (
            r#"import { GridAim, GridTargeting as Probe } from "grid_targeting.xr"; component App inherits Window { sight := Probe {} property <GridAim> sample <- sight.aim(0, 1); property <int> distance <- root.sample.dista|; }"#,
            "distance",
        ),
        (
            r#"import { GridAimState as State } from "grid_targeting.xr"; component App inherits Window { property <State> status: State::Occlu|; }"#,
            "Occluded",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridAim, GridTargeting } from "grid_targeting.xr"; component App inherits Window { sight := GridTargeting {} property <GridAim> sample <- sight.aim("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "aim(from: int, to: int) -> GridAim"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_contact_memory_completes_the_contact_and_snapshot_types() {
    let root = workspace_fixture("grid-contact-memory");
    for (name, source) in [
        (
            "tile_exploration.xr",
            include_str!("../../../xrack/ui/tile_exploration.xr"),
        ),
        ("canvas.xr", include_str!("../../../xrack/ui/canvas.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridContactMem| } from "tile_exploration.xr"; component App inherits Window {}"#,
            "GridContactMemory",
        ),
        (
            r#"import { GridContactMemory as Contacts, GridSightContact } from "tile_exploration.xr"; component App inherits Window { memory := Contacts {} property <GridSightContact> scout <- memory.contact("Scout"); property <bool> shown <- root.scout.seen-|; }"#,
            "seen-now",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridContactMemory } from "tile_exploration.xr"; component App inherits Window { contacts := GridContactMemory {} Button { clicked => { contacts.observe("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "observe(entities: [GridSightEntity]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_save_history_completes_archive_callbacks_and_navigation() {
    let root = workspace_fixture("game-save-history");
    for (name, source) in [
        (
            "game_history.xr",
            include_str!("../../../xrack/ui/game_history.xr"),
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
            r#"import { GameSaveHis| } from "game_history.xr"; component App inherits Window {}"#,
            "GameSaveHistory",
        ),
        (
            r#"import { GameSaveHistory as Timeline } from "game_history.xr"; component App inherits Window { timeline := Timeline {} property <bool> redo <- timeline.can-re|; }"#,
            "can-redo",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSaveHistory } from "game_history.xr"; component App inherits Window { timeline := GameSaveHistory {} Button { clicked => { timeline.record("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "record(tokens: [string], label: string) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_state_history_completes_restore_fields_and_seek() {
    let root = workspace_fixture("game-state-history");
    for (name, source) in [
        (
            "game_history.xr",
            include_str!("../../../xrack/ui/game_history.xr"),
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
            r#"import { GameStateHist| } from "game_history.xr"; component App inherits Window {}"#,
            "GameStateHistory",
        ),
        (
            r#"import { GameStateHistory as History } from "game_history.xr"; component App inherits Window { journal := History {} property <bool> ready <- journal.can-re|; }"#,
            "can-redo",
        ),
        (
            r#"import { GameStateHistory as History } from "game_history.xr"; component App inherits Window { History { apply(snapshot) => { let fields = snapshot.fie|; true } } }"#,
            "fields",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameStateHistory as History } from "game_history.xr"; component App inherits Window { journal := History {} Button { clicked => { journal.seek("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "seek(index: int) -> bool");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_traffic_completes_intents_and_movement_results() {
    let root = workspace_fixture("grid-traffic");
    std::fs::write(
        root.join("grid_traffic.xr"),
        include_str!("../../../xrack/ui/grid_traffic.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GridTraf| } from "grid_traffic.xr"; component App inherits Window {}"#,
            "GridTraffic",
        ),
        (
            r#"import { GridMoveStatus as Status } from "grid_traffic.xr"; component App inherits Window { property <Status> result: Status::Cross|; }"#,
            "Crossing",
        ),
        (
            r#"import { GridTraffic as Resolver } from "grid_traffic.xr"; component App inherits Window { Resolver { can-enter(intent, cell) => { let origin = intent.fro|; true } } }"#,
            "from",
        ),
        (
            r#"import { GridMove } from "grid_traffic.xr"; component App inherits Window { property <GridMove> move; property <int> destination <- root.move.reques|; }"#,
            "requested",
        ),
        (
            r#"import { GridTraffic, GridMove, GridMoveStatus } from "grid_traffic.xr"; component App inherits Window {
                traffic := GridTraffic {}
                callback run() => {
                    if traffic.resolve([]) {
                        for move in traffic.moves {
                            let cell = move.cell;
                            if move.sta|tus == GridMoveStatus::Moved {}
                        }
                    }
                }
            }"#,
            "status",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GridTraffic as Resolver } from "grid_traffic.xr"; component App inherits Window { traffic := Resolver {} Button { clicked => { traffic.resolve("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "resolve(intents: [GridMoveIntent]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_unit_orders_complete_modes_and_typed_completion_events() {
    let root = workspace_fixture("unit-orders");
    std::fs::write(
        root.join("unit_orders.xr"),
        include_str!("../../../xrack/ui/unit_orders.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameUnitOr| } from "unit_orders.xr"; component App inherits Window {}"#,
            "GameUnitOrders",
        ),
        (
            r#"import { UnitOrderMode as Mode } from "unit_orders.xr"; component App inherits Window { property <Mode> mode: Mode::AppendT|; }"#,
            "AppendTogether",
        ),
        (
            r#"import { GameUnitOrders as Queue } from "unit_orders.xr"; component App inherits Window { Queue { finished(order, reason) => { let route = order.destin|; } } }"#,
            "destination",
        ),
        (
            r#"import { GameUnitOrders } from "unit_orders.xr"; component App inherits Window { orders := GameUnitOrders {} property <int> count <- orders.pending-co|; }"#,
            "pending-count",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameUnitOrders as Queue } from "unit_orders.xr"; component App inherits Window { queue := Queue {} Button { clicked => { queue.complete("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "complete(unit: string, ticket: int, arrived: bool) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn formation_planner_completes_constraints_and_destinations() {
    let root = workspace_fixture("formation");
    std::fs::write(
        root.join("formation.xr"),
        include_str!("../../../xrack/ui/formation.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { FormationPlan| } from "formation.xr"; component App inherits Window {}"#,
            "FormationPlanner",
        ),
        (
            r#"import { FormationShape as Layout } from "formation.xr"; component App inherits Window { property <Layout> layout: Layout::Gr|; }"#,
            "Grid",
        ),
        (
            r#"import { FormationPlanner as Planner } from "formation.xr"; component App inherits Window { Planner { allows(member, slot) => { let point = slot.posi|; true } } }"#,
            "position",
        ),
        (
            r#"import { FormationOrder } from "formation.xr"; component App inherits Window { property <FormationOrder> order; property <int> slot-index <- root.order.slot.ind|; }"#,
            "index",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { FormationPlanner as Planner } from "formation.xr"; component App inherits Window { formation := Planner {} Button { clicked => { formation.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(members: [FormationMember], anchor: point3d, heading: float, shape: FormationShape, spacing: float) -> FormationResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_selection_completes_rosters_and_saved_group_members() {
    let root = workspace_fixture("game-selection");
    std::fs::write(
        root.join("game_selection.xr"),
        include_str!("../../../xrack/ui/game_selection.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSelec| } from "game_selection.xr"; component App inherits Window {}"#,
            "GameSelection",
        ),
        (
            r#"import { GameSelection as Crew } from "game_selection.xr"; component App inherits Window { crew := Crew {} property <string> lead <- crew.prim|; }"#,
            "primary",
        ),
        (
            r#"import { SelectableUnit } from "game_selection.xr"; component App inherits Window { property <SelectableUnit> pilot; property <bool> can-select <- root.pilot.enabl|; }"#,
            "enabled",
        ),
        (
            r#"import { SelectionGroup } from "game_selection.xr"; component App inherits Window { property <SelectionGroup> squad; property <int> count <- Model.count(root.squad.mem|); }"#,
            "members",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSelection as Crew } from "game_selection.xr"; component App inherits Window { crew := Crew {} Button { clicked => { crew.sync-roster("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "sync-roster(units: [SelectableUnit]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn group_camera_completes_subjects_and_frame_fields() {
    let root = workspace_fixture("group-camera");
    std::fs::write(
        root.join("group_camera.xr"),
        include_str!("../../../xrack/ui/group_camera.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GroupCam| } from "group_camera.xr"; component App inherits Window {}"#,
            "GroupCamera",
        ),
        (
            r#"import { GroupCamera as Rig } from "group_camera.xr"; component App inherits Window { rig := Rig { zoom-half-li| } }"#,
            "zoom-half-life",
        ),
        (
            r#"import { GroupCamera } from "group_camera.xr"; component App inherits Window { rig := GroupCamera {} property <float> clip <- rig.frame.far-cl|; }"#,
            "far-clip",
        ),
        (
            r#"import { CameraSubject } from "group_camera.xr"; component App inherits Window { property <CameraSubject> pilot; property <float> radius <- root.pilot.rad|; }"#,
            "radius",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GroupCamera as Rig } from "group_camera.xr"; component App inherits Window { rig := Rig {} Button { clicked => { rig.step("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(seconds: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_transit_completes_stop_requests_and_arrival_fields() {
    let root = workspace_fixture("game-transit");
    std::fs::write(
        root.join("game_transit.xr"),
        include_str!("../../../xrack/ui/game_transit.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTran| } from "game_transit.xr"; component App inherits Window {}"#,
            "GameTransit",
        ),
        (
            r#"import { GameTransit as Ferry } from "game_transit.xr"; component App inherits Window { ferry := Ferry { path-len| } }"#,
            "path-length",
        ),
        (
            r#"import { TransitRequest as Request } from "game_transit.xr"; component App inherits Window { property <Request> last: Request::AtSta|; }"#,
            "AtStation",
        ),
        (
            r#"import { GameTransit } from "game_transit.xr"; component App inherits Window { GameTransit { arrived(stop) => { let delay = stop.dwe|; } } }"#,
            "dwell",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTransit as Ferry } from "game_transit.xr"; component App inherits Window { ferry := Ferry {} Button { clicked => { ferry.request("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "request(id: string) -> TransitRequest"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_traffic_plan_completes_the_horizon_and_validates_arguments() {
    let items = complete_at(
        "component App inherits Window { out property <[int]> route <- Tiles2D.plan-tr|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "plan-traffic"),
        "{items:?}"
    );
    let source =
        "component App inherits Window { out property <[int]> route <- Tiles2D.plan-traffic(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Tiles2D.plan-traffic(tiles: [int], columns: int, starts: [int], goals: [int], blocking: [int], horizon: int, budget?: int) -> [int]"
    );
    let valid = r#"export component App inherits Window {
        out property <[int]> route <- Tiles2D.plan-traffic([0, 0, 0], 3, [0], [2], [1], 4);
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let invalid = valid.replace("[2], [1], 4", "2, [1], 4");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );

    let root = workspace_fixture("cooperative-grid");
    std::fs::write(
        root.join("cooperative_grid.xr"),
        include_str!("../../../xrack/ui/cooperative_grid.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let items = complete_in(
        r#"import { CooperativeGridPlan as Planner } from "cooperative_grid.xr"; component App inherits Window { Planner { hor| } }"#,
        Some(&workspace),
    );
    assert!(
        items.iter().any(|item| item["label"] == "horizon"),
        "{items:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cooperative_grid_motion_completes_the_clock_and_typed_reroute() {
    let root = workspace_fixture("cooperative-grid-motion");
    for (name, source) in [
        (
            "cooperative_motion.xr",
            include_str!("../../../xrack/ui/cooperative_motion.xr"),
        ),
        (
            "cooperative_grid.xr",
            include_str!("../../../xrack/ui/cooperative_grid.xr"),
        ),
        (
            "grid_route.xr",
            include_str!("../../../xrack/ui/grid_route.xr"),
        ),
        (
            "grid_traffic.xr",
            include_str!("../../../xrack/ui/grid_traffic.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TrafficCheckp| } from "cooperative_motion.xr"; component App inherits Window {}"#,
            "TrafficCheckpoint",
        ),
        (
            r#"import { TrafficArchive as Archive } from "cooperative_motion.xr"; component App inherits Window { file := Archive {} callback read() => { file.decode-a| } }"#,
            "decode-at",
        ),
        (
            r#"import { CooperativeGridMotion as Motion } from "cooperative_motion.xr"; component App inherits Window { nav := Motion {} callback save() => { nav.checkpo| } }"#,
            "checkpoint",
        ),
        (
            r#"import { CooperativeGridMotion as Motion } from "cooperative_motion.xr"; component App inherits Window { nav := Motion {} callback read() => { nav.can-rest| } }"#,
            "can-restore",
        ),
        (
            r#"import { CooperativeGridMo| } from "cooperative_motion.xr"; component App inherits Window {}"#,
            "CooperativeGridMotion",
        ),
        (
            r#"import { CooperativeGridMotion as Motion } from "cooperative_motion.xr"; component App inherits Window { Motion { ticks-per-sl| } }"#,
            "ticks-per-slot",
        ),
        (
            r#"import { GridTrafficGoal as Goal } from "cooperative_motion.xr"; component App inherits Window { property <Goal> target: Goal { go| }; }"#,
            "goal",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { CooperativeGridMotion as Motion } from "cooperative_motion.xr"; component App inherits Window { motion := Motion {} Button { clicked => { motion.reroute("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "reroute(goals: [GridTrafficGoal]) -> bool"
    );
    let source = r#"import { CooperativeGridMotion as Motion } from "cooperative_motion.xr"; component App inherits Window { nav := Motion {} callback read() => { nav.restore("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "restore(saved: TrafficCheckpoint) -> bool"
    );
    let source = r#"import { TrafficArchive as Archive } from "cooperative_motion.xr"; component App inherits Window { file := Archive {} callback read() => { file.decode-at(tokens, "#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode-at(tokens: [string], offset: int) -> TrafficCheckpoint"
    );
    assert_eq!(help["activeParameter"], 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn inherited_test_case_provides_game_steps_and_named_arguments() {
    let root = workspace_fixture("game-test-case");
    std::fs::write(
        root.join("test_case.xr"),
        include_str!("../../../xrack/ui/test_case.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("tst_game.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"import { UiTestCase as Case } from "test_case.xr"; export component Play inherits Case { run => { root."#;
    for (partial, name, argument) in [
        (
            "set-view",
            "set-viewport",
            "width: length, height: length, left: length, top: length, right: length, bottom: length",
        ),
        (
            "show-key",
            "show-keyboard",
            "x: length, y: length, width: length, height: length",
        ),
        ("hide-key", "hide-keyboard", ""),
        ("submit-e", "submit-editor", "accepted: bool"),
        (
            "set-appl",
            "set-application-state",
            "state: ApplicationState",
        ),
        ("system-b", "system-back", "handled: bool"),
        (
            "expect-in-v",
            "expect-in-view",
            "id: string, min-width: length, min-height: length",
        ),
        ("advance-t", "advance-ticks", "ticks: int"),
        ("checkp", "checkpoint", "name: string"),
        ("restore-c", "restore-checkpoint", "name: string"),
        ("expect-c", "expect-checkpoint", "name: string"),
    ] {
        let items = complete_in(&format!("{prefix}{partial}| }} }}"), Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
        let source = format!("{prefix}{name}(");
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(
            help["signatures"][0]["label"],
            format!("{name}({argument})")
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}
