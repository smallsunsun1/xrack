use super::*;
use std::{cell::RefCell, rc::Rc};
use xrack_game_editor as studio;
use xrack_testing::{Size, UiDriver};

fn capture(app: impl xrack_runtime::Component + 'static, name: &str) -> io::Result<()> {
    capture_after(app, name, || {})
}
fn capture_after(
    app: impl xrack_runtime::Component + 'static,
    name: &str,
    advance: impl FnOnce(),
) -> io::Result<()> {
    if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
        use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
        let mut scene = PreviewScene::new(Box::new(app));
        scene.set_simulation_paused(true);
        let mut gpu = pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
        .map_err(|e| io::Error::other(e.to_string()))?;
        scene
            .render_scaled(&mut gpu, 2.)
            .map_err(io::Error::other)?;
        gpu.poll_viewport_gpu_timing();
        advance();
        let data = scene
            .render_scaled(&mut gpu, 2.)
            .map_err(|e| io::Error::other(e.to_string()))?;
        std::fs::write(PathBuf::from(dir).join(name), data)?;
    }
    Ok(())
}

fn open_view(path: &std::path::Path) -> io::Result<(studio::Studio, xrack_runtime::SceneScope)> {
    let draft = balance::template(Arena::Ford)?;
    MapFile::new(path).save(&draft)?;
    studio::open_with_playtest(
        path,
        &[],
        balance::register,
        Some(studio::Playtest {
            validate: balance::validate,
            palette: PALETTE,
            mirror_layout: true,
            viewport: Some(Box::new(ironwood_game::viewport::Workspace::new())),
            launch: Box::new(|_| panic!("PIE must not launch a standalone player")),
        }),
    )
}

