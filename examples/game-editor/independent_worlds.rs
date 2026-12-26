//! Two instances of the same arena with separate clocks, AI and event streams.
use std::io;
use xrack_ecs::{Resource, Stage, System};
use xrack_game::{
    GameSession, WorldId, WorldSet,
    brain::Decision,
    map::WorldMap,
    play::{self, SceneWorld},
    worlds::{PostError, ai_enabled},
};

struct Ping;
#[derive(Resource, Default, Clone, Copy)]
struct Counters {
    updates: u64,
    messages: u64,
}

fn instrument(game: &mut SceneWorld, counters: Counters) {
    game.app.world.insert_resource(counters);
    game.app.schedule.system(
        "arena.metrics",
        &[],
        System::write(|w, _| {
            let received = w.current_events::<Ping>().len() as u64;
            if let Some(stats) = w.resource_mut::<Counters>() {
                stats.updates += 1;
                stats.messages += received;
            }
        })
        .in_stage(Stage::Input),
    );
}

fn show(worlds: &WorldSet, name: &str, id: WorldId) -> io::Result<()> {
    let scene = worlds
        .get(id)
        .ok_or_else(|| io::Error::other("Arena retired"))?;
    let w = &scene.app.world;
    let stats = w
        .resource::<Counters>()
        .ok_or_else(|| io::Error::other("Missing counters"))?;
    let decisions = w.query::<Decision>().filter(|(_, d)| d.ticks > 0).count();
    println!(
        "{name:<12} {:>5} {:>8} {:>5} {:>9} {:>8} {:>8}",
        scene.clock().tick,
        stats.updates,
        if ai_enabled(w) { "on" } else { "off" },
        decisions,
        stats.messages,
        if scene.is_paused() {
            "paused"
        } else {
            "running"
        }
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let map = WorldMap::from_scene(include_bytes!("samples/arena.xrscene"))?;
    let modules = play::modules()?;
    let mut worlds = WorldSet::new();
    let start = || -> io::Result<SceneWorld> {
        let mut game = SceneWorld::start(&map, &modules)?;
        instrument(&mut game, Counters::default());
        Ok(game)
    };
    let left = worlds.mount(start()?)?;
    let right = worlds.mount(start()?)?;
    let tx = worlds.sender(left)?;
    worlds.set_rate(left, 150)?;
    worlds.set_ai_enabled(right, false)?;
    tx.send(Ping)?;
    println!("Arena         Tick  Updates    AI  Deciders Messages    State");
    let advance = |worlds: &mut WorldSet| -> Result<(), xrack_game::GameError> {
        for report in worlds.advance(play::STEP).into_values() {
            if let Some(error) = report.error {
                return Err(error);
            }
        }
        Ok(())
    };
    advance(&mut worlds)?;
    show(&worlds, "A", left)?;
    show(&worlds, "B", right)?;
    worlds.pause(right, true)?;
    worlds.sender(right)?.send(Ping)?;
    advance(&mut worlds)?;
    show(&worlds, "A", left)?;
    show(&worlds, "B", right)?;
    let saved = worlds.hibernate(left, |scene| {
        let stats = *scene
            .app
            .world
            .resource::<Counters>()
            .ok_or_else(|| io::Error::other("Missing counters"))?;
        Ok((scene.checkpoint(&map, &modules)?, stats))
    })?;
    assert_eq!(tx.send(Ping), Err(PostError::Closed));
    worlds.pause(right, false)?;
    worlds.set_ai_enabled(right, true)?;
    advance(&mut worlds)?;
    let fresh = worlds.wake(&saved, |(save, stats)| {
        let mut game = SceneWorld::restore(&map, save, &modules)?;
        instrument(&mut game, *stats);
        Ok(game)
    })?;
    advance(&mut worlds)?;
    show(&worlds, "A restored", fresh)?;
    show(&worlds, "B", right)?;
    worlds.unload(fresh)?;
    worlds.unload(right)?;
    Ok(())
}
