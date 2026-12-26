use super::*;
use xrack_ecs::Inspection;
use xrack_game::{
    activity::InputActions,
    campaign::catalog::{self, Catalog, Resource},
    view::{
        CameraCurve, OrbitRig,
        cinematic::{Cinematic, Shot},
    },
};
use xrack_runtime::Value;

fn arena(keys: &[&str], power: u32, health: u32) -> io::Result<WorldMap> {
    let mut c: Catalog = serde_json::from_str(
        r#"{
      "slash":{"kind":"ability","damage":5,"cooldown":"2s","recovery":"0ms"},
      "bash":{"kind":"ability","damage":8,"cooldown":"3s","recovery":"0ms"},
      "jab":{"kind":"ability","damage":7,"cooldown":"1s","recovery":"0ms"},
      "guard":{"kind":"enemy","health":96,"abilities":["slash","bash"]}}"#,
    )?;
    if let Resource::Enemy { abilities, .. } = c.get_mut("guard").unwrap() {
        *abilities = keys.iter().map(|k| k.to_string()).collect();
    }
    if let Resource::Ability { damage, .. } = c.get_mut("bash").unwrap() {
        *damage = power;
    }
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let actor = map.place("spawn", [500, 500])?;
    let mut data = xrack_ecs::ComponentData::new();
    catalog::materialize_enemy(&c, "guard", 50, &mut data)?;
    data.insert(
        "InputActions".into(),
        Inspection::collect(&InputActions::default()).stored,
    );
    map.set_components(actor, data)?;
    for x in [600, 400] {
        let target = map.place("target", [x, 500])?;
        map.set_components(
            target,
            [(
                "Attributes".into(),
                Inspection::collect(&Attributes {
                    health,
                    ..Default::default()
                })
                .stored,
            )]
            .into(),
        )?;
    }
    Ok(map)
}

#[test]
fn cooldowns_follow_keys_across_upgrades_and_hud_commands_replay()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = GameProfile::new()?;
    let base = arena(&["slash", "bash"], 8, 100)?;
    let mut game = profile.start(&base, Default::default())?;
    game.record_actions("arena")?;
    assert_eq!(game.player_target(0), Some(2));
    game.cast()?;
    assert!(game.cast().is_err());
    game.step()?;
    game.hud_input(HudAction::parse("cast-slot", &[Value::Int(1), Value::Int(3)]).unwrap())?;
    game.step()?;
    let tape = game.finish_recording()?;
    assert_eq!(tape.commands(), 2);
    let mut copy = profile.start(&base, Default::default())?;
    copy.replay_actions("arena", tape)?;
    copy.step()?;
    copy.step()?;
    for id in [2, 3] {
        let stats = |s: &Session| {
            s.runtime
                .app
                .world
                .get::<Vitals>(s.entity(id).unwrap())
                .unwrap()
                .health
        };
        assert!(stats(&game) < 100);
        assert_eq!(stats(&game), stats(&copy));
    }
    let mut fields = BTreeMap::new();
    hud::HudFrame {
        level: "arena",
        size: [800., 600.],
        paused: false,
        loading: false,
        notice: "",
    }
    .visit(
        &game,
        ["skill-cooldowns", "skill-keys", "skill-targets"],
        |k, v| {
            fields.insert(k.to_owned(), v);
            Ok(())
        },
    )?;
    assert!(
        matches!(&fields["skill-cooldowns"],Value::IntList(list) if list.iter().copied().eq([99,150]))
    );
    assert!(
        matches!(&fields["skill-keys"],Value::StringList(list) if list.iter().map(String::as_str).eq(["slash","bash"]))
    );
    let save = game.checkpoint(&base)?;
    for (keys, power, expected) in [
        (vec!["slash", "bash"], 9, vec![99, 150]),
        (vec!["bash", "slash"], 8, vec![150, 99]),
        (vec!["bash"], 8, vec![150]),
        (vec!["jab", "slash"], 8, vec![0, 99]),
    ] {
        let next = arena(&keys, power, 100)?;
        let upgraded = profile.upgrade_save(&base, &next, &save)?;
        let loaded = profile.restore(&next, &upgraded, Default::default())?;
        assert_eq!(
            loaded
                .player_skills()
                .iter()
                .map(|s| s.cooldown)
                .collect::<Vec<_>>(),
            expected,
            "{keys:?}"
        );
    }
    Ok(())
}

