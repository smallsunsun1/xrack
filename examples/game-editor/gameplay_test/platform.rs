use super::*;
use xrack_game::{
    platform::{MovingPlatform2D, PlatformController2D, PlatformEvent},
    terrain::{PlatformTile, Surface, Terrain, TileBrush},
};

const PLATFORM: &str = include_str!("../samples/platform.xr");

fn level() -> std::io::Result<WorldMap> {
    let mut map = WorldMap::new([36, 24], [10; 2])?;
    let mut field = Terrain::sample([36, 24], 100, |_| 0, |_| Surface::Grass)?;
    field.paint_platform(
        &[[0, 16], [35, 16]],
        PlatformTile::Solid,
        TileBrush::Rectangle,
    )?;
    field.paint_platform(
        &[[4, 15], [9, 15]],
        PlatformTile::OneWay,
        TileBrush::Rectangle,
    )?;
    map.scene.terrain = Some(field);
    let actor = map.place("spawn", [85, 154])?;
    let logic = studio::logic::ActorSource {
        source: PLATFORM.into(),
        ..Default::default()
    };
    let controller = PlatformController2D {
        extra: 1,
        ..Default::default()
    };
    map.set_components(
        actor,
        [
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "PlatformController2D".into(),
                Inspection::collect(&controller).stored,
            ),
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("XRack".into(), Inspection::collect(&logic).stored),
        ]
        .into(),
    )?;
    Ok(map)
}

#[test]
fn platform_play_resumes_an_air_jump_and_in_flight_point_order_without_resampling_input()
-> Result<(), Box<dyn std::error::Error>> {
    let map = level()?;
    let profile = studio::GameProfile::new()?;
    let mut s = profile.start(&map, Default::default())?;
    let state = |s: &Session| {
        let w = &s.runtime.app.world;
        let e = s.hero().unwrap();
        let c = w.get::<PlatformController2D>(e).unwrap();
        let a = w.get::<Appearance>(e).unwrap();
        (a.yaw, a.scale, c.state.clone().unwrap())
    };
    let motion = |s: &Session| {
        xrack_game::locomotion::Motion::sample(&s.runtime.app.world, s.hero().unwrap()).unwrap()
    };
    assert!(state(&s).2.grounded);
    assert!(motion(&s).grounded);
    s.record_actions("platform")?;
    s.input_key(" ", true);
    s.step()?;
    assert_eq!(state(&s).1, 108);
    assert_eq!(motion(&s).phase(), xrack_game::locomotion::Phase::Rising);
    assert!(motion(&s).vertical > 0.);
    s.input_key(" ", false);
    for _ in 0..5 {
        s.step()?;
    }
    s.input_key(" ", true);
    s.step()?;
    assert_eq!((state(&s).0, state(&s).1), (15, 115));
    // Cutting both jumps immediately never clears the ledge. Hold the
    // second jump long enough for the character's feet to pass its top.
    for _ in 0..7 {
        s.step()?;
    }
    assert!(s.position(1).unwrap()[2] + 0.6 < 3.);
    s.input_key(" ", false);
    s.step()?;
    let mut copy = s.fork(&map)?;
    assert_eq!(state(&copy), state(&s));
    assert_eq!(motion(&copy), motion(&s));
    for tick in 0..65 {
        s.step()?;
        copy.step()?;
        assert_eq!(state(&s), state(&copy), "step {tick}");
        assert_eq!(s.position(1), copy.position(1));
    }
    assert!(state(&s).2.grounded);
    assert_eq!(state(&s).1, 100);
    assert_eq!(state(&s).2.floor, 15 * 36 + 8);
    s.input_key("s", true);
    s.input_key(" ", true);
    s.step()?;
    assert!(
        s.runtime
            .app
            .world
            .current_events::<PlatformEvent>()
            .contains(&PlatformEvent::Dropped(s.hero().unwrap()))
    );
    s.input_key("s", false);
    s.input_key(" ", false);
    for _ in 0..30 {
        s.step()?;
    }
    s.direct_ground(&map, [-5., 4.], Some(1))?;
    for _ in 0..7 {
        s.step()?;
    }
    let mut order = s.fork(&map)?;
    assert!(state(&order).2.order.is_some());
    for _ in 0..45 {
        s.step()?;
        order.step()?;
    }
    assert_eq!(state(&s), state(&order));
    assert!((s.position(1).unwrap()[0] + 5.).abs() < 1e-5);
    let tape = s.finish_recording()?;
    let mut replay = profile.start(&map, Default::default())?;
    replay.replay_actions("platform", tape.clone())?;
    for _ in 0..tape.ticks() {
        replay.step()?;
    }
    assert_eq!(state(&s), state(&replay));
    assert_eq!(
        s.checkpoint(&map)?.encode()?,
        replay.checkpoint(&map)?.encode()?
    );
    Ok(())
}

