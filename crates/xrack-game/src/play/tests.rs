//! These scenarios must compile and run without Studio, a compiler or a window.
use super::*;
use crate::{
    GameError, GameSession, GameplayCommand, activity::InputActions, view::cinematic::Cinematic,
};
use std::sync::Arc;
use xrack_ecs::Inspection;

pub(super) fn arena() -> io::Result<WorldMap> {
    let mut map = WorldMap::new([36, 24], [100; 2])?;
    let actor = map.place("spawn", [500, 500])?;
    let foe = map.place("guard", [600, 500])?;
    let stats = Inspection::collect(&Attributes::default()).stored;
    let skill = Skill {
        strength: 12,
        cost: 0,
        range: 3,
        cooldown: 80,
        ..Default::default()
    };
    map.set_components(
        actor,
        [
            (
                "Motion".into(),
                Inspection::collect(&Motion::default()).stored,
            ),
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            ("Attributes".into(), stats.clone()),
            ("Skill".into(), Inspection::collect(&skill).stored),
        ]
        .into(),
    )?;
    map.set_components(foe, [("Attributes".into(), stats)].into())?;
    let mut film = Cinematic {
        autoplay: true,
        ..Default::default()
    };
    film.actors
        .entry(actor)
        .or_default()
        .cues
        .extend([(0, 3), (1, 7)]);
    map.scene.cinematic = Some(film);
    Ok(map)
}
#[test]
fn standalone_world_runs_combat_cues_pause_restore_and_retirement()
-> Result<(), Box<dyn std::error::Error>> {
    let modules = modules()?;
    let map = arena()?;
    let mut scene = SceneWorld::start(&map, &modules)?;
    let hero = scene.layer.entity(1).unwrap();
    let enemy = scene.layer.entity(2).unwrap();
    let life = scene.app.world.get::<Vitals>(enemy).unwrap().health;
    assert_eq!(target_for(&scene.app.world, hero, 0), Some(2));
    assert_eq!(scene.app.world.current_events::<SceneCue>()[0].1, 3);
    scene.issue(&GameplayCommand::Slot {
        actor: 1,
        slot: 0,
        target: 2,
    })?;
    scene.step_checked()?;
    assert!(scene.app.world.get::<Vitals>(enemy).unwrap().health < life);
    assert_eq!(scene.app.world.resource::<SessionStats>().unwrap().casts, 1);
    let file = scene.checkpoint(&map, &modules)?;
    let mut loaded = SceneWorld::restore(&map, &file, &modules)?;
    assert!(loaded.is_paused());
    assert_eq!(loaded.drive_to(3, 4)?, 0);
    assert!(loaded.app.world.current_events::<SceneCue>().is_empty());
    loaded.step_checked()?;
    assert_eq!(loaded.app.world.current_events::<SceneCue>()[0].1, 7);
    loaded.step_checked()?;
    assert!(loaded.app.world.current_events::<SceneCue>().is_empty());
    let first = loaded.roster(&modules).spawn(2)?;
    let stale = loaded.layer.entity(first).unwrap();
    loaded.roster(&modules).retire(first)?;
    assert!(!loaded.app.world.contains(stale));
    let next = loaded.roster(&modules).spawn(2)?;
    assert_ne!(next, first);
    assert_eq!(prototype(&loaded.app.world, &loaded.layer, next), Some(2));
    Ok(())
}
#[test]
fn native_tape_uses_the_same_commands_and_stable_placement_ids()
-> Result<(), Box<dyn std::error::Error>> {
    use replay::{ActionTape, ReplayMode, Trial, fingerprint};
    let modules = modules()?;
    let map = arena()?;
    let mut a = SceneWorld::start(&map, &modules)?;
    let mut trial = Trial::default();
    trial.record_actions_with_mode(&mut a.app.world, &a.layer, 0, "arena", ReplayMode::Gameplay)?;
    let order = GameplayCommand::Move {
        actor: 1,
        point: [0., 0.],
    };
    a.issue(&order)?;
    trial.order(order);
    let check = |world: &SceneWorld| {
        fingerprint(
            &world.app.world,
            world.clock().tick,
            modules.components(),
            &world.systems.time,
            ReplayMode::Gameplay,
            || panic!("no checkpoint in gameplay mode"),
        )
    };
    for _ in 0..3 {
        let clock = a.step_checked()?;
        let sum = check(&a)?;
        assert!(!trial.after_actions(
            &mut a.app.world,
            &a.layer,
            clock.tick,
            sum,
            modules.components()
        )?);
    }
    let tape = ActionTape::decode(&trial.finish_recording()?.encode()?)?;
    let mut b = SceneWorld::start(&map, &modules)?;
    let mut player = Trial::default();
    player.replay_actions(&mut b.app.world, &b.layer, 0, "arena", Arc::new(tape))?;
    for tick in 0..3 {
        for command in player.before_actions(&mut b.app.world, &b.layer, tick)? {
            b.issue(command)?;
        }
        let clock = b.step_checked()?;
        let sum = check(&b)?;
        assert_eq!(
            player.after_actions(
                &mut b.app.world,
                &b.layer,
                clock.tick,
                sum,
                modules.components()
            )?,
            tick == 2
        );
    }
    assert_eq!(
        a.checkpoint(&map, &modules)?.encode()?,
        b.checkpoint(&map, &modules)?.encode()?
    );
    Ok(())
}