#[test]
fn action_tapes_check_non_player_state_and_keep_the_branch_mode()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = GameProfile::new()?;
    let base = arena(&["slash", "bash"], 8, 100)?;
    let changed = arena(&["slash", "bash"], 8, 175)?;
    let balance = arena(&["slash", "bash"], 9, 100)?;
    for mode in [ReplayMode::Gameplay, ReplayMode::Strict, ReplayMode::Input] {
        let mut game = profile.start(&base, Default::default())?;
        game.record_actions_with_mode("arena", mode)?;
        game.step()?;
        game.step()?;
        let tape = game.finish_recording()?;
        let tape = std::sync::Arc::new(ActionReplay::decode(&serde_json::to_vec(&*tape)?)?);
        let mut fork = profile.start(&base, Default::default())?;
        fork.replay_actions("arena", tape.clone())?;
        fork.step()?;
        fork.branch_recording()?;
        fork.step()?;
        assert_eq!(fork.finish_recording()?.mode(), mode);
        for (map, detect) in [
            (&changed, mode != ReplayMode::Input),
            (&balance, mode == ReplayMode::Strict),
        ] {
            let mut run = profile.start(map, Default::default())?;
            run.replay_actions("arena", tape.clone())?;
            let result = run.step();
            if detect {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("difference at frame 1")
                );
            } else {
                result?;
                run.step()?;
            }
        }
    }
    Ok(())
}

#[test]
fn cinematic_camera_follows_simulation_and_releases_to_gameplay()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = GameProfile::new()?;
    let mut base = arena(&["slash"], 8, 100)?;
    let mut film = Cinematic {
        end: 2,
        autoplay: true,
        ..Default::default()
    };
    let mut rig = OrbitRig::default();
    let key = Shot::capture(rig.pose(), CameraCurve::Cut);
    rig.pan([10., 20.]);
    let next = Shot::capture(rig.pose(), CameraCurve::Linear);
    film.camera.extend([(0, key.clone()), (1, next.clone())]);
    base.scene.cinematic = Some(film);
    let mut game = profile.start(&base, Default::default())?;
    assert_eq!(game.follow_view([1., 1.]).unwrap().pose(), key.pose());
    game.step()?;
    assert_eq!(game.follow_view([1., 1.]).unwrap().pose(), key.pose());
    game.step()?;
    assert_eq!(game.follow_view([1., 1.]).unwrap().pose(), next.pose());
    let save = game.checkpoint(&base)?;
    let mut restored = profile.restore(&base, &save, Default::default())?;
    assert_eq!(restored.follow_view([1., 1.]).unwrap().pose(), next.pose());
    for _ in 0..3 {
        restored.step()?;
    }
    assert!(restored.follow_view([1., 1.]).is_none());
    Ok(())
}