#[test]
fn platform_script_has_the_same_jump_ladder_and_landing_behavior_across_execution_paths()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(
        &studio::logic::source::Projection::parse(PLATFORM)?,
        &profile,
    )?;
    let doc = xrack_compiler::parse_document(PLATFORM, "platform.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "platform.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = platform_actor_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let out = a.clone();
    native.on_set_pose(move |x, y| out.borrow_mut().push((x, y)));
    native.on_platform_grounded(|| true);
    native.on_platform_air_left(|| 0);
    live.on_mut("platform-grounded", |_| Ok(Some(Value::Bool(true))))?;
    live.on_mut("platform-air-left", |_| Ok(Some(Value::Int(0))))?;
    let out = b.clone();
    live.on_mut("set-pose", move |args| {
        let [Value::Int(x), Value::Int(y)] = args else {
            panic!("Expected an actor pose")
        };
        out.borrow_mut().push((*x, *y));
        Ok(None)
    })?;
    native.invoke_tick(0, 100);
    live.invoke("tick", &[Value::Int(0), Value::Int(100)])?;
    for kind in ["ground", "air"] {
        native.emit_platform_jumped(kind.into(), 0);
        live.emit_signal(
            "platform-jumped",
            &[Value::String(kind.into()), Value::Int(0)],
        )?;
    }
    native.emit_platform_landed(42, 0);
    live.emit_signal("platform-landed", &[Value::Int(42), Value::Int(0)])?;
    native.emit_climbing_changed(true);
    live.emit_signal("climbing-changed", &[Value::Bool(true)])?;
    native.emit_platform_respawned();
    live.emit_signal("platform-respawned", &[])?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        *a.borrow(),
        [(0, 100), (0, 108), (15, 115), (0, 100), (0, 88), (0, 100)]
    );
    Ok(())
}

#[test]
fn authoring_a_platform_grid_and_controller_is_undoable_and_plays_the_saved_layer()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{Size, UiDriver};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("platforms");
    super::projects::create(&root, "empty")?;
    let mut map = WorldMap::new([36, 24], [10; 2])?;
    let player = map.place("spawn", [85, 154])?;
    let lift = map.place("lift", [158, 106])?;
    let path = root.join("scene.xrscene");
    std::fs::write(&path, map.to_scene()?)?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tile-mode");
    ui.click("platform-toggle");
    assert!(ui.component().get_platform_paint());
    super::drag(&mut ui, [249., 460.], [949., 460.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let solid = ui.component().get_platform_cells();
    assert_eq!(solid[16 * 36 + 8], PlatformTile::Solid as i64 - 1);
    ui.click("platform-kind");
    super::drag(&mut ui, [330., 440.], [430., 440.])?;
    assert_eq!(
        ui.component().get_platform_cells()[15 * 36 + 8],
        PlatformTile::OneWay as i64 - 1
    );
    ui.click("undo");
    assert_eq!(
        ui.component().get_platform_cells()[15 * 36 + 8],
        PlatformTile::Empty as i64 - 1
    );
    ui.click("redo");
    ui.click("tile-mode");
    ui.click("open-data");
    ui.update(|s| s.invoke_data_action("character".into(), player.into(), String::new()));
    ui.click("motor-dim");
    ui.click("motor-control");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let preview = ui.component().get_motor_form();
    assert!(preview.controlled && preview.side && preview.held_height > preview.tap_height);
    ui.click("motor-body");
    ui.click("platform-face");
    ui.click("motor-next");
    ui.click("add-lift");
    assert!(
        ui.component().get_motor_form().lift,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.invoke_data_action("motor-lift-width".into(), 430, String::new()));
    ui.click("motor-back");
    ui.click("data-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let saved = WorldMap::from_scene(&std::fs::read(&path)?)?;
    assert!(
        saved
            .scene
            .terrain
            .as_ref()
            .unwrap()
            .surfaces()
            .iter()
            .all(|s| s == &Surface::Grass)
    );
    assert!(
        studio::play::read::<PlatformController2D>(&saved, player, "PlatformController2D")
            .unwrap()
            .face_movement
    );
    assert_eq!(
        studio::play::read::<MovingPlatform2D>(&saved, lift, "MovingPlatform2D")
            .unwrap()
            .width,
        430
    );
    let mut game = studio::GameProfile::new()?.start(&saved, Default::default())?;
    game.input_action("interact", true);
    for _ in 0..50 {
        game.step()?;
    }
    assert!((game.position(player).unwrap()[2] - 2.4).abs() < 1e-5);
    Ok(())
}

#[test]
fn a_checkpoint_keeps_intermediate_legs_during_an_unrelated_scene_edit()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = studio::GameProfile::new()?;
    let mut map = level()?;
    let mut components = map.scene.components(1).unwrap().clone();
    components
        .get_mut("PlatformController2D")
        .unwrap()
        .insert("extra".into(), "0".into());
    map.set_components(1, components)?;
    map.scene.terrain.as_mut().unwrap().paint_platform(
        &[[10, 14], [13, 14]],
        PlatformTile::OneWay,
        TileBrush::Stroke,
    )?;
    let mut s = profile.start(&map, Default::default())?;
    s.direct_ground(&map, [-6.5, 2.2], None)?;
    let remaining = |s: &Session| {
        s.runtime
            .app
            .world
            .get::<PlatformController2D>(s.hero().unwrap())
            .unwrap()
            .state
            .as_ref()
            .unwrap()
            .order
            .as_ref()
            .map(|o| (o.remaining_legs(), o.remaining_ticks()))
    };
    assert!(remaining(&s).unwrap().0 >= 2);
    for _ in 0..5 {
        s.step()?;
    }
    let mut edited = map.clone();
    edited.place("decoration", [230, 40])?;
    let file = profile.upgrade_save(&map, &edited, &s.checkpoint(&map)?)?;
    let mut second = profile.restore(&edited, &file, Default::default())?;
    assert_eq!(remaining(&s), remaining(&second));
    for _ in 0..180 {
        s.step()?;
        second.step()?;
        assert_eq!(s.position(1), second.position(1));
        assert_eq!(remaining(&s), remaining(&second));
    }
    assert!(remaining(&second).is_none());
    assert!((second.position(1).unwrap()[2] - 1.4).abs() < 1e-5);
    Ok(())
}
