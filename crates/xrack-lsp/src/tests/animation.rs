use super::*;

#[test]
fn animation_player_module_completes_clip_properties_and_controls() {
    let root = workspace_fixture("animation3d-module-completion");
    std::fs::write(
        root.join("ik_track.xr"),
        include_str!("../../../xrack/ui/ik_track.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("biped_gait.xr"),
        include_str!("../../../xrack/ui/biped_gait.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("foot_ik.xr"),
        include_str!("../../../xrack/ui/foot_ik.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("skeleton2d.xr"),
        include_str!("../../../xrack/ui/skeleton2d.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation_action.xr"),
        include_str!("../../../xrack/ui/animation_action.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("foot_plant.xr"),
        include_str!("../../../xrack/ui/foot_plant.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("two_bone_ik.xr"),
        include_str!("../../../xrack/ui/two_bone_ik.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation_blend3d.xr"),
        include_str!("../../../xrack/ui/animation_blend3d.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation_graph.xr"),
        include_str!("../../../xrack/ui/animation_graph.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation_timeline.xr"),
        include_str!("../../../xrack/ui/animation_timeline.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation3d.xr"),
        include_str!("../../../xrack/ui/animation3d.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { AnimationBlendS| } from "animation_graph.xr"; component App inherits Window {}"#,
            "AnimationBlendSpace1D",
        ),
        (
            r#"import { IKTrack| } from "ik_track.xr"; component App inherits Window {}"#,
            "IKTrack3D",
        ),
        (
            r#"import { IKTrack2D as Track } from "ik_track.xr"; component App inherits Window { Track { event-rea| } }"#,
            "event-reached",
        ),
        (
            r#"import { IKKey3D as Key, IKTrack3D } from "ik_track.xr"; component App inherits Window { IKTrack3D { keys: [Key { bend-di| }]; } }"#,
            "bend-direction",
        ),
        (
            r#"import { IKCurve as Ease } from "ik_track.xr"; component App inherits Window { property <Ease> curve: Ease::Sm|; }"#,
            "Smooth",
        ),
        (
            r#"import { TwoBoneIK| } from "two_bone_ik.xr"; component App inherits Window {}"#,
            "TwoBoneIK3D",
        ),
        (
            r#"import { FootPlant3| } from "foot_plant.xr"; component App inherits Window {}"#,
            "FootPlant3D",
        ),
        (
            r#"import { BipedGait3| } from "biped_gait.xr"; component App inherits Window {}"#,
            "BipedGait3D",
        ),
        (
            r#"import { CharacterGait3| } from "biped_gait.xr"; component App inherits Window {}"#,
            "CharacterGait3D",
        ),
        (
            r#"import { CharacterGait2D as Gait } from "biped_gait.xr"; component App inherits Window { gait := Gait {} callback step() => { gait.obs| } }"#,
            "observe",
        ),
        (
            r#"import { CharacterGait3D as Gait } from "biped_gait.xr"; component App inherits Window { Gait { sole-wi| } }"#,
            "sole-width",
        ),
        (
            r#"import { BipedGait3D as Gait } from "biped_gait.xr"; component App inherits Window { feet := Gait {} property <vector3d> heading <- feet.left-fo|; }"#,
            "left-forward",
        ),
        (
            r#"import { FootPlant3D as Plant } from "foot_plant.xr"; component App inherits Window { foot := Plant {} property <point3d> ankle <- foot.place|; }"#,
            "placement",
        ),
        (
            r#"import { BipedGait3D as Gait } from "biped_gait.xr"; component App inherits Window { Gait { stance-fr| } }"#,
            "stance-fraction",
        ),
        (
            r#"import { BipedGait2D } from "biped_gait.xr"; component App inherits Window { gait := BipedGait2D {} property <point2d> ankle <- gait.left.pos|; }"#,
            "position",
        ),
        (
            r#"import { FootPlant3D as Plant } from "foot_plant.xr"; component App inherits Window { Plant { contact-t| } }"#,
            "contact-tolerance",
        ),
        (
            r#"import { FootPlant3D } from "foot_plant.xr"; component App inherits Window { FootPlant3D { sole-le| } }"#,
            "sole-length",
        ),
        (
            r#"import { FootPlant3D } from "foot_plant.xr"; component App inherits Window { FootPlant3D { max-lock-| } }"#,
            "max-lock-distance",
        ),
        (
            r#"import { FootIK3D } from "foot_ik.xr"; component App inherits Window { FootIK3D { planted-f| } }"#,
            "planted-forward",
        ),
        (
            r#"import { FootPlant2D } from "foot_plant.xr"; component App inherits Window { foot := FootPlant2D {} property <int> platform <- foot.contact.sup|; }"#,
            "support",
        ),
        (
            r#"import { TwoBoneIK3D as Arm } from "two_bone_ik.xr"; component App inherits Window { Arm { bend-dir| } }"#,
            "bend-direction",
        ),
        (
            r#"import { TwoBoneIK2D } from "two_bone_ik.xr"; component App inherits Window { arm := TwoBoneIK2D {} property <float> angle <- arm.pose.lower-a|; }"#,
            "lower-angle",
        ),
        (
            r#"import { AnimationBlendRootM| } from "animation_blend3d.xr"; component App inherits Window {}"#,
            "AnimationBlendRootMotion3D",
        ),
        (
            r#"import { AnimationBlendRootMotion3D as Drive } from "animation_blend3d.xr"; component App inherits Window { Drive { st| } }"#,
            "step",
        ),
        (
            r#"import { AnimationBlendRootMotion3D } from "animation_blend3d.xr"; component App inherits Window { drive := AnimationBlendRootMotion3D {} property <vector3d> change <- drive.sample.dis|; }"#,
            "displacement",
        ),
        (
            r#"import { AnimationBlendSpace1D } from "animation_graph.xr"; component App inherits Window { gait := AnimationBlendSpace1D {} property <float> travel <- gait.last-step.phase-tr|; }"#,
            "phase-travel",
        ),
        (
            r#"import { AnimationPhaseM| } from "animation_graph.xr"; component App inherits Window {}"#,
            "AnimationPhaseMarker1D",
        ),
        (
            r#"import { AnimationBlendSpace1D as Gait } from "animation_graph.xr"; component App inherits Window { Gait { marker-r| } }"#,
            "marker-reached",
        ),
        (
            r#"import { AnimationBlendSpace1D as Gait } from "animation_graph.xr"; component App inherits Window { Gait { marker-reached(mark, reverse) => { debug(mark.pha|); } } }"#,
            "phase",
        ),
        (
            r#"import { AnimationBlendSpace1D as Gait } from "animation_graph.xr"; component App inherits Window { gait := Gait {} Button { clicked => { gait.adva| } } }"#,
            "advance",
        ),
        (
            r#"import { AnimationBlendSpace1D } from "animation_graph.xr"; component App inherits Window { gait := AnimationBlendSpace1D {} property <float> value <- gait.sample.wei|; }"#,
            "weight",
        ),
        (
            r#"import { AnimationPl| } from "animation3d.xr"; component App inherits Window {}"#,
            "AnimationPlayer3D",
        ),
        (
            r#"import { AnimationMar| } from "animation3d.xr"; component App inherits Window {}"#,
            "AnimationMarker3D",
        ),
        (
            r#"import { InertialSke| } from "animation3d.xr"; component App inherits Window {}"#,
            "InertialSkeleton3D",
        ),
        (
            r#"import { InertialSkeleton3D } from "animation3d.xr"; component App inherits Window { blend := InertialSkeleton3D {} callback tick() => { blend.step-mo|; } }"#,
            "step-motion",
        ),
        (
            r#"import { AnimationRootMotion3D } from "animation3d.xr"; component App inherits Window { motion := AnimationRootMotion3D {} callback tick() => { motion.tracked-|; } }"#,
            "tracked-at",
        ),
        (
            r#"import { AnimationRootM| } from "animation3d.xr"; component App inherits Window {}"#,
            "AnimationRootMotion3D",
        ),
        (
            r#"import { AnimationRootMotion3D as Motion } from "animation3d.xr"; component App inherits Window { Motion { horizontal-| } }"#,
            "horizontal-only",
        ),
        (
            r#"import { AnimationRootMotion3D as Motion } from "animation3d.xr"; component App inherits Window { Motion { extract-y| } }"#,
            "extract-yaw",
        ),
        (
            r#"import { AnimationRootMotion3D } from "animation3d.xr"; component App inherits Window { motion := AnimationRootMotion3D {} callback advance() => { let sample = motion.between(0, 1); debug(sample.rot|); } }"#,
            "rotation",
        ),
        (
            r#"import { AnimationRootMotion3D } from "animation3d.xr"; component App inherits Window { motion := AnimationRootMotion3D {} callback advance() => { let sample = motion.between(0, 1); debug(sample.dis|); } }"#,
            "displacement",
        ),
        (
            r#"import { AnimationPlayer3D as Player } from "animation3d.xr"; component App inherits Window { Player { marker-r| } }"#,
            "marker-reached",
        ),
        (
            r#"import { AnimationPlayer3D as Player } from "animation3d.xr"; component App inherits Window { Player { marker-reached(mark) => { debug(mark.na|); } } }"#,
            "name",
        ),
        (
            r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { AnimationPlayer3D { auto-cl| } }"#,
            "auto-clock",
        ),
        (
            r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { player := AnimationPlayer3D {} property <string> active <- player.active-cl|; }"#,
            "active-clip",
        ),
        (
            r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { player := AnimationPlayer3D {} go := Button { clicked => { player.transition-t| } } }"#,
            "transition-to",
        ),
    ] {
        let (before, after) = source.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{before}{after}"),
            0,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { player := AnimationPlayer3D {} go := Button { clicked => { player.transition-to("Turn", |0.5); } } }"#;
    let (before, after) = source.split_once('|').unwrap();
    let help = completion::signature_help(
        &format!("{before}{after}"),
        (0, before.encode_utf16().count()),
        Some(&workspace),
    );
    assert_eq!(help["activeParameter"], 1, "{help}");
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("seconds: float")),
        "{help}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn scene_node_completion_and_selector_diagnostics_follow_builtin_signature() {
    let prefix = "component App inherits Window { property <meshnode3d> mount: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "scene-no|"));
    assert!(items.iter().any(|item| item["label"] == "scene-node"));
    let call = prefix.to_owned() + "scene-node(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.scene-node(objects: [record] | scenemodel3d, object: string, selector: string | int) -> meshnode3d"
    );
    let source = r#"
        export component App inherits Window {
            property <scenemodel3d> model;
            property <meshnode3d> mount <- Scene3D.scene-node(root.model, "rig", true);
        }
    "#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.values().flatten().any(|diagnostic| {
        diagnostic["message"]
            .as_str()
            .is_some_and(|message| message.contains("expected a node name, path or integer index"))
    }));
}

#[test]
fn scene_animation_layer_diagnostics_check_the_nested_record_schema() {
    let source = r#"
        struct Layer { clip: int, mode: string }
        struct Actor {
            id: string, mesh: string, animation-layers: [Layer],
            x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
            scale-x: float, scale-y: float, scale-z: float, color: color,
        }
        export component App inherits Window {
            property <[Actor]> rows: [];
            property <scenemodel3d> scene <- Scene3D.prepare(root.rows);
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("animation-layers field `clip` requires type string")
        })
    }));
}

