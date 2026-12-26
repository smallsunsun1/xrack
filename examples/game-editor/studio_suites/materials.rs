use super::*;

#[test]
fn material_graph_roundtrip_and_color_evaluation() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::graph::{Domain, MaterialGraph, NodeKind, Wire};
    let mut material = MaterialGraph::default();
    for value in [[255, 0, 0], [0, 0, 255]] {
        let to = material.graph.add(NodeKind::Color(value), 0, 0)?;
        material.graph.connect(
            Domain::Material,
            Wire {
                from: 1,
                to,
                ..Default::default()
            },
        )?;
    }
    assert_eq!(material.tint([255; 3])?, [127, 0, 128]);
    assert!(material.graph.validate(Domain::Behavior).is_err());
    let root = std::env::temp_dir().join(format!("material-{}.xrgame", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-enable".into());
    assert!(app.get_graph_attached(), "{}", app.get_notice());
    app.invoke_send("graph-new".into(), 0., 0., 0., 0.);
    let id = app.get_graph_nodes().last().unwrap().key as f64;
    app.invoke_send("graph-output".into(), 1., 0., 0., 0.);
    app.invoke_send("graph-node".into(), id, 0., 0., 0.);
    assert_eq!(app.get_graph_edges().len(), 1, "{}", app.get_notice());
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let (mut again, _scope) = studio::open_project(&root, false)?;
    again.invoke_action("graph-material".into());
    assert_eq!(again.get_graph_edges().len(), 1);
    studio::check_project(&root, 3)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn forge_layered_particles_survive_timeline_undo_and_playback()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("forge-fx-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("quick-fx");
    assert_eq!(ui.component().get_work_mode(), 9);
    ui.click("fx-increase");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        89.
    );
    for k in 1..=3 {
        ui.update(|a| a.invoke_send("wb-fx-add".into(), k as f64, 0., 0., 0.));
    }
    assert_eq!(ui.component().get_work_rows().len(), 4);
    assert!(ui.component().get_effects().is_empty());
    ui.click("fx-toggle");
    assert_eq!(ui.component().get_work_data().emitters.snapshot().len(), 3);
    ui.click("fx-toggle");
    ui.click("fx-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_effects().len(), 4);
    ui.click("work-close");
    ui.click("undo");
    assert!(ui.component().get_effects().is_empty());
    ui.click("redo");
    ui.click("save");
    let (mut reopened, _scope) = studio::open_project(&dir, false)?;
    reopened.invoke_action("play".into());
    assert!(reopened.get_playing(), "{}", reopened.get_notice());
    let first = reopened.get_effect_time();
    reopened.invoke_action("step".into());
    assert!(reopened.get_effect_time() > first);
    let layers = reopened.get_effects();
    assert_eq!(layers.len(), 4);
    assert_eq!(layers[2].trail_segments, 12);
    assert_eq!(layers[3].bursts.snapshot()[0].count, 100);
    assert_eq!(layers[0].position.x, reopened.get_points()[0].x);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_material_channels_preview_and_independent_reset() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_ecs::Reflect;
    use xrack_game::{
        graph::{MaterialGraph, MaterialInstance, NodeKind},
        map::WorldMap,
    };
    let dir = std::env::temp_dir().join(format!("forge-material-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_action("close-panel".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("quick-mi");
    assert_eq!(ui.component().get_work_mode(), 10);
    assert!(
        !ui.component().get_work_data().warning,
        "{}",
        ui.component().get_work_data().info
    );
    let slot = |ui: &UiDriver<Studio>, field: &str| {
        ui.component()
            .get_work_lines()
            .iter()
            .find(|r| r.label.contains(field))
            .unwrap()
            .key
    };
    let mut input = xrack_layout::Interaction::default();
    let thumb = xrack_layout::SliderGeometry::new(
        ui.bounds("mi-slider"),
        xrack_runtime::Orientation::Horizontal,
    );
    let scene = ui.scene().clone();
    assert!(input.range_pointer_press(&scene, ui.layout(), thumb.position(0.36)));
    if let Some(press) = input.slider_press(&scene, ui.layout()) {
        ui.update(|a| {
            a.adjust_range_at(&scene, &press.path, press.action);
        });
    }
    let scene = ui.scene().clone();
    input.pointer_move(&scene, ui.layout(), thumb.position(0.78));
    if let Some(drag) = input.slider_drag(&scene, ui.layout()) {
        ui.update(|a| assert!(a.adjust_range_at(&scene, &drag.path, drag.action)));
    }
    let scene = ui.scene().clone();
    let release = input.slider_release(&scene, ui.layout()).unwrap();
    assert_eq!(release.path, ui.path("mi-slider"));
    ui.update(|a| assert!(a.adjust_range_at(&scene, &release.path, release.action)));
    let preview = ui.component().get_work_data();
    assert!(
        preview.changed && (175..220).contains(&preview.value),
        "{}",
        preview.value
    );
    ui.click("mi-clear");
    assert!(!ui.component().get_work_data().changed);
    for (key, n) in [
        (slot(&ui, "Roughness"), 222),
        (slot(&ui, "Red"), 197),
        (slot(&ui, "Density"), 11),
    ] {
        ui.update(|a| {
            a.invoke_send("wb-mi-field".into(), key as f64, 0., 0., 0.);
            a.invoke_send("wb-mi-set".into(), n as f64, 0., 0., 0.);
        });
        assert!(
            ui.component().get_work_data().changed,
            "{}",
            ui.component().get_notice()
        );
    }
    assert_eq!(ui.component().get_parent_material(), 0);
    let preset = dir.join("Params.xrmi");
    ui.update(|a| {
        a.set_work_text(preset.display().to_string());
        a.invoke_action("wb-mi-export".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        a.invoke_action("wb-mi-clear".into());
        a.set_work_text(preset.display().to_string());
        a.invoke_action("wb-mi-import".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert_eq!(a.get_work_data().value, 222);
    });
    assert!(!std::fs::read_to_string(&preset)?.contains("\"source\""));
    let density_slot = slot(&ui, "Density");
    ui.update(|a| a.invoke_send("wb-mi-field".into(), density_slot as f64, 0., 0., 0.));
    ui.click("mi-compare");
    assert!(ui.component().get_work_data().comparing);
    ui.click("mi-inherit");
    assert!(!ui.component().get_work_data().changed);
    ui.click("mi-apply");
    assert_eq!(
        ui.component().get_parent_material(),
        1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("work-close");
    ui.click("undo");
    assert_eq!(ui.component().get_parent_material(), 0);
    ui.click("redo");
    ui.click("save");
    let map = WorldMap::from_scene(&std::fs::read(dir.join("arena.xrscene"))?)?;
    let mut parent =
        MaterialGraph::from_fields(&map.scene.components(1).unwrap()["MaterialGraph"])?;
    let child =
        MaterialInstance::from_fields(&map.scene.components(2).unwrap()["MaterialInstance"])?;
    assert_eq!(child.roughness, 222);
    assert_eq!(child.overrides.len(), 1);
    if let Some(capture) = std::env::var_os("IRONWOOD_CAPTURE") {
        let path = std::path::PathBuf::from(capture);
        std::fs::copy(&preset, path.join("Paint.xrmi"))?;
        std::fs::copy(dir.join("arena.xrscene"), path.join("paint.xrscene"))?;
    }
    let id = child.overrides[0].node;
    parent
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .kind = NodeKind::Color([42, 64, 78]);
    assert_eq!(
        child.resolve(parent.clone())?.graph.node(id).unwrap().kind,
        NodeKind::Color([197, 64, 78])
    );
    parent.graph.nodes.retain(|n| n.id != id);
    assert!(child.resolve(parent).is_err());
    studio::check_project(&dir, 10)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_split_stacks_persist_move_collapse_and_restore() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = std::env::temp_dir().join(format!("forge-dock-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_preferences("tabs".into(), 0);
    app.invoke_dock(1, 2, 1.);
    app.invoke_dock(3, 3, 1.);
    let mut ui = UiDriver::headless(app, Size::new(1540., 990.));
    let top = ui.bounds("tree-body");
    let low = ui.bounds("shelf-body");
    assert!(top.y + top.height <= low.y && low.height > 200.);
    assert_eq!(ui.component().get_lower_left(), 1);
    assert_eq!(ui.component().get_lower_right(), 3);
    let grip = ui.bounds("west-grip");
    drag(
        &mut ui,
        [grip.x + 65., grip.y + 3.],
        [grip.x + 65., grip.y + 49.],
    )?;
    let after = ui.bounds("tree-body");
    assert!(
        after.height > top.height + 28.,
        "{top:?} -> {after:?}, grip={grip:?}, low={low:?}, ratio={}",
        ui.component().get_left_ratio()
    );
    let ratio = ui.component().get_left_ratio();
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let (mut restored, _scope) = studio::open_project(&dir, false)?;
    assert_eq!(restored.get_lower_right(), 3);
    assert_eq!(restored.get_lower_left(), 1);
    assert!((restored.get_left_ratio() - ratio).abs() < 1e-6);
    restored.invoke_dock(0, 1, 1.);
    assert_eq!(restored.get_left_active(), 1);
    assert_eq!(restored.get_lower_left(), -1);
    let mut ids = restored.get_left_tabs();
    ids.extend(restored.get_right_tabs());
    ids.extend(restored.get_lower_right_tabs());
    let mut keys = ids.iter().map(|v| v.key).collect::<Vec<_>>();
    keys.sort();
    assert_eq!(keys, vec![0, 1, 2, 3]);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_profiler_freezes_independently_and_exports_capture()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("forge-profile-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    app.invoke_send("panel".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("open-profiler");
    let windows = ui.component().secondary_windows().unwrap();
    let mut child = UiDriver::headless(windows[0].mount().unwrap(), Size::new(912., 674.));
    ui.update(|a| {
        for _ in 0..16 {
            a.invoke_action("step".into());
        }
    });
    let count = ui.component().get_profile_bars().len();
    assert_eq!(count, 16);
    assert!(ui.component().get_profile_cpu().contains("P95"));
    assert!(
        ui.component()
            .get_profile_present()
            .contains("No valid samples")
    );
    child.update(|_| {});
    child.click("freeze-profile");
    ui.update(|a| {
        for _ in 0..4 {
            a.invoke_action("step".into());
        }
    });
    assert_eq!(ui.component().get_profile_bars().len(), count);
    child.click("slowest-profile");
    child.click("export-profile");
    let exported = std::path::PathBuf::from(ui.component().get_profile_path());
    let summary: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported.join("summary.json"))?)?;
    assert_eq!(summary["cpu"]["samples"], 16);
    assert!(summary["peak_ecs_buffer_bytes"].as_u64().unwrap() > 0);
    assert!(!ui.component().get_profile_timeline().is_empty());
    assert!(ui.component().get_profile_memory_bytes() > 0);
    let timeline: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported.join("timeline.json"))?)?;
    let spans = timeline["traceEvents"].as_array().unwrap();
    assert!(
        spans
            .iter()
            .any(|v| v["ph"] == "X" && v["tid"].as_u64().unwrap() > 0)
    );
    assert!(
        spans
            .iter()
            .any(|v| v["ph"] == "C" && v["args"]["reserved"].as_u64().is_some_and(|n| n > 0))
    );
    assert!(std::fs::read_to_string(exported.join("systems.folded"))?.contains("ECS;"));
    assert!(
        std::fs::read_to_string(exported.join("ecs-buffers.csv"))?
            .lines()
            .count()
            > 16
    );
    assert!(
        std::fs::read_to_string(exported.join("ecs-events.csv"))?.contains("current,previous,sent")
    );
    assert!(summary["gpu"].is_null() && summary["presentation"].is_null());
    assert_eq!(
        std::fs::read_to_string(exported.join("frames.csv"))?
            .lines()
            .count(),
        17
    );
    let systems = std::fs::read_to_string(exported.join("systems.csv"))?;
    assert!(systems.lines().count() > 17);
    assert!(
        systems
            .lines()
            .next()
            .is_some_and(|header| header.ends_with(",row_batches"))
    );
    assert!(systems.lines().skip(1).all(|row| {
        row.rsplit(',')
            .next()
            .is_some_and(|b| b.parse::<usize>().is_ok())
    }));
    assert_eq!(
        std::fs::read_to_string(exported.join("viewport.csv"))?
            .lines()
            .count(),
        1
    );
    child.click("clear-profile");
    assert!(ui.component().get_profile_bars().is_empty());
    child.click("freeze-profile");
    ui.update(|a| a.invoke_action("step".into()));
    assert_eq!(ui.component().get_profile_bars().len(), 1);
    ui.update(|a| {
        a.invoke_send("profile-fps".into(), 120., 0., 0., 0.);
        for _ in 0..129 {
            a.invoke_action("step".into());
        }
    });
    let bars = ui.component().get_profile_bars();
    assert_eq!(bars.len(), 120);
    assert!(bars[0].frame < bars[119].frame && bars[119].selected);
    assert_eq!(ui.component().get_profile_fps(), 120);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn forge_bent_sculpt_and_masked_forest_are_distinct_transactions()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{foliage::Species, map::WorldMap};
    let dir = std::env::temp_dir().join(format!("forge-path-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let (app, _scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("terrain-mode");
    ui.click("harder");
    ui.update(|a| a.set_brush_radius(2));
    for (phase, at) in [
        (ContactPhase::Down, [440., 265.]),
        (ContactPhase::Move, [600., 370.]),
        (ContactPhase::Up, [760., 265.]),
    ] {
        ui.dispatch_pointer_event(PointerStep {
            phase,
            at,
            contact: 1,
            device: PointerDevice::Mouse,
            button: ContactButton::Primary,
        })?;
    }
    assert!(
        ui.component().get_has_terrain(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_paint_trail().is_empty());
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    ui.click("redo");
    ui.click("plants-mode");
    ui.click("plant-set");
    assert_eq!(ui.component().get_biome(), 1);
    ui.update(|a| {
        a.set_plant_radius(48);
        a.set_density(90);
    });
    for _ in 0..3 {
        ui.click("min-plant");
    }
    assert_eq!(ui.component().get_low_altitude(), 100);
    drag(&mut ui, [420., 457.], [770., 457.])?;
    assert_eq!(ui.component().get_plant_count(), 0);
    ui.click("plant-unbound");
    drag(&mut ui, [420., 457.], [770., 457.])?;
    assert!(
        ui.component().get_plant_count() > 20,
        "{}",
        ui.component().get_notice()
    );
    ui.click("undo");
    assert!(ui.component().get_has_terrain());
    assert_eq!(ui.component().get_plant_count(), 0);
    ui.click("redo");
    ui.click("end-terrain");
    ui.click("all-save");
    let map = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert!(map.scene.terrain.as_ref().unwrap().elevation([0., 0.]) > 0.15);
    let plants = map.scene.foliage.plants().unwrap();
    for kind in [Species::Fir, Species::Oak, Species::Grass] {
        assert!(plants.iter().any(|p| p.1 == kind));
    }
    assert!(!plants.iter().any(|p| p.1 == Species::Rock));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn material_isolation_swap_prune_and_undo_preserve_scene_output()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-focus-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_action("save".into());
    let original = app.get_program_text();
    app.invoke_send("graph-node".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("mat-isolate");
    assert!(
        ui.component().get_node_solo() && ui.component().get_node_finish().valid,
        "{}",
        ui.component().get_notice()
    );
    assert_ne!(ui.component().get_node_code(), original);
    assert_eq!(ui.component().get_program_text(), original);
    assert!(!ui.component().get_dirty());
    ui.click("mat-isolate");
    ui.update(|a| a.invoke_send("graph-node".into(), 2., 0., 0., 0.));
    ui.click("mat-swap");
    assert_ne!(ui.component().get_program_text(), original);
    ui.click("undo");
    assert_eq!(ui.component().get_program_text(), original);
    ui.click("graph-color");
    assert_eq!(ui.component().get_unused_nodes(), 1);
    ui.click("mat-prune");
    assert_eq!(ui.component().get_unused_nodes(), 0);
    assert_eq!(ui.component().get_graph_nodes().len(), 4);
    ui.click("undo");
    assert_eq!(ui.component().get_unused_nodes(), 1);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn material_cleanup_rejects_removing_an_inherited_override_target()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-prune-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_action("close-panel".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 10., 0., 0., 0.);
    let key = app
        .get_work_lines()
        .iter()
        .find(|line| line.label.contains("Red"))
        .unwrap()
        .key;
    app.invoke_send("wb-mi-field".into(), key as f64, 0., 0., 0.);
    app.invoke_send("wb-mi-set".into(), 184., 0., 0., 0.);
    app.invoke_action("wb-mi-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("wb-close".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.invoke_action("graph-wire".into());
    app.invoke_action("graph-unlink".into());
    assert_eq!(app.get_unused_nodes(), 1);
    app.invoke_action("graph-prune".into());
    assert!(app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_graph_nodes().len(), 4);
    app.invoke_action("undo".into());
    assert_eq!(app.get_unused_nodes(), 0);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn linked_materials_publish_across_scenes_and_do_not_clobber_local_edits()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let select = |app: &mut Studio, level: f64| {
        app.invoke_action("close-panel".into());
        app.invoke_send("open-scene".into(), level, 0., 0., 0.);
        app.invoke_send("select".into(), 1., 0., 0., 0.);
        app.invoke_action("graph-material".into());
    };
    let open = |app: &mut Studio| {
        app.set_function_open(true);
        app.invoke_send("mf-select".into(), 0., 0., 0., 0.);
    };
    select(&mut app, 1.);
    app.invoke_action("graph-example".into());
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.set_function_name("Tint".into());
    app.invoke_action("mf-store".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    select(&mut app, 0.);
    app.invoke_action("graph-example".into());
    app.invoke_send("graph-node".into(), 3., 0., 0., 0.);
    open(&mut app);
    app.invoke_action("mf-link-wrap".into());
    let output = app.get_material_node();
    assert_eq!(app.get_graph_nodes().len(), 6, "{}", app.get_notice());
    let first = app.get_program_text();
    select(&mut app, 1.);
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    app.invoke_send("graph-value".into(), 2., 0., 17., 0.);
    open(&mut app);
    app.invoke_action("mf-publish".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_function_version().contains("v2"));
    select(&mut app, 0.);
    assert_ne!(app.get_program_text(), first);
    app.invoke_action("undo".into());
    assert_eq!(app.get_program_text(), first);
    open(&mut app);
    app.invoke_action("mf-sync".into());
    assert_ne!(app.get_program_text(), first);
    app.invoke_action("mf-revert".into());
    assert_eq!(app.get_program_text(), first);
    app.invoke_send("graph-node".into(), output as f64, 0., 0., 0.);
    app.invoke_send("graph-value".into(), output as f64, 0., 11., 0.);
    let local = app.get_program_text();
    select(&mut app, 1.);
    app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    open(&mut app);
    app.invoke_action("mf-publish".into());
    assert!(app.get_failed(), "{}", app.get_notice());
    select(&mut app, 0.);
    assert_eq!(app.get_program_text(), local);
    app.invoke_send("graph-node".into(), output as f64, 0., 0., 0.);
    open(&mut app);
    app.invoke_action("mf-detach".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("save-all".into());
    studio::check_project(&root, 4)?;
    Ok(())
}

#[test]
fn project_material_history_survives_migration_export_install_and_stale_writers()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("source");
    projects::create(&root, "arena")?;
    let open = |dir: &std::path::Path| -> std::io::Result<_> {
        let (mut app, scope) = studio::open_project(dir, false)?;
        app.invoke_send("select".into(), 1., 0., 0., 0.);
        app.invoke_action("graph-material".into());
        if !app.get_graph_attached() {
            app.invoke_action("graph-example".into());
        }
        app.invoke_send("graph-node".into(), 2., 0., 0., 0.);
        app.set_function_open(true);
        app.set_function_name("Panels".into());
        Ok((app, scope))
    };
    let (mut a, scope) = open(&root)?;
    let (mut stale, other) = open(&root)?;
    a.invoke_action("mf-store".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let catalog = root.join("materials.json");
    let v1 = std::fs::read(&catalog)?;
    stale.set_function_name("Stale".into());
    stale.invoke_action("mf-store".into());
    assert!(stale.get_failed());
    assert_eq!(std::fs::read(&catalog)?, v1);
    for n in [12., 18.] {
        a.invoke_send("graph-value".into(), 2., 0., n, 0.);
        a.invoke_action("mf-publish".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    }
    assert_eq!(a.get_function_revision(), 2);
    a.invoke_action("mf-previous".into());
    assert_eq!(a.get_function_revision(), 1);
    a.invoke_action("mf-revert".into());
    assert!(
        a.get_function_version().starts_with("v4"),
        "{}",
        a.get_notice()
    );
    a.invoke_action("save-all".into());
    let exchange = temp.path().join("library.json");
    a.set_function_path(exchange.to_string_lossy().into_owned());
    a.invoke_action("mf-export".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let saved = std::fs::read(&exchange)?;
    a.invoke_action("mf-export".into());
    assert!(a.get_failed());
    assert_eq!(std::fs::read(&exchange)?, saved);
    let imported = temp.path().join("imported");
    projects::create(&imported, "arena")?;
    let (mut target, _target) = open(&imported)?;
    target.set_function_path(exchange.to_string_lossy().into_owned());
    target.invoke_action("mf-import".into());
    assert!(
        !target.get_failed() && target.get_function_version().starts_with("v4"),
        "{}",
        target.get_notice()
    );
    target.invoke_action("mf-import".into());
    assert!(target.get_failed());
    assert_eq!(target.get_function_list().len(), 1);
    drop((a, scope, stale, other));
    let output = temp.path().join("output");
    studio::build_project(&root, &output, false)?;
    let package = temp.path().join("package");
    let installed = temp.path().join("installed");
    studio::cook(&root, "desktop", None, &package)?;
    studio::install(&package, None, &installed)?;
    for dir in [&output, &installed] {
        assert!(!dir.join(".xrack-recovery.layout").exists());
        let (mut app, _scope) = open(dir)?;
        app.invoke_send("mf-select".into(), 0., 0., 0., 0.);
        assert_eq!(app.get_function_name(), "Panels");
        assert!(app.get_function_version().starts_with("v4"));
        app.invoke_send("graph-node".into(), 3., 0., 0., 0.);
        app.invoke_action("mf-link-wrap".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
        assert_eq!(app.get_graph_nodes().len(), 6);
    }
    // A private layout cannot repopulate a deleted shared catalog.
    let encoded = String::from_utf8(v1)?;
    let start = encoded.find("\"library\": ").unwrap() + "\"library\": ".len();
    std::fs::write(
        root.join(".xrack-recovery.layout"),
        &encoded[start..encoded.rfind('}').unwrap()],
    )?;
    std::fs::remove_file(&catalog)?;
    let (mut isolated, _scope) = open(&root)?;
    isolated.invoke_action("save".into());
    assert!(!catalog.exists());
    std::fs::write(&catalog, b"{\"version\":2,\"library\":{}}")?;
    assert!(studio::open_project(&root, false).is_err());
    Ok(())
}

#[test]
fn effect_module_order_and_state_trees_survive_reopen() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-modules-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("quick-fx");
    ui.click("fx-graph-toggle");
    ui.click("fx-node-add");
    ui.click("fx-cycle");
    ui.click("fx-node-add");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        163.
    );
    ui.click("fx-node-up");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        151.
    );
    ui.click("fx-node-toggle");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        109.
    );
    ui.click("fx-apply");
    assert_eq!(ui.component().get_effects()[0].rate, 109.);
    ui.click("work-close");
    ui.update(|a| {
        a.invoke_action("animation-view".into());
        a.invoke_action("graph-open".into());
        a.invoke_action("graph-enable".into());
        a.invoke_action("wb-state-open".into());
        assert!(a.get_work_data().state_bound, "{}", a.get_notice());
        a.invoke_action("wb-space-tree".into());
        a.invoke_action("wb-space-apply".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert!(a.get_work_data().state_label.starts_with('●'));
        a.invoke_action("wb-space-state".into());
        assert!(!a.get_work_data().state_label.starts_with('●'));
        a.invoke_action("wb-space-load".into());
        assert!(!a.get_work_data().tree);
        a.invoke_action("wb-close".into());
        a.invoke_action("save".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    });
    let (mut reopened, _scope) = studio::open_project(&root, false)?;
    assert_eq!(reopened.get_effects()[0].rate, 109.);
    reopened.invoke_action("play".into());
    reopened.invoke_action("tick".into());
    assert!(!reopened.get_failed(), "{}", reopened.get_notice());
    assert!(!reopened.get_points()[0].mix.center.is_empty());
    // Force a transition from a mixed Idle state to a plain Travel clip.
    reopened.invoke_send("canvas".into(), 0., 0., 400., 240.);
    assert!(!reopened.get_failed(), "{}", reopened.get_notice());
    let mut transition = false;
    for _ in 0..12 {
        reopened.invoke_action("tick".into());
        let layers = reopened.get_points()[0].mix.layers.snapshot();
        transition |= layers
            .iter()
            .any(|l| l.clip == "Travel" && l.weight > 0. && l.weight < 1.);
    }
    assert!(
        transition,
        "expected a partial Travel layer during the transition"
    );
    assert!(reopened.get_points()[0].mix.center.is_empty());
    studio::check_project(&root, 5)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn pbr_inputs_compile_independent_of_order_and_diagnose_unused_nodes()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("packed");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_action("graph-material".into());
    a.invoke_action("graph-example".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    for k in [9., 10., 11., 12.] {
        a.invoke_send("graph-new".into(), k, 0., 0., 0.);
        assert!(!a.get_failed(), "{}", a.get_notice());
    }
    for (from, to) in [(1., 6.), (6., 7.), (1., 5.), (5., 3.)] {
        a.invoke_send("graph-connect".into(), from, to, 0., 0.);
        assert!(!a.get_failed(), "{from} -> {to} {}", a.get_notice());
    }
    let code = a.get_program_text();
    assert!(
        code.contains("result.roughness = clamp")
            && code.contains("input.view_direction")
            && code.contains("result.emissive = v")
    );
    a.invoke_send("graph-connect".into(), 8., 5., 0., 0.);
    assert!(a.get_failed());
    assert_eq!(a.get_program_text(), code);
    a.set_show_program(true);
    a.invoke_action("material-log".into());
    let issues = a.get_material_diagnostics();
    assert!(
        issues
            .iter()
            .any(|e| e.key == 8 && e.label.contains("Unused"))
    );
    assert!(issues.iter().any(|e| e.key == 7 && e.label.contains("L")));
    a.invoke_action("save".into());
    studio::check_project(&root, 2)?;
    Ok(())
}
