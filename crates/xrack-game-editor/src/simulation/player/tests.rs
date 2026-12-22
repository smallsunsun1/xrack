use super::*;
use crate::GameModule;
use xrack_ecs::{EditError, Reflect, Registry, Resource, Schedule, World};
use xrack_game::{Plugin, map::WorldMap, save::ModuleResources};

#[derive(Default, Resource, Reflect)]
struct Progress {
    score: u64,
}
#[derive(Default)]
struct Custom;
impl Plugin for Custom {
    fn build(self, world: &mut World, _: &mut Schedule) {
        world.insert_resource(Progress::default());
    }
}
impl GameModule for Custom {
    const ID: &'static str = "test.player";
    fn register(_: &mut Registry) -> Result<(), EditError> {
        Ok(())
    }
    fn save_resources(schema: &mut ModuleResources<'_>) -> io::Result<()> {
        schema.register::<Progress>("progress", 1)
    }
}
fn write(root: &Path) -> io::Result<()> {
    let mut catalog = SceneCatalog::default();
    catalog.add("arena")?;
    catalog.set_entry(1)?;
    catalog.set_modules(GameProfile::new()?.with::<Custom>()?.modules())?;
    fs::write(root.join("scenes.json"), catalog.encode()?)?;
    fs::write(
        root.join("assets.json"),
        xrack_assets::AssetDatabase::default().manifest()?,
    )?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    map.place("spawn", [1200, 500])?;
    for i in 0..2 {
        fs::write(root.join(catalog.file(i)?), map.to_scene()?)?;
    }
    Ok(())
}

#[test]
fn restart_uses_trusted_modules_and_never_replays_background_time() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let saves = tempfile::tempdir()?;
    write(dir.path())?;
    assert!(PlayerProject::open(dir.path(), GameProfile::new()?).is_err());
    let open = || PlayerProject::open(dir.path(), GameProfile::new()?.allow::<Custom>()?);
    let project = open()?;
    let level = project.catalog().entry();
    assert!(project.start(level, dir.path()).is_err());
    let mut session = project.start(level, saves.path())?;
    let ms = Duration::from_millis;
    assert_eq!(session.frame(ms(1))?, 0);
    assert_eq!(session.frame(ms(46))?, 2);
    assert!(session.frame(ms(40)).is_err());
    session
        .simulation
        .session
        .runtime
        .app
        .world
        .insert_resource(Progress { score: 43 });
    session.suspend()?;
    assert_eq!(session.frame(ms(4000))?, 0);
    session.resume();
    assert_eq!(session.frame(ms(5000))?, 0);
    assert_eq!(session.frame(ms(5015))?, 1);
    assert_eq!(session.frame(ms(9000))?, 8);
    drop(session);
    drop(project);
    let project = open()?;
    let mut session = project.start(level, saves.path())?;
    assert_eq!(session.simulation.tick(), 2);
    assert!(!session.simulation.session.runtime.app.paused());
    assert_eq!(
        session
            .simulation
            .session
            .runtime
            .app
            .world
            .resource::<Progress>()
            .unwrap()
            .score,
        43
    );
    assert_eq!(session.frame(ms(1))?, 0);
    assert_eq!(session.frame(ms(21))?, 1);
    assert_eq!(project.start(0, saves.path())?.simulation.tick(), 0);
    let slot = saves.path().join("arena.xrsave");
    fs::write(&slot, b"corrupt")?;
    assert!(session.suspend().is_err());
    assert_eq!(session.frame(ms(99))?, 0);
    assert!(project.start(level, saves.path()).is_err());
    assert_eq!(fs::read(slot)?, b"corrupt");
    Ok(())
}

