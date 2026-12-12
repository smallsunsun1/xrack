use super::*;

#[test]
fn replay_archive_completes_document_and_decode_signature() {
    let root = workspace_fixture("replay-archive");
    for (name, source) in [
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
        (
            "command_replay.xr",
            include_str!("../../../xrack/ui/command_replay.xr"),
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
        (
            "replay_archive.xr",
            include_str!("../../../xrack/ui/replay_archive.xr"),
        ),
        (
            "replay_audit.xr",
            include_str!("../../../xrack/ui/replay_audit.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameReplayArchiveCo| } from "replay_archive.xr"; component App inherits Window {}"#,
            "GameReplayArchiveCodec",
        ),
        (
            r#"import { ReplayArchiveDocument } from "replay_archive.xr"; component App inherits Window { property <ReplayArchiveDocument> result; property <int> ticks <- root.result.archive.tape.tic|; }"#,
            "ticks",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameReplayArchiveCodec as Archive } from "replay_archive.xr"; component App inherits Window { file := Archive {} Button { clicked => { file.decode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode(tokens: [string]) -> ReplayArchiveDocument"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn replay_audit_completes_status_field_and_verify_signature() {
    let root = workspace_fixture("replay-audit");
    for (name, source) in [
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
        (
            "replay_audit.xr",
            include_str!("../../../xrack/ui/replay_audit.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameReplayAu| } from "replay_audit.xr"; component App inherits Window {}"#,
            "GameReplayAudit",
        ),
        (
            r#"import { ReplayDifferenceKind } from "replay_audit.xr"; component App inherits Window { property <ReplayDifferenceKind> issue: ReplayDifferenceKind::ChangedFi|; }"#,
            "ChangedField",
        ),
        (
            r#"import { GameReplayAudit } from "replay_audit.xr"; component App inherits Window { audit := GameReplayAudit { diver| } }"#,
            "diverged",
        ),
        (
            r#"import { GameReplayAudit } from "replay_audit.xr"; component App inherits Window { audit := GameReplayAudit {} property <string> key <- audit.difference.ke|; }"#,
            "key",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameReplayAudit as Audit } from "replay_audit.xr"; component App inherits Window { audit := Audit {} Button { clicked => { audit.verify("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "verify(tick: int, fields: [CheckpointField]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn command_replay_module_completes_payloads_simulation_flags_and_snapshot_signatures() {
    let root = workspace_fixture("game-command-replay-completion");
    std::fs::write(
        root.join("command_replay.xr"),
        include_str!("../../../xrack/ui/command_replay.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCommandCo| } from "command_replay.xr"; component App inherits Window {}"#,
            "GameCommandCodec",
        ),
        (
            r#"component App inherits Window { property <[string]> lines <- Strings.sp|; }"#,
            "split",
        ),
        (
            r#"component App inherits Window { property <string> joined <- Strings.jo|; }"#,
            "join",
        ),
        (
            r#"import { GameCommandR| } from "command_replay.xr"; component App inherits Window {}"#,
            "GameCommandReplay",
        ),
        (
            r#"import { GameCommandValue } from "command_replay.xr"; component App inherits Window { property <GameCommandValue> where: GameCommandValue::At3|; }"#,
            "At3D",
        ),
        (
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { tape.bra|; } } }"#,
            "branch",
        ),
        (
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { let frame = tape.step(); debug(frame.simu|); } } }"#,
            "simulate",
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
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { tape.load("#,
            "load(tape: GameCommandTape) -> bool",
        ),
        (
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { tape.branch("#,
            "branch() -> bool",
        ),
        (
            r#"import { GameCommandCodec as Codec } from "command_replay.xr"; component App inherits Window { codec := Codec {} Button { clicked => { codec.decode("#,
            "decode(text: string) -> GameCommandDocument",
        ),
        (
            r#"component App inherits Window { property <string> joined <- Strings.join("#,
            "Strings.join(fields: [string], separator: string) -> string",
        ),
    ] {
        let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected, "{source}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn checkpoint_replay_offers_typed_recording_and_command_hooks() {
    let root = workspace_fixture("checkpoint-replay");
    for (name, text) in [
        (
            "checkpoint_replay.xr",
            include_str!("../../../xrack/ui/checkpoint_replay.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../../xrack/ui/checkpoints.xr"),
        ),
        (
            "command_replay.xr",
            include_str!("../../../xrack/ui/command_replay.xr"),
        ),
        (
            "replay_archive.xr",
            include_str!("../../../xrack/ui/replay_archive.xr"),
        ),
        (
            "replay_audit.xr",
            include_str!("../../../xrack/ui/replay_audit.xr"),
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
        std::fs::write(root.join(name), text).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCheckpointRep| } from "checkpoint_replay.xr"; component App inherits Window {}"#,
            "GameCheckpointReplay",
        ),
        (
            r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay { restore-st| } }"#,
            "restore-start",
        ),
        (
            r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay { apply-command(command) => { let type = command.na|; false } } }"#,
            "name",
        ),
        (
            r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay {} callback play() => { replay.resume-r|; } }"#,
            "resume-replay",
        ),
        (
            r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay {} callback jump() => { replay.se|; } }"#,
            "seek",
        ),
        (
            r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay {} callback fork() => { replay.bra|; } }"#,
            "branch",
        ),
        (
            r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay {} out property <int> end <- replay.end-b|; }"#,
            "end-boundary",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay {} callback load() => { replay.import-replay("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "import-replay(tokens: [string]) -> bool"
    );
    let source = r#"import { GameCheckpointReplay as Replay } from "checkpoint_replay.xr"; component App inherits Window { replay := Replay {} callback jump() => { replay.seek("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "seek(target: int) -> bool");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn replay_module_completes_typed_tapes_and_the_advance_signature() {
    let root = workspace_fixture("replay-module-completion");
    std::fs::write(
        root.join("replay.xr"),
        include_str!("../../../xrack/ui/replay.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GamepadBut| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadButtons",
        ),
        (
            r#"import { GamepadButtons as Pad } from "replay.xr"; component App inherits Window { property <int> south <- Pad.sou|; }"#,
            "south",
        ),
        (
            r#"import { GamepadInputMap| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadInputMapper",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad { move| } }"#,
            "movement-mode",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.configure-but| } } }"#,
            "configure-buttons",
        ),
        (
            r#"import { GamepadProfi| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadProfile",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} property <float> dz <- pad.active-profile.dead-zo|; }"#,
            "dead-zone",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.load-prof| } } }"#,
            "load-profile",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.begin-reb| } } }"#,
            "begin-rebind",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad { button-reb| } }"#,
            "button-rebound",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} property <int> conflict <- pad.conflicting-bu|; }"#,
            "conflicting-button",
        ),
        (
            r#"import { GamepadPlayerRou| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadPlayerRouter",
        ),
        (
            r#"import { GamepadPlayerRouter as Slots } from "replay.xr"; component App inherits Window { slots := Slots { player-inp| } }"#,
            "player-input",
        ),
        (
            r#"import { GamepadPlayerRouter as Slots } from "replay.xr"; component App inherits Window { slots := Slots {} property <int> p <- slots.device-fo|; }"#,
            "device-for",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.cons| } } }"#,
            "consume",
        ),
        (
            r#"import { GameInputMix| } from "replay.xr"; component App inherits Window {}"#,
            "GameInputMixer",
        ),
        (
            r#"import { GameInputMixer as Input } from "replay.xr"; component App inherits Window { input := Input {} Button { clicked => { input.submi| } } }"#,
            "submit",
        ),
        (
            r#"import { GameInputMixer as Input } from "replay.xr"; component App inherits Window { input := Input {} property <string> axis <- input.movement-so|; }"#,
            "movement-source",
        ),
        (
            r#"import { GameRepl| } from "replay.xr"; component App inherits Window {}"#,
            "GameReplay",
        ),
        (
            r#"import { GameInputFra| } from "replay.xr"; component App inherits Window {}"#,
            "GameInputFrame",
        ),
        (
            r#"import { GameReplay as Tape } from "replay.xr"; component App inherits Window { Tape { steps-per-s| } }"#,
            "steps-per-second",
        ),
        (
            r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.adva| } } }"#,
            "advance",
        ),
        (
            r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.pau| } } }"#,
            "pause",
        ),
        (
            r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.ste| } } }"#,
            "step",
        ),
        (
            r#"import { GameReplayRun } from "replay.xr"; component App inherits Window { property <GameReplayRun> run: GameReplayRun { inp| }; }"#,
            "input",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        signature.contains("GameInputFrame") && signature.contains("GameReplaySample"),
        "{help:?}"
    );
    let source = r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.configure-buttons("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("[GamepadButtonBinding]"), "{help:?}");
    let source = r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.configure-profile("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("profile: GamepadProfile"), "{help:?}");
    let source = r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.begin-rebind("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("action: int"), "{help:?}");
    let source = r#"import { GamepadPlayerRouter as Slots } from "replay.xr"; component App inherits Window { slots := Slots {} Button { clicked => { slots.submit-gamepad("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("snapshot: GamepadSnapshot"), "{help:?}");
    std::fs::remove_dir_all(root).unwrap();
}
