use super::*;

#[test]
fn terrain_strokes_use_screen_hits_and_undo_as_one_operation()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::terrain::Surface;
    let root = std::env::temp_dir().join(format!("editor-ground-{}", std::process::id()));
    projects::create(&root, "empty")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    assert!(ui.component().get_landscape());
    assert!(!ui.component().get_has_terrain());
    drag(&mut ui, [560., 370.], [641., 370.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_has_terrain());
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    assert!(!ui.component().get_dirty());
    ui.click("grade-road");
    ui.update(|app| app.set_brush_strength(12));
    drag(&mut ui, [560., 370.], [641., 370.])?;
    assert!(
        ui.component().get_has_terrain(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    // Restore the raised ground for the existing material stroke assertions.
    ui.update(|app| {
        app.set_ground_tool(0);
        app.set_brush_strength(40);
    });
    drag(&mut ui, [560., 370.], [641., 370.])?;
    ui.click("undo");
    ui.click("redo");
    ui.update(|app| app.set_ground_tool(8));
    drag(&mut ui, [560., 370.], [641., 370.])?;
    ui.click("end-terrain");
    ui.click("all-save");
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    let ground = map.scene.terrain.as_ref().unwrap();
    assert!(ground.elevation([0., 0.]) > 0.15);
    assert_eq!(ground.surface([0., 0.]), Surface::Water);
    assert_eq!(ground.surface([10., 6.]), Surface::Grass);
    let (again, _scope) = studio::open_project(&root, false)?;
    assert!(again.get_has_terrain());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn timeline_scrubs_and_plays_in_editor_without_ticking_gameplay()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("timeline-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("camera-tools");
    ui.click("open-track");
    assert!(
        ui.component().get_sequencing(),
        "{}",
        ui.component().get_notice()
    );
    let origin = ui.component().get_eye_x();
    ui.click("record-key");
    assert_eq!(ui.component().get_track_keys(), vec![0]);
    ui.click("change-curve");
    assert_eq!(ui.component().get_curve_name(), "Linear");
    // Timeline starts at x=270, at 2.2 logical pixels per frame.
    drag(&mut ui, [270., 575.], [402., 575.])?;
    assert_eq!(ui.component().get_track_frame(), 60);
    ui.update(|app| app.invoke_nav("truck".into(), 0, 95., 0., 0., 0.));
    let end = ui.component().get_eye_x();
    assert!((origin - end).abs() > 1.);
    ui.click("record-key");
    assert_eq!(ui.component().get_track_keys(), vec![0, 60]);
    drag(&mut ui, [402., 575.], [336., 575.])?;
    assert_eq!(ui.component().get_track_frame(), 30);
    assert!((ui.component().get_eye_x() - (origin + end) * 0.5).abs() < 1e-6);
    for (name, shift, frame) in [
        ("ArrowLeft", false, 29),
        ("ArrowRight", true, 60),
        ("ArrowLeft", true, 0),
    ] {
        let mut event = xrack_runtime::KeyEvent {
            key: name.into(),
            ..Default::default()
        };
        event.modifiers.shift = shift;
        let handled = ui.dispatch_focus_key(&event, true);
        ui.dispatch_focus_key(&event, false);
        assert_eq!(
            ui.component().get_track_frame(),
            frame,
            "{handled:?} {name} {}",
            ui.component().get_notice()
        );
    }
    ui.click("play-track");
    for _ in 0..30 {
        ui.advance_frame(std::time::Duration::from_millis(34));
    }
    assert!(ui.component().get_track_running());
    ui.click("play-track");
    assert!(!ui.component().get_track_running());
    ui.click("play-track");
    for _ in 0..38 {
        ui.advance_frame(std::time::Duration::from_millis(34));
    }
    assert!(!ui.component().get_track_running());
    assert_eq!(ui.component().get_track_frame(), 60);
    assert!((ui.component().get_eye_x() - end).abs() < 1e-6);
    assert!(!ui.component().get_dirty() && !ui.component().get_playing());
    ui.click("restore-track");
    assert_eq!(ui.component().get_eye_x(), origin);
    assert!(!ui.component().get_sequencing());
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_movie("open".into());
    assert_eq!(app.get_track_keys(), vec![0, 60]);
    app.invoke_movie("delete".into());
    assert_eq!(app.get_track_keys(), vec![60]);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(!app.get_sequencing());
    app.invoke_action("model".into());
    app.invoke_movie("open".into());
    assert!(app.get_track_keys().is_empty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn procedural_surface_controls_compile_and_persist() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("surface-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("logic-tab");
    ui.click("material-view");
    ui.click("graph-example");
    assert!(
        ui.component().get_finish().valid,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_graph_nodes().len(), 4);
    let code = ui.component().get_program_text();
    assert!(code.contains("floor(uv.x") && code.contains("result.roughness"));
    let first = element_path(&ui, 0, "adjust-parameter");
    let scene = ui.scene().clone();
    ui.update(|app| {
        assert!(app.adjust_range_at(
            &scene,
            &first,
            xrack_runtime::RangeAction::CommitFraction(0.75)
        ))
    });
    assert_eq!(ui.component().get_material_fields()[0].key, 191);
    assert_ne!(ui.component().get_program_text(), code);
    ui.click("undo");
    assert_eq!(ui.component().get_program_text(), code);
    ui.update(|app| app.invoke_send("graph-node".into(), 3., 0., 0., 0.));
    ui.update(|app| app.invoke_set_node_color(3, xrack_runtime::Color(0x33c585ff)));
    assert_eq!(
        ui.component().get_node_rgb(),
        xrack_runtime::Color(0x33c585ff)
    );
    ui.click("undo");
    assert_eq!(ui.component().get_program_text(), code);
    ui.update(|app| app.invoke_send("graph-node".into(), 1., 0., 0., 0.));
    ui.click("material-code");
    assert!(ui.component().get_show_program());
    ui.click("material-code");
    ui.click("float-preview");
    assert!(ui.component().get_swatch_window());
    ui.click("float-preview");
    // Disconnect and drag the output pin back onto the checker.
    ui.click("next-wire");
    ui.click("unlink-wire");
    assert_eq!(ui.component().get_graph_edges().len(), 2);
    assert!(!ui.component().get_program_text().contains("floor(uv.x"));
    drag_payload(&mut ui, [577., 389.], [689., 389.]);
    assert_eq!(
        ui.component().get_program_text(),
        code,
        "{}",
        ui.component().get_notice()
    );
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    assert_eq!(app.get_program_text(), code);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-copy".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    assert!(!app.get_graph_attached());
    app.invoke_action("graph-paste".into());
    assert_eq!(app.get_program_text(), code);
    app.invoke_action("undo".into());
    assert!(!app.get_finish().valid);
    app.invoke_action("close-panel".into());
    app.invoke_action("play".into());
    assert!(
        app.get_playing() && app.get_points()[0].surface.valid,
        "{}",
        app.get_notice()
    );
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn foliage_strokes_regions_undo_and_paged_playback() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use xrack_game::map::WorldMap;
    let root = std::env::temp_dir().join(format!("brush-play-{}", std::process::id()));
    let source = root.join("source");
    std::fs::create_dir(&root)?;
    projects::create(&source, "empty")?;
    let (editor, scope) = studio::open_project(&source, false)?;
    let mut ui = UiDriver::headless(editor, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("plants-mode");
    assert_eq!(ui.component().get_ground_mode(), 1);
    let actors = ui.component().get_tree().len();
    drag(&mut ui, [303., 244.], [891., 249.])?;
    let plants = ui.component().get_plant_count();
    assert!(plants > 60, "{}", ui.component().get_notice());
    assert_eq!(ui.component().get_visible_plants(), plants);
    assert_eq!(ui.component().get_tree().len(), actors);
    assert_eq!(
        ui.component()
            .get_forest()
            .iter()
            .map(|g| g.table.count())
            .sum::<i64>(),
        plants
    );
    drag(&mut ui, [303., 244.], [891., 249.])?;
    assert_eq!(ui.component().get_plant_count(), plants);
    ui.click("undo");
    assert_eq!(ui.component().get_plant_count(), 0);
    assert!(!ui.component().get_dirty());
    ui.click("redo");
    ui.click("erase-plants");
    drag(&mut ui, [303., 244.], [510., 244.])?;
    assert!(ui.component().get_plant_count() < plants);
    ui.click("undo");
    ui.click("cells-mode");
    let cells = ui.component().get_region_tiles();
    assert!(!cells.is_empty());
    let first = &cells[0];
    let point = |tile: &studio_ui::RegionTile| {
        [
            240. + (tile.x + tile.side * 0.5) as f32,
            130. + (tile.y + tile.side * 0.5) as f32,
        ]
    };
    drag(&mut ui, point(first), point(&cells[1]))?;
    assert_eq!(
        ui.component()
            .get_region_tiles()
            .iter()
            .filter(|t| t.selected)
            .count(),
        2
    );
    ui.click("world-only");
    let n = ui.component().get_visible_plants();
    assert!(n > 0 && n < plants);
    assert!(ui.component().get_proxy_count() > 0);
    ui.click("world-proxies");
    assert_eq!(ui.component().get_proxy_count(), 0);
    ui.click("world-exclude");
    assert_eq!(ui.component().get_visible_plants(), plants - n);
    ui.click("world-follow");
    assert_eq!(ui.component().get_world_filter(), 3);
    ui.click("world-all");
    assert_eq!(ui.component().get_visible_plants(), plants);
    ui.click("end-terrain");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let bundle = root.join("package");
    studio::build_project(&source, &bundle, true)?;
    let package = bundle.join("content.xrgame");
    let tmj = package.join("scene.xrscene");
    let map = WorldMap::from_scene(&std::fs::read(&tmj)?)?;
    assert_eq!(map.scene.foliage.len(), plants as usize);
    assert!(map.scene.foliage.plants().is_none());
    assert_eq!(
        std::fs::metadata(tmj.with_extension("xrf"))?.len(),
        plants as u64 * 12
    );
    let (reopened, _edit) = studio::open_project(&package, false)?;
    assert_eq!(reopened.get_visible_plants(), plants);
    let (mut player, _play) = studio::open_project(&package, true)?;
    assert!(player.get_world_pending() > 0 && player.get_proxy_count() > 0);
    player.set_player(true);
    let deadline = Instant::now() + Duration::from_secs(8);
    while player.get_world_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        player.invoke_action("world-poll".into());
    }
    assert_eq!(player.get_world_error(), "");
    assert_eq!(player.get_world_pending(), 0);
    assert!(player.get_loaded_cells() > 0 && player.get_visible_plants() < plants);
    assert!(player.get_proxy_count() > 0);
    let visible_start = player.get_visible_plants();
    player.invoke_send("canvas".into(), 100., 125., 100., 125.);
    for _ in 0..240 {
        player.invoke_action("tick".into());
    }
    assert!(player.get_points()[0].x < -6., "{}", player.get_notice());
    let deadline = Instant::now() + Duration::from_secs(8);
    while player.get_world_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        player.invoke_action("world-poll".into());
    }
    assert_eq!(player.get_world_pending(), 0);
    assert_ne!(player.get_visible_plants(), visible_start);
    let mut bad = std::fs::read(tmj.with_extension("xrf"))?;
    let offset = map
        .scene
        .foliage
        .pages()
        .unwrap()
        .iter()
        .take_while(|p| p.cell[0] < 2)
        .map(|p| p.count as usize)
        .sum::<usize>()
        * 12;
    bad[offset + 2] ^= 1;
    std::fs::write(tmj.with_extension("xrf"), bad)?;
    assert!(studio::check_project(&package, 1).is_err());
    let (mut degraded, _scope) = studio::open_project(&package, true)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while degraded.get_world_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        degraded.invoke_action("world-poll".into());
    }
    assert_eq!(degraded.get_world_pending(), 0);
    assert!(
        degraded.get_world_error().contains("checksum"),
        "{}",
        degraded.get_world_error()
    );
    assert!(degraded.get_visible_plants() > 0 && degraded.get_visible_plants() < visible_start);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn freehand_foliage_commits_once_and_cancel_discards_preview()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("grove-trace-{}", std::process::id()));
    projects::create(&root, "empty")?;
    let (editor, _owner) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(editor, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("plants-mode");
    ui.update(|app| app.set_plant_radius(44));
    for cancel in [true, false] {
        for (phase, at) in [
            (ContactPhase::Down, [405., 268.]),
            (ContactPhase::Move, [420., 435.]),
            (ContactPhase::Move, [565., 441.]),
        ] {
            ui.dispatch_pointer_event(PointerStep {
                phase,
                at,
                contact: 1,
                device: PointerDevice::Mouse,
                button: ContactButton::Primary,
            })?;
        }
        assert_eq!(ui.component().get_plant_count(), 0);
        // Trail points are local to the viewport at (240, 130).
        let path = ui.component().get_paint_trail();
        assert!(
            path.contains("180.0 305.0") && path.matches('L').count() == 2,
            "{path}"
        );
        ui.dispatch_pointer_event(PointerStep {
            phase: ContactPhase::Up,
            at: if cancel { [984., 443.] } else { [740., 443.] },
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Primary,
        })?;
        if cancel {
            assert!(!ui.component().get_dirty());
        }
    }
    assert!(
        ui.component().get_plant_count() > 25,
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert_eq!(ui.component().get_plant_count(), 0);
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn foliage_mesh_selection_is_undoable_and_checked_after_save()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("grove-mesh-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(1);
    app.invoke_send("paint-foliage".into(), 85., 112., 253., 129.);
    let n = app.get_plant_count();
    assert!(n > 10, "{}", app.get_notice());
    let original = app.get_forest()[0].model.clone();
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("next-plant-mesh");
    assert_eq!(ui.component().get_foliage_model(), "beacon.obj");
    assert_ne!(ui.component().get_forest()[0].model, original);
    assert_eq!(ui.component().get_plant_count(), n);
    ui.click("undo");
    assert_eq!(ui.component().get_forest()[0].model, original);
    ui.click("redo");
    ui.click("all-save");
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(1);
    assert_eq!(app.get_foliage_model(), "beacon.obj");
    assert_eq!(app.get_plant_count(), n);
    app.invoke_open_drawer();
    app.invoke_action("references".into());
    assert_eq!(app.get_layer_uses(), 1);
    studio::check_project(&root, 30)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn packed_static_actors_and_terrain_follow_the_player_and_unload()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        terrain::{Surface, Terrain},
    };
    let root = std::env::temp_dir().join(format!("xrack-static-{}", std::process::id()));
    let source = root.join("source");
    std::fs::create_dir(&root)?;
    projects::create(&source, "empty")?;
    let mut map = WorldMap::from_scene(&std::fs::read(source.join("scene.xrscene"))?)?;
    let west = map.place("camp", [48, 305])?;
    let west_second = map.place("camp", [52, 307])?;
    let center = map.place("oak", [570, 323])?;
    let east = map.place("gate", [1000, 322])?;
    map.set_label(west, "Gatehouse")?;
    let parent = map.place("camp", [35, 380])?;
    let child = map.place("oak", [35, 385])?;
    map.reparent(child, Some(parent))?;
    map.scene.terrain = Some(Terrain::sample(
        [47, 28],
        50,
        |[x, z]| (x + z) as i16,
        |_| Surface::Grass,
    )?);
    std::fs::write(source.join("scene.xrscene"), map.to_scene()?)?;
    let output = root.join("build");
    studio::build_project(&source, &output, true)?;
    let dir = output.join("content.xrgame");
    let path = dir.join("scene.xrscene");
    let mut file = MapFile::new(&path);
    let trimmed = file.load_streaming(|_| Ok(()))?;
    assert_eq!(trimmed.objects.len(), 3);
    assert!(trimmed.objects.iter().any(|p| p.id == parent));
    assert!(trimmed.objects.iter().any(|p| p.id == child));
    assert_eq!(file.load(|_| Ok(()))?, map);
    let (mut player, _scope) = studio::open_project(&dir, true)?;
    player.set_player(true);
    assert_eq!(player.get_terrain_tiles().len(), 40);
    assert!(player.get_static_ids().is_empty());
    drain_cells(&mut player)?;
    assert_eq!(player.get_scenery_error(), "");
    assert_eq!(player.get_high_tiles(), 25);
    assert!(player.get_middle_tiles() > 0);
    assert_eq!(player.get_hlod_saved(), 1);
    assert_eq!(player.get_cooked_proxies(), 1);
    assert!(
        player
            .get_distant_batches()
            .iter()
            .any(|b| b.cooked && b.model.bounds().valid())
    );
    assert_eq!(player.get_distant_count(), 2);
    assert_eq!(player.get_static_ids(), vec![center as i64]);
    assert!(player.get_points().iter().any(|p| p.label == "oak"));
    player.invoke_send("canvas".into(), 71., 234., 71., 234.);
    for _ in 0..220 {
        player.invoke_action("tick".into());
    }
    drain_cells(&mut player)?;
    assert!(player.get_static_ids().contains(&(west as i64)));
    assert!(player.get_static_ids().contains(&(west_second as i64)));
    assert!(!player.get_static_ids().contains(&(east as i64)));
    player.invoke_action("save-game".into());
    assert!(!player.get_failed(), "{}", player.get_notice());
    player.invoke_send("canvas".into(), 665., 240., 665., 240.);
    for _ in 0..310 {
        player.invoke_action("tick".into());
    }
    drain_cells(&mut player)?;
    assert!(
        player.get_static_ids().contains(&(east as i64)),
        "{:?}",
        player.get_static_ids()
    );
    assert!(!player.get_static_ids().contains(&(west as i64)));
    player.invoke_action("restore-game".into());
    assert!(!player.get_failed(), "{}", player.get_notice());
    drain_cells(&mut player)?;
    assert!(player.get_static_ids().contains(&(west as i64)));
    assert!(!player.get_static_ids().contains(&(east as i64)));
    for entry in std::fs::read_dir(dir.join("cells/objects"))? {
        std::fs::write(entry?.path(), b"corrupt")?;
    }
    assert!(studio::check_project(&dir, 1).is_err());
    let (mut degraded, _scope) = studio::open_project(&dir, true)?;
    drain_cells(&mut degraded)?;
    assert!(!degraded.get_scenery_error().is_empty());
    assert_eq!(degraded.get_terrain_tiles().len(), 40);
    assert!(degraded.get_static_ids().is_empty());
    assert_eq!(degraded.get_distant_count(), 3);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn partition_preview_uses_a_private_save_and_returns_to_untouched_drafts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("xrack-preview-static-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let before = std::fs::read(root.join("arena.xrscene"))?;
    let (mut editor, _scope) = studio::open_project(&root, false)?;
    editor.invoke_action("model".into());
    let mut app = UiDriver::headless(editor, Size::new(1200., 740.));
    app.click("terrain-mode");
    app.click("cells-mode");
    app.click("partition-preview");
    assert!(
        app.component().get_playing(),
        "{}",
        app.component().get_notice()
    );
    for _ in 0..400 {
        if app.component().get_scenery_pending() == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.update(|ui| ui.invoke_action("world-poll".into()));
    }
    assert!(app.component().get_high_tiles() > 0);
    assert!(!app.component().get_static_ids().is_empty());
    app.update(|ui| ui.invoke_action("save-game".into()));
    assert!(!root.join("arena.xrsave").exists());
    app.update(|ui| ui.invoke_action("restart".into()));
    app.update(|ui| ui.invoke_action("restore-game".into()));
    assert!(
        !app.component().get_failed(),
        "{}",
        app.component().get_notice()
    );
    app.click("stop");
    assert!(!app.component().get_playing() && !app.component().get_dirty());
    assert!(app.component().get_terrain_tiles().is_empty());
    assert_eq!(app.component().get_points().len(), 12);
    assert_eq!(std::fs::read(root.join("arena.xrscene"))?, before);
    assert!(!root.join("cells").exists());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn instances_follow_parent_preserve_overrides_and_detach() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("xrack-overrides-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let select = |app: &mut Studio, id: f64| {
        app.invoke_send("select".into(), id, 0., 0., 0.);
        app.invoke_action("graph-material".into());
    };
    select(&mut app, 1.);
    app.invoke_action("graph-example".into());
    app.invoke_action("graph-copy".into());
    select(&mut app, 2.);
    assert!(app.get_can_instance());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("link-instance");
    assert_eq!(
        ui.component().get_parent_material(),
        1,
        "{}",
        ui.component().get_notice()
    );
    let parent = ui.component().get_program_text();
    ui.update(|app| app.invoke_send("graph-value".into(), 1., 0., 22., 0.));
    assert_ne!(ui.component().get_program_text(), parent);
    assert_eq!(ui.component().get_material_fields()[0].key, 22);
    ui.update(|app| select(app, 1.));
    assert_eq!(ui.component().get_program_text(), parent);
    ui.update(|app| app.invoke_send("graph-value".into(), 1., 2., 155., 0.));
    ui.update(|app| app.invoke_action("delete".into()));
    assert!(ui.component().get_failed());
    ui.update(|app| select(app, 2.));
    let params = ui.component().get_material_fields();
    assert_eq!((params[0].key, params[2].key), (22, 155));
    ui.click("all-save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    select(&mut app, 2.);
    assert_eq!(app.get_parent_material(), 1);
    assert_eq!(app.get_material_fields()[0].key, 22);
    app.invoke_action("graph-reset-instance".into());
    assert_eq!(app.get_material_fields()[0].key, 100);
    app.invoke_action("undo".into());
    assert_eq!(app.get_material_fields()[0].key, 22);
    app.invoke_action("graph-unique".into());
    assert_eq!(app.get_parent_material(), 0);
    let independent = app.get_program_text();
    select(&mut app, 1.);
    app.invoke_send("graph-value".into(), 1., 2., 3., 0.);
    select(&mut app, 2.);
    assert_eq!(app.get_program_text(), independent);
    studio::check_project(&root, 60)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn named_regions_compose_and_reopen_without_modifying_authored_scene()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-regions-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let (app, scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("cells-mode");
    let cells = ui.component().get_region_tiles();
    for (i, name) in [(0, "North"), (cells.len() - 1, "Valley")] {
        let cell = &cells[i];
        let p = [
            240. + (cell.x + cell.side / 2.) as f32,
            130. + (cell.y + cell.side / 2.) as f32,
        ];
        drag(&mut ui, p, p)?;
        ui.click("world-bookmarks");
        ui.update(|a| a.set_world_set_name(name.into()));
        ui.click("area-save");
        assert!(
            !ui.component().get_failed(),
            "{}",
            ui.component().get_notice()
        );
        ui.click("world-bookmarks");
    }
    ui.click("world-bookmarks");
    ui.click("area-include");
    assert_eq!(ui.component().get_world_filter(), 5);
    let active = |a: &Studio| a.get_region_tiles().iter().filter(|c| c.active).count();
    assert_eq!(active(ui.component()), 2);
    ui.update(|a| a.invoke_send("world-set-toggle".into(), 0., 0., 0., 0.));
    assert_eq!(active(ui.component()), 1);
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let (app, _scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("cells-mode");
    assert_eq!(ui.component().get_world_sets().len(), 2);
    assert!(!ui.component().get_world_sets()[0].chosen);
    ui.click("world-bookmarks");
    ui.click("area-exclude");
    assert_eq!(active(ui.component()), cells.len() - 1);
    ui.update(|a| a.invoke_send("world-set-remove".into(), 1., 0., 0., 0.));
    assert_eq!(active(ui.component()), cells.len());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn layers_hide_in_viewport_and_sublevels_refresh_and_undo() -> Result<(), Box<dyn std::error::Error>>
{
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut a, _scope) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_action("layer-open".into());
    let n = a.get_points().len();
    a.set_layer_name("Heroes".into());
    let wins = a.secondary_windows().unwrap();
    let mut ui = UiDriver::headless(wins[0].mount().unwrap(), Size::new(812., 554.));
    ui.click("layer-new");
    assert_eq!(a.get_layer_members().len(), 1, "{}", a.get_notice());
    ui.click("layer-eye");
    assert_eq!(a.get_points().len(), n - 1);
    ui.click("layer-solo");
    assert_eq!(a.get_points().len(), 1);
    ui.click("layers-all");
    assert_eq!(a.get_points().len(), n);
    a.set_layer_name("Props".into());
    a.invoke_send("layer-choose".into(), 0., 0., 0., 0.);
    ui.update(|_| {});
    ui.click("compose-layer");
    assert!(!a.get_failed(), "{}", a.get_notice());
    let size = a.get_layer_members().len();
    assert!(size > 0);
    let key = a.get_layer_members()[0].key;
    ui.click("refresh-layer");
    assert_eq!(a.get_layer_members()[0].key, key);
    ui.click("layer-detach");
    assert!(a.get_layer_source().is_empty());
    a.invoke_action("undo".into());
    assert!(!a.get_layer_source().is_empty());
    a.invoke_action("save-all".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let (mut again, _owner) = studio::open_project(&root, false)?;
    again.invoke_action("layer-open".into());
    assert_eq!(again.get_layer_rows().len(), 2);
    assert_eq!(again.get_points().len(), n + size);
    studio::check_project(&root, 2)?;
    Ok(())
}

#[test]
fn painted_masks_and_model_batch_keep_separate_undo_history()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-batch-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_action("model".into());
    a.invoke_toggle_landscape();
    a.set_paint_stack(true);
    a.invoke_send("paint-layer-new".into(), 4., 0., 0., 0.);
    a.invoke_send("paint-ground".into(), 123., 160., 185., 143.);
    assert!(!a.get_failed(), "{}", a.get_notice());
    let painted = a.get_paint_rows()[0].label.clone();
    assert!(!painted.contains("  0 cells"), "{painted}");
    a.invoke_action("paint-layer-lock".into());
    a.invoke_send("paint-ground".into(), 123., 160., 185., 143.);
    assert!(a.get_failed() && a.get_paint_locked());
    a.invoke_action("undo".into());
    assert_eq!(a.get_paint_rows()[0].label, painted);
    a.invoke_toggle_landscape();
    let count = a.get_points().len();
    a.invoke_open_drawer();
    let mut ui = UiDriver::headless(a, Size::new(1200., 740.));
    ui.click("batch-toggle");
    ui.click("batch-select");
    let selected = ui.component().get_batch_count();
    assert!(selected >= 2, "{}", ui.component().get_notice());
    ui.click("batch-star");
    assert!(
        ui.component()
            .get_content_items()
            .iter()
            .all(|item| item.favorite && item.marked)
    );
    ui.update(|a| {
        a.set_content_search("prism".into());
        a.invoke_action("content-search".into());
    });
    assert_eq!(ui.component().get_content_items().len(), 1);
    assert_eq!(ui.component().get_batch_count(), selected);
    ui.click("batch-place");
    assert_eq!(
        ui.component().get_points().len(),
        count + selected as usize,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|a| a.invoke_action("undo".into()));
    assert_eq!(ui.component().get_points().len(), count);
    ui.update(|a| a.invoke_action("save".into()));
    let (mut b, _scope) = studio::open_project(&root, false)?;
    b.invoke_action("model".into());
    b.invoke_toggle_landscape();
    b.set_paint_stack(true);
    b.invoke_action("paint-layer-open".into());
    assert_eq!(b.get_paint_rows()[0].label, painted);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn scene_stream_profile_roundtrips_and_is_undoable() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("lod");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_action("model".into());
    a.invoke_toggle_landscape();
    a.set_ground_mode(2);
    a.invoke_action("world-all".into());
    assert!(a.get_stream_quality().contains("5 × 5"));
    a.invoke_action("world-quality".into());
    assert!(
        a.get_stream_quality().contains("7 × 7"),
        "{}",
        a.get_notice()
    );
    a.invoke_action("undo".into());
    assert!(a.get_stream_quality().contains("5 × 5"));
    a.invoke_action("world-quality".into());
    a.invoke_action("world-quality".into());
    a.invoke_action("save".into());
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    assert_eq!(map.scene.stream_quality.radius(), 1);
    assert_eq!(map.scene.stream_quality.far_stride(), 8);
    a.invoke_action("world-budget".into());
    a.invoke_action("world-light".into());
    assert_eq!(a.get_indirect_mode(), 1);
    assert_eq!(a.get_budget_name(), "512 KiB");
    a.invoke_action("world-preview".into());
    assert!(a.get_playing(), "{}", a.get_notice());
    drain_cells(&mut a)?;
    assert!(a.get_resident_kib() <= 512);
    assert_eq!(a.get_scenery_pending(), 0);
    a.invoke_action("stop".into());
    a.invoke_action("save".into());
    let (b, _scope) = studio::open_project(&root, true)?;
    assert_eq!(b.get_indirect_mode(), 1);
    Ok(())
}

#[test]
fn restrictive_budget_defers_expensive_pages_without_stalling()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        authoring::DetailBudget,
        map::WorldMap,
        terrain::{Surface, Terrain},
    };
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("budget");
    projects::create(&root, "empty")?;
    let path = root.join("scene.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.scene.terrain = Some(Terrain::sample([128, 96], 40, |_| 0, |_| Surface::Grass)?);
    map.scene.detail_budget = DetailBudget::Small;
    std::fs::write(path, map.to_scene()?)?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_toggle_landscape();
    app.set_ground_mode(2);
    app.invoke_action("world-preview".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    drain_cells(&mut app)?;
    assert!(app.get_high_tiles() > 0 && app.get_deferred_cells() > 0);
    assert!(app.get_resident_kib() <= 512 && app.get_middle_tiles() > 0);
    assert!(app.get_terrain_tiles().len() > app.get_high_tiles() as usize);
    assert!(app.get_scenery_error().is_empty());
    Ok(())
}

#[test]
fn distant_models_keep_material_identity_until_near_instances_replace_them()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::{MapFile, WorldMap};
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("materials");
    projects::create(&project, "patrol")?;
    let path = project.join("scene.xrscene");
    let mut m = WorldMap::new([32, 20], [32, 32])?;
    m.place("spawn", [512, 320])?;
    let a = m.place("beacon.obj", [30, 310])?;
    let b = m.place("beacon.obj", [44, 310])?;
    m.set_components(
        b,
        [(
            "Appearance".into(),
            [("yaw".into(), "32".into()), ("scale".into(), "135".into())].into(),
        )]
        .into(),
    )?;
    std::fs::write(path, m.to_scene()?)?;
    let out = tmp.path().join("packed");
    studio::build_project(&project, &out, true)?;
    let packed = out.join("content.xrgame");
    let mut disk = MapFile::new(packed.join("scene.xrscene"));
    let map = disk.load_streaming(|_| Ok(()))?;
    let page = map
        .scene
        .scenery
        .as_ref()
        .unwrap()
        .pages()
        .iter()
        .find(|p| p.models.contains_key(&a))
        .unwrap();
    assert_eq!(page.models[&b].euler[1], 32);
    let (mut player, _scope) = studio::open_project(&packed, true)?;
    drain_cells(&mut player)?;
    assert_eq!(player.get_material_proxies(), 2);
    assert!(
        player
            .get_distant_batches()
            .iter()
            .any(|v| v.kind == 3 && v.table.count() == 2 && v.model.bounds().valid())
    );
    player.invoke_send("canvas".into(), 71., 234., 71., 234.);
    for _ in 0..220 {
        player.invoke_action("tick".into());
    }
    drain_cells(&mut player)?;
    assert_eq!(player.get_material_proxies(), 0);
    assert!(
        player.get_static_ids().contains(&(a as i64))
            && player.get_static_ids().contains(&(b as i64))
    );
    Ok(())
}

#[test]
fn independent_resources_apply_to_selected_actor_as_one_undo_step_each()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("Assets.xrgame");
    projects::create(&dir, "empty")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("tools-open".into());
    for (name, action) in [
        ("Water.xrmaterial", "material"),
        ("Walk.xranim", "animation"),
        ("Cloud.xreffect", "effect"),
        ("Sounds.xrmix", "mix"),
    ] {
        let path = dir.join(name);
        let _asset = studio::resources::AssetDocument::open(&path, true)?;
        app.set_prefab_path(path.display().to_string());
        app.invoke_action(format!("gizmo-prefab-{action}"));
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    app.invoke_action("save".into());
    let map = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    let data = map.scene.components(1).unwrap();
    assert!(
        [
            "MaterialGraph",
            "Animator",
            "ParticleEffect",
            "AudioMix",
            "Transform3D"
        ]
        .iter()
        .all(|key| data.contains_key(*key))
    );
    for _ in 0..4 {
        app.invoke_action("undo".into());
    }
    app.invoke_action("save".into());
    let map = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert_eq!(map.scene.components(1).unwrap().len(), 1);
    Ok(())
}