#[test]
fn presentation_errors_finish_actor_events_but_never_mask_a_script_failure()
-> Result<(), Box<dyn std::error::Error>> {
    struct Host {
        scene: SceneWorld,
        commits: usize,
        actor_ticks: Vec<u64>,
        reject: bool,
    }
    impl SceneHost for Host {
        fn access(&mut self) -> SceneAccess<'_> {
            self.scene.access()
        }
        fn simulate(&mut self) -> Result<(), GameError> {
            self.scene.app.step()?;
            Err(GameError::Presentation("frame rejected".into()))
        }
        fn actor_events(&mut self) -> Result<(), GameError> {
            self.actor_ticks.push(self.scene.clock().tick);
            if self.reject {
                return Err(GameError::Host("actor failed".into()));
            }
            Ok(())
        }
        fn committed(&mut self) -> Result<(), GameError> {
            self.commits += 1;
            Ok(())
        }
    }
    let mut host = Host {
        scene: SceneWorld::start(&arena()?, &modules()?)?,
        commits: 0,
        actor_ticks: Vec::new(),
        reject: false,
    };
    assert!(matches!(
        step_scene(&mut host),
        Err(GameError::Presentation(_))
    ));
    assert_eq!(host.scene.clock().tick, 1);
    assert_eq!(host.actor_ticks, [1]);
    assert_eq!(host.commits, 1);
    assert!(!host.scene.app.failed());
    host.reject = true;
    assert!(
        matches!(step_scene(&mut host), Err(GameError::Host(message)) if message == "actor failed")
    );
    assert_eq!(host.scene.clock().tick, 1);
    assert_eq!(host.commits, 1);
    assert_eq!(host.actor_ticks, [1, 2]);
    assert!(host.scene.app.failed());
    Ok(())
}

#[test]
fn host_cannot_skip_a_tick_and_publish_actor_events() -> Result<(), Box<dyn std::error::Error>> {
    struct BadHost(SceneWorld);
    impl SceneHost for BadHost {
        fn access(&mut self) -> SceneAccess<'_> {
            self.0.access()
        }
        fn simulate(&mut self) -> Result<(), GameError> {
            Ok(())
        }
        fn actor_events(&mut self) -> Result<(), GameError> {
            panic!("no event without a committed clock")
        }
    }
    let mut bad = BadHost(SceneWorld::start(&arena()?, &modules()?)?);
    assert!(step_scene(&mut bad).is_err());
    assert_eq!(bad.0.clock().tick, 0);
    Ok(())
}

#[test]
fn native_spawner_commits_at_step_end_and_delivers_ready_exactly_once_after_restore()
-> Result<(), Box<dyn std::error::Error>> {
    let mut map = arena()?;
    let mut owner = map.scene.components(1).unwrap().clone();
    owner.insert(
        "TreeSpawner".into(),
        Inspection::collect(&TreeSpawner::new(2)).stored,
    );
    map.set_components(1, owner)?;
    let mut child = map.scene.components(2).unwrap().clone();
    child.insert(
        "Appearance".into(),
        Inspection::collect(&Appearance::default()).stored,
    );
    map.set_components(2, child)?;
    let modules = modules()?;
    let mut scene = SceneWorld::start(&map, &modules)?;
    let id = scene.layer.entity(1).unwrap();
    scene
        .app
        .world
        .get_mut::<TreeSpawner>(id)
        .unwrap()
        .request_spawn([750, 700])
        .unwrap();
    scene.set_paused(true);
    assert_eq!(scene.drive_to(1, 1)?, 0);
    assert_eq!(scene.scene.objects.len(), 2);
    let queued = scene.checkpoint(&map, &modules)?;
    let queued = crate::save::SceneSave::decode(&queued.encode()?)?;
    let mut saved_before = SceneWorld::restore(&map, &queued, &modules)?;
    assert_eq!(saved_before.scene.objects.len(), 2);
    saved_before.step_checked()?;
    scene.step_checked()?;
    assert_eq!(
        scene.checkpoint(&map, &modules)?.encode()?,
        saved_before.checkpoint(&map, &modules)?.encode()?
    );
    let handle = spawned_trees(&scene.app.world, 1)[0];
    assert_eq!(scene.scene.objects.len(), 3);
    assert_eq!(
        scene.app.world.get::<TreeSpawner>(id).unwrap().instances(),
        &[handle.root()]
    );
    let checkpoint = scene.checkpoint(&map, &modules)?;
    let mut resumed = SceneWorld::restore(&map, &checkpoint, &modules)?;
    resumed.step_checked()?;
    let ready = resumed.app.world.current_events::<Ready>();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].1, handle.root().id().unwrap());
    let owner = resumed.layer.entity(1).unwrap();
    resumed
        .app
        .world
        .get_mut::<TreeSpawner>(owner)
        .unwrap()
        .request_recycle(Some(handle.root()))
        .unwrap();
    let recycle = resumed.checkpoint(&map, &modules)?;
    let mut resumed = SceneWorld::restore(&map, &recycle, &modules)?;
    // Restoring creates a different ECS world. Resolve the placement again.
    assert!(!resumed.app.world.contains(owner));
    let owner = resumed.layer.entity(1).unwrap();
    assert!(resolve_tree(&resumed.app.world, &resumed.layer, handle).is_some());
    resumed.step_checked()?;
    assert!(resumed.app.world.current_events::<Ready>().is_empty());
    assert!(resolve_tree(&resumed.app.world, &resumed.layer, handle).is_none());
    assert!(
        resumed
            .app
            .world
            .get_mut::<TreeSpawner>(owner)
            .unwrap()
            .request_recycle(Some(handle.root()))
            .is_err()
    );
    Ok(())
}