#[test]
fn game_viewport_owns_the_clock_and_preserves_the_draft() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("edit.tmj");
    let (mut app, _scope) = open_view(&path)?;
    app.set_game_device_scale(2.);
    let source = std::fs::read(&path)?;
    let weak = app.as_weak();
    let mut driver = UiDriver::headless(app, Size::new(1440., 900.));
    assert!(driver.component().get_game_host());
    assert_eq!(driver.component().get_game_mode(), 0);
    assert_eq!(driver.component().get_game_problem(), "");
    assert!(driver.node("player-slot").find("stage").is_some());
    assert!(driver.component().get_game_count() > 100);
    capture(weak.upgrade().unwrap(), "edit.png")?;
    driver.click("pie-map");
    assert!(!driver.component().get_game_view());
    driver.click("model");
    assert!(driver.component().get_game_view());
    driver.click("play");
    assert_eq!(
        driver.component().get_game_mode(),
        2,
        "{}",
        driver.component().get_notice()
    );
    assert!(driver.component().get_game_hud());
    driver.click("hero-select");
    capture(weak.upgrade().unwrap(), "play.png")?;
    let tick = std::time::Duration::from_millis(50);
    driver.advance_frame(tick);
    let n = driver.component().get_game_tick();
    driver.advance_frame(tick);
    assert_eq!(driver.component().get_game_tick(), n + 1);
    let n = driver.component().get_game_tick();
    let t0 = driver
        .node("player-slot")
        .find("stage")
        .unwrap()
        .number("particle-time")
        .unwrap();
    driver.advance_frame(std::time::Duration::from_millis(17));
    let t1 = driver
        .node("player-slot")
        .find("stage")
        .unwrap()
        .number("particle-time")
        .unwrap();
    assert!(
        t1 > t0 && t1 - t0 < 0.05,
        "Presentation did not interpolate {t0} -> {t1}"
    );
    assert_eq!(driver.component().get_game_tick(), n);
    driver.click("pie-pause");
    let n = driver.component().get_game_tick();
    let frozen = driver
        .node("player-slot")
        .find("stage")
        .unwrap()
        .number("particle-time");
    driver.advance_frame(tick);
    assert_eq!(
        frozen,
        driver
            .node("player-slot")
            .find("stage")
            .unwrap()
            .number("particle-time")
    );
    assert_eq!(driver.component().get_game_tick(), n);
    driver.click("pie-step");
    assert_eq!(driver.component().get_game_tick(), n + 1);
    assert!(driver.component().get_game_paused());
    let hp = driver.component().get_game_health();
    driver.click("pie-profile");
    driver.click("pie-hurt");
    assert_eq!(driver.component().get_game_health(), hp - 10);
    driver.click("pie-resource");
    assert_eq!(driver.component().get_game_gold(), 550);
    driver.click("pie-views");
    assert_eq!(driver.node("observer-slot").children.len(), 1);
    driver.click("pie-side");
    assert_eq!(driver.component().get_game_gold(), 500);
    driver.click("pie-step");
    assert_eq!(driver.component().get_game_tick(), n + 2);
    assert!(driver.component().get_game_systems() > 0);
    assert!(
        driver
            .component()
            .get_game_actors()
            .iter()
            .any(|row| row.chosen)
    );
    assert!(driver.component().get_game_expanded());
    capture_after(weak.upgrade().unwrap(), "dual.png", || {
        driver.click("pie-step");
        assert!(
            driver.component().get_game_draws() > 0,
            "Missing embedded render sample"
        );
    })?;
    driver.click("pie-side");
    driver.click("pie-views");
    assert!(driver.node("observer-slot").children.is_empty());
    driver.click("pie-stop");
    assert_eq!(driver.component().get_game_mode(), 0);
    assert_eq!(driver.component().get_game_gold(), 500);
    assert_eq!(driver.component().get_game_tick(), 0);
    assert!(!driver.component().get_dirty());
    assert_eq!(source, std::fs::read(&path)?);
    driver.click("pie-sim");
    assert_eq!(driver.component().get_game_mode(), 1);
    driver.click("pie-pause");
    driver.click("pie-resource");
    driver.click("pie-apply-wallet");
    assert!(
        driver.component().get_dirty(),
        "{}",
        driver.component().get_notice()
    );
    driver.click("pie-stop");
    assert_eq!(driver.component().get_game_gold(), 550);
    driver.click("undo");
    assert_eq!(driver.component().get_game_gold(), 500);
    assert_eq!(source, std::fs::read(path)?);
    Ok(())
}

#[test]
fn project_descriptors_are_validated_and_never_select_a_binary() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let host = studio::GameProject {
        game: "ironwood",
        validate: balance::validate,
    };
    let project = dir.path().join("Test.xrgame");
    let maps = [
        ("Ford", balance::template(Arena::Ford)?),
        ("Forest", balance::template(Arena::Forest)?),
    ];
    host.create(&project, &maps)?;
    assert!(host.create(&project, &maps).is_err());
    assert_eq!(host.level(&project, None)?.file_name().unwrap(), "Ford.tmj");
    assert_eq!(
        host.level(&project, Some("Forest"))?.file_name().unwrap(),
        "Forest.tmj"
    );
    assert!(host.level(&project, Some("../other")).is_err());
    let manifest = project.join("game.json");
    let original = std::fs::read_to_string(&manifest)?;
    for data in [
        original.replace("ironwood", "unknown"),
        original.replace("Forest", "../other"),
        original.replace("Forest", "Ford"),
        original.replace("ironwood\"", "ironwood\", \"command\": \"test\""),
    ] {
        std::fs::write(&manifest, data)?;
        assert!(host.level(&project, None).is_err());
    }
    Ok(())
}

