use super::*;

#[test]
fn animation_player_module_completes_clip_properties_and_controls() {
    let root = workspace_fixture("animation3d-module-completion");
    std::fs::write(
        root.join("biped_gait.xr"),
        include_str!("../../../xrack/ui/biped_gait.xr"),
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
