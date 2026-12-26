//! A host deliberately outside both plugin crates.
use meter_example::{Level, Meter, Peak, Samples};
use recharge::{Battery, Recharge, Reserve};
use xrack_ecs::Execution;
use xrack_game::{Game, GameModule, PluginCatalog, map::WorldMap};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut catalog = PluginCatalog::default();
    catalog.register::<Meter>(vec![])?;
    assert!(catalog.resolve(&[Meter::ID]).is_err());
    assert!(Game::new("missing")?.module::<Meter>().is_err());
    catalog.register::<Recharge>(vec![])?;
    let lock = catalog.resolve(&[Meter::ID])?;
    assert!(
        lock.modules()
            .iter()
            .map(|m| m.id.as_str())
            .eq([Recharge::ID, Meter::ID])
    );
    let game = catalog.install(Game::new("battery")?, &lock)?;
    let mut running = game.start(WorldMap::new([8, 8], [16, 16])?)?;
    let app = &mut running.app;
    app.schedule.set_execution(Execution::Parallel);
    app.schedule.set_profiling(true);
    let mut actors = Vec::new();
    for _ in 0..10000 {
        actors.push(
            app.world
                .spawn((Battery(90), Reserve(20), Level::default(), Peak::default())),
        );
    }
    for &id in actors.iter().rev() {
        app.world
            .insert(id, Samples::default())
            .map_err(|_| "invalid actor")?;
    }
    app.step()?;
    app.world.remove::<Samples>(actors[1]);
    app.step()?;
    app.world
        .insert(actors[1], Samples::default())
        .map_err(|_| "invalid actor")?;
    app.step()?;
    for (i, id) in actors.into_iter().enumerate() {
        assert_eq!(app.world.get::<Level>(id).map(|v| v.0), Some(96));
        assert_eq!(app.world.get::<Peak>(id).map(|v| v.0), Some(110));
        assert_eq!(
            app.world.get::<Samples>(id).map(|v| v.0),
            Some(if i == 1 { 1 } else { 3 })
        );
    }
    let timing = app
        .schedule
        .timings()
        .iter()
        .find(|s| s.name == "meter.sample")
        .ok_or("missing meter timing")?;
    assert_eq!(timing.rows, Some(10000));
    println!(
        "Verified {} modules and 10000 actors in {} meter batches",
        lock.modules().len(),
        timing.row_batches
    );
    Ok(())
}
#[test]
fn external_host_runs_both_modules() -> Result<(), Box<dyn std::error::Error>> {
    main()
}