#[test]
fn native_session_owns_trial_injection_branching_and_failure_pause()
-> Result<(), Box<dyn std::error::Error>> {
    let map = arena()?;
    let modules = modules()?;
    for mode in [replay::ReplayMode::Gameplay, replay::ReplayMode::Strict] {
        let mut scene = SceneWorld::start(&map, &modules)?;
        scene.record_actions("arena", mode)?;
        let order = GameplayCommand::Slot {
            actor: 1,
            slot: 0,
            target: 2,
        };
        scene.issue(&order)?;
        assert!(scene.issue(&order).is_err());
        scene.drive_to(4, 4)?;
        let tape = scene.finish_recording()?;
        assert_eq!(tape.commands(), 1);
        let mut copy = SceneWorld::start(&map, &modules)?;
        copy.replay_actions("arena", tape.clone())?;
        assert!(copy.issue(&order).is_err());
        assert_eq!(copy.drive_to(8, 8)?, 4);
        assert!(!copy.is_replaying() && copy.is_paused());
        assert_eq!(
            copy.checkpoint(&map, &modules)?.encode()?,
            scene.checkpoint(&map, &modules)?.encode()?
        );
        let mut branch = SceneWorld::start(&map, &modules)?;
        branch.replay_actions("arena", tape.clone())?;
        branch.step_checked()?;
        branch.branch_recording()?;
        branch.step_checked()?;
        assert_eq!(branch.finish_recording()?.ticks(), 2);
        let mut changed = SceneWorld::start(&map, &modules)?;
        changed.replay_actions("arena", tape.clone())?;
        let foe = changed.layer.entity(2).unwrap();
        // Values above maximum health are clamped by the combat timer.
        changed.app.world.get_mut::<Vitals>(foe).unwrap().health /= 2;
        assert!(
            changed
                .step_checked()
                .unwrap_err()
                .to_string()
                .contains("difference at frame 1")
        );
        assert!(changed.is_paused() && !changed.is_replaying());
        assert!(changed.app.failed());
        assert_eq!(changed.clock().tick, 0);
        assert!(changed.checkpoint(&map, &modules).is_err());
        assert!(changed.step_checked().is_err());
        assert!(changed.record_actions("arena", mode).is_err());
        assert!(changed.replay_actions("arena", tape).is_err());
        assert!(!changed.is_recording() && !changed.is_replaying());
        assert!(
            changed
                .issue(&order)
                .unwrap_err()
                .to_string()
                .contains("incomplete simulation tick")
        );
        assert!(changed.roster(&modules).spawn(1).is_err());
        assert_eq!(changed.clock().tick, 0);
    }
    Ok(())
}

#[test]
fn native_pause_drops_pending_input_and_releases_a_sampled_hold_once()
-> Result<(), Box<dyn std::error::Error>> {
    let mut scene = SceneWorld::start(&arena()?, &modules()?)?;
    let id = scene.layer.entity(1).unwrap();
    scene
        .app
        .world
        .get_mut::<InputActions>(id)
        .unwrap()
        .key("d", true);
    scene.step_checked()?;
    assert!(
        scene
            .app
            .world
            .get::<InputActions>(id)
            .unwrap()
            .held("right")
    );
    scene
        .app
        .world
        .get_mut::<InputActions>(id)
        .unwrap()
        .key("Space", true);
    scene.set_paused(true);
    scene.set_paused(true);
    scene.set_paused(false);
    scene.step_checked()?;
    let sample = scene.app.world.get::<InputActions>(id).unwrap();
    assert!(sample.just_released("right"));
    assert!(!sample.just_pressed("interact"));
    scene.step_checked()?;
    assert!(
        !scene
            .app
            .world
            .get::<InputActions>(id)
            .unwrap()
            .just_released("right")
    );
    Ok(())
}

#[test]
fn sparse_trace_names_changed_actor_field_and_observed_hit()
-> Result<(), Box<dyn std::error::Error>> {
    let map = arena()?;
    let modules = modules()?;
    let mut original = SceneWorld::start(&map, &modules)?;
    original.record_actions("arena", replay::ReplayMode::Gameplay)?;
    original.issue(&GameplayCommand::Slot {
        actor: 1,
        slot: 0,
        target: 2,
    })?;
    original.step_checked()?;
    let expected = original
        .app
        .world
        .get::<Vitals>(original.layer.entity(2).unwrap())
        .unwrap()
        .health;
    let tape = original.finish_recording()?;
    assert_eq!(tape.diagnostic_ticks(), 1);
    let mut copy = SceneWorld::start(&map, &modules)?;
    copy.replay_actions(
        "arena",
        Arc::new(replay::ActionTape::decode(&tape.encode()?)?),
    )?;
    let id = copy.layer.entity(2).unwrap();
    copy.app.world.get_mut::<Vitals>(id).unwrap().health -= 5;
    let error = copy.step_checked().unwrap_err().to_string();
    for text in [
        "frame 1",
        "actor #2",
        "Vitals.health",
        &format!("expected {expected}"),
        &format!("actual {}", expected - 5),
        "from #1",
    ] {
        assert!(
            error.contains(text),
            "assertion failed: missing {text:?} in {error}"
        );
    }
    Ok(())
}

