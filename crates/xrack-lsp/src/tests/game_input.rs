use super::*;

#[test]
fn game_actions_complete_and_validate_the_focus_scope_contract() {
    let base = r#"struct KeyBinding { action: string, key: string }
        export component App inherits Window {
            out property <int> direction <- inputs.action-axis("west", "east");
            inputs := FocusScope {
                game-actions: [KeyBinding { action: "east", key: "ArrowRight" }];
                game-key-capture: true;
            }
        }"#;
    let diagnostics = analysis::analyze(URI, base, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = complete_at("component App inherits Window { FocusScope { game-act|");
    assert!(
        items.iter().any(|item| item["label"] == "game-actions"),
        "{items:?}"
    );
    let items = complete_at(
        "component App inherits Window { input := FocusScope {} out property <int> axis <- input.action-a|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "action-axis"),
        "{items:?}"
    );
    let signature = "component App inherits Window { input := FocusScope {} out property <int> axis <- input.action-axis(";
    let help = completion::signature_help(signature, (0, signature.len()), None);
    assert!(
        help["signatures"][0]["label"].as_str().is_some_and(
            |label| label.starts_with("action-axis(negative: string, positive: string)")
        ),
        "{help:?}"
    );
    for invalid in [
        base.replace("key: string", "key: bool")
            .replace("key: \"ArrowRight\"", "key: true"),
        base.replace("action-axis(\"west\", \"east\")", "action-axis(\"west\")"),
        base.replace("game-key-capture: true", "game-key-capture: 1"),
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
fn gamepad_events_complete_on_windows_with_typed_parameters() {
    let items = complete_at("component App inherits Window { gamepad-ch|");
    let event = items
        .iter()
        .find(|item| item["label"] == "gamepad-changed")
        .unwrap();
    assert_eq!(
        event["detail"],
        "gamepad-changed(device: int, connected: bool, left-stick: vector3d, right-stick: vector3d, buttons: int, left-trigger: float, right-trigger: float)"
    );
    assert!(
        event["textEdit"]["newText"]
            .as_str()
            .is_some_and(|text| text.contains("left-stick") && text.contains("right-trigger"))
    );
    assert!(
        complete_at("component Panel inherits Rectangle { gamepad-ch|")
            .iter()
            .all(|item| item["label"] != "gamepad-changed")
    );
    let source = r#"export component App inherits Window {
        out property <float> x-axis: 0;
        gamepad-changed(device, connected, left, right, buttons, lt, rt) => {
            root.x-axis = connected ? left.x + rt : 0;
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        !analysis::analyze(URI, &source.replace(", lt, rt", ""), None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn camera_2d_completes_viewport_properties_and_coordinate_queries() {
    for (source, label) in [
        (
            "component App inherits Window { eye := Camera2|",
            "Camera2D",
        ),
        (
            "component App inherits Window { Camera2D { limit-mi|",
            "limit-min",
        ),
        (
            "component App inherits Window { eye := Camera2D {} out property <point2d> pos <- eye.map-to-|",
            "map-to-world",
        ),
        (
            "component App inherits Window { eye := Camera2D {} out property <point2d> pos <- eye.screen-ce|",
            "screen-center",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        out property <point2d> pos <- eye.map-to-world(eye.map-from-world(Point2D.new(1px, 2px)));
        out property <point2d> midpoint <- eye.screen-center;
        eye := Camera2D { width: 90px; height: 60px; center: Point2D.new(32px, 32px); zoom: 2; }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        source.replace(
            "map-from-world(Point2D.new(1px, 2px))",
            "map-from-world(42)",
        ),
        source.replace("zoom: 2", "zoom: true"),
        source.replace("zoom: 2", "screen-center: Point2D.new(0px, 0px)"),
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
fn area_2d_completes_filters_and_typed_overlap_handlers() {
    for (source, label, detail) in [
        (
            "component App inherits Window { pickup := Are|",
            "Area2D",
            None,
        ),
        (
            "component App inherits Window { pickup := Area2D { collision-ma|",
            "collision-mask",
            Some("int"),
        ),
        (
            "component App inherits Window { pickup := Area2D { area-sh|",
            "area-shape",
            Some("string"),
        ),
        (
            "component App inherits Window { pickup := Area2D {} out property <int> occupied <- pickup.overlap-co|; }",
            "overlap-count",
            None,
        ),
        (
            "component App inherits Window { pickup := Area2D {} out property <[int]> handles <- pickup.overlap-ha|; }",
            "overlap-handles",
            None,
        ),
        (
            "component App inherits Window { pickup := Area2D {} out property <[string]> tags <- pickup.overlap-ta|; }",
            "overlap-tags",
            None,
        ),
        (
            r#"component App inherits Window { pickup := Area2D { area-shape: "el|"; } }"#,
            "ellipse",
            None,
        ),
        (
            r#"component App inherits Window { pickup := Area2D { area-shape: "ca|"; } }"#,
            "capsule",
            None,
        ),
        (
            "component App inherits Window { pickup := Area2D { area-ent|",
            "area-entered",
            Some("area-entered(other: string, handle: int)"),
        ),
        (
            "component App inherits Window { pickup := Area2D { area-ex|",
            "area-exited",
            Some("area-exited(other: string, handle: int)"),
        ),
        (
            "component App inherits Window { pickup := Area2D { area-cro|",
            "area-crossed",
            Some("area-crossed(other: string, handle: int, fraction?: float)"),
        ),
        (
            "component App inherits Window { pickup := Area2D { area-sweep-ep|",
            "area-sweep-epoch",
            Some("int"),
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && detail.is_none_or(|value| item["detail"] == value)),
            "{source}: {items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        out property <string> tag: "";
        out property <int> actor: 0;
        out property <int> count <- pickup.overlap-count;
        out property <[int]> handles <- pickup.overlap-handles;
        out property <[string]> tags <- pickup.overlap-tags;
        out property <float> entry: 0;
        pickup := Area2D {
            width: 24px; height: 24px;
            area-shape: "ellipse";
            area-sweep-epoch: 1;
            collision-layer: 2; collision-mask: 1;
            area-entered(other, handle) => { root.tag = other; root.actor = handle; }
            area-crossed(other, handle, fraction) => { root.tag = other; root.actor = handle; root.entry = fraction; }
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        source.replace("area-entered(other, handle)", "area-entered(other)"),
        source.replace(
            "area-crossed(other, handle, fraction)",
            "area-crossed(other)",
        ),
        source.replace("root.entry = fraction", "root.tag = fraction"),
        source.replace("area-sweep-epoch: 1", "area-sweep-epoch: false"),
        source.replace(r#"area-shape: "ellipse""#, r#"area-shape: "ellipsoid""#),
        source.replace(r#"area-shape: "ellipse""#, "area-shape: 3"),
        source.replace(r#"area-shape: "ellipse""#, "overlap-count: 3"),
        source.replace("collision-mask: 1", "collision-mask: false"),
        source.replace("Area2D", "Rectangle"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
    let legacy = source
        .replace(
            "area-crossed(other, handle, fraction)",
            "area-crossed(other, handle)",
        )
        .replace(" root.entry = fraction;", "");
    assert!(analysis::analyze(URI, &legacy, None).diagnostics.is_empty());
}

#[test]
fn game2d_module_completes_exports_properties_and_controls() {
    let root = workspace_fixture("game2d-module-completion");
    std::fs::write(
        root.join("crowd_motion.xr"),
        include_str!("../../../xrack/ui/crowd_motion.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation_timeline.xr"),
        include_str!("../../../xrack/ui/animation_timeline.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("game2d.xr"),
        include_str!("../../../xrack/ui/game2d.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileCrowdSteer| } from "game2d.xr"; component App inherits Window {}"#,
            "TileCrowdSteering2D",
        ),
        (
            r#"import { TileCrowdSteering2D as Crowd } from "game2d.xr"; component App inherits Window { Crowd { blocki| } }"#,
            "blocking",
        ),
        (
            r#"import { TileCrowdSteering2D as Crowd } from "game2d.xr"; component App inherits Window { crowd := Crowd {} Button { clicked => { crowd.pla| } } }"#,
            "plan",
        ),
        (
            r#"import { TileCrowdSteering2D as Crowd } from "game2d.xr"; component App inherits Window { Crowd { allows-mo| } }"#,
            "allows-motion",
        ),
        (
            r#"import { TileNavigationAg| } from "game2d.xr"; component App inherits Window {}"#,
            "TileNavigationAgent2D",
        ),
        (
            r#"import { VirtualJoyst| } from "game2d.xr"; component App inherits Window {}"#,
            "VirtualJoystick2D",
        ),
        (
            r#"import { VirtualJoystick2D as Stick } from "game2d.xr"; component App inherits Window { Stick { dead-zo| } }"#,
            "dead-zone",
        ),
        (
            r#"import { VirtualJoystick2D as Stick } from "game2d.xr"; component App inherits Window { stick := Stick {} property <float> x-axis <- stick.horiz|; }"#,
            "horizontal",
        ),
        (
            r#"import { TouchActionButton2D as Action } from "game2d.xr"; component App inherits Window { Action { relea| } }"#,
            "released",
        ),
        (
            r#"import { TouchActionButton2D as Action } from "game2d.xr"; component App inherits Window { boost := Action {} property <int> presses <- boost.press-co|; }"#,
            "press-count",
        ),
        (
            r#"import { TileTrafficGa| } from "game2d.xr"; component App inherits Window {}"#,
            "TileTrafficGate2D",
        ),
        (
            r#"import { TileTrafficGate2D as Gate } from "game2d.xr"; component App inherits Window { gate := Gate {} Button { clicked => { gate.req| } } }"#,
            "request",
        ),
        (
            r#"import { TileNavigationAgent2D as Agent } from "game2d.xr"; component App inherits Window { Agent { allow-trans| } }"#,
            "allow-transition",
        ),
        (
            r#"import { TileNavigationAgent2D } from "game2d.xr"; component App inherits Window { agent := TileNavigationAgent2D {} property <bool> queued <- agent.waiting-for-tr|; }"#,
            "waiting-for-transit",
        ),
        (
            r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { Courier { destin| } }"#,
            "destination",
        ),
        (
            r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { courier := Courier {} property <bool> gate-busy <- courier.occupies-ce|; }"#,
            "occupies-cell",
        ),
        (
            r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { courier := Courier {} property <vector2d> motion <- courier.preferred-mo|; }"#,
            "preferred-motion",
        ),
        (
            r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { courier := Courier {} callback tick() => { courier.prepare-st| } }"#,
            "prepare-step",
        ),
        (
            r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { courier := Courier {} callback tick() => { courier.apply-st| } }"#,
            "apply-step",
        ),
        (
            r#"import { TileRouteState2D as Route } from "game2d.xr"; component App inherits Window { property <Route> move: Route::Repl|; }"#,
            "Replanning",
        ),
        (
            r#"import { PhysicsWorld| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsWorld2D",
        ),
        (
            r#"import { RigidBody2D as Body } from "game2d.xr"; component App inherits Window { Body { body-w| } }"#,
            "body-width",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.add-ci| } } }"#,
            "add-circle",
        ),
        (
            r#"import { PhysicsTrans| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsTransitions2D",
        ),
        (
            r#"import { PhysicsHi| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsHit2D",
        ),
        (
            r#"import { PhysicsHit2D, PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} property <PhysicsHit2D> hit <- physics.ray-ca|; }"#,
            "ray-cast",
        ),
        (
            r#"import { PhysicsHit2D, PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} property <PhysicsHit2D> hit <- physics.sweep-ci|; }"#,
            "sweep-circle",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.sweep-circle-a| } } }"#,
            "sweep-circle-all",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} property <[int]> hits <- physics.overlap-b|; }"#,
            "overlap-box",
        ),
        (
            r#"import { PhysicsJoi| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsJoint2D",
        ),
        (
            r#"import { PhysicsJoint2D as Joint } from "game2d.xr"; component App inherits Window { property <Joint> gate: Joint::Hi|; }"#,
            "Hinge",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.drive-sl| } } }"#,
            "drive-slider",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { World { stepp| } }"#,
            "stepped",
        ),
        (
            r#"import { AcousticOcclusion2| } from "game2d.xr"; component App inherits Window {}"#,
            "AcousticOcclusion2D",
        ),
        (
            r#"import { AcousticOcclusion2D as Occlusion } from "game2d.xr"; component App inherits Window { Occlusion { blocked-cu| } }"#,
            "blocked-cutoff",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.add-box-se| } } }"#,
            "add-box-sensor",
        ),
        (
            r#"import { PhysicsWorld2D } from "game2d.xr"; component App inherits Window { physics := PhysicsWorld2D { stepped => { let changes = physics.sensor-changes(1); let n = Model.count(changes.en|); } } }"#,
            "entered",
        ),
        (
            r#"import { PhysicsWorld2D } from "game2d.xr"; component App inherits Window { physics := PhysicsWorld2D {} property <point2d> at <- physics.po|; }"#,
            "pose",
        ),
        (
            r#"import { TileChar| } from "game2d.xr"; component App inherits Window {}"#,
            "TileCharacter2D",
        ),
        (
            r#"import { Ladde| } from "game2d.xr"; component App inherits Window {}"#,
            "Ladder2D",
        ),
        (
            r#"import { Ladder2D as Rungs } from "game2d.xr"; component App inherits Window { ladder := Rungs { ladder-he| } }"#,
            "ladder-height",
        ),
        (
            r#"import { Ladder2D as Rungs, LadderRegion2D as Region } from "game2d.xr"; component App inherits Window { ladder := Rungs {} property <Region> bounds <- ladder.reg|; }"#,
            "region",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner { climb-sp| } }"#,
            "climb-speed",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} property <string> on <- actor.climbing-la|; }"#,
            "climbing-ladder",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { step-h| } }"#,
            "step-height",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} Button { clicked => { actor.step-ax| } } }"#,
            "step-axis",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { body-w| } }"#,
            "body-width",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { jump-buf| } }"#,
            "jump-buffer-seconds",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { coyot| } }"#,
            "coyote-seconds",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { jumpe| } }"#,
            "jumped",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} property <bool> pending <- actor.jump-pen|; }"#,
            "jump-pending",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} property <bool> grounded <- actor.on-fl|; }"#,
            "on-floor",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} Button { clicked => { actor.telep| } } }"#,
            "teleport",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { one-wa| } }"#,
            "one-way",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { rise-r| } }"#,
            "rise-right",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} Button { clicked => { actor.drop-th| } } }"#,
            "drop-through",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} property <bool> platform <- actor.on-one-w|; }"#,
            "on-one-way",
        ),
        (
            r#"import { MovingPlat| } from "game2d.xr"; component App inherits Window {}"#,
            "MovingPlatform2D",
        ),
        (
            r#"import { MovingPlatform2D as Lift } from "game2d.xr"; component App inherits Window { Lift { platform-wi| } }"#,
            "platform-width",
        ),
        (
            r#"import { MovingPlatform2D } from "game2d.xr"; component App inherits Window { lift := MovingPlatform2D {} Button { clicked => { lift.move-t| } } }"#,
            "move-to",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} property <string> ride <- actor.supporting-pl|; }"#,
            "supporting-platform",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { inherit-platform-| } }"#,
            "inherit-platform-velocity",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { wall-slide-sp| } }"#,
            "wall-slide-speed",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { wall-jumpe| } }"#,
            "wall-jumped",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { runner := Runner {} property <int> side <- runner.wall-si|; }"#,
            "wall-side",
        ),
        (
            r#"import { FollowCam| } from "game2d.xr"; component App inherits Window {}"#,
            "FollowCamera2D",
        ),
        (
            r#"import { FollowCamera2D as Rig } from "game2d.xr"; component App inherits Window { Rig { look-ahead-li| } }"#,
            "look-ahead-limit",
        ),
        (
            r#"import { FollowCamera2D } from "game2d.xr"; component App inherits Window { rig := FollowCamera2D {} Button { clicked => { rig.sha| } } }"#,
            "shake",
        ),
        (
            r#"import { FollowCamera2D } from "game2d.xr"; component App inherits Window { rig := FollowCamera2D {} property <point2d> settled <- rig.follow-cent|; }"#,
            "follow-center",
        ),
        (
            r#"import { AnimatedSpr| } from "game2d.xr"; component App inherits Window {}"#,
            "AnimatedSprite2D",
        ),
        (
            r#"import { SpriteCli| } from "game2d.xr"; component App inherits Window {}"#,
            "SpriteClip2D",
        ),
        (
            r#"import { AnimatedSprite2D as Actor } from "game2d.xr"; component App inherits Window { Actor { auto-cl| } }"#,
            "auto-clock",
        ),
        (
            r#"import { AnimatedSprite2D as Actor } from "game2d.xr"; component App inherits Window { Actor { sample-ph| } }"#,
            "sample-phase",
        ),
        (
            r#"import { AnimatedSprite2D, SpriteClip2D } from "game2d.xr"; component App inherits Window { AnimatedSprite2D { clips: [SpriteClip2D { fra| }]; } }"#,
            "frames",
        ),
        (
            r#"import { AnimatedSprite2D } from "game2d.xr"; component App inherits Window { actor := AnimatedSprite2D {} button := Button { clicked => { actor.adva| } } }"#,
            "advance",
        ),
        (
            r#"import { AnimatedSprite2D } from "game2d.xr"; component App inherits Window { actor := AnimatedSprite2D { loop| } }"#,
            "looped",
        ),
        (
            r#"import { SpriteMark| } from "game2d.xr"; component App inherits Window {}"#,
            "SpriteMarker2D",
        ),
        (
            r#"import { AnimatedSprite2D as Actor } from "game2d.xr"; component App inherits Window { Actor { marker-r| } }"#,
            "marker-reached",
        ),
        (
            r#"import { AnimatedSprite2D as Actor } from "game2d.xr"; component App inherits Window { Actor { marker-reached(mark) => { debug(mark.fra|); } } }"#,
            "frame",
        ),
        (
            r#"import { ParticleEmi| } from "game2d.xr"; component App inherits Window {}"#,
            "ParticleEmitter2D",
        ),
        (
            r#"import { ParticleEmitter2D as Emitter } from "game2d.xr"; component App inherits Window { Emitter { continuous-st| } }"#,
            "continuous-style",
        ),
        (
            r#"import { ParticleStyle2D } from "game2d.xr"; component App inherits Window { property <ParticleStyle2D> spark: ParticleStyle2D { lifeti| }; }"#,
            "lifetime-variation",
        ),
        (
            r#"import { ParticleEmitter2D } from "game2d.xr"; component App inherits Window { effect := ParticleEmitter2D {} button := Button { clicked => { effect.bur| } } }"#,
            "burst",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} Button { clicked => { actor.step-axis("#;
    let signature = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        signature["signatures"][0]["label"],
        "step-axis(seconds: float, horizontal: float, vertical: float, jump: bool)"
    );
    let source = r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { agent := Courier {} callback tick() => { agent.apply-step("#;
    let signature = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        signature["signatures"][0]["label"],
        "apply-step(ticket: int, velocity: vector2d) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn camera_sequence_completes_typed_keyframes_and_aliased_playback() {
    let root = workspace_fixture("camera-sequence");
    std::fs::write(
        root.join("camera_sequence.xr"),
        include_str!("../../../xrack/ui/camera_sequence.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCameraSe| } from "camera_sequence.xr"; component App inherits Window {}"#,
            "GameCameraSequence",
        ),
        (
            r#"import { CameraSequenceKey } from "camera_sequence.xr"; component App inherits Window { property <CameraSequenceKey> key: CameraSequenceKey { cu| }; }"#,
            "cue",
        ),
        (
            r#"import { CameraSequenceCurve as Curve } from "camera_sequence.xr"; component App inherits Window { property <Curve> curve: Curve::Smo|; }"#,
            "Smooth",
        ),
        (
            r#"import { GameCameraSequence as Reel } from "camera_sequence.xr"; component App inherits Window { reel := Reel {} property <float> time <- reel.prog|; }"#,
            "progress",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameCameraSequence as Reel } from "camera_sequence.xr"; component App inherits Window { reel := Reel {} Button { clicked => { reel.start("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "start(keys: [CameraSequenceKey]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_controls_complete_keyboard_bindings_and_profile_capture() {
    let root = workspace_fixture("game-controls");
    for (name, source) in [
        (
            "game_controls.xr",
            include_str!("../../../xrack/ui/game_controls.xr"),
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
            r#"import { GameKeyboardMa| } from "game_controls.xr"; component App inherits Window {}"#,
            "GameKeyboardMapper",
        ),
        (
            r#"import { GameKeyBinding } from "game_controls.xr"; component App inherits Window { property <GameKeyBinding> binding: GameKeyBinding { ac| }; }"#,
            "action",
        ),
        (
            r#"import { GameKeyboardMapper } from "game_controls.xr"; component App inherits Window { keys := GameKeyboardMapper {} property <string> conflict <- keys.conflic|; }"#,
            "conflicting-action",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameKeyboardMapper as Keyboard } from "game_controls.xr"; component App inherits Window { keys := Keyboard {} FocusScope { capture-key-pressed(event) => { keys.capture("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "capture(event: keyevent) -> EventResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_clock_completes_fixed_step_controls_and_parameter_types() {
    for (source, label, detail) in [
        (
            "component App inherits Window { sim := GameClo|",
            "GameClock",
            None,
        ),
        (
            "component App inherits Window { sim := GameClock { steps-per-se|",
            "steps-per-second",
            Some("int"),
        ),
        (
            "component App inherits Window { sim := GameClock { time-sc|",
            "time-scale",
            Some("float"),
        ),
        (
            "component App inherits Window { sim := GameClock { initial-ti|",
            "initial-tick",
            Some("int"),
        ),
        (
            "component App inherits Window { sim := GameClock {} out property <int> position <- sim.ti|; }",
            "tick",
            None,
        ),
        (
            "component App inherits Window { sim := GameClock { ste|",
            "step",
            Some("step(delta: float, elapsed: float, tick: int)"),
        ),
        (
            "component App inherits Window { sim := GameClock {} Button { clicked => { sim.re|",
            "restart",
            None,
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && detail.is_none_or(|value| item["detail"] == value)),
            "{items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        in-out property <bool> active: true;
        in property <float> speed: 0.5;
        out property <int> steps: 0;
        out property <int> logical-tick <- sim.tick;
        out property <float> time: 0;
        sim := GameClock {
            running <-> root.active;
            steps-per-second: 60;
            max-steps-per-frame: 4;
            initial-tick: 25;
            time-scale <- root.speed;
            step(delta, elapsed, tick) => { root.steps = tick; root.time = elapsed + delta; }
        }
        go := Button { clicked => { sim.restart(); } }
    }"#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for malformed in [
        source.replace("step(delta, elapsed, tick)", "step(delta, elapsed)"),
        source.replace("steps-per-second: 60", "steps-per-second: true"),
        source.replace("time-scale <- root.speed", "time-scale: false"),
        source.replace("initial-tick: 25", "initial-tick: false"),
        source.replace("initial-tick: 25", "tick: 25"),
        source.replace(
            "max-steps-per-frame: 4",
            "max-steps-per-frame: 4; Rectangle {}",
        ),
    ] {
        assert!(
            !analysis::analyze(URI, &malformed, None)
                .diagnostics
                .is_empty(),
            "{malformed}"
        );
    }
}

#[test]
fn phase_sync_lighting_and_particle_tracks_complete_from_game_imports() {
    let root = workspace_fixture("lit-sprite-layers");
    for (name, text) in [
        (
            "game_viewport2d.xr",
            include_str!("../../../xrack/ui/game_viewport2d.xr"),
        ),
        ("effects.xr", include_str!("../../../xrack/ui/effects.xr")),
        (
            "lighting2d.xr",
            include_str!("../../../xrack/ui/lighting2d.xr"),
        ),
        ("canvas.xr", include_str!("../../../xrack/ui/canvas.xr")),
        (
            "tile_lighting.xr",
            include_str!("../../../xrack/ui/tile_lighting.xr"),
        ),
        (
            "animation3d.xr",
            include_str!("../../../xrack/ui/animation3d.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
        (
            "animation_action.xr",
            include_str!("../../../xrack/ui/animation_action.xr"),
        ),
        (
            "skeleton2d.xr",
            include_str!("../../../xrack/ui/skeleton2d.xr"),
        ),
        (
            "crowd_motion.xr",
            include_str!("../../../xrack/ui/crowd_motion.xr"),
        ),
        ("game2d.xr", include_str!("../../../xrack/ui/game2d.xr")),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let uri = workspace_file_uri(&root.join("lights.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ParticleEmitter2D } from "game2d.xr"; component App inherits Window { fx := ParticleEmitter2D {} property <int> size <- fx.effective-cap|; }"#,
            "effective-capacity",
        ),
        (
            r#"import { ParticleEmitter2D } from "game2d.xr"; component App inherits Window { fx := ParticleEmitter2D {} property <bool> clipped <- fx.capacity-cl|; }"#,
            "capacity-clamped",
        ),
        (
            r#"import { EffectClock } from "effects.xr"; component App inherits Window { EffectClock { steps-per-| } }"#,
            "steps-per-frame",
        ),
        (
            r#"import { EffectLayer2D as Fx } from "effects.xr"; component App inherits Window { Fx { sour| } }"#,
            "source",
        ),
        (
            r#"import { ArtLayer2D } from "effects.xr"; component App inherits Window { panel := ArtLayer2D {} property <point2d> p <- panel.unproj|; }"#,
            "unproject",
        ),
        (
            r#"import { ArtProjection2D } from "effects.xr"; component App inherits Window { property <vector2d> p <- ArtProjection2D.rot|; }"#,
            "rotate",
        ),
        (
            r#"import { GameViewport2D as Stage } from "game_viewport2d.xr"; component App inherits Window { Stage { pixel-pe| } }"#,
            "pixel-perfect",
        ),
        (
            r#"import { GameViewport2D as Stage } from "game_viewport2d.xr"; component App inherits Window { fit := Stage {} property <point2d> p <- fit.to-vie|; }"#,
            "to-viewport",
        ),
        (
            r#"import { Lights2D, Light2D } from "lighting2d.xr"; component App inherits Window { property <Light2D> light <- Lights2D.local-ma|; }"#,
            "local-mask",
        ),
        (
            r#"import { Light2D as Lamp } from "lighting2d.xr"; component App inherits Window { property <Lamp> beam: Lamp { mask-ori| }; }"#,
            "mask-origin",
        ),
        (
            r#"import { LitLa| } from "lighting2d.xr"; component App inherits Window {}"#,
            "LitLayer2D",
        ),
        (
            r#"import { LitLayer2D as Layer } from "lighting2d.xr"; component App inherits Window { Layer { normal-gre| } }"#,
            "normal-green-up",
        ),
        (
            r#"import { LitLayer2D as Layer } from "lighting2d.xr"; component App inherits Window { Layer { orm-m| } }"#,
            "orm-map",
        ),
        (
            r#"import { Light2D as Lamp } from "lighting2d.xr"; component App inherits Window { property <Lamp> beam: Lamp { shadow-str| }; }"#,
            "shadow-strength",
        ),
        (
            r#"import { Skeleton2D as Rig } from "skeleton2d.xr"; component App inherits Window { Rig { cross-f| } }"#,
            "cross-fade",
        ),
        (
            r#"import { AnimationPlayer3D as Mixer } from "animation3d.xr"; component App inherits Window { Mixer { sync-tr| } }"#,
            "sync-transitions",
        ),
        (
            r#"import { AnimationSync as Sync } from "animation_timeline.xr"; component App inherits Window { gait := Sync {} property <float> value <- gait.sample-pa|; }"#,
            "sample-pair",
        ),
        (
            r#"import { AnimationSync as Gait } from "animation_timeline.xr"; component App inherits Window { gait := Gait {} property <float> next <- gait.target-ph|; }"#,
            "target-phase",
        ),
        (
            r#"import { AnimatedSprite2D as Hero } from "game2d.xr"; component App inherits Window { actor := Hero {} Button { clicked => { actor.play-sy| } } }"#,
            "play-synced",
        ),
        (
            r#"import { ParticleKey| } from "game2d.xr"; component App inherits Window {}"#,
            "ParticleKey2D",
        ),
        (
            r#"import { ParticleEmitter2D as FX } from "game2d.xr"; component App inherits Window { FX { align-vel| } }"#,
            "align-velocity",
        ),
        (
            r#"import { ShadowGri| } from "lighting2d.xr"; component App inherits Window {}"#,
            "ShadowGrid2D",
        ),
        (
            r#"import { LitLayer2D as Layer } from "lighting2d.xr"; component App inherits Window { Layer { sun-dire| } }"#,
            "sun-direction",
        ),
        (
            r#"import { LitLayer2D as Layer } from "lighting2d.xr"; component App inherits Window { Layer { shadow-sof| } }"#,
            "shadow-softness",
        ),
        (
            r#"import { LitLayer2D as Layer } from "lighting2d.xr"; component App inherits Window { Layer { shadow-gri| } }"#,
            "shadow-grid",
        ),
        (
            r#"import { LitLayer2D } from "lighting2d.xr"; component App inherits Window { LitLayer2D { shadow-ed| } }"#,
            "shadow-edges",
        ),
        (
            r#"import { ShadowE| } from "lighting2d.xr"; component App inherits Window {}"#,
            "ShadowEdge2D",
        ),
        (
            r#"import { TileLight2D } from "tile_lighting.xr"; component App inherits Window { TileLight2D { first-col| } }"#,
            "first-column",
        ),
        (
            r#"import { TileLight2D as Light } from "tile_lighting.xr"; component App inherits Window { lamp := Light {} property <point2d> o <- lamp.grid-or|; }"#,
            "grid-origin",
        ),
        (
            r#"import { TileLight2D as Light } from "tile_lighting.xr"; component App inherits Window { lamp := Light {} property <length> w <- lamp.grid-wi|; }"#,
            "grid-width",
        ),
        (
            r#"import { Skeleton2D as Rig } from "skeleton2d.xr"; component App inherits Window { rig := Rig {} property <bool> in-flight <- rig.inertializ|; }"#,
            "inertializing",
        ),
        (
            r#"import { Skeleton2D as Rig } from "skeleton2d.xr"; component App inherits Window { rig := Rig {} Button { clicked => { rig.reset-mo| } } }"#,
            "reset-motion",
        ),
        (
            r#"import { RootMotionWarp3D as Warp } from "animation3d.xr"; component App inherits Window { property <Warp> goal: Warp { tar| }; }"#,
            "target",
        ),
        (
            r#"import { ParticleEmitter2D as Trail } from "game2d.xr"; component App inherits Window { Trail { distance-st| } }"#,
            "distance-step",
        ),
        (
            r#"import { ParticleEmitter2D as Trail } from "game2d.xr"; component App inherits Window { Trail { inherit-vel| } }"#,
            "inherit-velocity",
        ),
        (
            r#"import { ParticleEmitter2D as Trail } from "game2d.xr"; component App inherits Window { trail := Trail {} Button { clicked => { trail.rean| } } }"#,
            "reanchor",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { AnimatedSprite2D } from "game2d.xr"; component App inherits Window { actor := AnimatedSprite2D {} Button { clicked => { actor.play-synced("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "play-synced(name: string) -> bool"
    );
    for (source, label) in [
        (
            r#"import { Skeleton2D } from "skeleton2d.xr"; component App inherits Window { rig := Skeleton2D {} Button { clicked => { rig.step-motion("#,
            "step-motion(seconds: float, transition: float) -> bool",
        ),
        (
            r#"import { ParticleEmitter2D } from "game2d.xr"; component App inherits Window { trail := ParticleEmitter2D {} Button { clicked => { trail.position-at("#,
            "position-at(index: int) -> point2d",
        ),
        (
            r#"import { AnimationRootMotion3D, RootMotionWarp3D } from "animation3d.xr"; component App inherits Window { motion := AnimationRootMotion3D {} Button { clicked => { motion.warped-between("#,
            "warped-between(from: float, to: float, warp: RootMotionWarp3D) -> RootMotionSample3D",
        ),
    ] {
        let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], label, "{source}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