#[test]
fn active_effects_use_the_sources_new_slot_even_on_another_actor()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::delivery::{Affliction, Projectile};
    let profile = GameProfile::new()?;
    let base = arena(&["slash", "bash"], 8, 100)?;
    let mut game = profile.start(&base, Default::default())?;
    let source = game.entity(1).unwrap();
    let target = game.entity(2).unwrap();
    game.runtime
        .app
        .world
        .insert(
            target,
            Afflictions {
                active: vec![Affliction {
                    source: 1,
                    slot: 1,
                    damage: 2,
                    remaining: 10,
                    interval: 3,
                    next: 2,
                }],
            },
        )
        .unwrap();
    game.runtime
        .app
        .world
        .insert(
            source,
            Flights {
                shots: vec![Projectile::default()],
            },
        )
        .unwrap();
    let save = game.checkpoint(&base)?;
    for keys in [vec!["bash", "slash"], vec!["slash"], vec!["jab"]] {
        let next = arena(&keys, 8, 100)?;
        let upgraded = profile.upgrade_save(&base, &next, &save)?;
        let loaded = profile.restore(&next, &upgraded, Default::default())?;
        let w = &loaded.runtime.app.world;
        let set = w.get::<SkillSet>(loaded.entity(1).unwrap()).unwrap();
        let shot = w
            .get::<Flights>(loaded.entity(1).unwrap())
            .and_then(|v| v.shots.first());
        let affliction = w
            .get::<Afflictions>(loaded.entity(2).unwrap())
            .and_then(|v| v.active.first());
        assert_eq!(affliction.map(|a| a.slot), set.slot("bash"));
        assert_eq!(shot.map(|s| s.slot), set.slot("slash"));
    }
    Ok(())
}

#[test]
fn replay_refuses_live_commands_and_uses_the_same_order_gate()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = GameProfile::new()?;
    let map = arena(&["slash", "bash"], 8, 100)?;
    let mut game = profile.start(&map, Default::default())?;
    let command = GameplayCommand::Slot {
        actor: 1,
        slot: 1,
        target: 3,
    };
    game.record_actions("arena")?;
    assert!(
        game.issue(GameplayCommand::Move {
            actor: 1,
            point: [f64::NAN, 0.]
        })
        .is_err()
    );
    game.issue(command.clone())?;
    assert!(game.issue(command.clone()).is_err());
    game.step()?;
    let tape = game.finish_recording()?;
    assert_eq!(tape.commands(), 1);
    let mut replay = profile.start(&map, Default::default())?;
    replay.replay_actions("arena", tape)?;
    assert!(replay.issue(command).is_err());
    assert!(replay.cast_slot(1, 0, 2).is_err());
    replay.step()?;
    assert_eq!(
        replay.player_skills()[1].cooldown,
        game.player_skills()[1].cooldown
    );
    Ok(())
}
#[test]
fn cinematic_override_ends_without_pausing_damage_or_cooldown()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::motion::compose;
    use xrack_game::view::cinematic::{ClipKey, TransformKey};
    let profile = GameProfile::new()?;
    let mut map = arena(&["slash", "bash"], 8, 100)?;
    let mut film = Cinematic {
        end: 3,
        autoplay: true,
        ..Default::default()
    };
    let track = film.actors.entry(1).or_default();
    track.poses.insert(
        0,
        TransformKey {
            mm: [1000, 2000, 3000],
            yaw: 78,
            scale: 150,
            visible: true,
            curve: CameraCurve::Cut,
        },
    );
    track.clips.insert(
        0,
        ClipKey {
            name: "entrance".into(),
            looping: false,
            fade: 0,
            offset: 0,
            speed: 100,
            span: 3,
        },
    );
    map.scene.cinematic = Some(film);
    let mut session = profile.start(&map, Default::default())?;
    let pos = session.position(1);
    session.cast_slot(1, 1, 2)?;
    session.step()?;
    let mut grids = Default::default();
    let mesh = Default::default();
    let shot = compose::sample(&mut grids, &session, 1, &mesh);
    assert_eq!(shot.motion.as_ref().unwrap().sample.source, "entrance");
    assert_eq!(shot.facing(19.), (78., [0.; 2]));
    assert_eq!(shot.placement.unwrap().position, [1., 2., 3.]);
    assert_eq!(session.position(1), pos);
    assert!(
        session
            .runtime
            .app
            .world
            .get::<Vitals>(session.entity(2).unwrap())
            .unwrap()
            .health
            < 100
    );
    let cd = session.player_skills()[1].cooldown;
    for _ in 0..6 {
        session.step()?;
    }
    let live = compose::sample(&mut grids, &session, 1, &mesh);
    assert!(live.placement.is_none());
    assert!(live.motion.is_none_or(|m| m.sample.source != "entrance"));
    assert_eq!(session.player_skills()[1].cooldown, cd - 6);
    Ok(())
}

