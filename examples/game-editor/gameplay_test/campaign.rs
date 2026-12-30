use super::*;
use std::{fs, io, path::Path, time::Duration};
use xrack_game::{activity::Facts, inventory::Inventory, scenes::SceneCatalog};
use xrack_game_editor::{GameProfile, interface::HudAction, player::PlayerProject};
use xrack_runtime::{Component, LocaleContext};
use xrack_testing::{Size, UiDriver};

fn setup(dir: &Path, broken: bool) -> io::Result<()> {
    projects::create(dir, "patrol")?;
    let mut levels = SceneCatalog::default();
    for (i, level) in ["board", "arena", "platform"].into_iter().enumerate() {
        levels.add(level)?;
        let mut map = WorldMap::new([36, 24], [16; 2])?;
        for x in [12, 25] {
            let id = map.place("spawn", [x * 16, 12 * 16])?;
            let mut data = xrack_ecs::ComponentData::from([
                (
                    "InputActions".to_owned(),
                    Inspection::collect(&InputActions::default()).stored,
                ),
                (
                    "TopDownController".to_owned(),
                    Inspection::collect(&TopDownController::default()).stored,
                ),
            ]);
            if !broken || i != 1 {
                data.insert(
                    "Inventory".into(),
                    Inspection::collect(&Inventory::default()).stored,
                );
            }
            map.set_components(id, data)?;
        }
        fs::write(dir.join(levels.file(i + 1)?), map.to_scene()?)?;
    }
    fs::write(dir.join("scenes.json"), levels.encode()?)?;
    fs::create_dir_all(dir.join("ui/i18n"))?;
    for (key, text) in [
        ("hud.xr", include_str!("../samples/ui/hud.xr")),
        (
            "i18n/catalog.toml",
            include_str!("../samples/ui/i18n/catalog.toml"),
        ),
        (
            "i18n/en-US.ftl",
            include_str!("../samples/ui/i18n/en-US.ftl"),
        ),
        (
            "i18n/zh-CN.ftl",
            include_str!("../samples/ui/i18n/zh-CN.ftl"),
        ),
    ] {
        fs::write(dir.join("ui").join(key), text)?;
    }
    fs::write(dir.join("play.json"),br#"{
        "version":1,"hud":"ui/hud.xr","fade_ms":32,
        "players":[{"id":"p1","actors":{"board":1,"arena":2,"platform":1},"carry":["Inventory"],"keyboard":true,"touch":true,"gamepad":true}],
        "globals":{"gold":35,"quest":0},"shop":[{"key":"blade","item":42,"price":10,"currency":"gold","power":4,"slot":1}]
    }"#)
}
fn state(s: &Session) -> io::Result<(String, i64, u32, u32)> {
    let w = &s.runtime.app.world;
    let c = s
        .campaign()
        .ok_or_else(|| io::Error::other("Missing test campaign"))?;
    let bag = s.local_actor().and_then(|id| w.get::<Inventory>(id));
    Ok((
        c.progress.route.current.clone(),
        w.resource::<Facts>()
            .ok_or_else(|| io::Error::other("Missing campaign facts"))?
            .value("gold"),
        bag.map_or(0, |b| b.count(42)),
        bag.map_or(0, |b| b.bonuses().0),
    ))
}
#[test]
fn custom_hud_loads_scopes_and_moves_a_player_between_different_actors()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("studio");
    setup(&root, false)?;
    let (app, _scope, capture) =
        studio::open_project_for_capture(&root, GameProfile::new()?, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.update(|w| w.emit_issue("play".into(), 0., 0., 0., 0.));
    assert!(
        ui.component().get_project_hud(),
        "{}",
        ui.component().get_notice()
    );
    let advance = |ui: &mut UiDriver<studio_ui::Studio>| {
        for _ in 0..7 {
            ui.advance_frame(Duration::from_millis(16));
        }
    };
    ui.click("begin");
    assert!(
        ui.component().get_changing_scene(),
        "{}",
        ui.component().get_notice()
    );
    advance(&mut ui);
    assert_eq!(capture.with_play(state)?, ("board".into(), 35, 0, 0));
    ui.click("bag-button");
    ui.click("item");
    ui.click("item");
    ui.click("save-campaign");
    assert_eq!(capture.with_play(state)?, ("board".into(), 25, 1, 4));
    ui.click("hide-bag");
    for _ in 0..4 {
        ui.advance_frame(Duration::from_millis(20));
    }
    ui.click("pause-button");
    assert!(ui.component().get_paused());
    let suspended = capture.with_play(|s| Ok(s.runtime.app.time().tick))?;
    assert!(suspended > 0);
    ui.click("travel");
    advance(&mut ui);
    assert_eq!(capture.with_play(state)?, ("arena".into(), 25, 1, 4));
    assert!(ui.component().get_paused());
    ui.click("return-level");
    advance(&mut ui);
    assert_eq!(capture.with_play(state)?, ("board".into(), 25, 1, 4));
    assert_eq!(
        capture.with_play(|s| Ok(s.runtime.app.time().tick))?,
        suspended
    );
    ui.update(|w| w.emit_issue("stop".into(), 0., 0., 0., 0.));
    assert!(!ui.component().get_project_hud());
    assert!(ui.find_path("begin").is_err());
    Ok(())
}
#[test]
fn failed_transition_keeps_the_previous_playable_world() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("studio");
    setup(&root, true)?;
    let (app, _scope, capture) =
        studio::open_project_for_capture(&root, GameProfile::new()?, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.update(|w| w.emit_issue("play".into(), 0., 0., 0., 0.));
    ui.click("begin");
    for _ in 0..7 {
        ui.advance_frame(Duration::from_millis(16));
    }
    ui.click("travel");
    for _ in 0..7 {
        ui.advance_frame(Duration::from_millis(16));
    }
    assert!(!ui.component().get_changing_scene());
    assert_eq!(capture.with_play(state)?, ("board".into(), 35, 0, 0));
    ui.click("bag-button");
    ui.click("item");
    assert_eq!(capture.with_play(state)?, ("board".into(), 25, 1, 0));
    Ok(())
}
#[test]
fn carried_progress_survives_cook_install_and_cold_resume() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_game::campaign::Destination;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("studio");
    let export = tmp.path().join("out");
    let saves = tmp.path().join("saves");
    fs::create_dir(&saves)?;
    setup(&root, false)?;
    studio::build_project(&root, &export, false)?;
    fs::remove_dir_all(root)?;
    let game = PlayerProject::open_streaming(&export, GameProfile::new()?)?;
    assert!(game.interface().has_hud());
    let mut a = game.start(1, &saves)?;
    let s = &mut a.simulation.session;
    s.record_actions("board")?;
    s.hud_input(HudAction::Buy(42))?;
    s.hud_input(HudAction::Equip(42, true))?;
    s.step()?;
    let tape = s.finish_recording()?;
    let mut replay = game.start(1, &saves)?;
    replay.simulation.session.replay_actions("board", tape)?;
    replay.simulation.session.step()?;
    assert_eq!(state(&replay.simulation.session)?, state(s)?);
    s.hud_input(HudAction::Setting("music".into(), 27))?;
    let (index, route) = s
        .campaign()
        .unwrap()
        .progress
        .route
        .plan(game.catalog(), Destination::Push("arena".into()))?;
    game.preload(index)?;
    let mut b = game.start(index, &saves)?;
    b.simulation.session.bring_players(s, route)?;
    b.save()?;
    drop((b, game));
    let game = PlayerProject::open(&export, GameProfile::new()?)?;
    let b = game.start(game.last_level(&saves)?, &saves)?;
    let s = &b.simulation.session;
    assert_eq!(state(s)?, ("arena".into(), 25, 1, 4));
    assert_eq!(s.local_actor(), s.entity(2));
    let p = &s.campaign().unwrap().progress;
    assert_eq!(p.setting("music"), Some(27));
    assert_eq!(p.route.previous(), Some("board"));
    Ok(())
}