#[test]
fn viewport_gestures_and_terrain_are_undoable() -> io::Result<()> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("gestures.tmj");
    let (app, _scope) = open_view(&path)?;
    let initial = MapFile::new(&path).load(balance::validate)?;
    let hero = initial.objects.iter().find(|o| o.kind == "hero").unwrap();
    let mut driver = UiDriver::headless(app, Size::new(1200., 740.));
    driver.update(|u| u.invoke_send("select".into(), hero.id.into(), 0., 0., 0.));
    driver.click("pie-focus");
    let before = driver
        .component()
        .get_points()
        .iter()
        .find(|p| p.actor_key == hero.id as i64)
        .map(|p| p.x);
    for (phase, x) in [
        (ContactPhase::Down, 600.),
        (ContactPhase::Move, 610.),
        (ContactPhase::Up, 611.),
    ] {
        driver
            .dispatch_pointer_event(PointerStep {
                contact: 1,
                device: PointerDevice::Mouse,
                button: ContactButton::Primary,
                phase,
                at: [x, 337.],
            })
            .map_err(io::Error::other)?;
    }
    assert!(
        driver.component().get_dirty(),
        "{} / {before:?}",
        driver.component().get_notice()
    );
    assert_eq!(driver.component().get_focus_id(), i64::from(hero.id));
    driver.click("undo");
    assert!(!driver.component().get_dirty());
    driver.click("pie-paint");
    driver.update(|u| u.invoke_send("pie-drag".into(), 258., 210., 290., 212.));
    assert!(
        driver.component().get_dirty(),
        "{}",
        driver.component().get_notice()
    );
    driver.click("save");
    let painted = MapFile::new(&path).load(balance::validate)?;
    assert!(painted.scene.terrain.is_some());
    assert_eq!(painted.objects, initial.objects);
    Ok(())
}

#[test]
fn playtest_input_and_apply_position_use_the_authored_actor() -> io::Result<()> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("apply.tmj");
    let (app, _scope) = open_view(&path)?;
    let initial = MapFile::new(&path).load(balance::validate)?;
    let hero = initial.objects.iter().find(|o| o.kind == "hero").unwrap();
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("play");
    ui.click("hero-select");
    ui.click("hero-select");
    let actor = ui
        .component()
        .get_game_actors()
        .into_iter()
        .find(|row| row.chosen)
        .unwrap();
    ui.update(|app| app.invoke_send("pie-actor".into(), actor.key as f64, 0., 0., 0.));
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        ui.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Secondary,
            phase,
            at: [651., 339.],
        })
        .map_err(io::Error::other)?;
    }
    for _ in 0..12 {
        ui.advance_frame(std::time::Duration::from_millis(50));
    }
    ui.click("pie-pause");
    assert!(ui.component().get_game_origin());
    ui.click("pie-apply");
    assert!(
        ui.component().get_dirty(),
        "{} {}",
        ui.component().get_game_order(),
        ui.component().get_notice()
    );
    ui.click("pie-stop");
    assert_eq!(ui.component().get_focus_id(), i64::from(hero.id));
    ui.click("save");
    let changed = MapFile::new(&path).load(balance::validate)?;
    let differences = initial
        .objects
        .iter()
        .zip(&changed.objects)
        .filter(|(a, b)| a != b)
        .map(|(o, _)| o.id)
        .collect::<Vec<_>>();
    assert_eq!(differences, [hero.id]);
    ui.click("undo");
    ui.click("save");
    assert_eq!(MapFile::new(&path).load(balance::validate)?, initial);
    Ok(())
}