#[test]
fn combat_hold_leaves_dialogue_and_film_running_without_duplicate_cues()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::activity::{Beat, Cue};
    let modules = modules()?;
    let mut map = arena()?;
    let mut data = map.scene.components(1).unwrap().clone();
    let lines = Sequence {
        beats: vec![
            Beat {
                duration: 4,
                cue: Cue::Dialogue("Wait".into()),
                ..Default::default()
            },
            Beat {
                duration: 1,
                cue: Cue::Award {
                    key: "coin".into(),
                    amount: 5,
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    data.insert("Sequence".into(), Inspection::collect(&lines).stored);
    map.set_components(1, data)?;
    let mut game = SceneWorld::start(&map, &modules)?;
    game.record_actions("arena", replay::ReplayMode::Gameplay)?;
    game.issue(&GameplayCommand::Slot {
        actor: 1,
        slot: 0,
        target: 2,
    })?;
    game.pace(Pacing::new(100, 4, true, true)?);
    for _ in 0..4 {
        assert!(!game.pulse()?);
    }
    let actor = game.layer.entity(1).unwrap();
    assert_eq!(game.clock().tick, 0);
    assert_eq!(game.systems.time.film_tick(0), 4);
    assert_eq!(game.app.world.get::<Sequence>(actor).unwrap().cursor, 1);
    assert_eq!(game.app.world.resource::<Facts>().unwrap().value("coin"), 0);
    assert_eq!(game.app.world.get::<Vitals>(actor).unwrap().cooldown, 0);
    let file = game.checkpoint(&map, &modules)?;
    let mut saved = SceneWorld::restore(&map, &file, &modules)?;
    saved.step_checked()?;
    assert!(game.pulse()?);
    assert_eq!(
        game.app
            .world
            .current_events::<SceneCue>()
            .iter()
            .map(|v| v.1)
            .collect::<Vec<_>>(),
        vec![7]
    );
    assert_eq!(saved.app.world.current_events::<SceneCue>().len(), 1);
    assert_eq!(game.app.world.resource::<Facts>().unwrap().value("coin"), 5);
    assert_eq!(game.app.world.get::<Vitals>(actor).unwrap().cooldown, 80);
    let tape = game.finish_recording()?;
    let mut replay = SceneWorld::start(&map, &modules)?;
    replay.replay_actions("arena", tape)?;
    replay.step_checked()?;
    assert_eq!(replay.app.world.current_events::<SceneCue>().len(), 1);
    game.pace(Pacing::new(50, 0, false, false)?);
    for _ in 0..8 {
        game.pulse()?;
    }
    assert_eq!(game.clock().tick, 5);
    assert_eq!(game.app.world.get::<Vitals>(actor).unwrap().cooldown, 76);
    assert!(game.app.world.current_events::<SceneCue>().is_empty());
    Ok(())
}

#[test]
fn closing_bridge_replans_to_a_lift_and_resumes_mid_crossing()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::navigation::traversal::*;
    let mut map = arena()?;
    let net = map.place("routes", [800, 1000])?;
    let npc = map.place("courier", [1000, 1200])?;
    let graph = TraversalMap {
        points: [[0, 0, 0], [1000, 0, 0], [0, 3000, 0], [1000, 3000, 0]]
            .into_iter()
            .map(|p| Landing {
                millimetres: p,
                floor: if p[1] == 0 { 0 } else { 1 },
            })
            .collect(),
        links: vec![
            Link {
                kind: Passage::Door,
                wait_ticks: 1,
                ..Default::default()
            },
            Link {
                from: 1,
                to: 3,
                kind: Passage::Bridge,
                ..Default::default()
            },
            Link {
                from: 0,
                to: 2,
                kind: Passage::Lift,
                wait_ticks: 2,
                travel_ticks: 4,
                ..Default::default()
            },
            Link {
                from: 2,
                to: 3,
                ..Default::default()
            },
        ],
    };
    assert_eq!(graph.route(0, 3), Some(vec![0, 1]));
    let mut shut = graph.clone();
    shut.set_open(1, false)?;
    assert_eq!(shut.route(0, 3), Some(vec![2, 3]));
    shut.set_open(2, false)?;
    assert!(shut.route(0, 3).is_none());
    map.set_components(
        net,
        [("TraversalMap".into(), Inspection::collect(&graph).stored)].into(),
    )?;
    let agent = TraversalAgent {
        network: EntityRef::new(net),
        goal: 3,
        ..Default::default()
    };
    map.set_components(
        npc,
        [("TraversalAgent".into(), Inspection::collect(&agent).stored)].into(),
    )?;
    let follower = map.place("pursuer", [1200, 1200])?;
    let chase = TraversalAgent {
        network: EntityRef::new(net),
        follow: EntityRef::new(npc),
        ..Default::default()
    };
    map.set_components(
        follower,
        [("TraversalAgent".into(), Inspection::collect(&chase).stored)].into(),
    )?;
    let modules = modules()?;
    let mut conflict = map.clone();
    let mut data = map.scene.components(npc).unwrap().clone();
    data.insert(
        "CharacterMotor".into(),
        Inspection::collect(&crate::physics::CharacterMotor::default()).stored,
    );
    conflict.set_components(npc, data)?;
    assert!(SceneWorld::start(&conflict, &modules).is_err());
    let mut live = SceneWorld::start(&map, &modules)?;
    live.record_actions("arena", replay::ReplayMode::Gameplay)?;
    live.step_checked()?;
    live.issue(&GameplayCommand::Passage {
        network: net,
        link: 0,
        open: false,
    })?;
    live.drive_to(5, 5)?;
    let id = live.layer.entity(npc).unwrap();
    let y = live
        .app
        .world
        .get::<LocalTransform>(id)
        .unwrap()
        .0
        .origin()
        .y;
    assert_eq!(y, 1.5);
    let shown = world_pose(&live.app.world, &live.layer, &live.pivots, npc).unwrap();
    assert_eq!(shown.origin().y, y);
    let checkpoint = live.checkpoint(&map, &modules)?;
    let mut resumed = SceneWorld::restore(&map, &checkpoint, &modules)?;
    for scene in [&mut resumed, &mut live] {
        scene.issue(&GameplayCommand::Passage {
            network: net,
            link: 0,
            open: true,
        })?;
        scene.step_checked()?;
        scene.step_checked()?;
        let arrived = scene.app.world.current_events::<Arrived>();
        assert_eq!((arrived[0].floor, arrived[0].kind), (1, Passage::Lift));
        scene.step_checked()?;
        let cursor = scene
            .app
            .world
            .get::<TraversalAgent>(scene.layer.entity(npc).unwrap())
            .unwrap();
        assert_eq!((cursor.landing, cursor.replans), (3, 3));
        let follower = scene
            .app
            .world
            .get::<TraversalAgent>(scene.layer.entity(follower).unwrap())
            .unwrap();
        assert_eq!(follower.goal, 2);
    }
    let mut player = SceneWorld::start(&map, &modules)?;
    player.replay_actions("arena", live.finish_recording()?)?;
    assert_eq!(player.drive_to(12, 12)?, 8);
    assert_eq!(
        player.checkpoint(&map, &modules)?.encode()?,
        resumed.checkpoint(&map, &modules)?.encode()?
    );
    Ok(())
}

#[test]
fn module_replay_fields_participate_in_checks_and_sparse_reports()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::components::authored;
    #[derive(Component, Reflect, Default, Clone)]
    struct Heat {
        charge: i32,
    }
    let mut modules = modules()?;
    let build = || authored::<Heat>("Heat").replay_field("charge", |h| i64::from(h.charge));
    assert!(
        modules
            .declare(vec![build().replay_field("charge", |_| 1).build()])
            .is_err()
    );
    modules.declare(vec![build().build()])?;
    let mut map = arena()?;
    let mut components = map.scene.components(1).unwrap().clone();
    components.insert(
        "Heat".into(),
        Inspection::collect(&Heat { charge: -7 }).stored,
    );
    map.set_components(1, components)?;
    let mut source = SceneWorld::start(&map, &modules)?;
    source.record_actions("arena", replay::ReplayMode::Gameplay)?;
    source.step_checked()?;
    let tape = source.finish_recording()?;
    let mut peer = SceneWorld::start(&map, &modules)?;
    peer.replay_actions(
        "arena",
        Arc::new(replay::ActionTape::decode(&tape.encode()?)?),
    )?;
    let actor = peer.layer.entity(1).unwrap();
    peer.app.world.get_mut::<Heat>(actor).unwrap().charge = 42;
    let err = peer.step_checked().unwrap_err().to_string();
    assert!(err.contains("Heat.charge, expected -7, actual 42"), "{err}");
    Ok(())
}

fn field_demo() -> io::Result<WorldMap> {
    use crate::view::{
        CameraCurve,
        cinematic::{FieldKey, FieldTrack},
    };
    let mut map = arena()?;
    let film = map.scene.cinematic.as_mut().unwrap();
    film.end = 30;
    film.actors.get_mut(&1).unwrap().fields.insert(
        0,
        FieldTrack {
            component: "Appearance".into(),
            path: "pitch".into(),
            keys: [(0, 0), (30, 100)]
                .map(|(at, n)| {
                    (
                        at,
                        FieldKey {
                            value: n.to_string(),
                            curve: CameraCurve::Linear,
                        },
                    )
                })
                .into(),
        },
    );
    WorldMap::from_scene(&map.to_scene()?)
}

#[test]
fn reflected_lanes_sample_roundtrip_and_reject_invalid_batches()
-> Result<(), Box<dyn std::error::Error>> {
    let mut map = field_demo()?;
    let modules = modules()?;
    let mut game = SceneWorld::start(&map, &modules)?;
    let hero = game.layer.entity(1).unwrap();
    let film = map.scene.cinematic.as_mut().unwrap();
    use crate::view::cinematic::{Lane, RangeEdit};
    let lanes = [Lane::Field(1, 0)].into();
    let original = film.clone();
    assert!(
        film.edit_range(&lanes, [0, 0], RangeEdit::Copy(30))
            .is_err()
    );
    assert_eq!(*film, original);
    film.edit_range(&lanes, [0, 30], RangeEdit::Reverse)?;
    assert_eq!(film.actors[&1].fields[&0].keys[&0].value, "100");
    film.edit_range(&lanes, [0, 30], RangeEdit::Reverse)?;
    let apply = |film: &Cinematic, world: &mut World, n| {
        film.apply_fields(modules.registry(), world, |_| Some(hero), n)
    };
    let world = &mut game.app.world;
    assert_eq!(apply(film, world, 15.)?, 1);
    assert_eq!(world.get::<Appearance>(hero).unwrap().pitch, 50);
    assert_eq!(apply(film, world, 15.)?, 0);
    let actor = film.actors.get_mut(&1).unwrap();
    let mut other = actor.fields[&0].clone();
    other.path = "roll".into();
    other.keys.get_mut(&0).unwrap().value = "999".into();
    actor.fields.insert(1, other);
    assert!(apply(film, world, 0.).is_err());
    assert_eq!(world.get::<Appearance>(hero).unwrap().pitch, 50);
    assert!(SceneWorld::start(&map, &modules).is_err());
    Ok(())
}

#[test]
fn local_clock_preserves_fraction_across_save_and_controls_children()
-> Result<(), Box<dyn std::error::Error>> {
    let mut map = field_demo()?;
    map.reparent(2, Some(1))?;
    let mut root = map.scene.components(1).unwrap().clone();
    root.insert(
        "TimeDomain".into(),
        Inspection::collect(&TimeDomain {
            percent: 50,
            ..Default::default()
        })
        .stored,
    );
    map.set_components(1, root)?;
    let mut child = map.scene.components(2).unwrap().clone();
    child.insert(
        "ActorTimer".into(),
        Inspection::collect(&ActorTimer {
            remaining: 10,
            ..Default::default()
        })
        .stored,
    );
    map.set_components(2, child)?;
    let modules = modules()?;
    let mut game = SceneWorld::start(&map, &modules)?;
    game.step_checked()?;
    let first = game.layer.entity(1).unwrap();
    assert_eq!(game.app.world.get::<Appearance>(first).unwrap().pitch, 0);
    let file = game.checkpoint(&map, &modules)?;
    let mut game = SceneWorld::restore(&map, &file, &modules)?;
    let root = game.layer.entity(1).unwrap();
    let child = game.layer.entity(2).unwrap();
    assert_eq!(LocalStep::frame(&game.app.world, child, 500), 0);
    assert!(!LocalStep::active(&game.app.world, child));
    game.step_checked()?;
    let remaining = |g: &SceneWorld| g.app.world.get::<ActorTimer>(child).unwrap().remaining;
    assert_eq!(remaining(&game), 9);
    assert_eq!(LocalStep::frame(&game.app.world, child, 500), 1);
    let pitch = game.app.world.get::<Appearance>(root).unwrap().pitch;
    assert!(pitch > 0);
    game.app.world.get_mut::<TimeDomain>(root).unwrap().paused = true;
    game.step_checked()?;
    assert_eq!(remaining(&game), 9);
    assert_eq!(game.app.world.get::<Appearance>(root).unwrap().pitch, pitch);
    game.app
        .world
        .insert(
            child,
            TimeDomain {
                mode: TimeMode::WhenParentPaused,
                ..Default::default()
            },
        )
        .unwrap();
    game.step_checked()?;
    assert_eq!(remaining(&game), 8);
    game.app.world.get_mut::<TimeDomain>(root).unwrap().paused = false;
    game.step_checked()?;
    assert_eq!(remaining(&game), 8);
    game.app.world.get_mut::<TimeDomain>(child).unwrap().mode = TimeMode::Always;
    game.step_checked()?;
    assert_eq!(remaining(&game), 7);
    game.app.world.remove::<TimeDomain>(root);
    game.app.world.remove::<TimeDomain>(child);
    game.step_checked()?;
    assert!(game.app.world.get::<LocalStep>(child).is_none());
    Ok(())
}

#[test]
fn local_cues_follow_the_same_clock_as_fields_without_resume_bursts()
-> Result<(), Box<dyn std::error::Error>> {
    let modules = modules()?;
    let mut map = field_demo()?;
    let film = map.scene.cinematic.as_mut().unwrap();
    film.end = 1;
    film.repeat = true;
    let actor = film.actors.get_mut(&1).unwrap();
    let keys = &mut actor.fields.get_mut(&0).unwrap().keys;
    let end = keys.remove(&30).unwrap();
    keys.insert(1, end);
    keys.get_mut(&0).unwrap().value = "15".into();
    let mut data = map.scene.components(1).unwrap().clone();
    data.insert(
        "TimeDomain".into(),
        Inspection::collect(&TimeDomain {
            percent: 50,
            ..Default::default()
        })
        .stored,
    );
    map.set_components(1, data)?;
    let mut game = SceneWorld::start(&map, &modules)?;
    let hero = game.layer.entity(1).unwrap();
    let events = |g: &SceneWorld| {
        g.app
            .world
            .current_events::<SceneCue>()
            .iter()
            .map(|cue| cue.1)
            .collect::<Vec<_>>()
    };
    assert_eq!(events(&game), [3]);
    assert_eq!(game.app.world.get::<Appearance>(hero).unwrap().pitch, 15);
    for _ in 0..3 {
        game.step_checked()?;
        assert!(events(&game).is_empty());
    }
    game.app.world.get_mut::<TimeDomain>(hero).unwrap().paused = true;
    for _ in 0..8 {
        game.step_checked()?;
        assert!(events(&game).is_empty());
    }
    game.app.world.get_mut::<TimeDomain>(hero).unwrap().paused = false;
    game.step_checked()?;
    assert_eq!(events(&game), [7]);
    assert_eq!(game.app.world.get::<Appearance>(hero).unwrap().pitch, 100);
    for _ in 0..3 {
        game.step_checked()?;
        assert!(events(&game).is_empty());
    }
    game.step_checked()?;
    assert_eq!(events(&game), [3]);
    Ok(())
}

#[test]
fn fast_clock_composes_and_retains_remainder_and_ordered_cues()
-> Result<(), Box<dyn std::error::Error>> {
    let mut map = field_demo()?;
    map.reparent(2, Some(1))?;
    for (id, percent) in [(1, 250), (2, 150)] {
        let mut data = map.scene.components(id).unwrap().clone();
        data.insert(
            "TimeDomain".into(),
            Inspection::collect(&TimeDomain {
                percent,
                ..Default::default()
            })
            .stored,
        );
        data.insert(
            "ActorTimer".into(),
            Inspection::collect(&ActorTimer {
                remaining: 100,
                ..Default::default()
            })
            .stored,
        );
        map.set_components(id, data)?;
    }
    let film = map.scene.cinematic.as_mut().unwrap();
    film.actors
        .get_mut(&1)
        .unwrap()
        .cues
        .extend([(2, 8), (3, 9), (4, 10)]);
    let modules = modules()?;
    let mut scene = SceneWorld::start(&map, &modules)?;
    let count = |s: &SceneWorld, id| {
        s.app
            .world
            .get::<ActorTimer>(s.layer.entity(id).unwrap())
            .unwrap()
            .remaining
    };
    scene.step_checked()?;
    assert_eq!((count(&scene, 1), count(&scene, 2)), (98, 97));
    let save = scene.checkpoint(&map, &modules)?;
    let mut live = SceneWorld::restore(&map, &save, &modules)?;
    live.step_checked()?;
    assert_eq!((count(&live, 1), count(&live, 2)), (95, 93));
    assert_eq!(
        live.app
            .world
            .current_events::<SceneCue>()
            .iter()
            .map(|e| e.1)
            .collect::<Vec<_>>(),
        [8, 9]
    );
    let child = live.layer.entity(2).unwrap();
    live.app.world.get_mut::<TimeDomain>(child).unwrap().percent = 400;
    live.step_checked()?;
    assert_eq!(LocalStep::count(&live.app.world, child), 8);
    live.step_checked()?;
    assert_eq!(LocalStep::count(&live.app.world, child), 8);
    Ok(())
}

#[test]
fn authored_spaces_restore_half_pulses_and_pause_separately()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::physics::PhysicsSpace;
    let mut map = WorldMap::new([20, 20], [100; 2])?;
    let space = map.place("arena", [100, 100])?;
    let falling = map.place("orb", [300, 300])?;
    let ordinary = map.place("orb", [300, 300])?;
    map.set_components(
        space,
        [
            (
                "PhysicsSpace".into(),
                Inspection::collect(&PhysicsSpace::default()).stored,
            ),
            (
                "TimeDomain".into(),
                Inspection::collect(&TimeDomain {
                    percent: 150,
                    ..Default::default()
                })
                .stored,
            ),
        ]
        .into(),
    )?;
    let motion = Inspection::collect(&Motion {
        gravity: true,
        height: 8,
        speed: 0,
    })
    .stored;
    map.set_components(
        falling,
        [
            (
                "PhysicsSpace".into(),
                Inspection::collect(&PhysicsSpace {
                    owner: xrack_ecs::EntityRef::new(space),
                    ..Default::default()
                })
                .stored,
            ),
            ("Motion".into(), motion.clone()),
        ]
        .into(),
    )?;
    map.set_components(ordinary, [("Motion".into(), motion)].into())?;
    let map = WorldMap::from_scene(&map.to_scene()?)?;
    let modules = modules()?;
    let mut game = SceneWorld::start(&map, &modules)?;
    let vy = |game: &SceneWorld, id| {
        game.app
            .world
            .get::<Velocity>(game.layer.entity(id).unwrap())
            .unwrap()
            .linear
            .y
    };
    game.step_checked()?;
    assert_eq!(game.app.host.space_count(), 1);
    assert_eq!(vy(&game, falling), vy(&game, ordinary));
    let save = game.checkpoint(&map, &modules)?;
    let mut copy = SceneWorld::restore(&map, &save, &modules)?;
    for scene in [&mut game, &mut copy] {
        scene.step_checked()?;
    }
    assert!((vy(&game, falling) - vy(&copy, falling)).abs() < 1e-6);
    assert!((vy(&game, falling) - 1.5 * vy(&game, ordinary)).abs() < 0.001);
    let clock = copy.layer.entity(space).unwrap();
    copy.app.world.get_mut::<TimeDomain>(clock).unwrap().paused = true;
    let paused = vy(&copy, falling);
    let old = vy(&copy, ordinary);
    copy.step_checked()?;
    assert_eq!(vy(&copy, falling), paused);
    assert!(vy(&copy, ordinary) < old);
    Ok(())
}

