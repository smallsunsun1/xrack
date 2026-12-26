use xrack_ecs::{Execution, Schedule, World};
use xrack_example_recharge::{Battery, Recharge, Reserve};
use xrack_game::{Game, GameModule, Plugin, PluginBundle, PluginCatalog, map::WorldMap};

#[test]
fn independent_host_loads_a_pinned_plugin() -> Result<(), Box<dyn std::error::Error>> {
    let mut catalog = PluginCatalog::default();
    catalog.register::<Recharge>(vec![])?;
    let bytes = catalog.resolve(&[Recharge::ID])?.encode()?;
    let lock = PluginBundle::decode(&bytes)?;
    let game = catalog.install(Game::new("battery")?, &lock)?;
    let mut runtime = game.start(WorldMap::new([8, 8], [16, 16])?)?;
    let app = &mut runtime.app;
    app.schedule.set_execution(Execution::Parallel);
    let id = app.world.spawn((Battery(97), Reserve(9)));
    for _ in 0..3 {
        app.step()?;
    }
    assert_eq!(app.world.get::<Battery>(id).unwrap().0, 100);
    assert_eq!(app.world.get::<Reserve>(id).unwrap().0, 6);
    Ok(())
}

#[derive(Default)]
struct Future;
impl Plugin for Future {
    fn build(self, _: &mut World, _: &mut Schedule) {
        panic!("incompatible factory ran");
    }
}
impl GameModule for Future {
    const ID: &'static str = "example.future";
    const HOST_API: (u32, u32) = (2, 3);
}
#[test]
fn incompatible_plugin_fails_before_installation() -> std::io::Result<()> {
    let mut catalog = PluginCatalog::default();
    assert!(catalog.register::<Future>(vec![]).is_err());
    assert!(Game::new("future")?.module::<Future>().is_err());
    Ok(())
}
