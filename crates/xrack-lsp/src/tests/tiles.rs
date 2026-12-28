use super::*;

#[test]
fn tile_flow_field_completes_multiple_goals_and_costs() {
    let items = complete_at(
        "component App inherits Window { out property <[int]> flow <- Tiles2D.flow-fi|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "flow-field"),
        "{items:?}"
    );
    let source = "component App inherits Window { out property <[int]> flow <- Tiles2D.flow-field(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Tiles2D.flow-field(tiles: [int], columns: int, goals: [int], blocking: [int], diagonal?: bool, costs?: [int]) -> [int]"
    );
    let valid = r#"export component App inherits Window {
        out property <[int]> flow <- Tiles2D.flow-field([0, 1, 0, 0], 2, [0, 3], [1], true, [1, 1, 2, 1]);
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        valid.replace("[0, 3]", "3"),
        valid.replace("true, [1, 1, 2, 1]", "true, [\"sand\"]"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn tile_reach_costs_completes_the_budget_and_occupied_cells() {
    let items = complete_at(
        "component App inherits Window { out property <[int]> range <- Tiles2D.reach-co|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "reach-costs"),
        "{items:?}"
    );
    let source =
        "component App inherits Window { out property <[int]> range <- Tiles2D.reach-costs(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Tiles2D.reach-costs(tiles: [int], columns: int, start: int, budget: int, blocking: [int], costs?: [int], occupied?: [int]) -> [int]"
    );
    let valid = r#"export component App inherits Window {
        out property <[int]> range <- Tiles2D.reach-costs([0, 0], 2, 0, 1, [], [1, 2], [1]);
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        valid.replace("0, 1, [],", "0, true, [],"),
        valid.replace("[1]);", "1);"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn sight_exposure_requires_position_and_weight() {
    let source = r#"struct Sample { position: point3d, weight: float }
        component Probe inherits Window {
            property <physicsworld3d> world;
            property <[Sample]> samples;
            out property <float> exposure <- Physics3D.sight-exposure(root.world, Point3D.new(0,0,0),
                Vector3D.new(0,0,1), 90, 8, root.samples, 1, 0, 0);
        }"#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.is_empty(), "{valid:?}");
    let invalid = source.replace("weight: float", "weight: string");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("weight") && message.contains("float"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn tile_line_of_sight_signature_preserves_exact_endpoint_types() {
    let source =
        "component App inherits Window { out property <bool> visible <- Tiles2D.line-of-sight(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("source: point2d, target: point2d") && label.ends_with("bool"),
        "{help:?}"
    );
}

#[test]
fn tile_navigation_completes_with_typed_route_diagonals_and_costs() {
    let items = complete_at(
        "component App inherits Window { out property <[int]> route <- Tiles2D.find-pa|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "find-path"),
        "{items:?}"
    );
    let source = "component App inherits Window { out property <[int]> route <- Tiles2D.find-path(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("diagonal?: bool")
            && label.contains("costs?: [int]")
            && label.ends_with("[int]"),
        "{help:?}"
    );
    let items = complete_at(
        "component App inherits Window { out property <[int]> route <- Tiles2D.find-link|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "find-linked-path"),
        "{items:?}"
    );
    let source =
        "component App inherits Window { out property <[int]> route <- Tiles2D.find-linked-path(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Tiles2D.find-linked-path(tiles: [int], columns: int, start: int, goal: int, blocking: [int], links: [int], costs?: [int], enter-goal?: bool) -> [int]"
    );
    let source =
        "component App inherits Window { out property <int> route <- Tiles2D.check-stage-route(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Tiles2D.check-stage-route(tiles: [int], columns: int, start: int, goal: int, links: [int], doors: [int], switches: [int]) -> int"
    );
    let items = complete_at(
        "component App inherits Window { out property <[int]> route <- Tiles2D.find-stage-r|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "find-stage-route"),
        "{items:?}"
    );
    let valid = r#"export component App inherits Window {
        in-out property <[int]> tiles: [0, 1, 0, 0];
        out property <int> cell <- Tiles2D.cell-index(root.tiles, 2, 16px, 16px, Point2D.new(8px, 8px));
        out property <[int]> route <- Tiles2D.find-path(root.tiles, 2, root.cell, 3, [1], true, [1, 1, 2, 1]);
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        valid.replace("[1], true, [1, 1, 2, 1]", "[1], 1"),
        valid.replace("[1], true, [1, 1, 2, 1]", "true"),
        valid.replace("[1, 1, 2, 1]", "[\"sand\"]"),
        valid.replace("16px, 16px, Point2D.new", "16, 16px, Point2D.new"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn tile_visibility_completes_imported_lights_fog_and_sensors() {
    let source =
        "component App inherits Window { out property <string> path <- Tiles2D.visibility-path(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("source: point2d")
            && label.contains("radius: length")
            && label.ends_with("string"),
        "{help:?}"
    );

    let root = workspace_fixture("tile-lighting");
    std::fs::write(
        root.join("tile_lighting.xr"),
        include_str!("../../../xrack/ui/tile_lighting.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("tile_exploration.xr"),
        include_str!("../../../xrack/ui/tile_exploration.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("tile_sight.xr"),
        include_str!("../../../xrack/ui/tile_sight.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("canvas.xr"),
        include_str!("../../../xrack/ui/canvas.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileLight2D as Lamp } from "tile_lighting.xr"; component App inherits Window { Lamp { radi| } }"#,
            "radius",
        ),
        (
            r#"import { TileLight2D as Lamp } from "tile_lighting.xr"; component App inherits Window { lamp := Lamp {} out property <string> path <- lamp.visibility-pa|; }"#,
            "visibility-path",
        ),
        (
            r#"import { CanvasCommand } from "canvas.xr"; import { TileLight2D as Lamp } from "tile_lighting.xr"; component App inherits Window { lamp := Lamp {} property <CanvasCommand> cmd <- lamp.local-ma|; }"#,
            "local-mask",
        ),
        (
            r#"import { TileFog2D as Fog } from "tile_exploration.xr"; component App inherits Window { Fog { remembered-col| } }"#,
            "remembered-color",
        ),
        (
            r#"import { TileExploration2D as Map } from "tile_exploration.xr"; component App inherits Window { explorer := Map {} out property <int> count <- explorer.explored-c|; }"#,
            "explored-count",
        ),
        (
            r#"import { TileSightSensor2D as Sensor } from "tile_sight.xr"; component App inherits Window { Sensor { field-of-v| } }"#,
            "field-of-view",
        ),
        (
            r#"import { TileSightSensor2D as Sensor } from "tile_sight.xr"; component App inherits Window { guard := Sensor {} out property <point2d> point <- guard.last-se|; }"#,
            "last-seen",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_map_completes_grid_bindings_and_collision_queries() {
    for (source, label) in [
        (
            "component App inherits Window { board := TileMap|",
            "TileMap2D",
        ),
        (
            "component App inherits Window { TileMap2D { map-col|",
            "map-columns",
        ),
        (
            "component App inherits Window { TileMap2D { tile-w|",
            "tile-width",
        ),
        (
            "component App inherits Window { TileMap2D { tile-tr|",
            "tile-transforms",
        ),
        (
            "component App inherits Window { property <point2d> center <- Tiles2D.mo|",
            "move-box",
        ),
        (
            "component App inherits Window { property <int> floor <- Tiles2D.contact-c|",
            "contact-cell",
        ),
        (
            "component App inherits Window { property <bool> clear <- Tiles2D.box-cl|",
            "box-clear",
        ),
    ] {
        let items = complete_at(source);
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"export component App inherits Window {
        in-out property <[int]> cells: [0, -1, 1, 0];
        out property <int> first <- Tiles2D.cell(root.cells, 2, 0, 0);
        out property <point2d> stopped <- Tiles2D.move-box(root.cells, 2, 16px, 16px,
            Point2D.new(8px, 8px), Vector2D.new(2px, 2px), Vector2D.new(64px, 0px), [1]);
        out property <int> contact <- Tiles2D.contact-cell(root.cells, 2, 16px, 16px,
            Point2D.new(8px, 14px), Vector2D.new(2px, 2px), Vector2D.new(0px, 1px), [1]);
        TileMap2D { map-columns: 2; tile-width: 16px; tiles <- root.cells; tile-transforms: [0, 6]; }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        source.replace("map-columns: 2", "map-columns: true"),
        source.replace(
            "Tiles2D.cell(root.cells, 2, 0, 0)",
            "Tiles2D.cell(root.cells, 2, 0)",
        ),
        source.replace("Vector2D.new(64px, 0px)", "Point2D.new(64px, 0px)"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn platform_tile_queries_advertise_the_optional_surface_arguments() {
    for name in ["move-box", "contact-cell"] {
        let source =
            format!("component App inherits Window {{ property <int> cell <- Tiles2D.{name}(");
        let help = completion::signature_help(&source, (0, source.len()), None);
        let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
        assert!(
            label.contains("one-way?: [int]")
                && label.contains("ignored-platform-row?: int")
                && label.contains("rise-right?: [int]")
                && label.contains("rise-left?: [int]"),
            "{help:?}"
        );
    }
    let source = r#"export component App inherits Window {
        property <[int]> tiles: [2];
        out property <int> support <- Tiles2D.contact-cell(root.tiles, 1, 16px, 16px,
            Point2D.new(8px, -4px), Vector2D.new(3px, 4px), Vector2D.new(0px, 1px), [], [2], -1);
        out property <bool> clear <- Tiles2D.box-clear(root.tiles, 1, 16px, 16px,
            Point2D.new(5px, 2px), Vector2D.new(3px, 4px), [], [2], []);
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        !analysis::analyze(URI, &source.replace("[2], -1", "[2], true"), None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn platform_stage_player_completes_typed_imported_map_fields() {
    let root = workspace_fixture("platform-stage-player");
    std::fs::write(
        root.join("platform_stage_objects.xr"),
        include_str!("../../../xrack/ui/platform_stage_objects.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("platform_stage_player.xr"),
        include_str!("../../../xrack/ui/platform_stage_player.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TilePlatformPla| } from "platform_stage_player.xr"; component App inherits Window {}"#,
            "TilePlatformPlayer",
        ),
        (
            r#"import { TilePlatformPlayer as Stage } from "platform_stage_player.xr"; component App inherits Stage { tile-he| }"#,
            "tile-height",
        ),
        (
            r#"import { TilePlatformPlayer as Stage } from "platform_stage_player.xr"; component App inherits Stage { artw| }"#,
            "artwork",
        ),
        (
            r#"import { TilePlatformPlayer as Stage } from "platform_stage_player.xr"; component App inherits Stage { show-coll| }"#,
            "show-collision",
        ),
        (
            r#"import { TilePlatformPlayer as Stage } from "platform_stage_player.xr"; component App inherits Stage { run-sta| }"#,
            "run-state",
        ),
        (
            r#"import { PlatformStageRu| } from "platform_stage_player.xr"; component App inherits Window {}"#,
            "PlatformStageRun",
        ),
        (
            r#"import { PlatformStageObjectKind as Kind } from "platform_stage_objects.xr"; component App inherits Window { property <Kind> kind: Kind::Haz|; }"#,
            "Hazard",
        ),
        (
            r#"import { TilePlatformPlayer as Stage } from "platform_stage_player.xr"; component App inherits Stage { checkpoint-act| }"#,
            "checkpoint-activated",
        ),
        (
            r#"import { TilePlatformPlayer as Stage } from "platform_stage_player.xr"; component App inherits Stage { obje| }"#,
            "objects",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TilePlatformPlayer } from "platform_stage_player.xr"; component App inherits TilePlatformPlayer { Button { clicked => { root.reset("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "reset() -> bool");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn stage_objects_complete_pickup_events_and_sample_signature() {
    let root = workspace_fixture("stage-objects");
    for (name, source) in [
        (
            "stage_objects.xr",
            include_str!("../../../xrack/ui/stage_objects.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameStageOb| } from "stage_objects.xr"; component App inherits Window {}"#,
            "GameStageObjects",
        ),
        (
            r#"import { StageObjectEventKind } from "stage_objects.xr"; component App inherits Window { property <StageObjectEventKind> kind: StageObjectEventKind::Pick|; }"#,
            "PickedUp",
        ),
        (
            r#"import { StageObjectEvent } from "stage_objects.xr"; component App inherits Window { property <StageObjectEvent> event; property <string> item <- root.event.marker.ta|; }"#,
            "tag",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameStageObjects as Objects } from "stage_objects.xr"; component App inherits Window { objects := Objects {} Button { clicked => { objects.sample("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "sample(actors: [StageActorCell]) -> StageObjectStep"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_stage_navigator_completes_ground_motion_and_route_state() {
    let root = workspace_fixture("tile-stage-navigator");
    for (name, source) in [
        (
            "stage_player.xr",
            include_str!("../../../xrack/ui/stage_player.xr"),
        ),
        (
            "stage_objects.xr",
            include_str!("../../../xrack/ui/stage_objects.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../../xrack/ui/tile_world3d.xr"),
        ),
        (
            "stage_navigation.xr",
            include_str!("../../../xrack/ui/stage_navigation.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../../xrack/ui/navigation_mesh.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../../xrack/ui/tile_level.xr"),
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
            r#"import { TileStageNav| } from "stage_navigation.xr"; component App inherits Window {}"#,
            "TileStageNavigator3D",
        ),
        (
            r#"import { TileStageNavigator3D as Guide } from "stage_navigation.xr"; component App inherits Window { pilot := Guide {} Button { clicked => { pilot.ground-st| } } }"#,
            "ground-steer",
        ),
        (
            r#"import { TileStageTravelState3D as Travel } from "stage_navigation.xr"; component App inherits Window { property <Travel> state: Travel::Unre|; }"#,
            "Unreachable",
        ),
        (
            r#"import { TileStagePla| } from "stage_player.xr"; component App inherits Window {}"#,
            "TileStagePlayer",
        ),
        (
            r#"import { TileStagePlayer as Player } from "stage_player.xr"; component App inherits Player { atlas-mar| }"#,
            "atlas-margin",
        ),
        (
            r#"import { TileStagePlayer as Player } from "stage_player.xr"; component App inherits Player { travel-c| }"#,
            "travel-costs",
        ),
        (
            r#"import { TileStagePlayer as Player } from "stage_player.xr"; component App inherits Player { Button { clicked => { root.rel| } } }"#,
            "reload-stage",
        ),
        (
            r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { portal-us| }"#,
            "portal-used",
        ),
        (
            r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { checkpoint-act| }"#,
            "checkpoint-activated",
        ),
        (
            r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { Button { clicked => { root.respa| } } }"#,
            "respawn",
        ),
        (
            r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { save-stage-i| }"#,
            "save-stage-id",
        ),
        (
            r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { require-authored-rou| }"#,
            "require-authored-route",
        ),
        (
            r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { Button { clicked => { root.guide-to-e| } } }"#,
            "guide-to-exit",
        ),
        (
            r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { door-open| }"#,
            "door-opened",
        ),
        (
            r#"import { TileStageNavigator3D as Guide } from "stage_navigation.xr"; component App inherits Window { Guide { cost-rev| } }"#,
            "cost-revision",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { TileStageNavigator3D } from "stage_navigation.xr"; component App inherits Window { pilot := TileStageNavigator3D {} Button { clicked => { pilot.ground-steer("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "ground-steer(feet: point3d, seconds: float) -> vector3d"
    );
    let source = r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { Button { clicked => { root.reload-stage("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "reload-stage(contents: string) -> bool"
    );
    let source = r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { Button { clicked => { root.respawn("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "respawn() -> bool");
    let source = r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { Button { clicked => { root.import-save("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "import-save(tokens: [string]) -> bool"
    );
    let source = r#"import { TileStagePlayer } from "stage_player.xr"; component App inherits TileStagePlayer { Button { clicked => { root.open-door("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "open-door(id: string) -> bool"
    );
    let atlas = root.join("atlas.png");
    std::fs::write(&atlas, []).unwrap();
    let source = r#"import { TileStagePlayer } from "stage_player.xr"; component ImportedStage inherits TileStagePlayer { art-atlas: @image-url("at|"); }"#;
    let items = complete_in(source, Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "atlas.png"));
    let links = completion::document_links(&source.replace("at|", "atlas.png"), &workspace);
    let atlas_uri = workspace.uri(&atlas).unwrap();
    assert!(
        links
            .as_array()
            .unwrap()
            .iter()
            .any(|link| link["target"] == atlas_uri)
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn stage_campaign_completes_aliased_components_and_stage_records() {
    let root = workspace_fixture("tile-stage-campaign");
    for (name, source) in [
        (
            "stage_campaign.xr",
            include_str!("../../../xrack/ui/stage_campaign.xr"),
        ),
        (
            "stage_player.xr",
            include_str!("../../../xrack/ui/stage_player.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileStageCa| } from "stage_campaign.xr"; component App inherits Window {}"#,
            "TileStageCampaign",
        ),
        (
            r#"import { TileStageCampaign as Campaign } from "stage_campaign.xr"; component App inherits Campaign { campaign-i| }"#,
            "campaign-id",
        ),
        (
            r#"import { TileStageCampaign as Campaign } from "stage_campaign.xr"; component App inherits Campaign { requ| }"#,
            "requirements",
        ),
        (
            r#"import { TileCampaignStage as Level } from "stage_campaign.xr"; component App inherits Window { property <Level> level; property <string> text <- root.level.con|; }"#,
            "contents",
        ),
        (
            r#"import { TileStageCampaign as Campaign } from "stage_campaign.xr"; component App inherits Campaign { Button { clicked => { root.advance-le| } } }"#,
            "advance-level",
        ),
        (
            r#"import { TileStageCampaign as Campaign } from "stage_campaign.xr"; component App inherits Campaign { Button { clicked => { root.guide-to-e| } } }"#,
            "guide-to-exit",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileStageCampaign as Campaign } from "stage_campaign.xr"; component App inherits Campaign { Button { clicked => { root.play-stage("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "play-stage(id: string) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_stage_completes_marker_types_placement_fields_and_edit_signatures() {
    let root = workspace_fixture("tile-stage");
    for (name, source) in [
        (
            "tile_level.xr",
            include_str!("../../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileStageCo| } from "tile_stage.xr"; component App inherits Window {}"#,
            "TileStageCodec",
        ),
        (
            r#"import { TileStageLayerV| } from "tile_stage.xr"; component App inherits Window {}"#,
            "TileStageLayerView2D",
        ),
        (
            r#"import { TileStageLayerPlane } from "tile_stage.xr"; component App inherits Window { property <TileStageLayerPlane> layer: TileStageLayerPlane::Ab|; }"#,
            "Above",
        ),
        (
            r#"import { TileStageCom| } from "tile_stage.xr"; component App inherits Window {}"#,
            "TileStageCommand",
        ),
        (
            r#"import { TileStageCommand } from "tile_stage.xr"; component App inherits Window { property <TileStageCommand> command: TileStageCommand::PutM|; }"#,
            "PutMarker",
        ),
        (
            r#"import { TileStageCommand } from "tile_stage.xr"; component App inherits Window { property <TileStageCommand> command: TileStageCommand::PaintT|; }"#,
            "PaintTransformedLayer",
        ),
        (
            r#"import { TileStage3D as Workshop } from "tile_stage.xr"; component App inherits Window { yard := Workshop { history-lim| } }"#,
            "history-limit",
        ),
        (
            r#"import { TileMarkerKind } from "tile_stage.xr"; component App inherits Window { property <TileMarkerKind> role: TileMarkerKind::Wayp|; }"#,
            "Waypoint",
        ),
        (
            r#"import { TileStagePlacement } from "tile_stage.xr"; component App inherits Window { property <TileStagePlacement> plan; property <int> cell <- root.plan.marker.ce|; }"#,
            "cell",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileStage3D as Workshop } from "tile_stage.xr"; component App inherits Window { yard := Workshop {} Button { clicked => { yard.move-marker("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "move-marker(id: string, cell: int) -> TileStageEdit"
    );
    let source = r#"import { TileStage3D as Workshop } from "tile_stage.xr"; component App inherits Window { yard := Workshop {} Button { clicked => { yard.edit("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "edit(commands: [TileStageCommand]) -> TileStageEdit"
    );
    let source = r#"import { TileStageCodec } from "tile_stage.xr"; component App inherits Window { codec := TileStageCodec {} Button { clicked => { codec.encode-with-layers("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "encode-with-layers(stage: TileStage, layers: [TileStageLayer]) -> string"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_world_completes_physically_editable_tile_maps() {
    let root = workspace_fixture("tile-world");
    for (name, source) in [
        (
            "tile_level.xr",
            include_str!("../../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileWorld3| } from "tile_world3d.xr"; component App inherits Window {}"#,
            "TileWorld3D",
        ),
        (
            r#"import { TileWorldResult } from "tile_world3d.xr"; component App inherits Window { property <TileWorldResult> result: TileWorldResult::RouteBlo|; }"#,
            "RouteBlocked",
        ),
        (
            r#"import { TileWorld3D as Yard } from "tile_world3d.xr"; component App inherits Window { yard := Yard {} property <[int]> route <- yard.rou|; }"#,
            "route",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileWorld3D as Yard } from "tile_world3d.xr"; component App inherits Window { yard := Yard {} Button { clicked => { yard.set-wall("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "set-wall(index: int, blocked: bool) -> TileWorldResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_level_module_completes_map_types_codec_options_and_decode_signature() {
    let root = workspace_fixture("tile-level-completion");
    std::fs::write(
        root.join("tile_level.xr"),
        include_str!("../../../xrack/ui/tile_level.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileLevelCo| } from "tile_level.xr"; component App inherits Window {}"#,
            "TileLevelCodec",
        ),
        (
            r#"import { TileLevelCodec as Map } from "tile_level.xr"; component App inherits Window { codec := Map { require-r| } }"#,
            "require-route",
        ),
        (
            r#"import { TileLevelIssue } from "tile_level.xr"; component App inherits Window { property <TileLevelIssue> issue: TileLevelIssue::Unr|; }"#,
            "Unreachable",
        ),
        (
            r#"import { TileLevelCodec } from "tile_level.xr"; component App inherits Window { codec := TileLevelCodec {} Button { clicked => { let map = codec.decode("S G"); debug(map.le|); } } }"#,
            "level",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileLevelCodec as Map } from "tile_level.xr"; component App inherits Window { codec := Map {} Button { clicked => { codec.decode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode(text: string) -> TileLevelDocument"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn build_grid_completes_footprints_route_results_and_placement_signature() {
    let root = workspace_fixture("tile-build-grid-completion");
    std::fs::write(
        root.join("build_grid.xr"),
        include_str!("../../../xrack/ui/build_grid.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileBui| } from "build_grid.xr"; component App inherits Window {}"#,
            "TileBuildGrid",
        ),
        (
            r#"import { GridBuilding } from "build_grid.xr"; component App inherits Window { property <GridBuilding> tower: GridBuilding { wid| }; }"#,
            "width",
        ),
        (
            r#"import { GridBuildResult } from "build_grid.xr"; component App inherits Window { property <GridBuildResult> result: GridBuildResult::Unrea|; }"#,
            "Unreachable",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileBuildGrid as Board } from "build_grid.xr"; component App inherits Window { grid := Board {} Button { clicked => { grid.place("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "place(building: GridBuilding, live-routes: [GridRoute]) -> GridBuildResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}