#[test]
fn project_hud_emits_identical_commands_in_aot_and_interpreter()
-> Result<(), Box<dyn std::error::Error>> {
    use game_hud_ui::GameHud;
    let path = "examples/game-editor/samples/ui/hud.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../samples/ui/hud.xr"),
        path,
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let live = program.create("GameHud")?;
    let mut native = GameHud::new();
    let locale = LocaleContext::default();
    native.set_locale_context(locale.clone());
    live.set_locale_context(locale.clone());
    native.set_level("scene".into());
    native.set_gold(35);
    native.set_offer_keys(vec!["other".into(), "blade".into()]);
    native.set_offer_ids(vec![42, 73]);
    native.set_offer_prices(vec![11, 35]);
    native.set_offer_currencies(vec!["silver".into(), "gold".into()]);
    live.set(
        "offer-keys",
        Value::StringList(vec!["other".into(), "blade".into()]),
    )?;
    live.set("offer-ids", Value::IntList(vec![42, 73]))?;
    live.set("offer-prices", Value::IntList(vec![11, 35]))?;
    live.set(
        "offer-currencies",
        Value::StringList(vec!["silver".into(), "gold".into()]),
    )?;
    live.set("level", Value::String("scene".into()))?;
    live.set("gold", Value::Int(35))?;
    let log = Rc::new(RefCell::new(Vec::new()));
    let other = Rc::new(RefCell::new(Vec::new()));
    let a = log.clone();
    let _a = native
        .navigate()
        .connect(move |(level, push)| a.borrow_mut().push(format!("{level}:{push}")));
    let b = log.clone();
    let _b = native
        .buy()
        .connect(move |id| b.borrow_mut().push(id.to_string()));
    let c = other.clone();
    let _c = live.connect("navigate", move |args| {
        if let [Value::String(level), Value::Bool(push)] = args {
            c.borrow_mut().push(format!("{level}:{push}"));
        }
    })?;
    let d = other.clone();
    let _d = live.connect("buy", move |args| {
        if let [Value::Int(id)] = args {
            d.borrow_mut().push(id.to_string());
        }
    })?;
    let size = Size::new(720., 480.);
    let mut x = UiDriver::headless(native, size);
    let mut y = UiDriver::headless(live, size);
    x.click("begin");
    y.click("begin");
    locale.set_locale("zh-CN")?;
    x.update(|ui| ui.set_level("board".into()));
    y.update(|ui| ui.set("level", Value::String("board".into())).unwrap());
    for name in ["bag-button", "item"] {
        x.click(name);
        y.click(name);
    }
    assert_eq!(*log.borrow(), ["board:true", "73"]);
    assert_eq!(*log.borrow(), *other.borrow());
    Ok(())
}

fn two_players(root: &Path) -> io::Result<()> {
    setup(root, false)?;
    let mut spec: serde_json::Value = serde_json::from_slice(&fs::read(root.join("play.json"))?)?;
    spec["views"] = "vertical".into();
    spec["players"]
        .as_array_mut()
        .ok_or_else(|| io::Error::other("Expected a player list in play.json"))?
        .push(serde_json::json!({
            "id":"p2","gamepad":true,"actors":{"board":2,"arena":1}
        }));
    fs::write(root.join("play.json"), serde_json::to_vec(&spec)?)?;
    let mut levels = SceneCatalog::decode(&fs::read(root.join("scenes.json"))?)?;
    levels.set_entry(1)?;
    fs::write(root.join("scenes.json"), levels.encode()?)
}