#[test]
fn palette_drop_and_rejected_keep_move_leave_a_valid_draft() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("palette.tmj");
    let (app, _scope) = open_view(&path)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert_eq!(ui.component().get_game_assets().len(), 6);
    ui.update(|app| app.invoke_send("pie-drag".into(), 640., 296., 700., 296.));
    assert!(!ui.component().get_dirty());
    assert!(ui.component().get_failed());
    let n = ui.component().get_points().len();
    use xrack_layout::{Interaction, Point};
    let mut input = Interaction::default();
    let end = Point { x: 606., y: 233. };
    input.arm_drag(ui.scene(), ui.layout(), Point { x: 1026., y: 238. });
    let motion = input.drag_motion(ui.scene(), ui.layout(), end, None);
    assert!(motion.captured);
    let drop = input.finish_drag(ui.scene(), ui.layout(), end, None);
    let scene = ui.scene().clone();
    assert!(
        drop.events
            .iter()
            .any(|e| matches!(e.event, xrack_runtime::DragEvent::Dropped { .. }))
    );
    ui.update(|app| {
        for e in motion.events.into_iter().chain(drop.events) {
            let dropped = matches!(e.event, xrack_runtime::DragEvent::Dropped { .. });
            let applied = e.apply(app, &scene);
            assert!(!dropped || applied);
        }
    });
    assert_eq!(
        ui.component().get_points().len(),
        n + 1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert_eq!(ui.component().get_points().len(), n);
    Ok(())
}

#[test]
fn game_settings_share_the_document_history() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("author.tmj");
    let (app, _scope) = open_view(&path)?;
    let weak = app.as_weak();
    let mut driver = UiDriver::headless(app, Size::new(1440., 900.));
    driver.click("pie-rules");
    let mana = driver.component().get_game_mana();
    driver.click("pie-mana-inc");
    assert_eq!(
        driver.component().get_game_mana(),
        mana + 5,
        "{}",
        driver.component().get_notice()
    );
    capture(weak.upgrade().unwrap(), "skills.png")?;
    driver.click("pie-quests");
    driver.click("pie-add-goal");
    assert_eq!(
        driver.component().get_game_goals(),
        1,
        "{}",
        driver.component().get_notice()
    );
    let gold = driver.component().get_game_reward();
    driver.click("pie-pay-more");
    assert_eq!(driver.component().get_game_reward(), gold + 10);
    driver.click("undo");
    assert_eq!(driver.component().get_game_reward(), gold);
    driver.click("save");
    let map = MapFile::new(path).load(balance::validate)?;
    assert_eq!(map.scene.abilities["starfall"].cost as i64, mana + 5);
    assert_eq!(map.scene.missions.len(), 1);
    Ok(())
}