#[test]
fn game_animation_graph_completes_trigger_variants_playback_and_ticket_signature() {
    let root = workspace_fixture("game-animation-graph");
    std::fs::write(
        root.join("animation_graph.xr"),
        include_str!("../../../xrack/ui/animation_graph.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAnimationGr| } from "animation_graph.xr"; component App inherits Window {}"#,
            "GameAnimationGraph",
        ),
        (
            r#"import { AnimationTransitionOn as When } from "animation_graph.xr"; component App inherits Window { property <When> trigger: When::Fin|; }"#,
            "Finished",
        ),
        (
            r#"import { GameAnimationGraph as Graph } from "animation_graph.xr"; component App inherits Window { graph := Graph {} property <int> active <- graph.playback.ti|; }"#,
            "ticket",
        ),
        (
            r#"import { GameAnimationGraph as Graph } from "animation_graph.xr"; component App inherits Window { graph := Graph {} property <int> edge <- graph.transition-in|; }"#,
            "transition-index",
        ),
        (
            r#"import { AnimationTransition, GameAnimationGraph } from "animation_graph.xr"; component App inherits Window { GameAnimationGraph { transitions: [AnimationTransition { pri| }]; } }"#,
            "priority",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAnimationGraph as Graph } from "animation_graph.xr"; component App inherits Window { graph := Graph {} Button { clicked => { graph.complete("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "complete(ticket: int) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn model_blend_node_references_complete_and_jump_in_their_scene() {
    let template = r#"struct Actor { id: string, model-blend-end-node: string, model-blend-activation-node: string }
    component Demo inherits Window {
        property <[Actor]> objects: [
            Actor { id: "landing", model-blend-end-node: "", model-blend-activation-node: "" },
            Actor { id: "lane", model-blend-end-node: "", model-blend-activation-node: "" },
            Actor { id: "lane", model-blend-end-node: "", model-blend-activation-node: "" },
            Actor { id: "model", FIELD: "la|" },
        ];
    }"#;
    for field in ["model-blend-end-node", "model-blend-activation-node"] {
        let source = template.replace("FIELD", field);
        let choices = complete_at(&source);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["label"], "landing");
        let reference = source.replace("la|", "la|nding");
        let definition = source
            .replace("la|", "landing")
            .replace("id: \"landing\"", "id: \"|landing\"");
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &definition, "landing")
        );
    }
}

#[test]
fn frame_animation_completes_its_type_handler_and_commands() {
    let items = complete_at("component App inherits Window { driver := FrameAnim|");
    assert!(
        items.iter().any(|item| item["label"] == "FrameAnimation"),
        "{items:?}"
    );
    let items = complete_at("component App inherits Window { driver := FrameAnimation { trig|");
    assert!(
        items.iter().any(|item| item["label"] == "triggered"
            && item["detail"]
                == "triggered(frame-time: float, elapsed-time: float, current-frame: int)"),
        "{items:?}"
    );
    let items = complete_at(
        "component App inherits Window { driver := FrameAnimation {} Button { clicked => { driver.re|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "restart"),
        "{items:?}"
    );
    let source = "component App inherits Window { driver := FrameAnimation {} Button { clicked => { driver.restart(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["signatures"][0]["label"], "restart()");
    let source = r#"
        export component App inherits Window {
            out property <float> last;
            driver := FrameAnimation {
                running <- true;
                triggered(delta, elapsed, index) => { root.last = delta; }
            }
        }
    "#;
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    let invalid = analysis::analyze(URI, &source.replace("delta, elapsed, index", "delta"), None);
    assert!(
        invalid
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("frame-time: float"))),
        "{:?}",
        invalid.diagnostics
    );
}

#[test]
fn rotation_tracks_complete_and_report_bad_key_types() {
    for (source, label) in [
        (
            "component App inherits Window { property <rotationtr|",
            "rotationtrack3d",
        ),
        (
            "component App inherits Window { property <rotationtrack3d> track: Quaternion3D.tr|",
            "track",
        ),
        (
            "component App inherits Window { property <rotationtrack3d> track; property <float> secs: root.track.du| }",
            "duration",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label)
        );
    }
    let text = "component App inherits Window { property <quaternion3d> pose: Quaternion3D.sample(";
    let help = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Quaternion3D.sample(track: rotationtrack3d, time: float) -> quaternion3d"
    );
    let invalid = r#"
        struct BadKey { time: float, orientation: vector3d }
        export component App inherits Window {
            property <[BadKey]> keys;
            out property <rotationtrack3d> track <- Quaternion3D.track(root.keys);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("requires a quaternion3d field named `orientation`")
        })
    }));
}