#[test]
fn independent_views_route_devices_and_keep_visual_samples_out_of_game_state()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{GamepadEvent, Vector3D};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("session");
    two_players(&root)?;
    let game = PlayerProject::open(&root, GameProfile::new()?)?;
    let mut run = game.start(1, tmp.path())?;
    let s = &mut run.simulation.session;
    s.join_player(414, "p2")?;
    assert!(s.join_player(414, "p1").is_err());
    let pad = GamepadEvent {
        device: 414,
        connected: true,
        left_stick: Vector3D::new(1., 0., 0.),
        ..Default::default()
    };
    assert!(s.input_key("a", true));
    assert!(s.input_gamepad(pad));
    let old = [s.position(1).unwrap()[0], s.position(2).unwrap()[0]];
    s.step()?;
    let committed = [s.position(1).unwrap()[0], s.position(2).unwrap()[0]];
    assert!(committed[0] < old[0] && committed[1] > old[1]);
    let tick = s.runtime.app.time().tick;
    assert!(s.present(0.5));
    let views = s.player_views([721, 471]);
    assert_eq!(views.len(), 2);
    for (i, v) in views.iter().enumerate() {
        assert!((v.focus[0] - (old[i] + committed[i]) * 0.5).abs() < 1e-6);
        assert_eq!(s.position(v.viewport.actor).unwrap()[0], committed[i]);
    }
    assert_eq!(views[0].viewport.local([360., 150.]), None);
    assert_eq!(views[1].viewport.local([360., 150.]).unwrap()[0], 0.);
    assert_eq!(tick, s.runtime.app.time().tick);
    assert!(s.leave_player(414));
    assert!(!s.leave_player(414));
    s.step()?;
    assert_eq!(s.position(2).unwrap()[0], committed[1]);
    s.join_player(441, "p2")?;
    s.rebind_player_key("p1", "interact", "h")?;
    run.save()?;
    let mut resumed = game.start(1, tmp.path())?;
    let s = &mut resumed.simulation.session;
    assert!(s.campaign().unwrap().controls.assigned(441).is_none());
    assert!(s.input_key("h", true));
    s.step()?;
    assert!(
        s.runtime
            .app
            .world
            .get::<InputActions>(s.entity(1).unwrap())
            .unwrap()
            .held("interact")
    );
    assert!(
        !s.runtime
            .app
            .world
            .get::<InputActions>(s.entity(2).unwrap())
            .unwrap()
            .held("interact")
    );
    Ok(())
}

#[test]
fn desktop_package_reopens_outside_its_installation_with_two_live_cameras()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("content.xrgame");
    let saves = tmp.path().join("progress");
    two_players(&root)?;
    assert!(studio::open_installed_project(&root, GameProfile::new()?, Some(&root)).is_err());
    {
        let (app, _scope) =
            studio::open_installed_project(&root, GameProfile::new()?, Some(&saves))?;
        let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
        let views = ui.component().get_player_views();
        assert_eq!(views.len(), 2);
        assert_eq!((views[0].w, views[1].left), (360., 360.));
        assert!(views[0].ax < views[1].ax);
        ui.click("bag-button");
        ui.click("item");
        ui.click("save-campaign");
        ui.click("hide-bag");
        ui.click("travel");
        for _ in 0..8 {
            ui.advance_frame(Duration::from_millis(16));
        }
        assert_eq!(
            ui.component().get_player_views()[0].actor,
            2,
            "{}",
            ui.component().get_notice()
        );
    }
    assert!(saves.join("arena.xrsave").is_file());
    assert!(!root.join("board.xrsave").exists());
    let (app, _scope) = studio::open_installed_project(&root, GameProfile::new()?, Some(&saves))?;
    assert!(!app.get_paused());
    assert_eq!(app.get_player_views()[0].actor, 2);
    let saved = xrack_game::save::SceneSave::read(&saves.join("arena.xrsave"))?;
    assert_eq!(saved.progress().unwrap().value("gold"), Some(25));
    Ok(())
}

#[test]
fn malformed_interfaces_cannot_escape_or_export_a_partial_project()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("source");
    setup(&root, false)?;
    for text in [
        "export component GameHud inherits Rectangle { signal buy(item:string); }",
        "export component GameHud inherits Rectangle { in property <string> gold; }",
        "export component Missing inherits Rectangle {}",
    ] {
        fs::write(root.join("ui/hud.xr"), text)?;
        assert!(
            PlayerProject::open(&root, GameProfile::new()?).is_err(),
            "{text}"
        );
    }
    for config in [
        r#"{"version":1,"hud":"ui/../other.xr"}"#,
        r#"{"version":1,"save_id":".."}"#,
        r#"{"version":1,"players":[{"id":"a","actors":{"board":1},"carry":["LocalTransform"]}]}"#,
    ] {
        fs::write(root.join("play.json"), config)?;
        assert!(
            PlayerProject::open(&root, GameProfile::new()?).is_err(),
            "{config}"
        );
    }
    Ok(())
}

