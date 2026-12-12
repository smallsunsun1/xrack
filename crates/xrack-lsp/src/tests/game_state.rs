use super::*;

#[test]
fn game_interaction_completes_aims_targets_and_an_activation_signature() {
    let root = workspace_fixture("game-interaction");
    std::fs::write(
        root.join("interaction.xr"),
        include_str!("../../../xrack/ui/interaction.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameIntera| } from "interaction.xr"; component App inherits Window {}"#,
            "GameInteraction",
        ),
        (
            r#"import { GameInteraction as Use } from "interaction.xr"; component App inherits Window { Use { field-of-v| } }"#,
            "field-of-view",
        ),
        (
            r#"import { InteractionAim } from "interaction.xr"; component App inherits Window { property <InteractionAim> aim: InteractionAim::In3|; }"#,
            "In3D",
        ),
        (
            r#"import { GameInteraction } from "interaction.xr"; component App inherits Window { use := GameInteraction {} Button { clicked => { debug(use.target.hold-t|); } } }"#,
            "hold-time",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameInteraction as Use } from "interaction.xr"; component App inherits Window { picker := Use {} Button { clicked => { picker.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance(seconds: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_abilities_complete_targets_cast_fields_and_use_signature() {
    let root = workspace_fixture("game-abilities");
    std::fs::write(
        root.join("abilities.xr"),
        include_str!("../../../xrack/ui/abilities.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAbil| } from "abilities.xr"; component App inherits Window {}"#,
            "GameAbilities",
        ),
        (
            r#"import { AbilityTarget as Target } from "abilities.xr"; component App inherits Window { property <Target> aim: Target::At3|; }"#,
            "At3D",
        ),
        (
            r#"import { GameAbilities as Skills } from "abilities.xr"; component App inherits Window { book := Skills {} property <int> time <- book.casting.rem|; }"#,
            "remaining",
        ),
        (
            r#"import { AbilitySpec } from "abilities.xr"; component App inherits Window { property <AbilitySpec> link: AbilitySpec { recha| }; }"#,
            "recharge",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAbilities as Skills } from "abilities.xr"; component App inherits Window { book := Skills {} Button { clicked => { book.use("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "use(id: string, target: AbilityTarget) -> AbilityUse"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_time_control_completes_caps_clock_bindings_and_expiration_fields() {
    let root = workspace_fixture("game-time");
    std::fs::write(
        root.join("game_time.xr"),
        include_str!("../../../xrack/ui/game_time.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTimeCon| } from "game_time.xr"; component App inherits Window {}"#,
            "GameTimeControl",
        ),
        (
            r#"import { GameTimeControl as Time } from "game_time.xr"; component App inherits Window { time := Time { base-sc| } }"#,
            "base-scale",
        ),
        (
            r#"import { GameTimeControl } from "game_time.xr"; component App inherits Window { time := GameTimeControl {} GameClock { time-scale <- time.sc|; } }"#,
            "scale",
        ),
        (
            r#"import { GameTimeControl } from "game_time.xr"; component App inherits Window { GameTimeControl { expired(lease) => { let deadline = lease.expires-a|; } } }"#,
            "expires-at",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTimeControl as Time } from "game_time.xr"; component App inherits Window { time := Time {} Button { clicked => { time.acquire("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "acquire(reason: string, max-scale: float, ticks: int) -> string"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_equipment_completes_slot_definitions_modifiers_and_equip_signature() {
    let root = workspace_fixture("game-equipment");
    for (name, source) in [
        (
            "equipment.xr",
            include_str!("../../../xrack/ui/equipment.xr"),
        ),
        (
            "inventory.xr",
            include_str!("../../../xrack/ui/inventory.xr"),
        ),
        (
            "status_effects.xr",
            include_str!("../../../xrack/ui/status_effects.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameEquip| } from "equipment.xr"; component App inherits Window {}"#,
            "GameEquipment",
        ),
        (
            r#"import { EquipmentSlot } from "equipment.xr"; component App inherits Window { property <EquipmentSlot> slot: EquipmentSlot { ki| }; }"#,
            "kind",
        ),
        (
            r#"import { EquipmentItem } from "equipment.xr"; component App inherits Window { property <EquipmentItem> item: EquipmentItem { modi| }; }"#,
            "modifiers",
        ),
        (
            r#"import { EquipmentResult as State } from "equipment.xr"; component App inherits Window { property <State> state: State::Incomp|; }"#,
            "Incompatible",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameEquipment as Gear } from "equipment.xr"; component App inherits Window { gear := Gear {} Button { clicked => { gear.equip("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "equip(slot: string, item: string) -> EquipmentResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_command_buffer_completes_typed_steps_and_rejects_float_masks() {
    let root = workspace_fixture("game-command-buffer");
    for (name, library) in [
        (
            "input_commands.xr",
            include_str!("../../../xrack/ui/input_commands.xr"),
        ),
        ("replay.xr", include_str!("../../../xrack/ui/replay.xr")),
    ] {
        std::fs::write(root.join(name), library).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCommandB| } from "input_commands.xr"; component App inherits Window {}"#,
            "GameCommandBuffer",
        ),
        (
            r#"import { GameCommandBuffer as Input } from "input_commands.xr"; component App inherits Window { Input { mat| } }"#,
            "matched",
        ),
        (
            r#"import { GameCommandStep as Step } from "input_commands.xr"; component App inherits Window { property <Step> chord: Step { pre| }; }"#,
            "pressed",
        ),
        (
            r#"component App inherits Window { property <int> mask <- Math.bit-|; }"#,
            "bit-and",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameCommandBuffer as Input } from "input_commands.xr"; component App inherits Window { buffer := Input {} Button { clicked => { buffer.step("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(input: GameInputFrame) -> string"
    );

    let source = "component App inherits Window { property <int> mask <- Math.bit-and(1.5, 3); }";
    let analysis = analysis::analyze(&uri, source, Some(&workspace));
    assert!(
        analysis.diagnostics[&uri].iter().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("int") && message.contains("float"))
        }),
        "{:?}",
        analysis.diagnostics
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_hearing_completes_effective_strength_and_noise_payloads() {
    let library = include_str!("../../../xrack/ui/hearing.xr");
    let root = workspace_fixture("game-hearing");
    std::fs::write(root.join("hearing.xr"), library).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameHear| } from "hearing.xr"; component App inherits Window {}"#,
            "GameHearing",
        ),
        (
            r#"import { GameHearing as Ears } from "hearing.xr"; component App inherits Window { Ears { transmi| } }"#,
            "transmission",
        ),
        (
            r#"import { NoiseRange as Range } from "hearing.xr"; component App inherits Window { property <Range> cue: Range::Pla|; }"#,
            "Planar",
        ),
        (
            r#"import { GameHearing as Ears } from "hearing.xr"; component App inherits Window { ears := Ears {} property <float> level <- ears.last-heard.stre|; }"#,
            "strength",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameHearing as Ears } from "hearing.xr"; component App inherits Window { ears := Ears {} Button { clicked => { ears.step(0, "#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(seconds: float, cues: [NoiseCue]) -> bool"
    );
    assert_eq!(help["activeParameter"], 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_scene_transition_completes_phase_callbacks_and_tickets() {
    let root = workspace_fixture("game-scene-transition");
    std::fs::write(
        root.join("scene_transition.xr"),
        include_str!("../../../xrack/ui/scene_transition.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSceneTrans| } from "scene_transition.xr"; component App inherits Window {}"#,
            "GameSceneTransition",
        ),
        (
            r#"import { SceneTransitionPhase as Phase } from "scene_transition.xr"; component App inherits Window { property <Phase> current: Phase::Revea|; }"#,
            "Revealing",
        ),
        (
            r#"import { GameSceneTransition as Fade } from "scene_transition.xr"; component App inherits Window { change := Fade { covere| } }"#,
            "covered",
        ),
        (
            r#"import { GameSceneTransition as Fade } from "scene_transition.xr"; component App inherits Window { change := Fade {} property <float> alpha <- change.curtain-op|; }"#,
            "curtain-opacity",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSceneTransition as Fade } from "scene_transition.xr"; component App inherits Window { change := Fade {} Button { clicked => { change.request("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "request(target: string) -> int"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn room_travel_completes_inherited_transition_controls_and_typed_arrivals() {
    let root = workspace_fixture("room-travel");
    for (name, source) in [
        (
            "room_travel.xr",
            include_str!("../../../xrack/ui/room_travel.xr"),
        ),
        (
            "scene_transition.xr",
            include_str!("../../../xrack/ui/scene_transition.xr"),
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
            r#"import { GameRoomTr| } from "room_travel.xr"; component App inherits Window {}"#,
            "GameRoomTravel",
        ),
        (
            r#"import { GameRoomTravel as Rooms } from "room_travel.xr"; component App inherits Window { route := Rooms { cover-se| } }"#,
            "cover-seconds",
        ),
        (
            r#"import { GameRoomTravel as Rooms } from "room_travel.xr"; component App inherits Window { route := Rooms { apply-room(entry, ticket) => { let fork = entry.ent|; true } } }"#,
            "entrance",
        ),
        (
            r#"import { GameRoomTravel as Rooms } from "room_travel.xr"; component App inherits Window { route := Rooms {} callback arrive() => { route.tra|; } }"#,
            "travel",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameRoomTravel as Rooms } from "room_travel.xr"; component App inherits Window { route := Rooms {} callback arrive() => { route.travel("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "travel(room: string, entrance: string) -> int"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_run_completes_restore_callbacks_results_and_signatures() {
    let root = workspace_fixture("game-run");
    std::fs::write(
        root.join("game_run.xr"),
        include_str!("../../../xrack/ui/game_run.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameRu| } from "game_run.xr"; component App inherits Window {}"#,
            "GameRun",
        ),
        (
            r#"import { RunLoadResult as Status } from "game_run.xr"; component App inherits Window { property <Status> result: Status::CheckpointRej|; }"#,
            "CheckpointRejected",
        ),
        (
            r#"import { GameRun as Expedition } from "game_run.xr"; component App inherits Window { run := Expedition { rest| } }"#,
            "restored",
        ),
        (
            r#"import { GameRun as Expedition } from "game_run.xr"; component App inherits Window { run := Expedition { requ| } }"#,
            "requirements",
        ),
        (
            r#"import { GameRun as Expedition } from "game_run.xr"; component App inherits Window { run := Expedition {} property <string> stage <- run.checkpoint-i|; }"#,
            "checkpoint-id",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameRun as Expedition } from "game_run.xr"; component App inherits Window { run := Expedition {} Button { clicked => { run.load-state("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "load-state(tokens: [string]) -> RunLoadResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_player_profile_completes_restore_results_and_signatures() {
    let root = workspace_fixture("game-player-profile");
    for (name, source) in [
        (
            "equipment.xr",
            include_str!("../../../xrack/ui/equipment.xr"),
        ),
        (
            "game_loot.xr",
            include_str!("../../../xrack/ui/game_loot.xr"),
        ),
        (
            "game_random.xr",
            include_str!("../../../xrack/ui/game_random.xr"),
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
            "player_profile.xr",
            include_str!("../../../xrack/ui/player_profile.xr"),
        ),
        (
            "status_effects.xr",
            include_str!("../../../xrack/ui/status_effects.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GamePlayerPr| } from "player_profile.xr"; component App inherits Window {}"#,
            "GamePlayerProfile",
        ),
        (
            r#"import { ProfileLoadResult as State } from "player_profile.xr"; component App inherits Window { property <State> state: State::InventoryRej|; }"#,
            "InventoryRejected",
        ),
        (
            r#"import { GamePlayerProfile as Player } from "player_profile.xr"; component App inherits Window { player := Player {} property <int> rng <- player.loot-st|; }"#,
            "loot-state",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GamePlayerProfile as Player } from "player_profile.xr"; component App inherits Window { player := Player {} Button { clicked => { player.load-state("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "load-state(tokens: [string]) -> ProfileLoadResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_loot_completes_table_modes_outcomes_and_pickup_signatures() {
    let root = workspace_fixture("game-loot");
    for (name, source) in [
        (
            "game_loot.xr",
            include_str!("../../../xrack/ui/game_loot.xr"),
        ),
        (
            "game_random.xr",
            include_str!("../../../xrack/ui/game_random.xr"),
        ),
        (
            "inventory.xr",
            include_str!("../../../xrack/ui/inventory.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameLootTa| } from "game_loot.xr"; component App inherits Window {}"#,
            "GameLootTable",
        ),
        (
            r#"import { LootDrawMode as Mode } from "game_loot.xr"; component App inherits Window { property <Mode> style: Mode::Without|; }"#,
            "WithoutReplacement",
        ),
        (
            r#"import { LootOutcome } from "game_loot.xr"; component App inherits Window { property <LootOutcome> prize: LootOutcome::It|; }"#,
            "Item",
        ),
        (
            r#"import { LootRoll } from "game_loot.xr"; component App inherits Window { property <LootRoll> drop; property <int> items <- Model.count(root.drop.rew|); }"#,
            "rewards",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameLootPickup as Cache } from "game_loot.xr"; component App inherits Window { cache := Cache {} Button { clicked => { cache.claim("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "claim(ticket: int) -> LootClaim"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_crafting_completes_recipes_tools_and_quotes() {
    let root = workspace_fixture("game-crafting");
    for (name, source) in [
        ("crafting.xr", include_str!("../../../xrack/ui/crafting.xr")),
        (
            "inventory.xr",
            include_str!("../../../xrack/ui/inventory.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCraf| } from "crafting.xr"; component App inherits Window {}"#,
            "GameCrafting",
        ),
        (
            r#"import { CraftRecipe as Recipe } from "crafting.xr"; component App inherits Window { property <Recipe> recipe: Recipe { to| }; }"#,
            "tools",
        ),
        (
            r#"import { CraftQuote } from "crafting.xr"; component App inherits Window { property <CraftQuote> quote; property <int> count <- Model.count(root.quote.rew|); }"#,
            "rewards",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameCrafting as Press } from "crafting.xr"; component App inherits Window { book := Press {} Button { clicked => { book.quote("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "quote(id: string, batches: int) -> CraftQuote"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_impact_events_complete_contact_details_and_deliver_signature() {
    let root = workspace_fixture("game-impact-events");
    std::fs::write(
        root.join("impact_events.xr"),
        include_str!("../../../xrack/ui/impact_events.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameImpactEv| } from "impact_events.xr"; component App inherits Window {}"#,
            "GameImpactEvents",
        ),
        (
            r#"import { GameImpactEvents as Watch } from "impact_events.xr"; component App inherits Window { Watch { quiet-s| } }"#,
            "quiet-samples",
        ),
        (
            r#"import { ImpactEvent } from "impact_events.xr"; component App inherits Window { property <ImpactEvent> last; property <float> amount <- root.last.contact.normal-im|; }"#,
            "normal-impulse",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameImpactEvents as Watch } from "impact_events.xr"; component App inherits Window { watch := Watch {} Button { clicked => { watch.deliver("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "deliver() -> int");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_effects_complete_stacking_policy_modifier_fields_and_stat_signature() {
    let root = workspace_fixture("game-status-effects");
    std::fs::write(
        root.join("status_effects.xr"),
        include_str!("../../../xrack/ui/status_effects.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameEff| } from "status_effects.xr"; component App inherits Window {}"#,
            "GameEffects",
        ),
        (
            r#"import { EffectStacking as Policy } from "status_effects.xr"; component App inherits Window { property <Policy> rule: Policy::StackAnd|; }"#,
            "StackAndRefresh",
        ),
        (
            r#"import { EffectModifier } from "status_effects.xr"; component App inherits Window { property <EffectModifier> change: EffectModifier { multi| }; }"#,
            "multiplier",
        ),
        (
            r#"import { GameEffects as Effects } from "status_effects.xr"; component App inherits Window { rules := Effects {} property <float> speed <- rules.sta|; }"#,
            "stat",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameEffects as Effects } from "status_effects.xr"; component App inherits Window { rules := Effects {} property <float> speed <- rules.stat("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "stat(id: string, base: float) -> float"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_behavior_tree_completes_node_variants_and_decision_fields() {
    let root = workspace_fixture("game-behavior-tree");
    std::fs::write(
        root.join("behavior_tree.xr"),
        include_str!("../../../xrack/ui/behavior_tree.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameBehaviorTr| } from "behavior_tree.xr"; component App inherits Window {}"#,
            "GameBehaviorTree",
        ),
        (
            r#"import { BehaviorNodeKind as Kind } from "behavior_tree.xr"; component App inherits Window { property <Kind> kind: Kind::Inv|; }"#,
            "Inverter",
        ),
        (
            r#"import { GameBehaviorTree as Tree } from "behavior_tree.xr"; component App inherits Window { brain := Tree {} property <string> action <- brain.decision.ac|; }"#,
            "action",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameBehaviorTree as Tree } from "behavior_tree.xr"; component App inherits Window { brain := Tree {} Button { clicked => { brain.evaluate("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "evaluate() -> BehaviorDecision"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_audio_mix_completes_buses_duck_fields_and_gain_signature() {
    let root = workspace_fixture("game-audio-mix");
    std::fs::write(
        root.join("audio_mix.xr"),
        include_str!("../../../xrack/ui/audio_mix.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAudioMi| } from "audio_mix.xr"; component App inherits Window {}"#,
            "GameAudioMix",
        ),
        (
            r#"import { GameAudioMix as Mix } from "audio_mix.xr"; component App inherits Window { Mix { master-v| } }"#,
            "master-volume",
        ),
        (
            r#"import { AudioDuck, GameAudioMix } from "audio_mix.xr"; component App inherits Window { GameAudioMix { ducks: [AudioDuck { rele| }]; } }"#,
            "release",
        ),
        (
            r#"import { GameAudioMix } from "audio_mix.xr"; component App inherits Window { mix := GameAudioMix {} property <float> room <- mix.duck-g|; }"#,
            "duck-gain",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAudioMix } from "audio_mix.xr"; component App inherits Window { mix := GameAudioMix {} property <float> room <- mix.gain("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "gain(id: string) -> float");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_turns_completes_budget_and_turn_event_fields() {
    let root = workspace_fixture("game-turns");
    std::fs::write(
        root.join("game_turns.xr"),
        include_str!("../../../xrack/ui/game_turns.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTur| } from "game_turns.xr"; component App inherits Window {}"#,
            "GameTurns",
        ),
        (
            r#"import { GameTurns as Turns } from "game_turns.xr"; component App inherits Window { turns := Turns {} property <int> budget <- turns.active.remaini|; }"#,
            "remaining",
        ),
        (
            r#"import { GameTurns } from "game_turns.xr"; component App inherits Window { GameTurns { began(turn) => { let next = turn.participant.initia|; } } }"#,
            "initiative",
        ),
        (
            r#"import { GameTurns } from "game_turns.xr"; component App inherits Window { GameTurns { began(turn) => { let starting = turn.budg|; } } }"#,
            "budget",
        ),
        (
            r#"import { TurnBudgetEffect } from "game_turns.xr"; component App inherits Window { property <TurnBudgetEffect> effect; property <int> bonus <- root.effect.adjus|; }"#,
            "adjustment",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTurns as Turns } from "game_turns.xr"; component App inherits Window { turns := Turns {} Button { clicked => { turns.spend("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "spend(ticket: int, cost: int) -> bool"
    );
    let source = r#"import { GameTurns as Turns } from "game_turns.xr"; component App inherits Window { turns := Turns {} Button { clicked => { turns.schedule-budget("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "schedule-budget(ticket: int, participant: string, effect: TurnBudgetEffect, cost: int) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_turns_completes_saved_turn_metadata_and_load_signature() {
    let root = workspace_fixture("turn-save");
    std::fs::write(
        root.join("game_turns.xr"),
        include_str!("../../../xrack/ui/game_turns.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TurnSaveSta| } from "game_turns.xr"; component App inherits Window {}"#,
            "TurnSaveState",
        ),
        (
            r#"import { TurnSaveState } from "game_turns.xr"; component App inherits Window { property <TurnSaveState> saved; property <string> actor <- root.saved.active-i|; }"#,
            "active-id",
        ),
        (
            r#"import { GameTurns as Turns } from "game_turns.xr"; component App inherits Window { turns := Turns {} Button { clicked => { turns.inspect-sta|; } } }"#,
            "inspect-state",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTurns } from "game_turns.xr"; component App inherits Window { turns := GameTurns {} Button { clicked => { turns.load-state("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "load-state(tokens: [string]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_random_module_completes_seeded_streams_and_snapshot_calls() {
    let root = workspace_fixture("game-random");
    std::fs::write(
        root.join("game_random.xr"),
        include_str!("../../../xrack/ui/game_random.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameRan| } from "game_random.xr"; component App inherits Window {}"#,
            "GameRandom",
        ),
        (
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw { str| } }"#,
            "stream",
        ),
        (
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw {} Button { clicked => { rng.res| } } }"#,
            "restore",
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
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw {} Button { clicked => { rng.reset("#,
            "reset(seed: int)",
        ),
        (
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw {} Button { clicked => { rng.restore("#,
            "restore(state: int) -> bool",
        ),
    ] {
        let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected, "{source}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_scheduler_completes_an_aliased_component_and_typed_delivery() {
    let root = workspace_fixture("game-tick-scheduler");
    for (name, source) in [
        (
            "game_scheduler.xr",
            include_str!("../../../xrack/ui/game_scheduler.xr"),
        ),
        (
            "command_replay.xr",
            include_str!("../../../xrack/ui/command_replay.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTickSched| } from "game_scheduler.xr"; component App inherits Window {}"#,
            "GameTickScheduler",
        ),
        (
            r#"import { GameTickScheduler as Scheduler } from "game_scheduler.xr"; component App inherits Window { queue := Scheduler {} callback spawn() => { queue.sch|; } }"#,
            "schedule",
        ),
        (
            r#"import { GameTickScheduler as Scheduler } from "game_scheduler.xr"; component App inherits Window { Scheduler { fired(action) => { let deadline = action.du|; } } }"#,
            "due",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameTickScheduler as Scheduler } from "game_scheduler.xr"; component App inherits Window { queue := Scheduler {} callback spawn() => { queue.schedule("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "schedule(command: GameCommand, delay: int, interval: int) -> int"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn state_machine_scopes_ids_and_events_to_the_imported_receiver() {
    let root = workspace_fixture("state-machine");
    std::fs::write(
        root.join("state_machine.xr"),
        include_str!("../../../xrack/ui/state_machine.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"import { GameStateMachine as Machine, GameState as Node, GameTransition as Edge, StateTrigger as When } from "state_machine.xr";
component App inherits Window {
    lock := Machine {
        states: [
            Node { id: "round", parent: "", initial: "sweep" },
            Node { id: "sweep", parent: "round", initial: "" },
            Node { id: "done", parent: "", initial: "" },
        ];
        transitions: [
            Edge { from: "sweep", to: "done", on: When::Event("lock"), guard: "", priority: 0 },
            Edge { from: "round", to: "done", on: When::Event("lock"), guard: "", priority: 1 },
        ];
    }
    other := Machine { states: [Node { id: "secret", parent: "", initial: "" }]; }
    callback run() => { lock.start("sweep"); }
}"#;
    let options = |body: &str| {
        complete_in(body, Some(&workspace))
            .iter()
            .map(|entry| entry["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let edit = |code: &str| source.replace("lock.start(\"sweep\")", code);
    assert_eq!(
        options(&edit("lock.start(\"|\")")),
        ["round", "sweep", "done"]
    );
    assert_eq!(options(&edit("lock.ticks-in(\"s|\")")), ["sweep"]);
    assert_eq!(options(&edit("other.active(\"|\")")), ["secret"]);
    assert_eq!(
        options(&edit("lock.send-if(lock.ticket, \"l|\")")),
        ["lock"]
    );
    assert_eq!(options(&edit("lock.send(\"|\")")), ["lock"]);
    assert!(options(&edit("lock.send(\"l|\" + \"ock\")")).is_empty());
    assert_eq!(
        options(&source.replace("initial: \"sweep\"", "initial: \"|\"")),
        ["sweep"]
    );
    assert_eq!(
        options(&source.replace("parent: \"round\"", "parent: \"|\"")),
        ["round"]
    );
    assert_eq!(
        options(&source.replace("from: \"sweep\"", "from: \"d|\"")),
        ["done"]
    );
    let open = format!(
        "{}lock.start(\"s|",
        source.split("lock.start").next().unwrap()
    );
    assert_eq!(
        complete_in(&open, Some(&workspace))[0]["textEdit"]["newText"],
        "sweep\""
    );
    // VS Code sends a trigger request on the opening quote, separately from manual completion.
    let automatic = |call: &str| {
        let draft = edit(call);
        let at = draft.rfind("\"\"").unwrap() + 1;
        completion_items(
            &draft,
            &json!({"context":{"triggerKind":2, "triggerCharacter":"\""}}),
            analysis::Source::new(&draft).coordinates(at),
            Some(&workspace),
            |_, _| vec![],
        )
    };
    assert_eq!(automatic("lock.send(\"\")")[0]["label"], "lock");
    assert!(automatic("root.other(\"\")").is_empty());
    let site = location_at(
        &uri,
        &source.replace("id: \"sweep\"", "id: \"|sweep\""),
        "sweep",
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &edit("lock.start(\"swe|ep\")"),
            Some(&workspace)
        ),
        site
    );
    for (body, label) in [
        (
            r#"import { GameStateMach| } from "state_machine.xr";"#,
            "GameStateMachine",
        ),
        (
            r#"import { StateTrigger as When } from "state_machine.xr"; component App inherits Window { property <When> trigger: When::Af|; }"#,
            "After",
        ),
        (
            r#"import { GameStateMachine as Machine } from "state_machine.xr"; component App inherits Window { Machine { ent| } }"#,
            "entered",
        ),
    ] {
        assert!(options(body).iter().any(|name| name == label), "{body}");
    }
    let call = format!(
        "{}lock.send-if(",
        source.split("lock.start").next().unwrap()
    );
    let help = completion::signature_help(
        &call,
        (call.lines().count() - 1, call.lines().last().unwrap().len()),
        Some(&workspace),
    );
    assert_eq!(
        help["signatures"][0]["label"],
        "send-if(ticket: int, event: string) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn state_machine_saves_complete_aliases_fields_and_restore_signatures() {
    let root = workspace_fixture("state-machine-saves");
    let path = root.join("state_machine.xr");
    let uri = workspace_file_uri(&root.join("app.xr"));
    let module_uri = workspace_file_uri(&path);
    // The open buffer is authoritative even if the saved module predates snapshots.
    std::fs::write(
        &path,
        "export component GameStateMachine inherits Rectangle {}",
    )
    .unwrap();
    let source = include_str!("../../../xrack/ui/state_machine.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module_uri.as_str(), source)].into_iter()).unwrap();
    let imports = r#"import { GameStateMachine as Fsm, StateMachineSnapshot as Snap, StateMachineCodec as Codec, StateVisit as Visit } from "state_machine.xr"; "#;
    for (code, expected) in [
        (
            "component Gate inherits Window { logic := Fsm { resto| } }",
            "restored",
        ),
        (
            "component Gate inherits Window { logic := Fsm {} callback test() => { logic.can-res|; } }",
            "can-restore",
        ),
        (
            "component Gate inherits Window { property <Snap> saved; property <int> step <- saved.ti|; }",
            "tick",
        ),
        (
            "component Gate inherits Window { property <Visit> leaf; property <int> entry <- leaf.si|; }",
            "since",
        ),
        (
            "component Gate inherits Window { file := Codec {} callback open() => { file.dec|; } }",
            "decode",
        ),
    ] {
        let items = complete_in(&format!("{imports}{code}"), Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{code}: {items:?}"
        );
    }
    for (method, expected) in [
        ("logic.snapshot", "snapshot() -> StateMachineSnapshot"),
        (
            "logic.restore",
            "restore(state: StateMachineSnapshot) -> bool",
        ),
        (
            "file.encode",
            "encode(key: string, state: StateMachineSnapshot) -> [string]",
        ),
    ] {
        let call = format!(
            "{imports}component Gate inherits Window {{ logic := Fsm {{}} file := Codec {{}} callback go() => {{ {method}("
        );
        let help = completion::signature_help(&call, (0, call.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected);
    }
    std::fs::remove_dir_all(root).unwrap();
}
