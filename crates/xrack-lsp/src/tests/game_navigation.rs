use super::*;

#[test]
fn navigation3d_completes_and_checks_structural_records() {
    let completion = complete_at(
        "component App inherits Window { out property <[int]> route <- Navigation3D.find-pa|",
    );
    assert!(
        completion.iter().any(|item| item["label"] == "find-path"),
        "{completion:?}"
    );
    let source =
        "component App inherits Window { out property <[int]> route <- Navigation3D.find-path(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("points: [record]") && label.ends_with("[int]"),
        "{help:?}"
    );
    let projection = complete_at(
        "component App inherits Window { out property <int> node <- Navigation3D.nearest-re|",
    );
    assert!(
        projection
            .iter()
            .any(|item| item["label"] == "nearest-reachable"),
        "{projection:?}"
    );
    let source = "component App inherits Window { out property <int> node <- Navigation3D.nearest-reachable(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("target: point3d") && label.contains("max-distance: float"),
        "{help:?}"
    );
    let valid = r#"
        struct Vertex { position: point3d }
        struct Edge { from-node: int, to-node: int }
        export component App inherits Window {
            property <[Vertex]> points;
            property <[Edge]> links;
            out property <[int]> route <- Navigation3D.find-path(root.points, root.links, 0, 1);
            out property <int> nearest <- Navigation3D.nearest-reachable(root.points, root.links, 0, Point3D.new(0, 1, 2), 3);
        }
    "#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        valid.replace("position: point3d", "position: point2d"),
        valid.replace("to-node: int", "to-node: string"),
        valid.replace("to-node: int", "to-node: int, two-way: string"),
        valid.replace("Point3D.new(0, 1, 2), 3", "Point2D.new(0px, 1px), 3"),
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
fn navigation_passage_completes_imports_and_inherited_permit_hooks() {
    let root = workspace_fixture("navigation-passage");
    for (name, source) in [
        (
            "navigation_passage.xr",
            include_str!("../../../xrack/ui/navigation_passage.xr"),
        ),
        (
            "navigation_character.xr",
            include_str!("../../../xrack/ui/navigation_character.xr"),
        ),
        (
            "navigation_navigator.xr",
            include_str!("../../../xrack/ui/navigation_navigator.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationPass| } from "navigation_passage.xr"; component App inherits Window {}"#,
            "NavigationPassage3D",
        ),
        (
            r#"import { NavigationPassage3D as Gate } from "navigation_passage.xr"; component App inherits Window { gate := Gate {} property <int> waiting <- gate.waiting-co|; }"#,
            "waiting-count",
        ),
        (
            r#"import { NavigationNavigator3D as Courier } from "navigation_navigator.xr"; component App inherits Window { Courier { permit-tra| } }"#,
            "permit-transfer",
        ),
        (
            r#"import { NavigationNavigator3D as Courier } from "navigation_navigator.xr"; component App inherits Window { Courier { release-tra| } }"#,
            "release-transfer",
        ),
        (
            r#"import { NavigationNavigator3D as Courier } from "navigation_navigator.xr"; component App inherits Window { pilot := Courier {} property <bool> held <- pilot.waiting-for-tra|; }"#,
            "waiting-for-transfer",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationPassage3D as Gate } from "navigation_passage.xr"; component App inherits Window { gate := Gate {} Button { clicked => { gate.request("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "request(actor: string, ticket: int) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_navigator_completes_tracking_and_request_state() {
    let root = workspace_fixture("navigation-navigator");
    for (name, source) in [
        (
            "navigation_navigator.xr",
            include_str!("../../../xrack/ui/navigation_navigator.xr"),
        ),
        (
            "navigation_character.xr",
            include_str!("../../../xrack/ui/navigation_character.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationNavi| } from "navigation_navigator.xr"; component App inherits Window {}"#,
            "NavigationNavigator3D",
        ),
        (
            r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { Agent { request-rou| } }"#,
            "request-route",
        ),
        (
            r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { Agent { request-pla| } }"#,
            "request-plan",
        ),
        (
            r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { Agent { portal-time| } }"#,
            "portal-timeout",
        ),
        (
            r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { pilot := Agent {} property <vector3d> velocity <- pilot.preferred-ground-mo|; }"#,
            "preferred-ground-motion",
        ),
        (
            r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { pilot := Agent {} callback tick() => { pilot.drive-prepare-cr| } }"#,
            "drive-prepare-crowd",
        ),
        (
            r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { pilot := Agent {} property <bool> ready <- pilot.ground-motion-re|; }"#,
            "ground-motion-ready",
        ),
        (
            r#"import { NavigationRequestState3D as Status } from "navigation_navigator.xr"; component App inherits Window { property <Status> state: Status::Unreach|; }"#,
            "Unreachable",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { pilot := Agent {} Button { clicked => { pilot.track-target("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "track-target() -> bool");
    let source = r#"import { NavigationNavigator3D as Agent } from "navigation_navigator.xr"; component App inherits Window { pilot := Agent {} callback tick() => { pilot.apply-ground-motion("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply-ground-motion(velocity: vector3d) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_character_completes_link_actions_and_route_methods() {
    let root = workspace_fixture("navigation-character");
    for (name, source) in [
        (
            "navigation_character.xr",
            include_str!("../../../xrack/ui/navigation_character.xr"),
        ),
        (
            "navigation_jump.xr",
            include_str!("../../../xrack/ui/navigation_jump.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../../xrack/ui/navigation_mesh.xr"),
        ),
        (
            "ladder_motion.xr",
            include_str!("../../../xrack/ui/ladder_motion.xr"),
        ),
        (
            "physics_portal.xr",
            include_str!("../../../xrack/ui/physics_portal.xr"),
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
            r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { Pilot { climb-sp| } }"#,
            "climb-speed",
        ),
        (
            r#"import { NavigationCharacterAction3D as Action } from "navigation_character.xr"; component App inherits Window { property <Action> action: Action::Lad|; }"#,
            "Ladder",
        ),
        (
            r#"import { NavigationCharacterAction3D as Action } from "navigation_character.xr"; component App inherits Window { property <Action> action: Action::Por|; }"#,
            "Portal",
        ),
        (
            r#"import { NavigationCharacterPortal3D as Gate } from "navigation_character.xr"; component App inherits Window { property <Gate> gate: Gate { aperture-m| }; }"#,
            "aperture-margin",
        ),
        (
            r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { Pilot { portal-ti| } }"#,
            "portal-timeout",
        ),
        (
            r#"import { NavigationCharacterLink3D as Link } from "navigation_character.xr"; component App inherits Window { property <Link> link: Link { reverse-su| }; }"#,
            "reverse-support",
        ),
        (
            r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { pilot := Pilot {} property <int> ticket <- pilot.failed-tra|.ticket; }"#,
            "failed-transfer",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { rider := Pilot {} Button { clicked => { rider.follow-route("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "follow-route(route: NavigationRoute3D) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_jump_completes_constraints_and_the_ticketed_begin_signature() {
    let root = workspace_fixture("navigation-jump");
    for (name, source) in [
        (
            "navigation_jump.xr",
            include_str!("../../../xrack/ui/navigation_jump.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../../xrack/ui/navigation_mesh.xr"),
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
            r#"import { NavigationJump3D as Jumper } from "navigation_jump.xr"; component App inherits Window { Jumper { apex-cl| } }"#,
            "apex-clearance",
        ),
        (
            r#"import { NavigationJumpIssue3D as Issue } from "navigation_jump.xr"; component App inherits Window { property <Issue> issue: Issue::WrongL|; }"#,
            "WrongLanding",
        ),
        (
            "component App inherits Window { property <float> dt <- Physics3D.times|; }",
            "timestep",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationJump3D as Jumper } from "navigation_jump.xr"; component App inherits Window { jump := Jumper {} Button { clicked => { jump.begin("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin(request: NavigationTraversal3D, landing-body: int) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn platform_navigation_completes_the_planner_actions_and_route_signature() {
    let root = workspace_fixture("platform-navigation");
    for (name, contents) in [
        (
            "platform_navigation.xr",
            include_str!("../../../xrack/ui/platform_navigation.xr"),
        ),
        (
            "physics_portal.xr",
            include_str!("../../../xrack/ui/physics_portal.xr"),
        ),
        ("game2d.xr", include_str!("../../../xrack/ui/game2d.xr")),
        ("game3d.xr", include_str!("../../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../../xrack/ui/crowd_motion.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(name), contents).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PlatformNav| } from "platform_navigation.xr"; component App inherits Window {}"#,
            "PlatformNavigator2D",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { max-leg-| } }"#,
            "max-leg-ticks",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { lift-l| } }"#,
            "lift-links",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { portal-l| } }"#,
            "portal-links",
        ),
        (
            r#"import { PlatformRouteExclusions2D as Exclusions } from "platform_navigation.xr"; component App inherits Window { property <Exclusions> skip: Exclusions { por| }; }"#,
            "portals",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.begin-plan-av| } } }"#,
            "begin-plan-avoiding",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Por|; }"#,
            "Portal",
        ),
        (
            r#"import { PlatformPortalLink2D as Gate } from "platform_navigation.xr"; component App inherits Window { property <Gate> link: Gate { exit-of| }; }"#,
            "exit-offset",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Cl|; }"#,
            "Climb",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Li|; }"#,
            "Lift",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Dou|; }"#,
            "DoubleJump",
        ),
        (
            r#"import { PlatformDoubleJump2D as Arc } from "platform_navigation.xr"; component App inherits Window { property <Arc> arc: Arc { second-ti| }; }"#,
            "second-tick",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { Planner { double-j| } }"#,
            "double-jump-enabled",
        ),
        (
            r#"import { PlatformLiftLink2D as Connection } from "platform_navigation.xr"; component App inherits Window { property <Connection> link: Connection { travel-| }; }"#,
            "travel-ticks",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { world-rev| } }"#,
            "world-revision",
        ),
        (
            r#"import { PlatformPlanState2D as State } from "platform_navigation.xr"; component App inherits Window { property <State> state: State::Inval|; }"#,
            "Invalidated",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(from: point2d, destination: point2d) -> PlatformRoute2D"
    );
    let source = r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.begin-plan-avoiding("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin-plan-avoiding(from: point2d, destination: point2d, avoiding: PlatformRouteExclusions2D) -> int"
    );
    let source = r#"import { PlatformPortalMotion2D as Gate } from "platform_navigation.xr"; component App inherits Window { gate := Gate {} Button { clicked => { gate.begin("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin(trip: PlatformPortalTrip2D) -> bool"
    );
    let source = r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.advance-plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance-plan(ticket: int, budget: int) -> bool"
    );
    let source = r#"import { PlatformRouteMotion2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <point2d> start; property <point2d> goal; property <int> tick; out property <bool> jump <- Motion.input-at(root.start, root.goal, "#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["activeParameter"], 2);
    assert_eq!(help["signatures"][0]["parameters"][5]["label"], "tick: int");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_traversal_completes_link_configuration_and_route_following() {
    let root = workspace_fixture("navigation-traversal");
    for (name, source) in [
        (
            "navigation_mesh.xr",
            include_str!("../../../xrack/ui/navigation_mesh.xr"),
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
            r#"import { NavigationMeshLi| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationMeshLink3D",
        ),
        (
            r#"import { NavigationMeshLink3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationMeshLink3D> link: NavigationMeshLink3D { two-| }; }"#,
            "two-way",
        ),
        (
            r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { map := Mesh { traversal-co| } }"#,
            "traversal-costs",
        ),
        (
            r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { map := Mesh {} callback route() => { map.plan-av| } }"#,
            "plan-avoiding",
        ),
        (
            r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { map := Mesh {} callback route() => { map.plan-par| } }"#,
            "plan-partial",
        ),
        (
            r#"import { NavigationPlan3D as Plan } from "navigation_mesh.xr"; component App inherits Window { property <Plan> plan; property <bool> ready <- root.plan.compl|; }"#,
            "complete",
        ),
        (
            r#"import { NavigationMeshLinkCost3D as LinkCost } from "navigation_mesh.xr"; component App inherits Window { property <LinkCost> entry: LinkCost { co| }; }"#,
            "cost",
        ),
        (
            r#"import { NavigationRoute3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationRoute3D> route; property <bool> result <- Model.count(root.route.trans|) > 0; }"#,
            "transfers",
        ),
        (
            r#"import { NavigationPathFollower3D as Follower } from "navigation_mesh.xr"; component App inherits Window { pilot := Follower {} property <bool> reverse <- pilot.traversal.transfer.rev|; }"#,
            "reversed",
        ),
        (
            r#"import { NavigationGroundFol| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationGroundFollower3D",
        ),
        (
            r#"import { NavigationGroundFollower3D as Walker } from "navigation_mesh.xr"; component App inherits Window { walker := Walker {} Button { clicked => { walker.ground-st| } } }"#,
            "ground-steer",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationPathFollower3D as Follower } from "navigation_mesh.xr"; component App inherits Window { pilot := Follower {} Button { clicked => { pilot.complete-transfer("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "complete-transfer(ticket: int) -> bool"
    );
    let source = r#"import { NavigationGroundFollower3D as Walker } from "navigation_mesh.xr"; component App inherits Window { walker := Walker {} Button { clicked => { walker.complete-transfer("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "complete-transfer(ticket: int, actual: point3d) -> bool"
    );
    let source = r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { map := Mesh {} callback route() => { map.plan-avoiding("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan-avoiding(from: point3d, to: point3d, tolerance: float, avoiding: [string]) -> NavigationRoute3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_terrain_completes_height_samples_geometry_and_plan_cells() {
    let root = workspace_fixture("navigation-terrain");
    for (name, source) in [
        (
            "navigation_terrain.xr",
            include_str!("../../../xrack/ui/navigation_terrain.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../../xrack/ui/navigation_mesh.xr"),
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
            r#"import { NavigationTerrain3D as Terrain } from "navigation_terrain.xr"; component App inherits Window { grid := Terrain {} callback route() => { grid.plan-cells-av| } }"#,
            "plan-cells-avoiding",
        ),
        (
            r#"import { NavigationTer| } from "navigation_terrain.xr"; component App inherits Window {}"#,
            "NavigationTerrain3D",
        ),
        (
            r#"import { NavigationTerrainHeight3D as Sample } from "navigation_terrain.xr"; component App inherits Window { property <Sample> height: Sample { off| }; }"#,
            "offset",
        ),
        (
            r#"import { NavigationTerrain3D } from "navigation_terrain.xr"; component App inherits Window { terrain := NavigationTerrain3D {} property <[int]> faces <- terrain.geometry.ind|; }"#,
            "indices",
        ),
        (
            r#"import { NavigationTerrainIssue as Issue } from "navigation_terrain.xr"; component App inherits Window { property <Issue> state: Issue::InvalidHei|; }"#,
            "InvalidHeights",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationTerrain3D } from "navigation_terrain.xr"; component App inherits Window { terrain := NavigationTerrain3D {} Button { clicked => { terrain.plan-cells("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan-cells(from: int, to: int) -> NavigationRoute3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_mesh_completes_dynamic_obstacle_controls() {
    let root = workspace_fixture("navigation-obstacle-module");
    std::fs::write(
        root.join("navigation_mesh.xr"),
        include_str!("../../../xrack/ui/navigation_mesh.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationMeshObs| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationMeshObstacle3D",
        ),
        (
            r#"import { NavigationMeshObstacle3D as Door } from "navigation_mesh.xr"; component App inherits Window { property <Door> door; property <vector3d> dimensions <- root.door.si|; }"#,
            "size",
        ),
        (
            r#"import { NavigationMesh3D as Grid } from "navigation_mesh.xr"; component App inherits Window { Grid { obstacle-ag| } }"#,
            "obstacle-agent-height",
        ),
        (
            r#"import { NavigationMesh3D as Grid } from "navigation_mesh.xr"; component App inherits Window { nav := Grid {} property <int> mark <- nav.blocked-face-c|; }"#,
            "blocked-face-count",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationMesh3D as Grid } from "navigation_mesh.xr"; component App inherits Window { nav := Grid {} Button { clicked => { nav.refresh-obstacles("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "refresh-obstacles() -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_mesh_completes_triangle_fields_route_fields_and_locate_signature() {
    let root = workspace_fixture("navigation-mesh");
    for (name, source) in [
        (
            "navigation_mesh.xr",
            include_str!("../../../xrack/ui/navigation_mesh.xr"),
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
            r#"import { NavigationMe| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationMesh3D",
        ),
        (
            r#"import { NavigationTriangle3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationTriangle3D> face: NavigationTriangle3D { ena| }; }"#,
            "enabled",
        ),
        (
            r#"import { NavigationRoute3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationRoute3D> route; property <bool> success <- root.route.fou|; }"#,
            "found",
        ),
        (
            r#"import { NavigationMeshIssue as Issue } from "navigation_mesh.xr"; component App inherits Window { property <Issue> error: Issue::NonMan|; }"#,
            "NonManifold",
        ),
        (
            r#"import { NavigationGroundL| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationGroundLocation3D",
        ),
        (
            r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { mesh := Mesh {} callback plan() => { mesh.allows-ground-st| } }"#,
            "allows-ground-step",
        ),
        (
            r#"import { NavigationGroundLocation3D as Location } from "navigation_mesh.xr"; component App inherits Window { property <Location> sample; property <int> stamp <- root.sample.rev|; }"#,
            "revision",
        ),
        (
            r#"import { CrowdSteering3D as Steering } from "game3d.xr"; component App inherits Window { Steering { allows-mo| } }"#,
            "allows-motion",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationMesh3D } from "navigation_mesh.xr"; component App inherits Window { mesh := NavigationMesh3D {} Button { clicked => { mesh.locate("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "locate(point: point3d, tolerance: float) -> NavigationLocation3D"
    );
    let source = r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { mesh := Mesh {} callback plan() => { mesh.allows-ground-step("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "allows-ground-step(origin: NavigationGroundLocation3D, displacement: vector3d) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}