#[test]
fn a_thousand_actor_instances_reuse_programs_but_not_sessions_or_ports()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::logic::{
        ActorSource,
        host::{clear_script_cache, prepare_scripts, script_cache_stats},
    };
    clear_script_cache();
    let reg = GameProfile::new()?;
    let mut map = WorldMap::new([64, 64], [16; 2])?;
    let variant = |speed: i32| {
        let mut script = ActorSource::default();
        script.source = script
            .source
            .replace("frame * 2", &format!("frame * {speed}"));
        xrack_ecs::ComponentData::from([("XRack".to_owned(), Inspection::collect(&script).stored)])
    };
    let data = [variant(1), variant(2), variant(3)];
    for i in 0..1024 {
        let id = map.place("spawn", [(i % 32) * 16 + 8, (i / 32) * 16 + 8])?;
        map.set_components(id, data[i as usize % 3].clone())?;
    }
    let cold = prepare_scripts(&map, &reg)?;
    let warm = prepare_scripts(&map, &reg)?;
    assert_eq!((cold.actors, cold.compiled, cold.sources), (1024, 3, 3));
    assert_eq!((warm.compiled, warm.reused), (0, 3));
    let mut old = reg.start(&map, Default::default())?;
    map.set_components(1, variant(9))?;
    let mut next = reg.start(&map, Default::default())?;
    let change = next.actors.preparation;
    assert_eq!((change.compiled, change.reused), (1, 3));
    let stats = script_cache_stats();
    eprintln!("actor-preparation cold={cold:?} warm={warm:?} edit={change:?} resident={stats:?}");
    clear_script_cache();
    old.step()?;
    next.step()?;
    assert_eq!(old.actors.get(1).unwrap().pose.unwrap().0, 1);
    assert_eq!(next.actors.get(1).unwrap().pose.unwrap().0, 9);
    let mut bad = ActorSource::default();
    bad.source.push_str(" invalid text ");
    map.set_components(
        2,
        [("XRack".to_owned(), Inspection::collect(&bad).stored)].into(),
    )?;
    assert!(prepare_scripts(&map, &reg).is_err());
    assert!(script_cache_stats().entries < 2);
    next.step()?;
    assert_eq!(next.actors.get(1).unwrap().pose.unwrap().0, 18);
    Ok(())
}

#[test]
fn asset_batches_preserve_logical_ids_validate_sidecars_and_repair_external_moves() -> io::Result<()>
{
    use studio::{AssetMove, relocate_assets};
    use xrack_assets::AssetDatabase;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("assets");
    projects::create(&root, "patrol")?;
    let read = || fs::read(root.join("assets.json"));
    let action = |from: &str, to: &str, relink: bool| AssetMove {
        from: from.into(),
        to: to.into(),
        relink,
    };
    let original = read()?;
    assert_eq!(relocate_assets(&root, &[], false)?.inputs.len(), 2);
    let broken = action("assets/beacon.obj", "models/beacon.obj", false);
    assert!(relocate_assets(&root, &[broken], true).is_err());
    assert_eq!(read()?, original);
    assert!(!root.join("models").exists());
    let plan = [action("assets", "models", false)];
    let lock = fs::File::open(root.join("assets.json"))?;
    lock.try_lock().map_err(io::Error::other)?;
    assert!(relocate_assets(&root, &plan, true).is_err());
    drop(lock);
    assert_eq!(read()?, original);
    assert!(root.join("assets/beacon.obj").exists());
    assert!(!root.join("models").exists());
    assert_eq!(
        relocate_assets(&root, &plan, false)?.affected,
        ["beacon.obj"]
    );
    assert_eq!(read()?, original);
    let report = relocate_assets(&root, &plan, true)?;
    assert!(report.applied && report.retained.is_empty());
    let db = AssetDatabase::from_manifest(&read()?)?;
    let source = db.source("beacon.obj").unwrap();
    assert_eq!(source.revision, 2);
    assert_eq!(source.inputs.len(), 2);
    assert_eq!(source.file, Path::new("models/beacon.obj"));
    assert!(!root.join("assets/beacon.obj").exists());
    fs::rename(
        root.join("models/beacon.obj"),
        root.join("models/lantern.obj"),
    )?;
    assert!(studio::check_project(&root, 0).is_err());
    let repair = action("models/beacon.obj", "models/lantern.obj", true);
    let report = relocate_assets(&root, &[repair], true)?;
    assert!(!report.inputs[0].existing);
    assert_eq!(report.inputs[0].keys, ["beacon.obj"]);
    assert_eq!(studio::check_project(&root, 1)?, 1);
    let before = read()?;
    let moved = action("models/lantern.obj", "models/../b", false);
    assert!(relocate_assets(&root, &[moved], true).is_err());
    let dup = action("models/lantern.obj", "models/beacon.mtl", false);
    assert!(relocate_assets(&root, &[dup], true).is_err());
    assert_eq!(read()?, before);
    Ok(())
}

#[test]
fn planar_bodies_and_joint_anchors_round_trip_through_studio_inspection()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::{
        BodyKind2D, Collider2D, Joint2D, JointKind2D, RigidBody2D, Velocity,
    };
    let reg = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    for x in [16, 20] {
        let id = map.place("block", [x * 16, 12 * 16])?;
        let rigid = RigidBody2D {
            kind: if id == 1 {
                BodyKind2D::Fixed
            } else {
                BodyKind2D::Dynamic
            },
            impulse_x: if id == 1 { 0. } else { 2. },
            ..Default::default()
        };
        let mut parts = xrack_ecs::ComponentData::from([
            ("RigidBody2D".into(), Inspection::collect(&rigid).stored),
            (
                "Collider2D".into(),
                Inspection::collect(&Collider2D::default()).stored,
            ),
        ]);
        if id == 2 {
            let joint = Joint2D {
                target: xrack_ecs::EntityRef::new(1),
                kind: JointKind2D::Slider,
                min: -2.,
                max: 2.,
                ..Default::default()
            };
            parts.insert("Joint2D".into(), Inspection::collect(&joint).stored);
        }
        map.set_components(id, parts)?;
    }
    let mut s = reg.start(&map, Default::default())?;
    let id = s.entity(2).unwrap();
    let before = s.position(2).unwrap();
    s.step()?;
    assert!(s.position(2).unwrap()[0] > before[0]);
    assert_eq!(s.runtime.app.host.planar_counts(), (2, 1));
    assert_eq!(
        s.runtime
            .app
            .world
            .get::<RigidBody2D>(id)
            .unwrap()
            .impulse_x,
        0.
    );
    let velocity = *s.runtime.app.world.get::<Velocity>(id).unwrap();
    let saved = s.checkpoint(&map)?;
    let mut restored = reg.restore(&map, &saved, Default::default())?;
    restored.pause(false);
    restored.step()?;
    let e = restored.entity(2).unwrap();
    assert_eq!(restored.runtime.app.host.planar_counts(), (2, 1));
    assert!(
        (restored
            .runtime
            .app
            .world
            .get::<Velocity>(e)
            .unwrap()
            .linear
            .x
            - velocity.linear.x)
            .abs()
            < 0.01
    );
    Ok(())
}