#[test]
fn snapshot_transport_rejects_truncation_and_excess_input() -> io::Result<()> {
    let scene = balance::template(Arena::Forest)?;
    assert_eq!(read_snapshot(snapshot(&scene)?)?, scene);
    let bytes = scene.to_tiled()?;
    assert!(read_snapshot(&bytes[..bytes.len() / 2]).is_err());
    let large = io::repeat(0).take(xrack_game::map::MAX_MAP_BYTES as u64 + 1);
    assert_eq!(
        read_snapshot(large).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    Ok(())
}

#[test]
fn unsaved_inspector_edits_launch_a_real_match_and_round_trip() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("battle.tmj");
    let draft = balance::template(Arena::Ford)?;
    MapFile::new(&path).save(&draft)?;
    let saved = std::fs::read(&path)?;
    let keep = draft.objects.iter().find(|p| p.kind == "keep").unwrap().id;
    let observed = Rc::new(RefCell::new(Vec::new()));
    let results = observed.clone();
    let (mut ui, _scope) = studio::open_with_playtest(
        &path,
        &[],
        balance::register,
        Some(studio::Playtest {
            validate: balance::validate,
            palette: PALETTE,
            mirror_layout: true,
            viewport: None,
            launch: Box::new(move |draft| {
                let (app, _scope) = ironwood_game::playtest(read_snapshot(snapshot(draft)?)?)?;
                assert!(!app.get_figures().is_empty());
                results
                    .borrow_mut()
                    .push((app.get_gold(), app.get_timber(), app.get_hero()));
                Ok(())
            }),
        }),
    )?;
    ui.invoke_send("select".into(), f64::from(keep), 0., 0., 0.);
    assert!(ui.get_mirror_layout());
    assert!(
        ui.get_library()
            .iter()
            .any(|row| row.label.ends_with("chest"))
    );
    assert!(
        !ui.get_library()
            .iter()
            .any(|row| row.label.ends_with("spawn"))
    );
    let editor = ui.as_weak();
    let mut driver = UiDriver::headless(ui, Size::new(1200., 740.));
    driver.click("inspect");
    driver.click("catalog");
    driver.click("filter");
    driver.fill_focused(balance::NAME);
    let entry = driver.component().get_results()[0].key;
    driver.update(|ui| ui.invoke_send("pick-component".into(), entry as f64, 0., 0., 0.));
    assert!(driver.component().get_attached());
    assert!(
        driver
            .component()
            .get_component_name()
            .starts_with(balance::NAME)
    );
    fn inputs(node: &xrack_runtime::Node, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if node.element_id() == Some("value-input") {
            out.push(path.clone());
        }
        for (index, child) in node.children.iter().enumerate() {
            path.push(index);
            inputs(child, path, out);
            path.pop();
        }
    }
    for (slot, value) in ["724", "231", "2000"].into_iter().enumerate() {
        let mut paths = Vec::new();
        inputs(
            driver.node("field-list"),
            &mut driver.path("field-list"),
            &mut paths,
        );
        driver.click_at_path(&paths[slot]);
        driver.fill_focused(value);
        driver.tab();
        assert_eq!(driver.component().get_fields()[slot].value, value);
        assert!(
            !driver.component().get_failed(),
            "{}",
            driver.component().get_notice()
        );
    }
    assert!(driver.component().get_dirty());
    capture(editor.upgrade().unwrap(), "editor.png")?;
    driver.click("play");
    assert!(
        !driver.component().get_failed(),
        "{}",
        driver.component().get_notice()
    );
    assert!(!driver.component().get_playing());
    assert_eq!(driver.component().get_focus_id(), i64::from(keep));
    assert_eq!(std::fs::read(&path)?, saved);
    assert_eq!(observed.borrow()[0].0, 724);
    assert_eq!(observed.borrow()[0].1, 231);
    assert!(
        observed.borrow()[0].2.contains('6'),
        "{:?}",
        observed.borrow()
    );
    driver.click("undo");
    driver.click("play");
    assert!(observed.borrow()[1].2.contains('1'));
    driver.click("redo");
    driver.click("save");
    assert!(
        !driver.component().get_dirty(),
        "{}",
        driver.component().get_notice()
    );
    driver.update(|ui| ui.invoke_send("move".into(), 1., 0., 0., 0.));
    assert!(driver.component().get_dirty());
    let good = std::fs::read(&path)?;
    for action in ["play", "save"] {
        driver.click(action);
        assert!(
            driver.component().get_failed(),
            "Invalid keep was accepted by {action}"
        );
        assert_eq!(std::fs::read(&path)?, good);
        assert_eq!(observed.borrow().len(), 2);
    }
    driver.click("undo");
    let saved = MapFile::new(&path).load(balance::validate)?;
    let rules = balance::read(&saved)?.unwrap();
    assert_eq!(
        (rules.gold, rules.lumber, rules.starting_xp),
        (724, 231, 2000)
    );
    let (mut game, _scope) = ironwood_game::custom(
        false,
        None,
        Some(1),
        None,
        &path,
        ironwood_game::Bot::Normal,
    )?;
    capture(game.as_weak().upgrade().unwrap(), "match.png")?;
    assert_eq!(
        (game.get_gold(), game.get_timber(), game.get_hero()),
        observed.borrow()[0]
    );
    for key in ["f1", "k", "r", "r"] {
        game.invoke_action(key.to_owned());
    }
    assert_eq!(game.get_points(), 5);
    assert!(game.get_effects().iter().any(|fx| fx.kind == 9));
    assert!(game.get_figures().iter().any(|actor| actor.inspired));
    capture(game, "war-cry.png")?;
    Ok(())
}

