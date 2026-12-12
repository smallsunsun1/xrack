use super::*;

#[test]
fn stage_encounter_completes_named_spawn_and_admission_signatures() {
    let root = workspace_fixture("stage-encounter");
    for (name, source) in [
        (
            "encounter.xr",
            include_str!("../../../xrack/ui/encounter.xr"),
        ),
        (
            "stage_encounter.xr",
            include_str!("../../../xrack/ui/stage_encounter.xr"),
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
            r#"import { GameStageEn| } from "stage_encounter.xr"; component App inherits Window {}"#,
            "GameStageEncounter",
        ),
        (
            r#"import { StageSpawn } from "stage_encounter.xr"; component App inherits Window { property <StageSpawn> birth: StageSpawn { mark| }; }"#,
            "marker",
        ),
        (
            r#"import { GameStageEncounter } from "stage_encounter.xr"; component App inherits Window { launch := GameStageEncounter { can-sp| } }"#,
            "can-spawn",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { EncounterRetirement } from "encounter.xr"; import { GameStageEncounter as Queue } from "stage_encounter.xr"; component App inherits Window { queue := Queue {} Button { clicked => { queue.retire("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "retire(ticket: int, id: string, reason: EncounterRetirement) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn encounter_module_completes_wave_models_spawn_handlers_and_retirement() {
    let root = workspace_fixture("game-encounter-completion");
    std::fs::write(
        root.join("encounter.xr"),
        include_str!("../../../xrack/ui/encounter.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameEnc| } from "encounter.xr"; component App inherits Window {}"#,
            "GameEncounter",
        ),
        (
            r#"import { EncounterWave } from "encounter.xr"; component App inherits Window { property <EncounterWave> wave: EncounterWave { spa| }; }"#,
            "spawns",
        ),
        (
            r#"import { GameEncounter as Waves } from "encounter.xr"; component App inherits Window { Waves { spaw| } }"#,
            "spawned",
        ),
        (
            r#"import { GameEncounter as Waves } from "encounter.xr"; component App inherits Window { Waves { spawned(actor) => { debug(actor.wa|); } } }"#,
            "wave",
        ),
        (
            r#"import { EncounterPosition } from "encounter.xr"; component App inherits Window { property <EncounterPosition> at: EncounterPosition::At3|; }"#,
            "At3D",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameEncounter as Waves } from "encounter.xr"; component App inherits Window { encounter := Waves {} Button { clicked => { encounter.retire("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "retire(ticket: int, id: string, reason: EncounterRetirement) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn attack_module_completes_hit_handlers_targets_and_contact_signature() {
    let root = workspace_fixture("game-attack-completion");
    for (name, source) in [
        ("attack.xr", include_str!("../../../xrack/ui/attack.xr")),
        ("health.xr", include_str!("../../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAt| } from "attack.xr"; component App inherits Window {}"#,
            "GameAttack",
        ),
        (
            r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { Swing { hi| } }"#,
            "hit",
        ),
        (
            r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { Swing { hit(strike) => { debug(strike.target.te|); } } }"#,
            "team",
        ),
        (
            r#"import { AttackSpec } from "attack.xr"; component App inherits Window { property <AttackSpec> config: AttackSpec { active-t| }; }"#,
            "active-time",
        ),
        (
            r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { swing := Swing {} Button { clicked => { swing.begin-mar| } } }"#,
            "begin-marked",
        ),
        (
            r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { swing := Swing {} Button { clicked => { swing.contact-sw|; } } }"#,
            "contact-sweep",
        ),
        (
            r#"import { AttackSweep2D as Sweep } from "attack.xr"; component App inherits Window { Sweep { blocker-m| } }"#,
            "blocker-mask",
        ),
        (
            r#"import { AttackSweep2D, AttackSweepShape2D as Shape } from "attack.xr"; component App inherits Window { AttackSweep2D { shape: Shape::Bo|; } }"#,
            "Box",
        ),
        (
            r#"import { AttackSweepResult } from "attack.xr"; component App inherits Window { callback probe(result: AttackSweepResult) => { let value = result.blo|; } }"#,
            "blocker",
        ),
        (
            r#"import { AttackMarkerTrack } from "attack.xr"; component App inherits Window { property <AttackMarkerTrack> track: AttackMarkerTrack { close-mar| }; }"#,
            "close-marker",
        ),
        (
            r#"import { AttackMarkerResult as Result } from "attack.xr"; component App inherits Window { property <Result> marker: Result::Ope|; }"#,
            "Opened",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { swing := Swing {} Button { clicked => { swing.contact("#;
    let signature = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        signature["signatures"][0]["label"],
        "contact(ticket: int, target: AttackTarget) -> AttackContact"
    );
    for (method, expected) in [
        (
            "begin-marked",
            "begin-marked(action: AttackAction, track: AttackMarkerTrack) -> int",
        ),
        (
            "contact-sweep",
            "contact-sweep(ticket: int, sweep: AttackSweepResult, hitboxes: [AttackHitbox]) -> int",
        ),
        (
            "animation-marker",
            "animation-marker(ticket: int, clip: string, name: string, position: float) -> AttackMarkerResult",
        ),
    ] {
        let source = source.replace("swing.contact(", &format!("swing.{method}("));
        let signature = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(signature["signatures"][0]["label"], expected);
    }
    let source = r#"import { AttackPhase as Phase } from "attack.xr";
enum Move { Wait, Dash }
component App inherits Window {
    in property <Phase> phase: Phase::Active;
    in property <Move> move: Move::Dash;
    in property <Move> incomplete: Move::Unknown;
}"#;
    let tokens = completion::query(
        "textDocument/semanticTokens/full",
        &uri,
        source,
        None,
        Some(&workspace),
    );
    let legend = completion::legend();
    let positions = analysis::Source::new(source);
    let mut previous = (0, 0);
    let tokens = tokens["data"].as_array().unwrap();
    let mut resolved = Vec::new();
    for token in tokens.chunks_exact(5) {
        let number = |i: usize| token[i].as_u64().unwrap() as usize;
        let lines = number(0);
        previous.0 += lines;
        previous.1 = if lines == 0 {
            previous.1 + number(1)
        } else {
            number(1)
        };
        let start = positions.offset_at(previous.0, previous.1).unwrap();
        let end = positions
            .offset_at(previous.0, previous.1 + number(2))
            .unwrap();
        resolved.push((
            &source[start..end],
            legend["tokenTypes"][number(3)].as_str().unwrap(),
            number(4),
        ));
    }
    for expected in [
        ("Phase", "enum", 0),
        ("Active", "enumMember", 0),
        ("Dash", "enumMember", 1),
        ("Dash", "enumMember", 0),
    ] {
        assert!(resolved.contains(&expected), "{expected:?}: {resolved:?}");
    }
    assert!(
        resolved
            .iter()
            .all(|(name, kind, _)| *name != "Unknown" || *kind != "enumMember")
    );
    let variant = source.find("Phase::Active").unwrap() + "Phase::".len() + 2;
    let module = workspace.uri(&root.join("attack.xr")).unwrap();
    assert_eq!(
        completion::query(
            "textDocument/definition",
            &uri,
            source,
            Some(positions.coordinates(variant)),
            Some(&workspace),
        ),
        location_at(
            &module,
            &include_str!("../../../xrack/ui/attack.xr")
                .replace("Windup, Active", "Windup, |Active"),
            "Active"
        ),
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn health_module_completes_damage_handlers_enum_variants_and_snapshot_fields() {
    let root = workspace_fixture("game-health-completion");
    std::fs::write(
        root.join("health.xr"),
        include_str!("../../../xrack/ui/health.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameHea| } from "health.xr"; component App inherits Window {}"#,
            "GameHealth",
        ),
        (
            r#"import { GameHealth as Health } from "health.xr"; component App inherits Window { Health { damag| } }"#,
            "damaged",
        ),
        (
            r#"import { GameHealth as Health } from "health.xr"; component App inherits Window { hp := Health {} out property <int> left <- hp.state.shi|; }"#,
            "shield",
        ),
        (
            r#"import { GameHealthP| } from "health.xr"; component App inherits Window {}"#,
            "GameHealthPool",
        ),
        (
            r#"import { GameHealthPool as Roster } from "health.xr"; component App inherits Window { hp := Roster {} Button { clicked => { hp.regi| } } }"#,
            "register",
        ),
        (
            r#"import { GameHealthPool as Roster } from "health.xr"; component App inherits Window { Roster { damaged(id, report) => { debug(report.remaining.shi|); } } }"#,
            "shield",
        ),
        (
            r#"import { DamageMode } from "health.xr"; component App inherits Window { property <DamageMode> mode: DamageMode::Byp|; }"#,
            "BypassShield",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameHealth as Health } from "health.xr"; component App inherits Window { hp := Health {} Button { clicked => { hp.apply-damage("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply-damage(amount: int, mode: DamageMode, source: string) -> DamageReport"
    );
    let source = source.replace("GameHealth as Health", "GameHealthPool as Health");
    let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply-damage(id: string, amount: int, mode: DamageMode, source: string) -> DamageReport"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn hit_reaction_completes_the_damage_report_and_dimensional_impulse() {
    let root = workspace_fixture("hit-reaction");
    for (name, source) in [
        ("health.xr", include_str!("../../../xrack/ui/health.xr")),
        (
            "hit_reaction.xr",
            include_str!("../../../xrack/ui/hit_reaction.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameHitRea| } from "hit_reaction.xr"; component App inherits Window {}"#,
            "GameHitReaction2D",
        ),
        (
            r#"import { GameHitReaction3D as Reaction } from "hit_reaction.xr"; component App inherits Window { Reaction { recovery-ti| } }"#,
            "recovery-ticks",
        ),
        (
            r#"import { HitReactionSpec as Spec } from "hit_reaction.xr"; component App inherits Window { property <Spec> spec: Spec { poise-d| }; }"#,
            "poise-damage",
        ),
        (
            r#"import { HitReactionKind } from "hit_reaction.xr"; component App inherits Window { property <HitReactionKind> kind: HitReactionKind::Stag|; }"#,
            "Staggered",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (kind, vector) in [
        ("GameHitReaction2D", "vector2d"),
        ("GameHitReaction3D", "vector3d"),
    ] {
        let source = format!(
            r#"import {{ {kind} as Reaction }} from "hit_reaction.xr"; component App inherits Window {{ reaction := Reaction {{}} Button {{ clicked => {{ reaction.hit("#,
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(
            help["signatures"][0]["label"],
            format!(
                "hit(report: DamageReport, spec: HitReactionSpec, impulse: {vector}) -> HitReactionResult"
            )
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn directional_guard_completes_the_cone_and_dimensional_impact_signature() {
    let root = workspace_fixture("directional-guard");
    for (name, source) in [
        ("health.xr", include_str!("../../../xrack/ui/health.xr")),
        ("guard.xr", include_str!("../../../xrack/ui/guard.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameGua| } from "guard.xr"; component App inherits Window {}"#,
            "GameGuard2D",
        ),
        (
            r#"import { GameGuard3D as Guard } from "guard.xr"; component App inherits Window { Guard { half-an| } }"#,
            "half-angle",
        ),
        (
            r#"import { GuardImpact as Impact } from "guard.xr"; component App inherits Window { property <Impact> impact: Impact { parrya| }; }"#,
            "parryable",
        ),
        (
            r#"import { GuardOutcome } from "guard.xr"; component App inherits Window { property <GuardOutcome> result: GuardOutcome::Parr|; }"#,
            "Parried",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (kind, vector) in [("GameGuard2D", "vector2d"), ("GameGuard3D", "vector3d")] {
        let source = format!(
            r#"import {{ {kind} as Guard }} from "guard.xr"; component App inherits Window {{ guard := Guard {{}} Button {{ clicked => {{ guard.intercept("#,
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(
            help["signatures"][0]["label"],
            format!(
                "intercept(impact: GuardImpact, source: {vector}, target: GameHealthState) -> GuardReport"
            )
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn buffered_attack_chain_exposes_link_fields_and_typed_attack_timing() {
    let root = workspace_fixture("attack-chain");
    for (name, source) in [
        ("attack.xr", include_str!("../../../xrack/ui/attack.xr")),
        (
            "attack_chain.xr",
            include_str!("../../../xrack/ui/attack_chain.xr"),
        ),
        ("health.xr", include_str!("../../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAttackCh| } from "attack_chain.xr"; component App inherits Window {}"#,
            "GameAttackChain",
        ),
        (
            r#"import { AttackChainLink as Link } from "attack_chain.xr"; component App inherits Window { property <Link> link: Link { require-h| }; }"#,
            "require-hit",
        ),
        (
            r#"import { AttackTickSpec as Timing } from "attack.xr"; component App inherits Window { property <Timing> attack: Timing { active-t| }; }"#,
            "active-ticks",
        ),
        (
            r#"import { GameAttackChain as Chain } from "attack_chain.xr"; component App inherits Window { Chain { buffer-ti| } }"#,
            "buffer-ticks",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (module, kind, method, signature) in [
        (
            "attack.xr",
            "GameAttack",
            "begin-ticked",
            "begin-ticked(spec: AttackTickSpec) -> int",
        ),
        (
            "attack_chain.xr",
            "GameAttackChain",
            "confirm-hit",
            "confirm-hit(ticket: int) -> bool",
        ),
    ] {
        let source = format!(
            r#"import {{ {kind} as Attack }} from "{module}"; component App inherits Window {{ attack := Attack {{}} Button {{ clicked => {{ attack.{method}("#,
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], signature);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn animation_driven_attack_chain_exposes_markers_and_playback_tickets() {
    let root = workspace_fixture("marked-attack-chain");
    for (name, source) in [
        ("attack.xr", include_str!("../../../xrack/ui/attack.xr")),
        (
            "attack_chain.xr",
            include_str!("../../../xrack/ui/attack_chain.xr"),
        ),
        ("health.xr", include_str!("../../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { AttackChainMark| } from "attack_chain.xr"; component App inherits Window {}"#,
            "AttackChainMarkedMove",
        ),
        (
            r#"import { AttackChainMarkerLink as Link } from "attack_chain.xr"; component App inherits Window { property <Link> link: Link { close-m| }; }"#,
            "close-marker",
        ),
        (
            r#"import { GameAttackChain } from "attack_chain.xr"; component App inherits Window { chain := GameAttackChain {} property <string> clip-name <- chain.marked-cl|; }"#,
            "marked-clip",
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
            "configure-marked",
            "configure-marked(moves: [AttackChainMarkedMove], links: [AttackChainMarkerLink]) -> bool",
        ),
        (
            "animation-marker",
            "animation-marker(ticket: int, clip: string, name: string, position: float) -> bool",
        ),
    ] {
        let source = format!(
            r#"import {{ GameAttackChain as Chain }} from "attack_chain.xr"; component App inherits Window {{ chain := Chain {{}} Button {{ clicked => {{ chain.{method}("#,
        );
        let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], signature);
    }
    std::fs::remove_dir_all(root).unwrap();
}