#[test]
fn reuse_asset_pack_with_a_namespace_and_preserve_the_project_on_conflict() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("source");
    let dest = tmp.path().join("another");
    let export = tmp.path().join("models");
    projects::create(&root, "arena")?;
    projects::create(&dest, "patrol")?;
    let published = studio::export_asset_pack(&root, &["beacon.obj".into()], &export)?;
    assert_eq!(published.files, 3);
    assert_eq!(published.keys, ["beacon.obj"]);
    fs::remove_dir_all(root)?;
    let path = dest.join("assets.json");
    let original = fs::read(&path)?;
    assert!(studio::import_asset_pack(&dest, &export, None, true).is_err());
    let check = studio::import_asset_pack(&dest, &export, Some("shared"), false)?;
    assert!(!check.published);
    assert_eq!(check.keys, ["shared.beacon.obj"]);
    assert_eq!(fs::read(&path)?, original);
    let lock = fs::File::open(&path)?;
    lock.try_lock().map_err(io::Error::other)?;
    assert!(studio::import_asset_pack(&dest, &export, Some("shared"), true).is_err());
    drop(lock);
    assert_eq!(fs::read(&path)?, original);
    let installed = studio::import_asset_pack(&dest, &export, Some("shared"), true)?;
    assert!(installed.published);
    assert_eq!(installed.keys, check.keys);
    let bytes = fs::read(&path)?;
    let db = xrack_assets::AssetDatabase::from_manifest(&bytes)?;
    assert_eq!(db.source("shared.beacon.obj").unwrap().inputs.len(), 2);
    assert!(db.source("beacon.obj").is_some());
    assert!(db.source("prism.gltf").is_none());
    assert_eq!(studio::check_project(&dest, 2)?, 2);
    assert!(studio::import_asset_pack(&dest, &export, Some("shared"), true).is_err());
    assert_eq!(fs::read(&path)?, bytes);
    assert!(studio::reimport_asset_pack(&dest, &export, Some("missing"), true).is_err());
    let preview = studio::reimport_asset_pack(&dest, &export, Some("shared"), false)?;
    assert!(!preview.published);
    assert_eq!(fs::read(&path)?, bytes);
    let old = db.source("shared.beacon.obj").unwrap().file.clone();
    let update = studio::reimport_asset_pack(&dest, &export, Some("shared"), true)?;
    assert!(update.published);
    let live = xrack_assets::AssetDatabase::from_manifest(&fs::read(&path)?)?;
    assert_ne!(live.source("shared.beacon.obj").unwrap().file, old);
    assert_eq!(
        live.source("beacon.obj").unwrap().file,
        db.source("beacon.obj").unwrap().file
    );
    assert_eq!(studio::check_project(&dest, 2)?, 2);
    Ok(())
}

#[test]
fn editing_hud_source_keeps_the_session_and_bad_edits_keep_the_previous_hud()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("local");
    setup(&root, false)?;
    let (app, _scope, capture) =
        studio::open_project_for_capture(&root, GameProfile::new()?, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.update(|app| app.emit_issue("play".into(), 0., 0., 0., 0.));
    assert!(ui.component().get_xr_watch_files());
    ui.click("begin");
    for _ in 0..7 {
        ui.advance_frame(Duration::from_millis(16));
    }
    ui.click("bag-button");
    ui.click("item");
    ui.click("hide-bag");
    let script = root.join("ui/hud.xr");
    let source = fs::read_to_string(&script)?;
    let prior = capture.with_play(state)?;
    fs::write(
        &script,
        "export component GameHud inherits Rectangle { signal save(x:int); }",
    )?;
    ui.update(|app| app.emit_issue("xr-file-tick".into(), 0., 0., 0., 0.));
    assert!(ui.component().get_failed());
    assert_eq!(capture.with_play(state)?, prior);
    ui.click("bag-button");
    ui.click("item");
    assert_eq!(capture.with_play(state)?, ("board".into(), 25, 1, 4));
    fs::write(&script, source.replace("bag-button :=", "new-bag :="))?;
    ui.update(|app| app.emit_issue("xr-file-tick".into(), 0., 0., 0., 0.));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(capture.with_play(state)?, ("board".into(), 25, 1, 4));
    assert!(ui.find_path("bag-button").is_err());
    ui.click("new-bag");
    ui.click("item");
    assert_eq!(capture.with_play(state)?, ("board".into(), 25, 1, 0));
    Ok(())
}