#[test]
fn shared_game_sources_publish_atomically_across_levels() -> io::Result<()> {
    use std::fs;
    use studio::ProjectDocument;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("game");
    let host = studio::GameProject {
        game: "ironwood",
        validate: balance::validate,
    };
    let ford = balance::studio_template(Arena::Ford)?;
    let forest = balance::studio_template(Arena::Forest)?;
    host.create_linked(
        &root,
        &[("Ford", ford), ("Forest", forest)],
        &[balance::NAME],
    )?;
    let script = root.join("Studio/scripts/Hero.xr");
    let text = fs::read_to_string(&script)?;
    fs::write(root.join("Studio/prefs.json"), "private")?;
    let check = |doc: &ProjectDocument| -> io::Result<()> {
        let map = WorldMap::from_tiled(&doc.bytes)?;
        assert!(balance::read(&map)?.is_some());
        let (mut game, _scope) = ironwood_game::playtest_with_assets(map, doc.assets()?, false)?;
        assert_eq!(game.get_gold(), 500);
        game.emit_frame();
        Ok(())
    };
    let full = tmp.path().join("full");
    let base = tmp.path().join("base");
    let total = studio::cook_game(&root, "test", None, &full, check)?;
    studio::install_game(&full, None, &base, None, check)?;
    assert!(!base.join("Studio/prefs.json").exists());
    let patch = tmp.path().join("patch");
    let built = tmp.path().join("installed");
    let updated = text.replace("hp < 70", "hp < 90");
    assert_ne!(updated, text);
    fs::write(&script, &updated)?;
    let changed = studio::cook_game(&root, "test", Some(&full), &patch, check)?;
    assert!(changed > 0 && changed < total);
    assert!(studio::install_game(&patch, None, &built, None, check).is_err());
    assert!(!built.exists());
    studio::install_game(&patch, Some(&base), &built, None, check)?;
    for name in ["Ford", "Forest"] {
        let doc = ProjectDocument::game_level(&built, Some(name), "ironwood")?;
        assert!(String::from_utf8_lossy(&doc.bytes).contains("hp < 90"));
        assert_eq!(doc.bytes, ProjectDocument::load(&root, Some(name))?.bytes);
    }
    fs::write(&script, "export component Bad inherits Object { broken")?;
    assert!(ProjectDocument::load(&root, None).is_err());
    let broken = tmp.path().join("rejected");
    let error = studio::cook_game(&root, "test", None, &broken, check).unwrap_err();
    assert!(
        error.to_string().contains("Ford.tmj") && error.to_string().contains("scripts/Hero.xr"),
        "{error}"
    );
    assert!(!broken.exists());
    let mut map = balance::studio_template(Arena::Ford)?;
    let id = map.objects.iter().find(|p| p.kind == "hero").unwrap().id;
    let mut data = map.scene.components(id).unwrap().clone();
    let actor = data.get_mut("XRack").unwrap();
    actor.insert("shared".into(), String::new());
    actor.insert(
        "source".into(),
        "export component Bad inherits Object { broken".into(),
    );
    map.set_components(id, data)?;
    assert!(ironwood_game::playtest(map).is_err());
    Ok(())
}

