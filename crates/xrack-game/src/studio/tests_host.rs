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

#[test]
fn host_palette_and_atomic_component_changes_use_the_game_registry() -> Test {
    let game = Game::new("score")?
        .module::<Counter<false>>()?
        .archetype("counter", &["Score"])?
        .with_step(std::time::Duration::from_nanos(16_666_667))?;
    assert_eq!(ModuleInfo::from_game(&game).step_nanos, 16_666_667);
    assert!(game.clone().archetype("bad", &["Missing"]).is_err());
    let mut host = Host::open(&game, session()?, &map()?.to_tiled()?)?;
    let edit = |host: &mut Host<'_>, ids: Vec<u32>, action: scene::Action| {
        let world = host.view().world;
        host.handle(Request::Author { world, ids, action }, &[], &mut |_, _| {
            Err(invalid("unexpected frame"))
        })
    };
    let (_, bytes) = edit(
        &mut host,
        vec![],
        scene::Action::Create {
            kind: "counter".into(),
            at: [5, 7],
            parent: None,
        },
    )?;
    let doc = WorldMap::from_tiled(&bytes)?;
    assert!(doc.scene.components(2).unwrap().contains_key("Score"));
    let world = host.view().world;
    let detach = scene::Action::Detach {
        component: "Score".into(),
    };
    assert!(edit(&mut host, vec![1, 99], detach.clone()).is_err());
    assert_eq!(host.view().world, world);
    let (_, bytes) = edit(&mut host, vec![1, 2], detach)?;
    assert!(
        WorldMap::from_tiled(&bytes)?
            .scene
            .components(1)
            .is_none_or(|d| d.is_empty())
    );
    let (_, bytes) = edit(
        &mut host,
        vec![1, 2],
        scene::Action::Attach {
            component: "Score".into(),
        },
    )?;
    assert!(
        WorldMap::from_tiled(&bytes)?
            .scene
            .components(1)
            .unwrap()
            .contains_key("Score")
    );
    let kernel = scene::Action::CapturePrefab {
        name: "Counter".into(),
    };
    let (_, bytes) = edit(&mut host, vec![1], kernel.clone())?;
    assert_eq!(WorldMap::from_tiled(&bytes)?.scene.prefabs().len(), 1);
    assert!(edit(&mut host, vec![2], kernel).is_err());
    let (_, bytes) = edit(
        &mut host,
        vec![],
        scene::Action::PlacePrefab {
            index: 0,
            at: [44, 44],
        },
    )?;
    assert_eq!(WorldMap::from_tiled(&bytes)?.scene.instances().len(), 2);
    Ok(())
}

#[test]
fn standard_component_families_install_and_validate_dependencies() -> Test {
    let game = Game::new("tools")?
        .systems(Systems::Planar)
        .standard_components()?;
    let mut map = WorldMap::new([20, 20], [16; 2])?;
    let id = map.place("actor", [20, 30])?;
    let mut data = Default::default();
    for key in ["AnimationLayers", "Area2D", "InputActions", "RayCast2D"] {
        game.modules().registry().attach_data(&mut data, key)?;
    }
    assert!(data.contains_key("Animator"));
    map.set_components(id, data)?;
    assert_eq!(
        ModuleInfo::from_game(&game).domains["InputActions"],
        crate::ComponentDomain::Input
    );
    assert_eq!(game.headless(map, 3)?.app.time().tick, 3);
    Ok(())
}

#[test]
fn visual_tools_validate_before_replacing_the_draft_and_scrub_without_mutating_it() -> Test {
    use crate::{
        animation::AnimationLayers,
        physics::{Area2D, Shape2D},
    };
    use xrack_ecs::Reflect;
    let game = Game::new("tools")?.standard_components()?;
    let mut doc = WorldMap::new([16, 16], [32, 32])?;
    let id = doc.place("actor", [50, 50])?;
    let mut host = Host::open(&game, session()?, &doc.to_tiled()?)?;
    let layer = |fade_in| scene::Action::EditLayer {
        index: 0,
        clip: "Walk".into(),
        start: 3,
        duration: 20,
        fade_in,
        fade_out: 4,
        weight: 75,
        remove: false,
    };
    let edit = |h: &mut Host<'_>, action| {
        let world = h.view().world;
        h.handle(
            Request::Author {
                world,
                ids: vec![id],
                action,
            },
            &[],
            &mut |_, _| unreachable!(),
        )
    };
    let old = host.view().world;
    assert!(edit(&mut host, layer(19)).is_err());
    assert_eq!(host.view().world, old);
    edit(&mut host, layer(3))?;
    let (_, bytes) = edit(
        &mut host,
        scene::Action::EditDetector {
            shape: 2,
            width: 80,
            depth: 32,
            x: 4,
            z: -8,
            yaw: 30,
        },
    )?;
    let map = WorldMap::from_tiled(&bytes)?;
    let fields = map.scene.components(id).unwrap();
    assert_eq!(
        AnimationLayers::from_fields(&fields["AnimationLayers"])?.tracks[0].duration,
        20
    );
    let area = Area2D::from_fields(&fields["Area2D"])?;
    assert_eq!(area.footprint.shape, Shape2D::Capsule);
    assert_eq!(area.footprint.z, -8);
    let world = host.view().world;
    host.handle(
        Request::Scrub { world, tick: 31 },
        &[],
        &mut |_, _| unreachable!(),
    )?;
    assert_eq!(host.view().tick, 31);
    assert_eq!(
        host.handle(Request::Export, &[], &mut |_, _| unreachable!())?
            .1,
        bytes
    );
    Ok(())
}