#[test]
fn actor_trace_uses_source_breakpoints_and_never_publishes_invalid_watches()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("scene");
    projects::create(&root, "patrol")?;
    let mut map = WorldMap::new([20, 20], [16; 2])?;
    let actor = map.place("spawn", [128, 128])?;
    let logic = studio::logic::ActorSource::default();
    map.set_components(
        actor,
        [
            ("XRack".to_owned(), Inspection::collect(&logic).stored),
            (
                "Attributes".to_owned(),
                Inspection::collect(&xrack_game::combat::Attributes::default()).stored,
            ),
        ]
        .into(),
    )?;
    fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let line = logic
        .source
        .lines()
        .position(|l| l.contains("let angle"))
        .unwrap()
        + 1;
    let trace = tmp.path().join("capture.jsonl");
    let run = |watched: &str, stop_line| {
        studio::trace_actor(
            &root,
            GameProfile::new()?,
            studio::ActorTrace {
                scene: None,
                actor,
                ticks: 8,
                watches: &[watched.into()],
                stop_line,
                when_changed: None,
                replay: None,
            },
            &trace,
        )
    };
    assert!(run("Attributes.missing", None).is_err() && !trace.exists());
    assert!(run("signal.not-declared", Some(line)).is_err() && !trace.exists());
    assert!(run("Attributes.health", Some(999)).is_err() && !trace.exists());
    let report = run("Attributes.health", Some(line))?;
    assert_eq!(report.stopped_at, Some(line));
    let bytes = fs::read_to_string(&trace)?;
    let samples = bytes
        .lines()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(samples.len(), report.samples);
    assert!(samples.iter().any(|s| {
        s["signals"][0][0] == "pose"
            && s["signals"][0][1]
                .as_array()
                .is_some_and(|args| args.len() == 2)
    }));
    assert!(samples.iter().any(|s| {
        s["event"] == "tick"
            && s["watched"][0]
                .as_str()
                .unwrap()
                .starts_with("Attributes.health")
            && s["stops"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["line"] == line)
    }));
    assert!(run("Attributes.health", None).is_err());
    assert_eq!(fs::read_to_string(trace)?, bytes);
    let plugin = studio::ProcessPlugin::extension(Path::new(&std::env::var("XRACK_TEST_LIFT")?))?;
    let observed = studio::trace_actor_with_extension(
        &root,
        GameProfile::new()?,
        studio::ActorTrace {
            scene: None,
            actor,
            ticks: 12,
            watches: &["Attributes.health".into()],
            stop_line: None,
            when_changed: None,
            replay: None,
        },
        &tmp.path().join("analyzed.jsonl"),
        Some(&plugin),
    )?;
    assert_eq!(observed.notes.len(), 1);
    assert!(observed.notes[0].tick <= observed.last_tick);
    assert!(
        observed.notes[0]
            .message
            .starts_with("Largest heading change")
    );
    Ok(())
}

#[test]
fn setup_assigns_players_across_levels_and_rebuilds_the_same_two_cameras()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("co-op");
    setup(&root, false)?;
    let read = || -> io::Result<xrack_game::campaign::GameSettings> {
        let catalog = SceneCatalog::decode(&fs::read(root.join("scenes.json"))?)?;
        xrack_game::campaign::GameSettings::decode(&fs::read(root.join("play.json"))?, &catalog)
    };
    let before = read()?;
    {
        let (app, _scope) = studio::open_project(&root, false)?;
        let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
        ui.click("project-tab");
        ui.click("configure-play");
        assert!(ui.component().get_play_setup().opened);
        ui.click("setup-next-scene");
        let board = ui.component().get_play_setup();
        assert_eq!(board.scene, "board");
        assert!(board.can_add && board.keyboard && board.touch);
        assert!(board.candidate.starts_with("#2"));
        ui.click("setup-add");
        let added = ui.component().get_play_setup();
        assert_eq!(added.seats, 2);
        assert_eq!(added.player_id, "player-1");
        assert!(added.gamepad && !added.keyboard && !added.touch && added.last_binding);
        ui.click("setup-keyboard");
        ui.click("setup-next-scene");
        assert_eq!(ui.component().get_play_setup().scene, "arena");
        ui.click("setup-assign");
        assert!(!ui.component().get_play_setup().last_binding);
        ui.click("setup-clear");
        assert!(ui.component().get_play_setup().actor.is_empty());
        ui.click("setup-assign");
        ui.click("setup-vertical");
        assert_eq!(read()?, before);
        ui.click("setup-apply");
        assert!(
            !ui.component().get_failed(),
            "{}",
            ui.component().get_notice()
        );
        assert!(!ui.component().get_play_setup().opened);
    }
    let saved = read()?;
    assert_eq!(
        (saved.shop, saved.globals, saved.hud),
        (before.shop, before.globals, before.hud)
    );
    assert_eq!(saved.players[0].carry, before.players[0].carry);
    assert!(!saved.players[0].keyboard && saved.players[1].keyboard);
    assert!(saved.players[0].touch && !saved.players[1].touch);
    assert_eq!(saved.players[1].actors["board"], 2);
    assert_eq!(saved.players[1].actors["arena"], 1);
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("open-scene".into(), 1., 0., 0., 0.);
    app.invoke_action("play".into());
    let views = app.get_player_views();
    assert_eq!(views.len(), 2, "{}", app.get_notice());
    assert_eq!((views[0].actor, views[1].actor), (1, 2));
    Ok(())
}

#[test]
fn setup_creates_a_game_document_only_when_the_draft_is_applied()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("unconfigured");
    setup(&root, false)?;
    let settings = root.join("play.json");
    fs::remove_file(&settings)?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("project-tab");
    ui.click("configure-play");
    assert!(ui.component().get_play_setup().can_hud);
    ui.click("setup-hud");
    ui.click("setup-fade-more");
    ui.click("close-panel");
    assert!(ui.component().get_play_setup().dirty && ui.component().get_failed());
    assert!(!settings.exists());
    ui.click("setup-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(settings.exists());
    ui.click("close-panel");
    ui.update(|app| app.invoke_action("play".into()));
    assert!(
        ui.component().get_project_hud(),
        "{}",
        ui.component().get_notice()
    );
    Ok(())
}

