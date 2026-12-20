use super::*;
use xrack_ecs::{Fields, World};
use xrack_game::{Plugin, save::ModuleResources};

#[derive(Default, Resource, Reflect)]
struct Wallet {
    coins: u64,
}
#[derive(Default, Resource, Reflect)]
struct Quests {
    complete: u32,
}
#[derive(Default)]
struct Economy;
impl Plugin for Economy {
    fn build(self, world: &mut World, _: &mut Schedule) {
        world.insert_resource(Wallet { coins: 25 });
        world.insert_resource(Quests::default());
    }
}
impl GameModule for Economy {
    const ID: &'static str = "test.economy";
    fn register(_: &mut Registry) -> Result<(), EditError> {
        Ok(())
    }
    fn save_resources(schema: &mut ModuleResources<'_>) -> io::Result<()> {
        schema.register_migrating::<Wallet>("bank", 2, |old, fields| {
            if old != 1 {
                return Err(invalid("unknown wallet schema"));
            }
            let coins = fields.get("gold").ok_or_else(|| invalid("no gold"))?;
            Ok(Fields::from([("coins".into(), coins.clone())]))
        })?;
        schema.register::<Quests>("quests", 1)
    }
}

#[test]
fn module_resources_survive_disk_fork_and_live_reconfiguration() -> io::Result<()> {
    let profile = GameProfile::new()?.with::<Economy>()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    map.place("spawn", [1200, 500])?;
    let mut s = profile.start(&map, Default::default())?;
    s.runtime.app.world.insert_resource(Wallet { coins: 93 });
    s.runtime.app.world.insert_resource(Quests { complete: 2 });
    let mut next = map.clone();
    next.place("guard", [900, 200])?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.xrsave");
    s.save(&map, &path)?;
    for copy in [
        s.fork(&map)?,
        profile.load(&map, &path, Default::default())?,
        s.migrate(&map, &next, Default::default(), HostHealth::default())?,
    ] {
        assert_eq!(
            copy.runtime.app.world.resource::<Wallet>().unwrap().coins,
            93
        );
        assert_eq!(
            copy.runtime
                .app
                .world
                .resource::<Quests>()
                .unwrap()
                .complete,
            2
        );
    }
    assert!(
        GameProfile::new()?
            .load(&map, &path, Default::default())
            .is_err()
    );
    let legacy = GameProfile::new()?
        .start(&map, Default::default())?
        .checkpoint(&map)?;
    let up = profile.restore(&map, &legacy, Default::default())?;
    assert_eq!(up.runtime.app.world.resource::<Wallet>().unwrap().coins, 25);
    Ok(())
}

#[test]
fn module_resources_upgrade_and_reject_partial_restore() -> io::Result<()> {
    let profile = GameProfile::new()?.with::<Economy>()?;
    let schema = profile.resource_schema();
    let mut world = World::default();
    world.insert_resource(Wallet { coins: 42 });
    assert!(schema.capture(&world).is_err());
    let mut old = xrack_ecs::ComponentData::from([
        (
            "module/test.economy/bank@1".into(),
            Fields::from([("gold".into(), "81".into())]),
        ),
        (
            "module/test.economy/quests@1".into(),
            Fields::from([("complete".into(), "bad".into())]),
        ),
    ]);
    assert!(schema.restore(&mut world, &old).is_err());
    assert_eq!(world.resource::<Wallet>().unwrap().coins, 42);
    old.remove("module/test.economy/quests@1");
    schema.restore(&mut world, &old)?;
    assert_eq!(world.resource::<Wallet>().unwrap().coins, 81);
    for suffix in ["2", "3", "0", "01", "unknown"] {
        let key = format!("module/test.economy/bank@{suffix}");
        old.insert(key.clone(), Default::default());
        assert!(schema.restore(&mut world, &old).is_err());
        old.remove(&key);
    }
    let mut clone = schema.clone();
    assert!(clone.register::<Economy>().is_err());
    assert_eq!(clone.declarations().count(), 2);
    Ok(())
}
