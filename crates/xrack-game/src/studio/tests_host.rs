use super::{objects::*, *};
use crate::{Game, GameModule, Plugin, Systems, map::WorldMap, save::ModuleResources};
use xrack_ecs::{
    Component, EditError, Fields, Reflect, Registry, Resource, Schedule, System, World, Write,
};

#[derive(Default, Clone, Component, Reflect)]
struct Old {
    score: i32,
}
#[derive(Default, Clone, Component, Reflect)]
struct Score {
    points: i32,
}
#[derive(Resource, Default, Reflect)]
struct Count {
    steps: i32,
}
#[derive(Default)]
struct Counter<const CURRENT: bool>(i32);
impl<const CURRENT: bool> Plugin for Counter<CURRENT> {
    fn build(self, w: &mut World, schedule: &mut Schedule) {
        w.insert_resource(Count { steps: 10 });
        let rate = self.0;
        if CURRENT {
            schedule.system(
                "score",
                &[],
                System::each::<(Write<Score>,)>(move |_, (mut item,), _| item.points += rate),
            );
        } else {
            schedule.system(
                "score",
                &[],
                System::each::<(Write<Old>,)>(move |_, (mut item,), _| item.score += rate),
            );
        }
        schedule.system(
            "count",
            &[],
            System::write(|w, _| {
                if let Some(count) = w.resource_mut::<Count>() {
                    count.steps += 1;
                }
            }),
        );
    }
}
impl<const CURRENT: bool> GameModule for Counter<CURRENT> {
    const ID: &'static str = "test.score";
    fn register(r: &mut Registry) -> Result<(), EditError> {
        if CURRENT {
            r.register_migrating::<Score>("Score", 2, |v, fields| {
                if v != 1 {
                    return Err(EditError::InvalidVersion);
                }
                let mut next = fields.clone();
                let value = next.remove("score").ok_or(EditError::UnknownField)?;
                next.insert("points".into(), value);
                Ok(next)
            })
        } else {
            r.register::<Old>("Score")
        }
    }
    fn save_resources(scope: &mut ModuleResources<'_>) -> io::Result<()> {
        scope.register::<Count>("total", 1)
    }
}
fn map() -> io::Result<WorldMap> {
    let mut map = WorldMap::new([40, 20], [32, 32])?;
    let id = map.place("actor", [22, 35])?;
    map.set_components(
        id,
        [("Score".into(), Fields::from([("score".into(), "4".into())]))].into(),
    )?;
    Ok(map)
}
type Test = Result<(), Box<dyn std::error::Error>>;
#[test]
fn configured_modules_use_isolated_worlds_and_restore_migrated_snapshots() -> Test {
    let game = Game::new("drill")?.configured(|| Counter::<false>(2))?;
    assert!(game.clone().module::<Counter<false>>().is_err());
    let before = game.headless(map()?, 7)?;
    let other = game.start(map()?)?;
    assert_eq!(other.app.world.resource::<Count>().unwrap().steps, 10);
    let save = game.checkpoint(&before)?;
    let upgrade = Game::new("drill")?.configured(|| Counter::<true>(3))?;
    let original = map()?;
    let mut resumed = upgrade.restore(&original, &save)?;
    assert_eq!(resumed.map, original);
    assert_eq!(resumed.app.time().tick, 7);
    assert_eq!(resumed.app.world.resource::<Count>().unwrap().steps, 17);
    assert_eq!(
        resumed.app.world.query::<Score>().next().unwrap().1.points,
        18
    );
    resumed.app.step()?;
    let again = upgrade.restore(&original, &upgrade.checkpoint(&resumed)?)?;
    assert_eq!(again.app.time().tick, 8);
    assert_eq!(
        again.app.world.query::<Score>().next().unwrap().1.points,
        21
    );
    assert!(ModuleInfo::from_game(&upgrade).compatible_with(&ModuleInfo::from_game(&game)));
    assert!(!ModuleInfo::from_game(&game).compatible_with(&ModuleInfo::from_game(&upgrade)));
    let mut future = ModuleInfo::from_game(&upgrade);
    let resource = future.resources.keys().next().unwrap().to_owned();
    future.resources.insert(resource.clone(), 2);
    assert!(!future.compatible_with(&ModuleInfo::from_game(&game)));
    future.migrating_resources.push(resource);
    assert!(future.compatible_with(&ModuleInfo::from_game(&game)));
    assert_eq!(before.app.world.query::<Old>().next().unwrap().1.score, 18);
    Ok(())
}
#[test]
fn presets_install_valid_schedules() -> Test {
    for systems in [Systems::Minimal, Systems::Planar, Systems::Gameplay] {
        let app = Game::new("sample")?
            .systems(systems)
            .headless(WorldMap::new([2, 2], [32, 32])?, 2)?;
        assert_eq!(app.app.time().tick, 2);
    }
    Ok(())
}
fn session() -> io::Result<Session> {
    let offer = Hello::new("score", "test", false);
    offer.negotiate(&offer)
}
#[test]
fn portable_host_tracks_draft_revision_and_rejects_stale_edits_and_bad_handoffs() -> Test {
    let game = Game::new("score")?.module::<Counter<false>>()?;
    let mut host = Host::open(&game, session()?, &map()?.to_tiled()?)?;
    let world = host.view().world;
    let mut no_draw = |_: &crate::RunningGame, _| Err(invalid("Unexpected render"));
    let (_, tree) = host.handle(Request::Outliner { world }, &[], &mut no_draw)?;
    let tree = scene::Tree::decode(&tree, world)?;
    assert_eq!(tree.live.len(), 1);
    let target = Target {
        world,
        object: tree.nodes[0].object.as_ref().unwrap().id,
        component: "Score".into(),
        version: 1,
    };
    let (Reply::Inspector { inspector }, _) = host.handle(
        Request::Inspect {
            target: target.clone(),
            offset: 0,
        },
        &[],
        &mut no_draw,
    )?
    else {
        panic!()
    };
    let edit = Request::Patch {
        target,
        revision: inspector.revision,
        edits: vec![Edit::Set {
            path: "score".into(),
            value: Value::Int(17),
        }],
    };
    let (Reply::Opened { view }, bytes) = host.handle(edit.clone(), &[], &mut no_draw)? else {
        panic!()
    };
    assert_ne!(view.world, world);
    assert_eq!(
        WorldMap::from_tiled(&bytes)?.scene.components(1).unwrap()["Score"]["score"],
        "17"
    );
    assert!(host.handle(edit, &[], &mut no_draw).is_err());
    assert!(
        host.handle(
            Request::ResumeCheckpoint { world: view.world },
            b"malformed",
            &mut no_draw
        )
        .is_err()
    );
    assert_eq!(host.view().world, view.world);
    assert_eq!(host.handle(Request::Export, &[], &mut no_draw)?.1, bytes);
    Ok(())
}