#[test]
fn move_and_reorder_a_hundred_scenes_without_changing_save_or_player_identity()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::{ScenePlan, organize_scenes};
    let scratch = tempfile::tempdir()?;
    let root = scratch.path().join("campaign.xrgame");
    let saves = scratch.path().join("progress");
    fs::create_dir(&saves)?;
    setup(&root, false)?;
    let catalog_path = root.join("scenes.json");
    let mut catalog = SceneCatalog::decode(&fs::read(&catalog_path)?)?;
    for index in 4..100 {
        let key = catalog.add(&format!("level_{index}"))?;
        fs::copy(root.join("scene.xrscene"), root.join(catalog.file(key)?))?;
    }
    catalog.set_entry(1)?;
    fs::write(&catalog_path, catalog.encode()?)?;
    let old = PlayerProject::open(&root, GameProfile::new()?)?;
    let mut run = old.start(1, &saves)?;
    run.simulation.session.step()?;
    run.save()?;
    let tick = run.simulation.session.runtime.app.time().tick;
    drop(run);
    let mut plan = ScenePlan {
        order: catalog.names().iter().cloned().rev().collect(),
        ..Default::default()
    };
    for (i, key) in catalog.names().iter().enumerate() {
        plan.paths.insert(
            key.clone(),
            format!("chapters/c{}/stage{i}.xrscene", i / 12),
        );
    }
    let snapshot = fs::read(&catalog_path)?;
    let preview = organize_scenes(&root, &plan, false)?;
    assert!(!preview.applied);
    assert!(!root.join("chapters").exists());
    assert_eq!(fs::read(&catalog_path)?, snapshot);
    let mut collision = ScenePlan::default();
    collision
        .paths
        .insert("board".into(), "scene.xrscene".into());
    assert!(organize_scenes(&root, &collision, true).is_err());
    assert_eq!(fs::read(&catalog_path)?, snapshot);
    let result = organize_scenes(&root, &plan, true)?;
    assert!(result.applied && result.retained.is_empty());
    assert_eq!(result.catalog.entry.as_deref(), Some("board"));
    assert!(root.join("chapters/c0/stage1.xrscene").is_file());
    assert!(!root.join("board.xrscene").exists());
    let game = PlayerProject::open(&root, GameProfile::new()?)?;
    assert_eq!(game.catalog().entry(), 98);
    assert_eq!(game.last_level(&saves)?, 98);
    let run = game.start(98, &saves)?;
    assert_eq!(run.simulation.session.runtime.app.time().tick, tick);
    let session = &run.simulation.session;
    assert_eq!(session.campaign().unwrap().progress.route.current, "board");
    assert_eq!(session.local_actor(), session.entity(1));
    assert!(session.local_actor().is_some());
    Ok(())
}

#[test]
fn input_fingerprints_report_ambiguity_without_guessing_or_mutating() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("repair");
    projects::create(&root, "patrol")?;
    assert_eq!(studio::index_asset_inputs(&root)?, 2);
    let manifest = fs::read(root.join("assets.json"))?;
    let old = root.join("assets/beacon.obj");
    let renamed = root.join("assets/moved.obj");
    let duplicate = root.join("assets/another.obj");
    fs::rename(&old, &renamed)?;
    fs::copy(&renamed, &duplicate)?;
    let report = studio::relocate_assets_with_usage(&root, &[], false, Some(GameProfile::new()?))?;
    assert!(report.scene_references.as_ref().unwrap()["beacon.obj"]["scene"] > 0);
    assert!(report.suggested.is_empty());
    let missing = report.inputs.iter().find(|i| !i.existing).unwrap();
    assert_eq!(
        missing
            .candidates
            .iter()
            .map(|p| p.to_str().unwrap())
            .collect::<Vec<_>>(),
        ["assets/another.obj", "assets/moved.obj"]
    );
    fs::write(&duplicate, b"no match")?;
    let report = studio::relocate_assets(&root, &[], false)?;
    assert_eq!(report.suggested.len(), 1);
    assert_eq!(report.suggested[0].to, Path::new("assets/moved.obj"));
    assert!(report.suggested[0].relink);
    assert_eq!(fs::read(root.join("assets.json"))?, manifest);
    studio::relocate_assets(&root, &report.suggested, true)?;
    assert!(
        studio::relocate_assets(&root, &[], false)?
            .inputs
            .iter()
            .all(|i| i.existing)
    );
    Ok(())
}

#[test]
fn pack_upgrade_rejects_a_changed_animation_binding_before_install() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("import");
    let dest = tmp.path().join("dest");
    let bundle = tmp.path().join("candidate");
    projects::create(&root, "arena")?;
    projects::create(&dest, "arena")?;
    let db = xrack_assets::AssetDatabase::from_manifest(&fs::read(root.join("assets.json"))?)?;
    let file = root.join(&db.source("prism.gltf").unwrap().file);
    let mut source: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    source["animations"][0]["name"] = "RenamedByArtist".into();
    fs::write(file, serde_json::to_vec(&source)?)?;
    studio::export_asset_pack(&root, &["prism.gltf".into()], &bundle)?;
    let original = fs::read(dest.join("assets.json"))?;
    for apply in [false, true] {
        let err = studio::reimport_asset_pack(&dest, &bundle, None, apply).unwrap_err();
        assert!(err.to_string().contains("clip"), "{err}");
        assert_eq!(fs::read(dest.join("assets.json"))?, original);
    }
    Ok(())
}

