use super::*;

#[test]
fn campaign_module_completes_level_types_and_ticketed_events() {
    let root = workspace_fixture("campaign-module-completion");
    std::fs::write(
        root.join("campaign.xr"),
        include_str!("../../../xrack/ui/campaign.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameLe| } from "campaign.xr"; component App inherits Window {}"#,
            "GameLevel",
        ),
        (
            r#"import { GameLevelReq| } from "campaign.xr"; component App inherits Window {}"#,
            "GameLevelRequirement",
        ),
        (
            r#"import { GameLevelRequirement as Gate } from "campaign.xr"; component App inherits Window { property <Gate> gate; property <string> needed <- root.gate.pre|; }"#,
            "prerequisite",
        ),
        (
            r#"import { GameCampaign as Flow } from "campaign.xr"; component App inherits Window { flow := Flow {} property <string> next <- flow.next-le|; }"#,
            "next-level",
        ),
        (
            r#"import { GameCampaign as Flow } from "campaign.xr"; component App inherits Window { Flow { enter| } }"#,
            "entered",
        ),
        (
            r#"import { GameCampaign as Flow } from "campaign.xr"; component App inherits Window { Flow { level-cl| } }"#,
            "level-cleared",
        ),
        (
            r#"import { GameCampaign as Flow } from "campaign.xr"; component App inherits Window { flow := Flow {} Button { clicked => { flow.comple| } } }"#,
            "complete",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_save_module_completes_sections_and_codecs() {
    let root = workspace_fixture("game-save-completion");
    for (file, source) in [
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
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSaveSec| } from "game_save.xr"; component App inherits Window {}"#,
            "GameSaveSection",
        ),
        (
            r#"import { GameSaveCodec as Save } from "game_save.xr"; component App inherits Window { save := Save {} Button { clicked => { save.decode-in| } } }"#,
            "decode-inventory",
        ),
        (
            r#"import { GameSaveCodec as Save } from "game_save.xr"; component App inherits Window { save := Save {} Button { clicked => { let bundle = save.decode([]); debug(bundle.val|); } } }"#,
            "valid",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSaveCodec as Save } from "game_save.xr"; component App inherits Window { save := Save {} go := Button { clicked => { save.encode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "encode(sections: [GameSaveSection]) -> [string]"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn dialogue_module_completes_options_events_and_ticketed_signatures() {
    let root = workspace_fixture("game-dialogue-completion");
    std::fs::write(
        root.join("dialogue.xr"),
        include_str!("../../../xrack/ui/dialogue.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { DialogueCho| } from "dialogue.xr"; component App inherits Window {}"#,
            "DialogueChoice",
        ),
        (
            r#"import { DialogueResult as Result } from "dialogue.xr"; component App inherits Window { property <Result> state: Result::NeedsCh|; }"#,
            "NeedsChoice",
        ),
        (
            r#"import { GameDialogue as Talk } from "dialogue.xr"; component App inherits Window { Talk { transitioned(change) => { debug(change.act|); } } }"#,
            "action",
        ),
        (
            r#"import { GameDialogue as Talk } from "dialogue.xr"; component App inherits Window { talk := Talk {} Button { clicked => { talk.choo| } } }"#,
            "choose",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameDialogue as Talk } from "dialogue.xr"; component App inherits Window { talk := Talk {} go := Button { clicked => { talk.choose("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "choose(ticket: int, id: string) -> DialogueResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn objectives_module_completes_events_states_and_record_signature() {
    let root = workspace_fixture("game-objectives-completion");
    std::fs::write(
        root.join("objectives.xr"),
        include_str!("../../../xrack/ui/objectives.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ObjectiveDef| } from "objectives.xr"; component App inherits Window {}"#,
            "ObjectiveDefinition",
        ),
        (
            r#"import { ObjectiveState as Status } from "objectives.xr"; component App inherits Window { property <Status> state: Status::Act|; }"#,
            "Active",
        ),
        (
            r#"import { GameObjectives as Quest } from "objectives.xr"; component App inherits Window { log := Quest {} Button { clicked => { log.recor| } } }"#,
            "record",
        ),
        (
            r#"import { GameObjectives as Quest } from "objectives.xr"; component App inherits Window { Quest { recorded(progress) => { debug(progress.tar|); } } }"#,
            "target",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameObjectives as Quest } from "objectives.xr"; component App inherits Window { log := Quest {} go := Button { clicked => { log.record("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        signature.contains("ticket: int") && signature.contains("key: string"),
        "{help}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn inventory_module_completes_stack_types_results_and_exchange_signature() {
    let root = workspace_fixture("game-inventory-completion");
    std::fs::write(
        root.join("inventory.xr"),
        include_str!("../../../xrack/ui/inventory.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { InventorySt| } from "inventory.xr"; component App inherits Window {}"#,
            "InventoryStack",
        ),
        (
            r#"import { InventoryResult as Result } from "inventory.xr"; component App inherits Window { property <Result> status: Result::NoSp|; }"#,
            "NoSpace",
        ),
        (
            r#"import { GameInventory as Pack } from "inventory.xr"; component App inherits Window { pack := Pack {} Button { clicked => { pack.exch| } } }"#,
            "exchange",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameInventory as Pack } from "inventory.xr"; component App inherits Window { pack := Pack {} go := Button { clicked => { pack.exchange("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        signature.contains("costs: [InventoryStack]")
            && signature.contains("rewards: [InventoryStack]"),
        "{help}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn checkpoints_module_completes_snapshot_types_and_restore_callbacks() {
    let root = workspace_fixture("checkpoints-module-completion");
    std::fs::write(
        root.join("checkpoints.xr"),
        include_str!("../../../xrack/ui/checkpoints.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { CheckpointSnap| } from "checkpoints.xr"; component App inherits Window {}"#,
            "CheckpointSnapshot",
        ),
        (
            r#"import { CheckpointSpawn as Spawn } from "checkpoints.xr"; component App inherits Window { property <Spawn> start: Spawn::At3|; }"#,
            "At3D",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { Save { restore| } }"#,
            "restored",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { save := Save {} Button { clicked => { save.cap| } } }"#,
            "capture",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { save := Save {} Button { clicked => { save.save-st| } } }"#,
            "save-state",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { save := Save {} Button { clicked => { save.load-st| } } }"#,
            "load-state",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}
