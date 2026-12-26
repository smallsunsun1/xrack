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

#[test]
fn host_injects_resources_and_updates_overlapping_queries() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_ecs::{Component, Local, Or, Read, Res, ResMut, Resource, System, With, Write};
    #[derive(Component)]
    struct Standby;
    #[derive(Resource)]
    struct Limit(u32);
    #[derive(Resource, Default)]
    struct Report {
        ticks: u32,
        changed: usize,
        total: u32,
    }
    let mut world = World::new();
    let full = world.spawn((Battery(99), Reserve(3)));
    let spare = world.spawn((Battery(30), Standby));
    world.spawn((Battery(50),));
    world.insert_resource(Limit(100));
    world.insert_resource(Report::default());
    let mut plan = Schedule::new();
    plan.system(
        "host",
        &[],
        System::params::<(Res<Limit>, ResMut<Report>, Local<u32>)>(
            |(limit, report, tick), queries, _| {
                *tick += 1;
                report.ticks = *tick;
                report.changed = queries
                    .filtered::<(Write<Battery>,), With<Reserve>>(|_, (mut b,)| {
                        b.0 = limit.0.min(b.0 + 1)
                    })
                    .unwrap();
                report.total = 0;
                queries
                    .filtered::<(Read<Battery>,), Or<(With<Reserve>, With<Standby>)>>(|_, (b,)| {
                        report.total += b.0
                    })
                    .unwrap();
            },
        )?,
    );
    plan.run(&mut world)?;
    plan.run(&mut world)?;
    let state = world.resource::<Report>().unwrap();
    assert_eq!((state.ticks, state.changed, state.total), (2, 1, 130));
    assert_eq!(world.get::<Battery>(full).unwrap().0, 100);
    assert_eq!(world.get::<Battery>(spare).unwrap().0, 30);
    Ok(())
}

#[test]
fn host_schedules_typed_resources_and_complementary_writers()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Not, Read, Res, ResMut, Resource, System, With, Write};
    #[derive(Resource)]
    struct Budget(u32);
    #[derive(Resource)]
    struct Sum(u32);

    let mut world = World::new();
    let charged = world.spawn((Battery(10), Reserve(3)));
    let spare = world.spawn((Battery(10),));
    world.insert_resource(Budget(100));
    world.insert_resource(Sum(0));
    world.pack_archetypes(&[]);
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.system(
        "charge",
        &[],
        System::each_filtered::<(Write<Battery>, Read<Reserve>), With<Reserve>>(
            |_, (mut battery, reserve), _| battery.0 += reserve.0,
        )?,
    );
    plan.system(
        "drain",
        &[],
        System::each_filtered::<(Write<Battery>,), Not<With<Reserve>>>(|_, (mut battery,), _| {
            battery.0 -= 1
        })?,
    );
    plan.system(
        "audit",
        &["charge", "drain"],
        System::params_for::<(Res<Budget>, ResMut<Sum>), (Read<Battery>,)>(
            |(budget, sum), rows, _| {
                rows.for_each(|_, (b,)| sum.0 += b.0.min(budget.0));
            },
        )?,
    );
    plan.system(
        "settle",
        &["audit"],
        System::resources::<(ResMut<Budget>, Res<Sum>)>(|(budget, sum), _| budget.0 -= sum.0)?,
    );
    plan.prepare(&mut world)?;
    plan.run(&mut world)?;
    assert_eq!(world.get::<Battery>(charged).unwrap().0, 13);
    assert_eq!(world.get::<Battery>(spare).unwrap().0, 9);
    assert_eq!(world.resource::<Budget>().unwrap().0, 78);
    Ok(())
}