#[test]
fn selective_update_preserves_live_world_and_checks_rollback() -> io::Result<()> {
    use xrack_assets::{AssetDatabase, cook::CookIndex};
    let source = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let saves = tempfile::tempdir()?;
    let root = source.path();
    write(root)?;
    let mut db = AssetDatabase::default();
    for name in [
        "assets.json",
        "scenes.json",
        "scene.xrscene",
        "arena.xrscene",
    ] {
        db.register(name, name.into(), Default::default())?;
    }
    let index = || CookIndex::build(&db, root, "portable-1");
    let store = PlayerStore::new(
        dir.path(),
        saves.path(),
        GameProfile::new()?.allow::<Custom>()?,
    )?;
    let file = |path: &Path, _| fs::File::open(root.join(path));
    let initial = index()?;
    let old = store.install(&initial, 1 << 20, file)?;
    assert!(store.rollback().is_err());
    let manifest = root.join("scenes.json");
    let mut catalog = old.catalog().clone();
    catalog.set_entry(0)?;
    fs::write(&manifest, catalog.encode()?)?;
    let patch = index()?;
    let fetch = |path: &Path, size| {
        assert_eq!(path, Path::new("scenes.json"));
        file(path, size)
    };
    assert!(
        store
            .install(&patch, 1 << 20, |_, _| Ok(&b"bad"[..]))
            .is_err()
    );
    assert!(
        store
            .install(&patch, 1 << 20, |_, _| Err::<fs::File, _>(
                io::Error::other("offline")
            ))
            .is_err()
    );
    assert_eq!(store.current()?.catalog().entry(), 1);
    let next = store.install(&patch, 1 << 20, fetch)?;
    assert_eq!(next.catalog().entry(), 0);
    assert_eq!(old.catalog().entry(), 1);
    old.start(1, saves.path())?.suspend()?;
    assert_eq!(next.last_level(saves.path())?, 1);
    assert_eq!(
        store
            .bootstrap(&initial, 1 << 20, |_, _| -> io::Result<fs::File> {
                panic!("unexpected downgrade")
            })?
            .catalog()
            .entry(),
        0
    );
    assert_eq!(store.rollback()?.catalog().entry(), 1);
    assert_eq!(store.rollback()?.catalog().entry(), 0);
    // The payload is valid, but an existing save belongs to another scene
    // revision. Installation must fail without losing the active release.
    let mut changed = WorldMap::new([36, 24], [100, 100])?;
    changed.place("spawn", [1500, 500])?;
    fs::write(root.join("arena.xrscene"), changed.to_scene()?)?;
    let incompatible = store.install(&index()?, 1 << 20, file);
    assert!(
        incompatible
            .err()
            .is_some_and(|e| e.to_string().contains("different scene revision"))
    );
    assert_eq!(store.current()?.catalog().entry(), 0);
    fs::write(root.join("arena.xrscene"), b"invalid")?;
    assert!(store.install(&index()?, 1 << 20, file).is_err());
    assert_eq!(store.current()?.catalog().entry(), 0);
    fs::write(old.root.join("scene.xrscene"), b"tampered")?;
    assert!(store.rollback().is_err());
    assert_eq!(store.current()?.catalog().entry(), 0);
    Ok(())
}

#[test]
fn streamed_scene_uses_referenced_meshes_and_defers_inactive_inputs() -> io::Result<()> {
    use xrack_assets::AssetDatabase;
    let dir = tempfile::tempdir()?;
    let saves = tempfile::tempdir()?;
    let root = dir.path();
    write(root)?;
    let mut db = AssetDatabase::default();
    for name in ["first.obj", "second.obj", "unused.obj"] {
        db.register(name, name.into(), Default::default())?;
        fs::write(
            root.join(name),
            if name == "unused.obj" {
                "invalid"
            } else {
                "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n"
            },
        )?;
    }
    fs::write(root.join("assets.json"), db.manifest()?)?;
    for (scene, key) in [("scene", "first.obj"), ("arena", "second.obj")] {
        let mut map = WorldMap::new([36, 24], [100, 100])?;
        map.place(key, [700, 500])?;
        fs::write(root.join(format!("{scene}.xrscene")), map.to_scene()?)?;
    }
    let profile = GameProfile::new()?.allow::<Custom>()?;
    let project = PlayerProject::open_streaming(root, profile)?;
    let mut first = project.start(0, saves.path())?;
    assert_eq!(
        first.assets().meshes.keys().collect::<Vec<_>>(),
        ["first.obj"]
    );
    assert!(project.preload(2).is_err());
    let wait = |index| {
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while project.load_status(index) == LoadStatus::Pending && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        project.load_status(index)
    };
    assert_eq!(project.preload(1)?, LoadStatus::Pending);
    assert_ne!(project.preload(1)?, LoadStatus::Cold);
    assert_eq!(wait(1), LoadStatus::Ready);
    // The worker pinned its snapshot. A later I/O failure must not leak into
    // the staged level, or invalidate the running world's handles.
    fs::write(root.join("second.obj"), "invalid")?;
    let second = project.start(1, saves.path())?;
    assert_eq!(
        second.assets().meshes.keys().collect::<Vec<_>>(),
        ["second.obj"]
    );
    assert_eq!(project.load_status(1), LoadStatus::Cold);
    project.preload(1)?;
    assert_eq!(wait(1), LoadStatus::Cold);
    assert!(project.start(1, saves.path()).is_err());
    first.advance(1)?;
    assert_eq!(first.simulation.tick(), 1);
    assert!(first.assets().meshes["first.obj"].is_loaded());
    Ok(())
}