#[test]
fn studio_kit_checks_dependencies_and_refuses_local_edits_on_upgrade() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("demo");
    projects::create(&root, "patrol")?;
    let mut scene = WorldMap::new([48, 36], [32, 32])?;
    let target = scene.place("wave", [32, 32])?;
    let origin = scene.place("enemy", [128, 128])?;
    fs::write(root.join("scene.xrscene"), scene.to_scene()?)?;
    let input = temp.path().join("kit");
    fs::create_dir(&input)?;
    for (name, body) in [
        ("kit.json", include_str!("../samples/kit.json")),
        ("wave.xr", include_str!("../samples/wave.xr")),
        ("EntityRef.xr", include_str!("../samples/EntityRef.xr")),
        ("WaveGrid.xr", include_str!("../samples/WaveGrid.xr")),
    ] {
        fs::write(input.join(name), body)?
    }
    let install = |src: &Path, dest: &Path, upgrade: bool| -> io::Result<()> {
        let kit = studio::logic::kit::Kit::load(&input)?;
        studio::KitInstall {
            level: "scene",
            actor: "wave",
            placement: target,
            prototype: Some(origin),
            upgrade,
        }
        .publish(&kit, src, dest, GameProfile::new()?)
    };
    let first = temp.path().join("installed");
    let upgraded = temp.path().join("upgraded");
    let manifest = input.join("kit.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    json["requires"] = serde_json::json!({"missing":2});
    fs::write(&manifest, serde_json::to_vec(&json)?)?;
    assert!(install(&root, &first, false).is_err());
    assert!(!first.exists());
    json["requires"] = serde_json::json!({});
    fs::write(&manifest, serde_json::to_vec(&json)?)?;
    install(&root, &first, false)?;
    assert!(install(&first, &upgraded, true).is_err());
    assert!(!upgraded.exists());
    json["revision"] = 2.into();
    json["shop"][0]["price"] = 11.into();
    fs::write(&manifest, serde_json::to_vec(&json)?)?;
    install(&first, &upgraded, true)?;
    let read = |root: &Path| -> io::Result<serde_json::Value> {
        Ok(serde_json::from_slice(&fs::read(root.join("play.json"))?)?)
    };
    assert_eq!(read(&first)?["shop"][0]["price"], 10);
    assert_eq!(read(&upgraded)?["shop"][0]["price"], 11);
    let mut edited = read(&first)?;
    edited["shop"][0]["price"] = 8.into();
    fs::write(first.join("play.json"), serde_json::to_vec(&edited)?)?;
    let conflict = temp.path().join("conflict");
    assert!(install(&first, &conflict, true).is_err());
    assert!(!conflict.exists());
    assert_eq!(read(&first)?, edited);
    Ok(())
}

#[test]
fn scrub_hud_inputs_in_generated_and_interpreted_components()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::view::{
        CameraCurve::{Cut, Linear, Smooth},
        ui_timeline::UiTimeline,
    };
    use xrack_runtime::Length;
    let path = "examples/game-editor/samples/ui/hud.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../samples/ui/hud.xr"),
        path,
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let mut live = program.create("GameHud")?;
    let mut native = game_hud_ui::GameHud::new();
    let mut timeline = UiTimeline::default();
    timeline.capture(&native, "view-width", 0, Linear)?;
    timeline.key("view-width", 30, Value::Length(Length(960.)), Linear)?;
    timeline.key("gold", 0, Value::Int(20), Smooth)?;
    timeline.key("gold", 30, Value::Int(100), Linear)?;
    timeline.key("paused", 0, Value::Bool(false), Cut)?;
    timeline.key("paused", 30, Value::Bool(true), Cut)?;
    timeline.key("level", 0, Value::String("camp".into()), Cut)?;
    timeline.key("level", 30, Value::String("ridge".into()), Cut)?;
    assert!(
        timeline
            .key("paused", 30, Value::Bool(true), Linear)
            .is_err()
    );
    assert!(timeline.key("gold", 15, Value::Float(0.5), Linear).is_err());
    for ui in [
        &mut native as &mut dyn Component,
        &mut live as &mut dyn Component,
    ] {
        assert!(ui.input_scalar("bag").is_none());
        assert!(ui.input_scalar("offer-ids").is_none());
        assert!(!ui.set_input_scalar("bag", Value::Bool(true)));
        assert!(!ui.set_input_scalar("gold", Value::Bool(true)));
        for (at, width, gold, paused, label) in [
            (7.5, 780., 33, false, "camp"),
            (30., 960., 100, true, "ridge"),
            (15., 840., 60, false, "camp"),
        ] {
            timeline.seek(ui, at)?;
            assert_eq!(ui.input_scalar("gold"), Some(Value::Int(gold)));
            assert_eq!(ui.input_scalar("paused"), Some(Value::Bool(paused)));
            assert_eq!(ui.input_scalar("level"), Some(Value::String(label.into())));
            assert_eq!(ui.render().length("width"), Some(width));
            assert_eq!(timeline.seek(ui, at)?, 0);
        }
        let mut broken = timeline.clone();
        broken.key("z-missing", 0, Value::Int(1), Cut)?;
        assert!(broken.seek(ui, 30.).is_err());
        assert_eq!(ui.input_scalar("gold"), Some(Value::Int(60)));
    }
    Ok(())
}

#[test]
fn project_hud_timeline_loads_exports_and_tracks_simulation_time()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("hud-motion");
    setup(&root, false)?;
    let file = root.join("ui/hud.timeline.json");
    for invalid in [
        r#"{"gold":{"0":{"curve":"Linear","value":{"Int":1}}}}"#,
        r#"{"missing":{"20":{"curve":"Linear","value":{"Length":12}}}}"#,
        r#"{"reveal":{"30":{"curve":"Linear","value":{"Bool":true}}}}"#,
    ] {
        fs::write(&file, invalid)?;
        assert!(PlayerProject::open(&root, GameProfile::new()?).is_err());
    }
    let data = include_str!("../samples/ui/hud.timeline.json");
    fs::write(&file, data)?;
    let project = PlayerProject::open(&root, GameProfile::new()?)?;
    let export = tmp.path().join("copy");
    fs::create_dir(&export)?;
    project.interface().export(&export)?;
    assert_eq!(
        fs::read_to_string(export.join("ui/hud.timeline.json"))?,
        data
    );
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.update(|app| app.invoke_action("play".into()));
    assert!(
        ui.component().get_project_hud(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.node("title-accent").length("width"), Some(20.));
    ui.update(|app| app.invoke_action("step".into()));
    assert_eq!(ui.node("title-accent").length("width"), Some(22.));
    Ok(())
}