#[test]
fn fast_motion_keeps_the_travel_pose_across_multiple_local_steps()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::animation::{Animator, Player, Pose};
    let mut map = arena()?;
    let mut data = map.scene.components(1).unwrap().clone();
    data.insert(
        "Motion".into(),
        Inspection::collect(&Motion {
            speed: 1,
            ..Default::default()
        })
        .stored,
    );
    data.insert(
        "TimeDomain".into(),
        Inspection::collect(&TimeDomain {
            percent: 200,
            ..Default::default()
        })
        .stored,
    );
    data.insert(
        "Animator".into(),
        Inspection::collect(&Animator::default()).stored,
    );
    map.set_components(1, data)?;
    let mut game = SceneWorld::start(&map, &modules()?)?;
    let id = game.layer.entity(1).unwrap();
    let origin = |game: &SceneWorld| {
        game.app
            .world
            .get::<LocalTransform>(id)
            .unwrap()
            .0
            .origin()
            .x
    };
    let start = origin(&game);
    for _ in 0..3 {
        game.step_checked()?;
    }
    assert!((origin(&game) - start - 0.12).abs() < 1e-6);
    assert_eq!(
        game.app.world.get::<Player>(id).unwrap().state,
        Pose::Travel
    );
    Ok(())
}

#[test]
fn independent_arenas_route_ai_targets_groups_and_restore_by_mount()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        WorldSet,
        brain::{Brain, Decision},
        groups::{Delivery, GroupMessage, Groups},
        perception::{Engagement, Faction, Perception, TargetChanged},
        worlds::PostError,
    };
    let mut map = arena()?;
    for id in [1, 2] {
        let mut data = map.scene.components(id).unwrap().clone();
        let mut g = Groups::default();
        g.join("guards")?;
        data.insert("Groups".into(), Inspection::collect(&g).stored);
        data.insert(
            "Faction".into(),
            Inspection::collect(&Faction { team: id }).stored,
        );
        if id == 1 {
            data.insert(
                "Brain".into(),
                Inspection::collect(&Brain::default()).stored,
            );
            data.insert(
                "Perception".into(),
                Inspection::collect(&Perception::default()).stored,
            );
        }
        map.set_components(id, data)?;
    }
    let modules = modules()?;
    let mut worlds = WorldSet::new();
    let a = worlds.mount(SceneWorld::start(&map, &modules)?)?;
    let b = worlds.mount(SceneWorld::start(&map, &modules)?)?;
    let actor = |id| worlds.get(id).unwrap().layer.entity(1).unwrap();
    let (left, right) = (actor(a), actor(b));
    assert_ne!(left, right);
    assert!(!worlds.world(b).unwrap().contains(left));
    worlds.set_ai_enabled(b, false)?;
    let tx = worlds.sender(a)?;
    let notify = |sender| GameplayCommand::Notify {
        sender,
        group: "guards".into(),
        value: 41,
        delivery: Delivery::Forward,
    };
    tx.command(notify(1))?;
    tx.command(notify(9999))?;
    let reports = worlds.advance(STEP);
    assert_eq!(reports[&a].accepted, 1);
    assert_eq!(reports[&a].rejected.len(), 1);
    assert!(reports.values().all(|r| r.steps == 1 && r.error.is_none()));
    let wa = worlds.world(a).unwrap();
    let wb = worlds.world(b).unwrap();
    assert_eq!(wa.current_events::<GroupMessage>().len(), 2);
    assert!(
        wa.current_events::<GroupMessage>()
            .iter()
            .all(|msg| msg.sender == left && wa.contains(msg.recipient))
    );
    assert!(wb.current_events::<GroupMessage>().is_empty());
    assert_eq!(wa.get::<Engagement>(left).unwrap().target, 2);
    assert_eq!(wa.current_events::<TargetChanged>()[0].actor, left);
    assert!(wb.current_events::<TargetChanged>().is_empty());
    assert!(wb.get::<Decision>(right).is_none_or(|d| d.ticks == 0));
    let save = worlds.get(a).unwrap().checkpoint(&map, &modules)?;
    worlds.pause(a, true)?;
    tx.command(notify(1))?;
    worlds.set_ai_enabled(b, true)?;
    worlds.advance(STEP);
    assert_eq!(
        worlds
            .world(b)
            .unwrap()
            .get::<Engagement>(right)
            .unwrap()
            .target,
        2
    );
    let next = worlds.replace(a, || SceneWorld::restore(&map, &save, &modules))?;
    assert_eq!(tx.command(notify(1)), Err(PostError::Closed));
    assert!(worlds.get(next).unwrap().is_paused());
    assert_eq!(worlds.step(next)?.steps, 1);
    assert!(
        worlds
            .world(next)
            .unwrap()
            .current_events::<GroupMessage>()
            .is_empty()
    );
    assert_eq!(worlds.get(b).unwrap().clock().tick, 2);
    Ok(())
}