#[test]
fn picking_samples_the_rendered_height_in_both_camera_orientations() -> io::Result<()> {
    use crate::scenery::{ground_scale, pick_ground, terrain_mesh};
    use xrack_game::terrain::{Surface, Terrain};
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    assert_eq!(pick_ground(&map, [1., -2.], true)?, [1., -2.]);
    map.scene.terrain = Some(Terrain::sample([12, 8], 100, |_| 200, |_| Surface::Grass)?);
    assert!(terrain_mesh(&map)?.is_loaded());
    assert_eq!(ground_scale(&map), [3., 3.]);
    let height = map.scene.terrain.as_ref().unwrap().elevation([0., 0.]);
    let shift = height * 14. / 48.;
    for (side, expected) in [(true, [1. + shift, -2.]), (false, [1., -2. + shift])] {
        let found = pick_ground(&map, [1., -2.], side)?;
        assert!((found[0] - expected[0]).abs() < 1e-6 && (found[1] - expected[1]).abs() < 1e-6);
    }
    assert!(pick_ground(&map, [999., 0.], false).is_err());
    Ok(())
}

#[test]
fn spatial_cells_follow_the_observer_without_losing_gameplay_or_saves() -> io::Result<()> {
    use xrack_game::scene::SceneTransform;
    let folder = tempfile::tempdir()?;
    let saves = tempfile::tempdir()?;
    let root = folder.path();
    write(root)?;
    let profile = GameProfile::new()?.with::<Custom>()?;
    let mut map = WorldMap::new_scene()?;
    let hero = map.place_3d("spawn", None, SceneTransform::at([0., 0., 0.]))?;
    let bound = map.place_3d("guard", None, SceneTransform::at([3072., 1., 0.]))?;
    map.set_components(bound, {
        let mut fields = map.scene.components(bound).unwrap().clone();
        profile.attach_data(&mut fields, "Collider").unwrap();
        fields
    })?;
    let parent = map.place_3d("banner", None, SceneTransform::at([3000., 0., 0.]))?;
    let child = map.place_3d("flag", Some(parent), SceneTransform::at([1., 1., 1.]))?;
    for n in -24..=24 {
        map.place_3d(
            "oak",
            None,
            SceneTransform::at([128. * f64::from(n) + 0.25, 0., 0.]),
        )?;
    }
    let (core, bytes) = map
        .separate_static_cells(&profile, |p| p.kind != "spawn")?
        .unwrap();
    assert_eq!(core.objects.len(), 4);
    assert!(
        core.objects
            .iter()
            .all(|p| [hero, bound, parent, child].contains(&p.id))
    );
    fs::write(root.join("scene.xrscene"), core.to_scene()?)?;
    fs::write(root.join("scene.xrscene.xrcells"), bytes)?;
    let project = PlayerProject::open_streaming(root, profile)?;
    let mut game = project.start(0, saves.path())?;
    game.verify_cells()?;
    assert_eq!(game.cell_usage().total, 49);
    assert_eq!(game.cell_usage().active, 3);
    assert!(game.static_visuals().all(|row| row.pose.x.abs() < 129.));
    for center in [20., -20., 0.] {
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        loop {
            game.update_cells([center * 128., 0., 0.])?;
            let s = game.cell_usage();
            assert!(s.active <= 5 && s.resident_bytes + s.loading_bytes <= 32 << 20);
            if s.active == 5 {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "Page load timed out");
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(
            game.static_visuals()
                .all(|p| (p.pose.x - center * 128.).abs() < 257.)
        );
        assert!(game.simulation.session.entity(bound).is_some());
    }
    assert!(game.update_cells([f64::NAN, 0., 0.]).is_err());
    let view_a = [0.; 3];
    let view_b = [128. * 20., 0., 0.];
    let future = [-128. * 12., 0., 0.];
    let limit = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        game.update_cell_views(&[view_a, view_b, view_b], &[future])?;
        let usage = game.cell_usage();
        assert_eq!(usage.observers, 2);
        if usage.active == 10 && usage.prefetched == 3 {
            assert_eq!(usage.missing_near, 0);
            break;
        }
        assert!(
            std::time::Instant::now() < limit,
            "Multi-view prefetch timed out: {usage:?}"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
    assert!(!game.static_visuals().any(|row| row.pose.x < -1000.));
    assert!(game.update_cell_views(&[future], &[])?);
    assert_eq!(game.cell_usage().missing_near, 0);
    assert!(game.static_visuals().all(|row| row.pose.x < -1000.));
    assert!(game.update_cell_views(&[], &[]).is_err());
    assert_eq!(game.cell_usage().observers, 1);
    game.advance(4)?;
    game.suspend()?;
    let restored = project.start(0, saves.path())?;
    assert_eq!(restored.simulation.tick(), 4);
    assert_eq!(restored.cell_usage().active, 3);
    Ok(())
}

#[test]
fn upgrade_stages_all_levels_and_switches_content_and_saves_together() -> io::Result<()> {
    use xrack_assets::{AssetDatabase, cook::CookIndex};
    let source = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let saves = tempfile::tempdir()?;
    let root = source.path();
    write(root)?;
    let mut db = AssetDatabase::default();
    for name in [
        "assets.json",
        "scenes.json",
        "scene.xrscene",
        "arena.xrscene",
    ] {
        db.register(name, name.into(), Default::default())?;
    }
    let index = || CookIndex::build(&db, root, "portable-1");
    let file = |path: &Path, _| fs::File::open(root.join(path));
    let open = || {
        PlayerStore::new(
            dir.path(),
            saves.path(),
            GameProfile::new()?.allow::<Custom>()?,
        )
    };
    let store = open()?;
    let old = store.install(&index()?, 1 << 20, file)?;
    for level in 0..2 {
        let mut s = old.start(level, saves.path())?;
        s.advance(level as u32 + 3)?;
        s.simulation
            .session
            .runtime
            .app
            .world
            .insert_resource(Progress { score: 58 });
        s.save()?;
    }
    let original = fs::read(saves.path().join("arena.xrsave"))?;
    let initial_slots = fs::read(dir.path().join("slots.json"))?;
    let mut changed = WorldMap::new([36, 24], [100, 100])?;
    changed.place("spawn", [1200, 500])?;
    changed.place("camp", [1550, 700])?;
    fs::write(root.join("scene.xrscene"), changed.to_scene()?)?;
    let missing = WorldMap::new([36, 24], [100, 100])?;
    fs::write(root.join("arena.xrscene"), missing.to_scene()?)?;
    let failed = store.install_upgrading(&index()?, 1 << 20, file);
    assert!(
        failed
            .err()
            .is_some_and(|e| e.to_string().contains("repurposed"))
    );
    assert_eq!(fs::read(dir.path().join("slots.json"))?, initial_slots);
    assert_eq!(fs::read_dir(saves.path())?.count(), 3);
    fs::write(root.join("arena.xrscene"), changed.to_scene()?)?;
    assert!(store.install(&index()?, 1 << 20, file).is_err());
    let next = store.install_upgrading(&index()?, 1 << 20, file)?;
    assert_eq!(next.last_level(saves.path())?, 1);
    let mut s = next.start(1, saves.path())?;
    assert!(s.simulation.session.entity(2).is_some());
    assert_eq!(s.simulation.tick(), 4);
    assert_eq!(
        s.simulation
            .session
            .runtime
            .app
            .world
            .resource::<Progress>()
            .unwrap()
            .score,
        58
    );
    s.advance(5)?;
    s.save()?;
    assert_eq!(fs::read(saves.path().join("arena.xrsave"))?, original);
    assert_eq!(
        open()?.current()?.start(1, saves.path())?.simulation.tick(),
        9
    );
    let prior = open()?.rollback()?.start(1, saves.path())?;
    assert_eq!(prior.simulation.tick(), 4);
    assert!(prior.simulation.session.entity(2).is_none());
    assert_eq!(
        store.rollback()?.start(1, saves.path())?.simulation.tick(),
        9
    );
    assert_eq!(old.start(0, saves.path())?.simulation.tick(), 3);
    assert!(next.start(1, dir.path()).is_err());
    Ok(())
}