#[test]
fn model_blend_completes_modes_and_checks_scene_fields() {
    let source = r#"struct Actor { model-blend-mode: string, model-blend-order: string }
    component Demo inherits Window {
        property <Actor> actor: Actor { model-blend-mode: "tr|", model-blend-order: "activation" };
    }"#;
    assert!(
        complete_at(source)
            .iter()
            .any(|item| item["label"] == "transfer")
    );
    let sweep = source
        .replace("tr|", "transfer")
        .replace("\"activation\"", "\"act|\"");
    assert!(
        complete_at(&sweep)
            .iter()
            .any(|item| item["label"] == "activation")
    );
    let invalid = r#"struct Actor {
        id: string, mesh: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float,
        yaw: float, pitch: float, roll: float, color: color, model-blend-time: int,
    }
    component Demo inherits Window {
        property <[Actor]> rows: [];
        SceneView3D { model: root.rows; }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("model-blend-time") && text.contains("float"))
    }));
}

#[test]
fn animation_player_completes_named_clips_in_play_and_crossfade_calls() {
    let root = workspace_fixture("animation3d-clip-completion");
    std::fs::write(
        root.join("animation3d.xr"),
        include_str!("../../../xrack/ui/animation3d.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("rig.gltf"),
        r#"{"asset":{"version":"2.0"},"animations":[{"name":"Slide"},{"name":"Turn"}]}"#,
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (binding, call, clip) in [
        (
            r#"source: @mesh-url("rig.gltf");"#,
            r#"player.play("Sl|");"#,
            "Slide",
        ),
        (
            r#"asset <- loader.asset;"#,
            r#"player.transition-to("Tu|", 0.5);"#,
            "Turn",
        ),
    ] {
        let source = format!(
            r#"import {{ AnimationPlayer3D as Player }} from "animation3d.xr";
            component App inherits Window {{
                loader := MeshLoader3D {{ source: "rig.gltf"; }}
                player := Player {{ {binding} }}
                go := Button {{ clicked => {{ {call} }} }}
            }}"#,
        );
        let cursor = source.find('|').unwrap();
        let text = source.replace('|', "");
        let (line, character) = analysis::Source::new(&text).coordinates(cursor);
        let items = completion::complete(&text, line, character, Some(&workspace));
        assert_eq!(items.len(), 1, "{call}: {items:?}");
        assert_eq!(items[0]["textEdit"]["newText"], clip);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn planar_blend_space_completes_scoped_gltf_clips_and_sample_fields() {
    let root = workspace_fixture("animation-blend-plane");
    for (name, content) in [
        (
            "animation_graph.xr",
            include_str!("../../../xrack/ui/animation_graph.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
        (
            "animation_blend3d.xr",
            include_str!("../../../xrack/ui/animation_blend3d.xr"),
        ),
        (
            "animation3d.xr",
            include_str!("../../../xrack/ui/animation3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), content).unwrap();
    }
    std::fs::write(
        root.join("runner.gltf"),
        r#"{"asset":{"version":"2.0"},"animations":[{"name":"Run"},{"name":"Idle"}]}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("drone.gltf"),
        r#"{"asset":{"version":"2.0"},"animations":[{"name":"Rise"}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("demo.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"import { AnimationBlendSpace2D as Plane, AnimationBlendPoint2D as Vertex } from "animation_graph.xr";
    import { AnimationBlendPose3D as Pose } from "animation_blend3d.xr";
    component Runner inherits Window {
        property <string> mesh-path: @mesh-url("runner.gltf");
        gait := Plane {}
        flight := Plane {}
        drone := Pose { source: @mesh-url("drone.gltf"); sample <- flight.sample; }
        actor := Pose { source <- root.mesh-path; sample <- gait.sample; }
        callback boot() => { gait.configure([Vertex { x: 0, y: 1, clip: "R|", cycle-seconds: 1 }], []); }
    }"#;
    let options = |text: &str| {
        complete_in(text, Some(&workspace))
            .into_iter()
            .map(|item| item["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(options(source), ["Run"]);
    assert_eq!(
        options(&source.replace("gait.configure", "flight.configure")),
        ["Rise"]
    );
    assert!(options(&source.replace("gait.configure", "unknown.configure")).is_empty());
    assert!(options(&source.replace("flight.sample", "gait.sample")).is_empty());
    let motion = source
        .replace(
            "AnimationBlendPose3D as Pose",
            "AnimationBlendSpaceMotion3D as Pose",
        )
        .replace("sample <- gait.sample", "step <- gait.last-step")
        .replace("sample <- flight.sample", "step <- flight.last-step");
    assert_eq!(options(&motion), ["Run"]);
    assert_eq!(
        options(&motion.replace("gait.configure", "flight.configure")),
        ["Rise"]
    );
    assert!(options(&motion.replace("gait.last-step", "gait.sample")).is_empty());
    assert!(options(&motion.replace("flight.last-step", "gait.last-step")).is_empty());
    let drive = r#"import { AnimationBlendSpaceMotion3D as Drive } from "animation_blend3d.xr"; component Demo inherits Window { drive := Drive {} "#;
    for (expr, label) in [
        (
            "property <vector3d> delta <- drive.sample.dis|;",
            "displacement",
        ),
        (
            "property <quaternion3d> turn <- drive.sample.rot|;",
            "rotation",
        ),
        (
            "Model3D { animation-node-overrides <- drive.pose-ov|; }",
            "pose-overrides",
        ),
        ("Model3D { animation-layers <- drive.la|; }", "layers"),
    ] {
        assert!(
            options(&format!("{drive}{expr} }}"))
                .iter()
                .any(|s| s == label),
            "{expr}"
        );
    }
    let query = format!("{drive}callback tick() => {{ let d = drive.map-delta(");
    let help = completion::signature_help(&query, (0, query.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "map-delta(facing: quaternion3d, units: length) -> vector2d"
    );
    let draft = source.replace("R|", "");
    let at = draft.find("clip: \"\"").unwrap() + 7;
    let automatic = completion_items(
        &draft,
        &json!({"context":{"triggerKind":2,"triggerCharacter":"\""}}),
        analysis::Source::new(&draft).coordinates(at),
        Some(&workspace),
        |_, _| vec![],
    );
    assert!(automatic.iter().any(|row| row["label"] == "Idle"));
    assert!(!automatic.iter().any(|row| row["label"] == "Rise"));
    for (text, expected) in [
        (
            r#"import { AnimationBlendSpace2| } from "animation_graph.xr";"#,
            "AnimationBlendSpace2D",
        ),
        (
            r#"import { AnimationBlendPoint2D as P } from "animation_graph.xr"; component Demo inherits Window { property <P> p: P { cycle-| }; }"#,
            "cycle-seconds",
        ),
        (
            r#"import { AnimationBlendSpace2D as Plane } from "animation_graph.xr"; component Demo inherits Window { gait := Plane {} property <float> amount <- gait.sample.weight-|; }"#,
            "weight-c",
        ),
        (
            r#"import { AnimationBlendPose3D as Pose } from "animation_blend3d.xr"; component Demo inherits Window { pose := Pose {} Model3D { animation-layers <- pose.la|; } }"#,
            "layers",
        ),
    ] {
        assert!(options(text).iter().any(|name| name == expected), "{text}");
    }
    let call = r#"import { AnimationBlendSpace2D as Plane } from "animation_graph.xr"; component Demo inherits Window { gait := Plane {} callback tick() => { gait.advance(0.2, "#;
    let help = completion::signature_help(call, (0, call.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance(x: float, y: float, seconds: float) -> bool"
    );
    assert_eq!(help["activeParameter"], 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn character_animation_uses_the_bound_mesh_and_only_offers_root_nodes() {
    let root = workspace_fixture("character-animation");
    for (file, source) in [
        (
            "character_animation.xr",
            include_str!("../../../xrack/ui/character_animation.xr"),
        ),
        (
            "character_motor.xr",
            include_str!("../../../xrack/ui/character_motor.xr"),
        ),
        (
            "animation3d.xr",
            include_str!("../../../xrack/ui/animation3d.xr"),
        ),
        (
            "animation_blend3d.xr",
            include_str!("../../../xrack/ui/animation_blend3d.xr"),
        ),
        (
            "animation_graph.xr",
            include_str!("../../../xrack/ui/animation_graph.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    std::fs::write(
        root.join("courier.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Drive","children":[1]},{"name":"DriveChild"}],
        "animations":[{"name":"Rise"},{"name":"Run"},{"name":"Land"}]}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("other.gltf"),
        r#"{"asset":{"version":"2.0"},"animations":[{"name":"Rival"}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"import { CharacterAnimator3D as Skin } from "character_animation.xr";
        import { CharacterMotor as Motor, CharacterStride3D as Stride } from "character_motor.xr";
        component App inherits Window {
            property <string> rig: @mesh-url("courier.gltf");
            other := Skin { source: @mesh-url("other.gltf"); }
            loader := MeshLoader3D { source: "courier.gltf"; }
            motor := Motor {}
            skin := Skin { "#;
    for (binding, field, expected) in [
        ("source <- root.rig;", r#"rising: "Ri|";"#, "Rise"),
        ("asset <- loader.asset;", r#"landing <- "La|";"#, "Land"),
        ("source <- root.rig;", r#"node: "Dr|";"#, "Drive"),
        ("source <- root.rig;", r##"node: "#|";"##, "#0"),
    ] {
        let input = format!("{prefix}{binding} {field} }} }}");
        let cursor = input.find('|').unwrap();
        let text = input.replace('|', "");
        for items in [
            complete_in(&input, Some(&workspace)),
            completion::game_literal_trigger(&text, cursor, Some(&workspace)),
        ] {
            assert_eq!(items.len(), 1, "{input}: {items:?}");
            assert_eq!(items[0]["textEdit"]["newText"], expected);
        }
    }
    for (fragment, name) in [
        (
            "source <- root.rig; } callback jump() => { skin.str|; }",
            "stride",
        ),
        ("} callback jump() => { motor.sub|; }", "submit-3d"),
        ("} property <Stride> command: Stride { cyc| };", "cycles"),
        ("} out property <float> mix <- skin.run-w|;", "run-weight"),
    ] {
        let items = complete_in(&format!("{prefix}{fragment} }}"), Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{fragment}: {items:?}"
        );
    }
    let call = format!("{prefix}}} callback jump() => {{ skin.stride(");
    let (line, column) = analysis::Source::new(&call).coordinates(call.len());
    let help = completion::signature_help(&call, (line, column), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "stride(phase: float, velocity: vector3d, seconds: float) -> CharacterStride3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn bone_names_are_scoped_to_the_selected_skeleton_and_jump_to_the_inline_declaration() {
    let root = workspace_fixture("skeleton-members");
    for (file, source) in [
        (
            "skeleton2d.xr",
            include_str!("../../../xrack/ui/skeleton2d.xr"),
        ),
        (
            "animation_action.xr",
            include_str!("../../../xrack/ui/animation_action.xr"),
        ),
        (
            "animation_layer3d.xr",
            include_str!("../../../xrack/ui/animation_layer3d.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    std::fs::write(
        root.join("robot.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,
        "scenes":[{"nodes":[0]}],"nodes":[{"name":"Drive","children":[1]},{"name":"Shoulder.L"}],
        "animations":[{"name":"Wave"}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("main.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"import { Skeleton2D as Rig, Bone2D as Bone, Joint2D } from "skeleton2d.xr";
        import { ActionBlend, AnimationAction } from "animation_action.xr";
        import { AnimationLayer3D as Layer } from "animation_layer3d.xr";
        component Test inherits Window {
            other := Rig { bones: [Bone { name: "Hand.R" }]; }
            pose := Rig {
                bones: [Bone { name: "Hand.L" }, Bone { name: "Hand" }, Bone { name: "Hand" }];
                MASK
            }
            CALL
        }"#;
    for (key, reference) in [
        ("MASK", r#"root-bone: "Ha|nd.L";"#),
        (
            "CALL",
            r#"out property <Joint2D> wrist <- pose.joint("Ha|nd.L");"#,
        ),
        (
            "CALL",
            r#"out property <int> key <- pose.index-of("Ha|nd.L");"#,
        ),
    ] {
        let marked = prefix
            .replace(key, reference)
            .replace("MASK", "")
            .replace("CALL", "");
        let choices = complete_in(&marked, Some(&workspace));
        assert_eq!(choices.len(), 1, "{choices:?}");
        assert_eq!(choices[0]["label"], "Hand.L");
        let plain = marked.replace('|', "");
        let target = plain.replacen("name: \"Hand.L\"", "name: \"|Hand.L\"", 1);
        assert_eq!(
            request_at("textDocument/definition", &uri, &marked, Some(&workspace)),
            location_at(&uri, &target, "Hand.L")
        );
    }
    for (fragment, label) in [
        (
            r#"a := Layer { source: @mesh-url("robot.gltf"); root-node: "Sho|"; }"#,
            "Shoulder.L",
        ),
        (
            r#"a := Layer { source: @mesh-url("robot.gltf"); clip-name: "Wa|"; }"#,
            "Wave",
        ),
        ("a := Layer { mode: ActionBlend::Add|; }", "Additive"),
        ("a := AnimationAction { cue-p| }", "cue-phase"),
        ("callback deform() => { pose.skin-p|; }", "skin-point"),
    ] {
        let input = prefix.replace("MASK", "").replace("CALL", fragment);
        let choices = complete_in(&input, Some(&workspace));
        assert!(
            choices.iter().any(|item| item["label"] == label),
            "{fragment}: {choices:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn leg_selectors_follow_the_actual_parent_and_open_rig_buffer() {
    let root = workspace_fixture("leg-completion");
    for (file, source) in [
        (
            "skeleton2d.xr",
            include_str!("../../../xrack/ui/skeleton2d.xr"),
        ),
        ("foot_ik.xr", include_str!("../../../xrack/ui/foot_ik.xr")),
        (
            "two_bone_ik.xr",
            include_str!("../../../xrack/ui/two_bone_ik.xr"),
        ),
        (
            "foot_plant.xr",
            include_str!("../../../xrack/ui/foot_plant.xr"),
        ),
        (
            "animation_action.xr",
            include_str!("../../../xrack/ui/animation_action.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let rig = r#"import { Skeleton2D as Bones, Bone2D, Joint2D } from "skeleton2d.xr";
        export component Doll inherits Rectangle {
            out property <[Joint2D]> animated <- rig.animated;
            rig := Bones { bones: [
                Bone2D { name: "Hip", parent: -1 }, Bone2D { name: "Knee", parent: 0 },
                Bone2D { name: "Boot", parent: 1 }, Bone2D { name: "Boot.Other", parent: 0 }
            ]; }
        }"#;
    std::fs::write(root.join("rig.xr"), rig.replace("Boot", "Saved")).unwrap();
    std::fs::write(root.join("rig.gltf"), r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Hip","children":[1,3]},{"name":"Knee","children":[2]},{"name":"Boot"},{"name":"Boot.Other"}]}"#).unwrap();
    let uri = workspace_file_uri(&root.join("main.xr"));
    let other = workspace_file_uri(&root.join("rig.xr"));
    let workspace =
        completion::Workspace::new(&uri, std::iter::once((other.as_str(), rig))).unwrap();
    let source = r#"import { FootIK2D as Leg, FootIK3D as Chain } from "foot_ik.xr";
        import { Doll as Player } from "rig.xr";
        component Test inherits Window {
            puppet := Player {}
            leg := Leg { animated <- puppet.animated; upper-bone: "Hip"; lower-bone: "Knee"; foot-bone: "Bo|ot"; }
            chain := Chain { source: @mesh-url("rig.gltf"); upper-node: "Hip"; lower-node: "Knee"; foot-node: "Boot"; }
        }"#;
    for marked in [
        source.to_owned(),
        source
            .replace("Bo|ot", "Boot")
            .replace("foot-node: \"Boot\"", "foot-node: \"Bo|ot\""),
        source
            .replace("Bo|ot", "Boot")
            .replace("lower-node: \"Knee\"", "lower-node: \"#1\"")
            .replace("foot-node: \"Boot\"", "foot-node: \"Bo|ot\""),
    ] {
        let items = complete_in(&marked, Some(&workspace));
        assert_eq!(items.len(), 1, "{marked}: {items:?}");
        assert_eq!(items[0]["label"], "Boot");
    }
    let definition = request_at("textDocument/definition", &uri, source, Some(&workspace));
    assert_eq!(
        definition,
        location_at(&other, &rig.replacen("Boot", "|Boot", 1), "Boot")
    );
    let wrong = source.replace("lower-bone: \"Knee\"", "lower-bone: \"Missing\"");
    assert!(complete_in(&wrong, Some(&workspace)).is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn retarget_joint_completion_uses_each_rig_and_skips_claimed_aliases() {
    let root = workspace_fixture("retarget-joints");
    std::fs::write(
        root.join("rig.xr"),
        include_str!("../../../xrack/ui/animation_retarget3d.xr"),
    )
    .unwrap();
    for (name, label) in [("scout", "Hand"), ("amber", "Paw")] {
        let value = serde_json::json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"name":"Spine","children":[1,2]},{"name":format!("{label}.A")},{"name":format!("{label}.B")}],
            "animations":[{"name":format!("{label} wave")}]
        });
        std::fs::write(root.join(format!("{name}.gltf")), value.to_string()).unwrap();
    }
    let uri = workspace_file_uri(&root.join("main.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r##"import { AnimationRetarget3D as Player, JointMap3D as Link } from "rig.xr";
        component App inherits Window {
            property <string> actor: @mesh-url("scout.gltf");
            other := MeshLoader3D { source: "amber.gltf"; }
            rig := Player {
                source <- root.actor; target-asset <- other.asset;
                clip-name: "CLIP";
                mapping: [
                    Link { source-node: "#1", target-node: "/Spine/Paw.A", translation-scale: 0 },
                    Link { source-node: "SOURCE", target-node: "TARGET", translation-scale: 0 },
                ];
            }
        }"##;
    for (field, prefix_text, name) in [
        ("SOURCE", "Ha|", "Hand.B"),
        ("TARGET", "Pa|", "Paw.B"),
        ("TARGET", "#|2", "#2"),
        ("CLIP", "Han|", "Hand wave"),
    ] {
        let input = prefix.replace(field, prefix_text);
        let choices = complete_in(&input, Some(&workspace));
        let labels: Vec<_> = choices.iter().filter_map(|i| i["label"].as_str()).collect();
        assert!(labels.contains(&name), "{field}: {labels:?}");
        assert!(
            !labels
                .iter()
                .any(|v| matches!(*v, "Paw.A" | "Hand.A" | "#1" | "Paw wave"))
        );
    }
    let missing = prefix.replace("TARGET", "Ha|");
    assert!(complete_in(&missing, Some(&workspace)).is_empty());
    let members = complete_in(
        &prefix.replace("clip-name: \"CLIP\";", "map|"),
        Some(&workspace),
    );
    assert!(members.iter().any(|item| item["label"] == "mapping"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn retarget_diagnostics_resolve_aliases_and_use_edited_gltf_nodes() {
    let root = workspace_fixture("retarget-diagnostics");
    std::fs::write(
        root.join("rig.xr"),
        include_str!("../../../xrack/ui/animation_retarget3d.xr"),
    )
    .unwrap();
    std::fs::write(root.join("left.gltf"), r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Body","children":[1,2]},{"name":"Arm","children":[3]},{"name":"Head"},{"name":"Wrist"}]}"#).unwrap();
    let right = r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Base","children":[1,2]},{"name":"Link","children":[3]},{"name":"Mask"},{"name":"Twist","children":[4]},{"name":"Paw"}]}"#;
    std::fs::write(root.join("right.gltf"), right.replace("Paw", "Old")).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let path = workspace_file_uri(&root.join("right.gltf"));
    let workspace =
        completion::Workspace::new(&uri, std::iter::once((path.as_str(), right))).unwrap();
    let sample = r#"import { AnimationRetarget3D as Rig, JointMap3D as Pair } from "rig.xr";
    component App inherits Window {
        adapter := Rig {
            source: @mesh-url("left.gltf"); target: @mesh-url("right.gltf");
            mapping: [
                Pair { source-node: "Wrist", target-node: "Paw", translation-scale: 0 },
                Pair { source-node: "Arm", target-node: "Link", translation-scale: 0 },
                Pair { source-node: "Body", target-node: "Base", translation-scale: 0 },
            ];
        }
    }"#;
    let check = |text: &str| workspace.retarget_diagnostics(text, &analysis::Source::new(text));
    assert!(check(sample).is_empty());
    for (label, message) in [
        ("Ghost", "Unknown"),
        ("#4", "already mapped"),
        ("Mask", "ancestors"),
    ] {
        let text = if label == "#4" {
            sample.replace("\"Link\"", "\"#4\"")
        } else {
            sample.replace("Paw", label)
        };
        let issues = check(&text);
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(
            issues[0]["message"].as_str().unwrap().contains(message),
            "{issues:?}"
        );
        assert_eq!(issues[0]["code"], "retarget-map");
        assert_eq!(issues[0]["severity"], 2);
        let at = text.find(label).unwrap();
        assert_eq!(
            issues[0]["range"],
            analysis::Source::new(&text).range(at, at + label.len())
        );
    }
    let dynamic = sample.replace("\"Paw\"", "root.joint");
    assert!(check(&dynamic).is_empty());
    let completions = complete_in(&sample.replace("Paw", "Pa|"), Some(&workspace));
    assert!(completions.iter().any(|item| item["label"] == "Paw"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn joint_map_protocol_tracks_utf16_ranges_and_rejects_stale_or_computed_rows() {
    let root = workspace_fixture("joint-map-protocol");
    std::fs::write(
        root.join("rig.xr"),
        include_str!("../../../xrack/ui/animation_retarget3d.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("rig.gltf"),
        r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Base","children":[1]},{"name":"Hand"}],"animations":[{"name":"Wave"}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("actor.xr"));
    let text = r#"import { AnimationRetarget3D as Player, JointMap3D as Link } from "rig.xr";
        component App inherits Window {
            property <string> rig: @mesh-url("rig.gltf");
            property <quaternion3d> axes: Quaternion3D.from-axis-angle(Vector3D.new(0,1,0),-90);
            first := Player {
                source <- root.rig; target <- root.rig; alignment <- root.axes;
                mapping: [/* 🎵 */ Link { source-node: "Hand", target-node: "Hand", translation-scale: 0.25 },];
            }
            second := Player { source <- root.rig; target <- root.rig; mapping <- second.by-name(); }
        }"#;
    let query = |id, version| json!({"jsonrpc":"2.0","id":id,"method":"xrack/jointMap","params":{"textDocument":{"uri":uri,"version":version}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":8,"languageId":"xrack","text":text}}}),
        query(2, 7),
        query(3, 8),
    ]);
    let response = |id: u64| &messages.iter().find(|m| m["id"] == id).unwrap()["result"];
    assert!(response(2).is_null());
    let maps = &response(3)["maps"];
    assert_eq!(maps[0]["label"], "App / first", "{maps:?}");
    assert_eq!(maps[0]["range"]["start"], json!({"line":4,"character":12}));
    assert_eq!(maps[1]["range"]["start"], json!({"line":8,"character":12}));
    assert_eq!(maps[0]["target"]["joints"][1]["parent"], 0);
    assert_eq!(maps[0]["source"]["clips"][0], "Wave");
    assert_eq!(maps[0]["alignment"]["values"][3], -90.);
    let row = &maps[0]["mapping"]["rows"][0];
    let begin = text.find("\"Hand\"").unwrap();
    assert_eq!(
        row["source"]["range"],
        analysis::Source::new(text).range(begin, begin + 6)
    );
    assert_eq!(row["scale"]["value"], 0.25);
    assert!(row["comma"].is_object());
    assert!(maps[1]["error"].is_string());
    assert!(maps[1]["mapping"].is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn graph_editor_reads_aliased_tables_guards_and_state_calls_in_one_version() {
    let root = workspace_fixture("animation-graph-editor");
    std::fs::write(
        root.join("animation_graph.xr"),
        include_str!("../../../xrack/ui/animation_graph.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("graph.xr"));
    let text = r#"import { GameAnimationGraph as Flow, AnimationState as Pose, AnimationTransition as Edge, AnimationTransitionOn as When } from "animation_graph.xr";
    export component App inherits Window {
        machine := Flow {
            states: [/* 🧭 */ Pose { id:"walk", rate:-1.5, looping:true, clip:root.run },];
            transitions <- [
                Edge { from:"", to:"walk", enabled:root.ready(1,2) && !root.paused, priority:-9007199254740999, blend:0.1, on: When::Signal("ready") },
                Edge { from:"walk", to:"walk", enabled:true, priority:0, blend:0, on: When::Finished },
            ];
        }
        callback go() => { machine.start("walk"); other.start("walk"); another.machine.start("walk"); }
        other := Flow { states <- root.dynamic; transitions: []; }
    }
    export component Other inherits Window { callback tick() => { machine.start("walk"); } }"#;
    let query = |id, version| json!({"jsonrpc":"2.0","id":id,"method":"xrack/animationGraph","params":{"textDocument":{"uri":uri,"version":version}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":2,"languageId":"xrack","text":text}}}),
        query(2, 1),
        query(3, 2),
    ]);
    let reply = |id| &messages.iter().find(|m| m["id"] == id).unwrap()["result"];
    assert!(reply(2).is_null());
    let graphs = &reply(3)["graphs"];
    let graph = &graphs[0];
    assert_eq!(graph["label"], "App / machine", "{graphs:?}");
    assert_eq!(graph["range"]["start"], json!({"line":2,"character":8}));
    let state = &graph["states"]["rows"][0]["fields"];
    assert_eq!(state["rate"]["value"], -1.5);
    assert!(state["clip"]["value"].is_null());
    assert_eq!(
        state["id"]["range"]["start"]["character"],
        text.lines()
            .nth(3)
            .unwrap()
            .split("\"walk\"")
            .next()
            .unwrap()
            .encode_utf16()
            .count()
    );
    let edges = &graph["transitions"]["rows"];
    assert_eq!(
        edges[0]["fields"]["enabled"]["expected"],
        "root.ready(1,2) && !root.paused"
    );
    assert_eq!(edges[0]["fields"]["priority"]["value"], "-9007199254740999");
    assert_eq!(edges[0]["fields"]["on"]["value"]["signal"], "ready");
    assert_eq!(edges[1]["fields"]["on"]["value"]["kind"], "finished");
    assert_eq!(graph["references"].as_array().unwrap().len(), 1);
    assert!(graphs[1]["error"].is_string());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn animation_graph_literal_completion_and_definition_stay_on_the_selected_machine() {
    let root = workspace_fixture("animation-graph-options");
    std::fs::write(
        root.join("animation_graph.xr"),
        include_str!("../../../xrack/ui/animation_graph.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("stage.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let text = r#"import { GameAnimationGraph as Graph, AnimationState as Pose, AnimationTransition as Edge, AnimationTransitionOn as When } from "animation_graph.xr";
component App inherits Window {
    moves := Graph {
        states: [Pose { id:"rest", clip:"Idle", looping:true, rate:1 },Pose { id:"run", clip:"Run", looping:true, rate:1 }];
        transitions <- [
            Edge { from:"rest", to:"run", on:When::Signal("move"), enabled:true, priority:1, blend:0 },
            Edge { from:"", to:"run", on:When::Signal("move"), enabled:true, priority:0, blend:0 },
        ];
    }
    other := Graph { states:[Pose { id:"foreign", clip:"Idle", looping:true, rate:1 }]; }
    callback test() => { moves.start("rest"); }
}"#;
    let edit = |call: &str| text.replace(r#"moves.start("rest")"#, call);
    let options = |draft: &str| {
        complete_in(draft, Some(&workspace))
            .iter()
            .map(|v| v["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(options(&edit(r#"moves.named("r|")"#)), ["rest", "run"]);
    assert_eq!(options(&edit(r#"other.start("|")"#)), ["foreign"]);
    assert_eq!(
        options(
            &text
                .replace(r#"to:"run""#, r#"to:"r|u""#)
                .replacen("r|u", "run", 1)
        ),
        ["rest", "run"]
    );
    assert_eq!(options(&edit(r#"moves.signal("m|")"#)), ["move"]);
    assert!(options(&edit(r#"moves.signal("m|" + "ove")"#)).is_empty());
    let draft = edit(r#"moves.signal("")"#);
    let at = draft.rfind("\"\"").unwrap() + 1;
    assert_eq!(
        completion_items(
            &draft,
            &json!({"context":{"triggerKind":2,"triggerCharacter":"\""}}),
            analysis::Source::new(&draft).coordinates(at),
            Some(&workspace),
            |_, _| vec![]
        )[0]["label"],
        "move"
    );
    let site = location_at(&uri, &text.replace(r#"id:"rest""#, r#"id:"|rest""#), "rest");
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &edit(r#"moves.start("re|st")"#),
            Some(&workspace)
        ),
        site
    );
    let sites = request_at(
        "textDocument/definition",
        &uri,
        &edit(r#"moves.signal("mo|ve")"#),
        Some(&workspace),
    );
    assert_eq!(sites.as_array().unwrap().len(), 2);
    let open = format!(
        "{}moves.start(\"ru|",
        text.split("moves.start").next().unwrap()
    );
    assert_eq!(
        complete_in(&open, Some(&workspace))[0]["textEdit"]["newText"],
        "run\""
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ik_timeline_rejects_stale_edits_and_preserves_computed_targets() {
    let root = workspace_fixture("ik-timeline");
    for (name, source) in [
        ("ik_track.xr", include_str!("../../../xrack/ui/ik_track.xr")),
        (
            "two_bone_ik.xr",
            include_str!("../../../xrack/ui/two_bone_ik.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("game.xr"));
    let text = r#"import { IKTrack3D as Arm, IKTrack2D as Leg, IKKey2D, IKKey3D as K, IKCurve as Ease } from "ik_track.xr";
import { TwoBoneIK2D as Direct } from "two_bone_ik.xr";
export component Game inherits Window {
    private property <point2d> goal: Point2D.new(112px, 79px);
    hand := Arm { keys: [
        K { time:0, target:Point3D.new(1, -2, 3.1), bend-direction:Vector3D.new(0,1,0), curve:Ease::Smooth, event:"✋" },
        K { time:1, target:root.goal3, bend-direction:Vector3D.new(1,/* keep */0,0), curve:Ease::Linear, event:"" },
    ]; }
    foot := Leg { keys <- [IKKey2D { time: 0, target: Point2D.new(-20px, 90px), clockwise: false, curve:Ease::Hold, event:"" }]; }
    marker := Direct { target <- root.goal; }
    other := Arm { keys <- root.motion; }
}"#;
    let query = |id, version| json!({"jsonrpc":"2.0","id":id,"method":"xrack/ikTimeline","params":{"textDocument":{"uri":uri,"version":version}}});
    let answers = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":5,"languageId":"xrack","text":text}}}),
        query(2, 4),
        query(3, 5),
    ]);
    let reply = |id| &answers.iter().find(|m| m["id"] == id).unwrap()["result"];
    assert!(reply(2).is_null());
    let rigs = &reply(3)["rigs"];
    assert_eq!(rigs[0]["id"], "hand", "{rigs:?}");
    assert_eq!(rigs[0]["curve"], "Ease");
    assert_eq!(rigs[0]["keys"]["kind"], "K");
    let rows = &rigs[0]["keys"]["rows"];
    assert_eq!(rows[0]["fields"]["target"]["value"], json!([1., -2., 3.1]));
    assert_eq!(rows[0]["fields"]["curve"]["value"], "Smooth");
    assert!(rows[1]["fields"]["target"]["value"].is_null());
    assert_eq!(rows[1]["fields"]["bend-direction"]["comment"], true);
    assert_eq!(rigs[1]["keys"]["binding"]["expected"], "<-");
    assert_eq!(
        rigs[1]["keys"]["rows"][0]["fields"]["target"]["value"],
        json!([-20., 90.])
    );
    assert_eq!(
        rigs[2]["fields"]["target"]["expected"],
        "Point2D.new(112px, 79px)"
    );
    assert_eq!(
        rigs[2]["fields"]["target"]["preview"]["expected"],
        "root.goal"
    );
    assert!(rigs[3]["error"].is_string());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn animation_sequence_completes_imports_steps_handlers_and_sampling() {
    let root = workspace_fixture("animation-sequence");
    for (file, source) in [
        (
            "animation_sequence.xr",
            include_str!("../../../xrack/ui/animation_sequence.xr"),
        ),
        (
            "property_animation.xr",
            include_str!("../../../xrack/ui/property_animation.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let header = r#"import { AnimationSequence as Sequence, AnimationStep as Step, SpringCurve } from "animation_sequence.xr";
        export component Demo inherits Window {"#;
    for (body, label) in [
        ("motion := Sequence { steps: [Step::Sta|]; }", "Stagger"),
        ("motion := Sequence { cue-re| }", "cue-reached"),
        ("motion := Sequence { auto-cl| }", "auto-clock"),
        ("spring := SpringCurve { stiff| }", "stiffness"),
        (
            "motion := Sequence {} Button { clicked => { motion.rev| } }",
            "reverse",
        ),
        (
            "motion := Sequence {} property <float> t <- motion.item-pr|;",
            "item-progress",
        ),
    ] {
        let items = complete_in(&format!("{header} {body} }}"), Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{body}: {items:?}"
        );
    }
    let source = format!(
        r#"{header} motion := Sequence {{}} property <float> p <- motion.item-progress("deal", "#
    );
    let help = completion::signature_help(
        &source,
        (1, source.lines().last().unwrap().len()),
        Some(&workspace),
    );
    assert_eq!(
        help["signatures"][0]["label"],
        "item-progress(name: string, index: int) -> float"
    );
    assert_eq!(help["activeParameter"], 1);
    let marked = format!(
        r#"{header}
        motion := Sequence {{ steps: [Step::Stagger {{ name: "deal", count: 3, duration: 0.5, interval: 0.1 }}]; }}
        out property <float> p <- motion.item-pro|gress("deal", 1);
    }}"#
    );
    let text = marked.replace('|', "");
    let result = analysis::analyze(&uri, &text, Some(&workspace));
    assert!(
        result.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        result.diagnostics
    );
    let definition = request_at("textDocument/definition", &uri, &marked, Some(&workspace));
    assert_eq!(
        definition["uri"],
        workspace_file_uri(&root.join("animation_sequence.xr"))
    );
    let invalid = text.replace(r#""deal", 1"#, r#""deal", false"#);
    let errors = analysis::analyze(&uri, &invalid, Some(&workspace)).diagnostics;
    assert!(
        errors
            .values()
            .flatten()
            .any(|error| error["message"].as_str().is_some_and(|s| s.contains("int"))),
        "{errors:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn property_curve_editor_tracks_clocks_aliases_guards_and_versions() {
    let root = workspace_fixture("property-editor");
    for (file, source) in [
        (
            "property_animation.xr",
            include_str!("../../../xrack/ui/property_animation.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("main.xr"));
    let text = r#"import { AnimationTimeline as Clock, AnimationCue as Mark, FloatTrack as Track,
        CurveKey as K, TrackCurve as Mode, FloatMixer as Bus, FloatLayer as L, TrackBlend as Blend } from "property_animation.xr";
export component WindowA inherits Window {
    motion := Clock { duration: 2; cues: [Mark { time: 0.3, name: "fly" }]; }
    other := Clock { duration:2; }
    tilt := Track { time <- motion.time;
        keys: [/* 🪐 */ K {time:0, value:2.5, curve:Mode::Cubic, incoming: -2, outgoing: root.tangent}]; }
    dynamic := Track { time <- motion.time; keys <- root.keys; }
    skip := Track { time <- motion.time * 2; keys: []; }
    height-track := Track { time <- other.time; keys: []; }
    bus := Bus { layers <- [L {name:"a", value:tilt.value, mode:Blend::Additive, weight:0.7, enabled:root.enabled}] ; }
}
export component WindowB inherits Window {
    motion := Clock {duration:1;}
    b := Track { time <- motion.time; keys: []; }
}"#;
    let query = |id, version| json!({"jsonrpc":"2.0","id":id,"method":"xrack/curves","params":{"textDocument":{"uri":uri,"version":version}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":7,"languageId":"xrack","text":text}}}),
        query(2, 6),
        query(3, 7),
    ]);
    let reply = |id| &messages.iter().find(|m| m["id"] == id).unwrap()["result"];
    assert!(reply(2).is_null());
    let list = &reply(3)["timelines"];
    assert_eq!(list.as_array().unwrap().len(), 3, "{list:?}");
    let group = &list[0];
    assert_eq!(group["tracks"].as_array().unwrap().len(), 2);
    let track = &group["tracks"][0];
    assert_eq!(track["id"], "tilt");
    assert_eq!(track["table"]["kind"], "K");
    assert_eq!(group["curve"], "Mode");
    assert_eq!(group["blend"], "Blend");
    let key = &track["table"]["rows"][0]["fields"];
    assert_eq!(key["curve"]["value"], "Cubic");
    assert_eq!(key["incoming"]["value"], -2.);
    assert!(key["outgoing"]["value"].is_null());
    let line = text.lines().nth(6).unwrap();
    assert_eq!(
        key["value"]["range"]["start"]["character"],
        line.split("2.5").next().unwrap().encode_utf16().count()
    );
    assert!(group["tracks"][1]["table"].is_null());
    let layer = &group["mixers"][0]["table"]["rows"][0]["fields"];
    assert_eq!(layer["mode"]["value"], "Additive");
    assert_eq!(layer["enabled"]["expected"], "root.enabled");
    assert!(layer["enabled"]["value"].is_null());
    assert_eq!(group["cues"]["rows"][0]["fields"]["name"]["value"], "fly");
    assert_eq!(list[1]["tracks"][0]["id"], "height-track");
    assert_eq!(list[2]["tracks"][0]["id"], "b");
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (snippet, label) in [
        ("a := Clock { cue-rea| }", "cue-reached"),
        ("a := Track { keys: [K { outgo| }]; }", "outgoing"),
        ("a := Bus { layers: [L { wei| }]; }", "weight"),
        ("property <Mode> curve: Mode::Cu|;", "Cubic"),
        ("a := Track {} property <float> f <- a.sam|;", "sample"),
        (
            "a := Bus {} property <int> f <- a.active-l|;",
            "active-layers",
        ),
    ] {
        let draft = format!(
            "{}component Demo inherits Window {{ {snippet} }}",
            text.split("export component").next().unwrap()
        );
        let results = complete_in(&draft, Some(&workspace));
        assert!(
            results.iter().any(|r| r["label"] == label),
            "{draft}: {results:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn clip_sequences_resolve_an_unsaved_library_by_alias_and_scope() {
    let root = workspace_fixture("clip-sequences");
    for (file, source) in [
        (
            "animation_clips.xr",
            include_str!("../../../xrack/ui/animation_clips.xr"),
        ),
        (
            "property_animation.xr",
            include_str!("../../../xrack/ui/property_animation.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("main.xr"));
    let library = workspace_file_uri(&root.join("library.xr"));
    let catalog = r#"import { AnimationClip as Motion, ClipChannel as Axis } from "animation_clips.xr";
        export component Moves inherits Object {
            out property <[Motion]> data: [
                Motion { name:"Hop", duration:2, channels:[Axis { name:"lift", keys:[] }], cues:[] },
                Motion { name:"Bow", duration:1, channels:[Axis { name:"lift", keys:[] },Axis { name:"bend", keys:[] }], cues:[] },
            ];
        }"#;
    std::fs::write(root.join("library.xr"), catalog.replace("Hop", "Saved")).unwrap();
    let workspace =
        completion::Workspace::new(&uri, std::iter::once((library.as_str(), catalog))).unwrap();
    let text = r#"import { ClipSequence as Sequence, ClipSegment as Take, ClipTrack as Track } from "animation_clips.xr";
        import { Moves as Deck } from "library.xr";
        export component Stage inherits Window {
            library := Deck {}
            animation := Sequence {
                clips <- library.data;
                segments: [Take {clip:"Hop", from:0, to:2, speed:1, overlap:0}];
            }
            arm := Track { pose <- animation.sample(0.5); channel:"lift"; }
        }"#;
    let options = |draft: &str| {
        complete_in(draft, Some(&workspace))
            .iter()
            .map(|v| v["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(options(&text.replace("Hop", "|")), ["Hop", "Bow"]);
    assert_eq!(options(&text.replace("lift", "|")), ["lift", "bend"]);
    assert_eq!(options(&text.replace("Hop", "Ho|")), ["Hop"]);
    let partial = format!("{}Ho|", text.split("Hop").next().unwrap());
    assert_eq!(
        complete_in(&partial, Some(&workspace))[0]["textEdit"]["newText"],
        "Hop\""
    );
    let auto = text.replace("Hop", "");
    let at = auto.find("clip:\"\"").unwrap() + 6;
    assert_eq!(
        completion_items(
            &auto,
            &json!({"context":{"triggerKind":2,"triggerCharacter":"\""}}),
            analysis::Source::new(&auto).coordinates(at),
            Some(&workspace),
            |_, _| vec![]
        )[0]["label"],
        "Hop"
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &text.replace("Hop", "H|op"),
            Some(&workspace)
        ),
        location_at(&library, &catalog.replace("Hop", "|Hop"), "Hop")
    );
    let list = request_at(
        "textDocument/definition",
        &uri,
        &text.replace("lift", "li|ft"),
        Some(&workspace),
    );
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(workspace.clip_diagnostics(text).is_empty());
    for draft in [
        text.replace("Hop", "Saved"),
        text.replace("speed:1", "speed:0"),
        text.replace("overlap:0", "overlap:0.1"),
        text.replace("to:2", "to:3"),
    ] {
        assert_eq!(
            workspace.clip_diagnostics(&draft)[0]["code"],
            "clip-sequence"
        );
    }
    let q = |id, version| json!({"jsonrpc":"2.0","id":id,"method":"xrack/clipSequences","params":{"textDocument":{"uri":uri,"version":version}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":library,"version":3,"languageId":"xrack","text":catalog}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":8,"languageId":"xrack","text":text}}}),
        q(2, 7),
        q(3, 8),
    ]);
    let reply = |id| &messages.iter().find(|m| m["id"] == id).unwrap()["result"];
    assert!(reply(2).is_null());
    let group = &reply(3)["sequences"][0];
    assert_eq!(group["library"]["clips"][0]["name"], "Hop");
    assert_eq!(group["library"]["uri"], library);
    assert_eq!(group["segments"]["kind"], "Take");
    assert_eq!(
        group["segments"]["rows"][0]["fields"]["speed"]["value"],
        1.0
    );
    std::fs::remove_dir_all(root).unwrap();
}
