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

#[test]
fn declared_host_queries_update_and_read_back_the_same_column()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{Read, ResMut, Resource, System, Write};
    #[derive(Resource)]
    struct Charge(u32);
    type Steps = ((Write<Battery>, Read<Reserve>), (Read<Battery>,));
    let mut world = World::new();
    world.spawn((Battery(2), Reserve(4)));
    world.spawn((Battery(7),));
    world.insert_resource(Charge(0));
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    plan.system(
        "charge",
        &[],
        System::params_for_queries::<(ResMut<Charge>,), Steps>(|(sum,), mut queries, _| {
            queries
                .first()
                .for_each(|_, (mut level, rate)| level.0 += rate.0);
            sum.0 = 0;
            queries.second().for_each(|_, (b,)| sum.0 += b.0);
        })?,
    );
    plan.system(
        "observe reserve",
        &[],
        System::queries::<((Read<Reserve>,), (Read<Reserve>,))>(|mut queries, _| {
            assert_eq!(queries.second().for_each(|_, (r,)| assert_eq!(r.0, 4)), 1);
        })?,
    );
    assert_eq!(plan.batches()?.len(), 1);
    plan.run(&mut world)?;
    assert_eq!(world.resource::<Charge>().unwrap().0, 13);
    Ok(())
}

#[test]
fn host_mixes_runtime_chosen_queries_and_scoped_rows() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::{QueryBatch, Read, System, Write};
    let mut world = World::new();
    let id = world.spawn((Battery(7), Reserve(3)));
    let mut plan = Schedule::new();
    plan.set_execution(Execution::Parallel);
    let mut batch = QueryBatch::new();
    batch.each::<(Write<Battery>, Read<Reserve>)>("charge", |_, (mut level, rate), _| {
        level.0 += rate.0
    });
    batch.each::<(Read<Battery>,)>("check", |_, (level,), _| assert_eq!(level.0, 10));
    plan.system(
        "drive",
        &[],
        System::query_set(move |set, commands| {
            if set.get::<Reserve>(id).is_some() {
                set.run_batch(&mut batch, commands).unwrap();
            }
            let cost = 2;
            set.par_each::<(Write<Battery>,)>(commands, |_, (mut b,), _| b.0 -= cost)
                .unwrap();
        }),
    );
    type Access = ((Write<Battery>, Read<Reserve>),);
    plan.system(
        "observe",
        &["drive"],
        System::queries::<Access>(|mut views, _| {
            views
                .try_each::<(Read<Battery>,)>(|_, (b,)| assert_eq!(b.0, 8))
                .unwrap();
        })?,
    );
    plan.run(&mut world)?;
    assert_eq!(world.get::<Battery>(id).unwrap().0, 8);
    Ok(())
}