#[test]
fn native_and_hosted_scenes_exchange_checkpoints_and_continue_in_lockstep()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{GameSession, play::SceneWorld};
    let profile = GameProfile::new()?;
    let modules = xrack_game::play::modules()?;
    let map = arena(&["slash", "bash"], 8, 100)?;
    let mut native = SceneWorld::start(&map, &modules)?;
    let mut hosted = profile.start(&map, Default::default())?;
    for tick in 0..18 {
        let command = match tick {
            0 => Some(GameplayCommand::Slot {
                actor: 1,
                slot: 1,
                target: 2,
            }),
            1 => Some(GameplayCommand::Slot {
                actor: 1,
                slot: 0,
                target: 3,
            }),
            2 => Some(GameplayCommand::Move {
                actor: 1,
                point: [1., 0.],
            }),
            _ => None,
        };
        if let Some(c) = command {
            native.issue(&c)?;
            hosted.issue(c)?;
        }
        assert_eq!(native.step_checked()?, hosted.step_checked()?);
        let left = native.checkpoint(&map, &modules)?;
        let right = hosted.checkpoint(&map)?;
        assert_eq!(left.encode()?, right.encode()?, "tick {tick}");
        if tick == 7 {
            hosted = profile.restore(&map, &left, Default::default())?;
            native = SceneWorld::restore(&map, &right, &modules)?;
        }
    }
    Ok(())
}

#[test]
fn deferred_tree_orders_cross_host_boundaries_in_both_saves_and_tapes()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        GameSession,
        play::{SceneWorld, TreeSpawner, spawned_trees},
    };
    let profile = GameProfile::new()?;
    let modules = xrack_game::play::modules()?;
    let mut map = arena(&["slash", "bash"], 8, 100)?;
    let mut data = map.scene.components(1).unwrap().clone();
    data.insert(
        "TreeSpawner".into(),
        Inspection::collect(&TreeSpawner::new(2)).stored,
    );
    map.set_components(1, data)?;
    let mut target = map.scene.components(2).unwrap().clone();
    target.insert(
        "Appearance".into(),
        Inspection::collect(&Appearance::default()).stored,
    );
    map.set_components(2, target)?;
    let mut game = SceneWorld::start(&map, &modules)?;
    game.record_actions("arena", ReplayMode::Strict)?;
    assert!(
        game.issue(&GameplayCommand::SpawnTree {
            owner: 1,
            at: [99999, 0]
        })
        .is_err()
    );
    assert!(
        game.issue(&GameplayCommand::RecycleTree {
            owner: 1,
            root: Some(2)
        })
        .is_err()
    );
    game.issue(&GameplayCommand::SpawnTree {
        owner: 1,
        at: [900, 500],
    })?;
    let file = game.checkpoint(&map, &modules)?;
    let mut loaded = profile.restore(&map, &file, Default::default())?;
    assert!(loaded.spawned_trees(1).is_empty());
    loaded.step()?;
    game.step_checked()?;
    let handles = spawned_trees(&game.app.world, 1);
    assert_eq!(handles.len(), 1);
    assert_eq!(loaded.spawned_trees(1), handles);
    assert_eq!(
        loaded.checkpoint(&map)?.pending_activation(),
        &[handles[0].root().id().unwrap()]
    );
    game.issue(&GameplayCommand::RecycleTree {
        owner: 1,
        root: handles[0].root().id(),
    })?;
    game.step_checked()?;
    let tape = game.finish_recording()?;
    assert_eq!(tape.commands(), 2);
    let mut hosted = profile.start(&map, Default::default())?;
    hosted.replay_actions(
        "arena",
        std::sync::Arc::new(ActionReplay::decode(&tape.encode()?)?),
    )?;
    hosted.step()?;
    assert_eq!(hosted.spawned_trees(1), handles);
    hosted.step()?;
    assert!(hosted.spawned_trees(1).is_empty());
    assert!(hosted.is_paused() && !hosted.is_replaying());
    Ok(())
}