#[test]
fn parallel_arena_steps_produce_the_same_checkpoints_and_cues()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::WorldSet;
    let modules = modules()?;
    let map = field_demo()?;
    let make = || -> Result<_, Box<dyn std::error::Error>> {
        let mut worlds = WorldSet::new();
        for rate in [50, 100, 150, 250] {
            let id = worlds.mount(SceneWorld::start(&map, &modules)?)?;
            worlds.set_rate(id, rate)?;
            worlds.sender(id)?.command(GameplayCommand::Slot {
                actor: 1,
                slot: 0,
                target: 2,
            })?;
        }
        Ok(worlds)
    };
    let (mut a, mut b) = (make()?, make()?);
    let pool = xrack_ecs::ComputeBudget::new(std::num::NonZeroUsize::new(4).unwrap());
    for elapsed in [STEP, STEP / 2, STEP * 3, STEP, STEP * 8, STEP / 2] {
        let l = a.advance(elapsed);
        let r = b.advance_parallel(elapsed, &pool);
        for (left, right) in a.ids().zip(b.ids()) {
            assert_eq!(
                (l[&left].steps, l[&left].dropped),
                (r[&right].steps, r[&right].dropped)
            );
            assert!(r[&right].error.is_none() && l[&left].error.is_none());
            let (x, y) = (a.get(left).unwrap(), b.get(right).unwrap());
            assert_eq!(
                x.checkpoint(&map, &modules)?.encode()?,
                y.checkpoint(&map, &modules)?.encode()?
            );
            let cues = |s: &SceneWorld| {
                s.app
                    .world
                    .current_events::<SceneCue>()
                    .iter()
                    .map(|cue| cue.1)
                    .collect::<Vec<_>>()
            };
            assert_eq!(cues(x), cues(y));
        }
    }
    Ok(())
}
