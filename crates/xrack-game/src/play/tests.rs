//! These scenarios must compile and run without Studio, a compiler or a window.
use super::*;
use crate::{
    GameError, GameSession, GameplayCommand, activity::InputActions, view::cinematic::Cinematic,
};
use std::sync::Arc;
use xrack_ecs::Inspection;

fn arena() -> io::Result<WorldMap> {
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
            ReplayMode::Gameplay,
            || panic!("no checkpoint in gameplay mode"),
        )
    };
    for _ in 0..3 {
        let clock = a.step_checked()?;
        let sum = check(&a)?;
        assert!(!trial.after_actions(&mut a.app.world, &a.layer, clock.tick, sum)?);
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
            player.after_actions(&mut b.app.world, &b.layer, clock.tick, sum)?,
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