#[test]
fn training_heroes_can_target_a_mirrored_opponent() -> Result<(), Box<dyn std::error::Error>> {
    let map = balance::training()?;
    let mut duplicate = map.clone();
    duplicate.place("ranger", [2700, 2100])?;
    assert!(balance::validate(&duplicate).is_err());
    for (key, kind, name) in [("f2", 4, "frost"), ("f3", 6, "entangle")] {
        let (mut game, _scope) =
            ironwood_game::playtest_with_assets(map.clone(), Default::default(), true)?;
        assert!(game.get_has_companion() && game.get_has_ranger());
        for code in [key, key, "k", "q", "escape", "q"] {
            game.emit_issue(code.into(), 0., 0., 0., 0.);
        }
        let enemy = game
            .get_figures()
            .into_iter()
            .find(|row| row.enemy && row.kind == 18)
            .ok_or("Missing opposing Frostcaller")?;
        let x = 640. + (enemy.x - game.get_pan_x()) * game.get_zoom() * 45.;
        let y = 360.
            + ((enemy.z - game.get_pan_z()) * game.get_ground_px()
                - enemy.altitude * game.get_height_px())
                * game.get_zoom();
        game.emit_issue("select".into(), x, y, x, y);
        for _ in 0..5 {
            game.emit_frame();
        }
        assert!(
            game.get_effects().iter().any(|e| e.kind == kind),
            "{name} {}",
            game.get_hint()
        );
        assert!(!game.get_surges().is_empty());
        if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
            use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
            game.set_playing(false);
            let mut scene = PreviewScene::new(Box::new(game));
            scene.set_simulation_paused(true);
            let mut gpu = pollster::block_on(Renderer::new(
                wgpu::Instance::new(
                    wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
                ),
                None,
            ))?;
            scene.advance_at(&mut gpu, std::time::Instant::now());
            let png = scene.draw_prepared_scaled(&mut gpu, 3.)?;
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("{name}-4K.png")),
                png,
            )?;
        }
    }
    Ok(())
}

#[test]
fn project_recording_keeps_assets_and_actor_logic_after_the_source_moves() -> io::Result<()> {
    use std::fs;
    let folder = tempfile::tempdir()?;
    let root = folder.path().join("game");
    let host = studio::GameProject {
        game: "ironwood",
        validate: balance::validate,
    };
    let mut map = balance::studio_template(Arena::Ford)?;
    let id = map.place("actor", [1930, 1740])?;
    map.set_components(
        id,
        [(
            "Visual".into(),
            [("model".into(), "prop.obj".into())].into(),
        )]
        .into(),
    )?;
    host.create_linked(&root, &[("Ford", map)], &[balance::NAME])?;
    let work = root.join("Studio");
    fs::create_dir(work.join("assets"))?;
    fs::write(
        work.join("assets/prop.obj"),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )?;
    fs::write(
        work.join("assets.json"),
        r#"{"version":1,"assets":{"prop.obj":{"file":"assets/prop.obj","inputs":["assets/prop.obj"],"revision":1}}}"#,
    )?;
    let script = work.join("scripts/Hero.xr");
    let source = fs::read_to_string(&script)?.replace("tilt.emit(0, 0)", "tilt.emit(9, -3)");
    fs::write(script, source)?;
    let path = folder.path().join("match.iw");
    let expected = {
        let (mut app, _scope) =
            ironwood_game::play_project_recording(&root, None, false, Some(&path))?;
        for _ in 0..20 {
            app.emit_frame();
        }
        assert!(
            app.get_figures()
                .iter()
                .any(|f| f.kind == 11 && f.pitch == 9.)
        );
        assert!(app.get_actor_props().iter().any(|f| f.model.is_loaded()));
        app.get_figures()
    };
    fs::rename(root, folder.path().join("moved"))?;
    let bytes = fs::read(&path)?;
    assert_eq!(&bytes[..4], b"IW14");
    let (mut replay, _scope) = ironwood_game::replay(false, &path)?;
    assert!(replay.get_actor_props().iter().any(|f| f.model.is_loaded()));
    for _ in 0..20 {
        replay.emit_frame();
    }
    assert_eq!(replay.get_figures(), expected);
    let (resumed, _session) = ironwood_game::resume(false, &path)?;
    assert_eq!(resumed.get_figures(), expected);
    assert!(
        resumed
            .get_actor_props()
            .iter()
            .any(|f| f.model.is_loaded())
    );
    fs::write(&path, &bytes[..24])?;
    assert!(ironwood_game::resume(false, &path).is_err());
    Ok(())
}
