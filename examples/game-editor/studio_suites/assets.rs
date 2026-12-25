use super::*;

#[test]
fn imports_and_subtree_moves_survive_save() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let root = std::env::temp_dir().join(format!("xrack-editor-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let file = root.join("world.xrscene");
    let mesh = root.join("peak.obj");
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("attach");
    drag(&mut ui, [65., 178.], [65., 178.])?;
    assert!(
        ui.component().get_failed(),
        "{} / {} / {}",
        ui.component().get_focus_id(),
        ui.component().get_notice(),
        ui.component().get_inspector()
    );
    ui.click("cancel");
    assert!(!ui.component().get_linked_prefab());
    assert!(!ui.can_hit("compare-prefab"));
    ui.click("prefab");
    assert!(!ui.component().get_failed());
    assert!(ui.component().get_linked_prefab());
    assert!(ui.can_hit("compare-prefab"));
    assert!(
        ui.component()
            .get_library()
            .iter()
            .any(|row| row.label.contains("Prefab"))
    );
    drag(&mut ui, [1030., 335.], [632., 345.])?;
    assert_eq!(ui.component().get_points().len(), 14);
    ui.click("save");
    let captured = WorldMap::from_scene(&std::fs::read(&file)?)?;
    let copies = captured.scene.instances()[1].members();
    assert_eq!(captured.scene.parent_id(copies[1]), Some(copies[0]));
    assert_eq!(captured.scene.parent_id(copies[2]), Some(copies[0]));
    ui.click("undo");
    drag(&mut ui, [65., 146.], [65., 146.])?;

    ui.click("right");
    drag(&mut ui, [1040., 144.], [590., 325.])?;
    assert_eq!(ui.component().get_command(), "drop");
    assert!(ui.component().get_points().iter().any(|p| p.file));
    ui.click("undo");
    assert!(!ui.component().get_points().iter().any(|p| p.file));
    ui.click("redo");
    ui.click("save");
    assert!(!ui.component().get_dirty());
    let map = WorldMap::from_scene(&std::fs::read(&file)?)?;
    assert_eq!(map.objects[0].at, [293, 270]);
    assert_eq!(map.objects[1].at, [357, 242]);
    assert_eq!(map.scene.parent_id(2), Some(1));
    assert_eq!(map.objects.last().unwrap().kind, "peak.obj");
    let (reopened, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    assert_eq!(reopened.get_points().len(), map.objects.len());
    std::fs::remove_file(mesh)?;
    std::fs::remove_file(file)?;
    std::fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn model_reference_and_rgb_survive_export_and_resolve_in_new_location()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("model-binding-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("scene.xrscene");
    let obj = dir.join("stone.obj");
    std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&path, std::slice::from_ref(&obj))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("inspect");
    ui.click("prior-component");
    assert!(ui.component().get_component_name().starts_with("Visual"));
    field(&mut ui, 0, "field-switch");
    assert_eq!(ui.component().get_fields()[0].value, "stone.obj");
    assert!(ui.component().get_points()[0].file);
    ui.click("next-fields");
    assert_eq!(ui.component().get_fields()[0].key, "tint[2]");
    field(&mut ui, 0, "value-input");
    ui.fill_focused("80");
    ui.tab();
    assert_eq!(
        ui.component().get_points()[0].tint,
        xrack_runtime::Color(0xffff50ff)
    );
    ui.click("save");
    ui.click("export-project");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_file(&obj)?;
    let (moved, _scope) = studio::open_project(&dir.join("scene.xrgame"), true)?;
    assert!(moved.get_points()[0].file);
    assert_eq!(moved.get_points()[0].tint, xrack_runtime::Color(0xffff50ff));
    let (missing, _scope) = studio::open(&path, &[])?;
    let mut missing = UiDriver::headless(missing, Size::new(1200., 740.));
    missing.click("play");
    assert!(missing.component().get_failed());
    assert!(missing.component().get_notice().contains("stone.obj"));
    assert!(studio::export(&path, &[], &dir.join("missing")).is_err());
    assert!(!dir.join("missing").exists());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn dropped_model_and_sidecar_are_portable_after_project_save()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("import-assets-{}", std::process::id()));
    let root = dir.join("project");
    std::fs::create_dir(&dir)?;
    projects::create(&root, "empty")?;
    let obj = dir.join("token.obj");
    let mtl = dir.join("metal.mtl");
    std::fs::write(
        &obj,
        "mtllib metal.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl metal\nf 1 2 3\n",
    )?;
    std::fs::write(&mtl, "newmtl metal\nKd 0.3 0.8 0.5\n")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("project-tab");
    drop_model(&mut ui, &obj)?;
    wait_for_import(&mut ui)?;
    assert!(
        ui.component().get_browser_title().contains("token.obj"),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_asset_details().contains("metal.mtl"));
    assert!(ui.component().get_browser_model().is_loaded());
    drop_model(&mut ui, &obj)?;
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    ui.click("bind-asset");
    assert!(ui.component().get_points()[0].file);
    ui.click("save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    std::fs::remove_file(obj)?;
    std::fs::remove_file(mtl)?;
    let moved = dir.join("moved");
    std::fs::rename(root, &moved)?;
    let (restored, _scope) = studio::open_project(&moved, true)?;
    assert!(restored.get_points()[0].file);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn live_asset_revision_survives_bad_source_then_replaces_models()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    tokio::task::LocalSet::new().block_on(&rt, async {
        let dir = std::env::temp_dir().join(format!("live-asset-{}", std::process::id()));
        projects::create(&dir, "arena")?;
        let path = dir.join("assets/prism.gltf");
        let mut original = std::fs::read(&path)?;
        let mut host = studio::Authority::project("127.0.0.1:0".parse()?, &dir).await?;
        let addr = host.address()?;
        let service = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
        });
        let (mut ui, _scope) = studio::join(addr, dir.join("backup.xrscene"), &[]).await?;
        let first = ui.get_points()[0].model.clone();
        assert!(first.is_loaded());
        std::fs::write(&path, b"{broken")?;
        for _ in 0..60 {
            ui.invoke_action("sync-tick".into());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(ui.get_points()[0].model, first);
        assert!(!ui.get_disconnected());
        original.extend_from_slice(b"\n  ");
        std::fs::write(&path, &original)?;
        for _ in 0..500 {
            ui.invoke_action("sync-tick".into());
            if ui.get_notice().contains("Asset revision 2") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            ui.get_notice()
                .contains(&format!("{} bytes", original.len())),
            "{}",
            ui.get_notice()
        );
        assert!(ui.get_points()[0].model.is_loaded());
        assert_ne!(ui.get_points()[0].model, first);
        assert!(ui.get_room().contains("r1"));
        assert!(!ui.get_disconnected());
        service.abort();
        std::fs::remove_dir_all(dir)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn browser_filter_placement_visibility_and_scene_cameras() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("browser-studio-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_open_drawer();
    app.set_content_filter(1);
    app.set_content_search("PRISM".into());
    app.invoke_action("content-search".into());
    let cards = app.get_content_items();
    assert_eq!(cards.len(), 1);
    assert!(app.get_content_is_mesh());
    let start = app.get_points().len();
    app.invoke_action("projection".into());
    app.invoke_send("tool".into(), 3., 0., 0., 0.);
    app.invoke_send("canvas".into(), 220., 180., 273., 225.);
    app.invoke_send("asset".into(), cards[0].key as f64, 0., 0., 0.);
    app.invoke_send("canvas".into(), 392., 260., 392., 260.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_preview());
    let placed = app.get_points().last().unwrap().clone();
    assert!(placed.file);
    assert!(
        (placed.screen_x - 392.).abs() < 3. && (placed.screen_y - 260.).abs() < 3.,
        "{}, {}",
        placed.screen_x,
        placed.screen_y
    );
    app.invoke_action("undo".into());
    assert!(!app.get_dirty());
    assert_eq!(app.get_points().len(), start);
    app.invoke_send("visibility".into(), 2., 0., 0., 0.);
    assert!(app.get_tree().iter().any(|p| p.key == 2 && p.hidden));
    assert_eq!(app.get_points().len(), start - 1);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_hidden_count(), 0);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(app.get_hidden_count(), 1);
    app.invoke_action("play".into());
    assert!(app.get_playing());
    assert_eq!(app.get_points().len(), start);
    app.invoke_action("stop".into());
    assert_eq!(app.get_points().len(), start - 1);
    app.invoke_action("show-all".into());
    assert_eq!(app.get_points().len(), start);
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn drag_content_card_onto_3d_view_and_follow_references() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("drop-3d-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    assert_eq!(ui.component().get_use_count(), 2);
    ui.click("users");
    assert_eq!(ui.component().get_selected_count(), 2);
    ui.click("content-drawer");
    let count = ui.component().get_points().len();
    drag_payload(&mut ui, [230., 518.], [550., 310.]);
    assert!(!ui.component().get_drawer());
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let points = ui.component().get_points();
    assert_eq!(points.len(), count + 1);
    let item = points.last().unwrap();
    assert!(item.file);
    assert_eq!(ui.component().get_axes_input().len(), 9);
    assert!(
        (item.screen_x - 310.).abs() < 3. && (item.screen_y - 180.).abs() < 3.,
        "{}, {}",
        item.screen_x,
        item.screen_y
    );
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn directory_import_is_atomic_cancelable_and_preserves_dependencies()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("import-queue-{}", std::process::id()));
    let project = root.join("game");
    let inputs = root.join("source");
    std::fs::create_dir_all(inputs.join("inner"))?;
    projects::create(&project, "empty")?;
    let model = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    std::fs::write(inputs.join("a.obj"), model)?;
    let second = inputs.join("inner/a.obj");
    std::fs::write(&second, b"not a mesh")?;
    std::fs::write(inputs.join("ignore.png"), b"not a height field")?;
    let (app, _scope) = studio::open_project(&project, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let begin = |app: &mut Studio| app.invoke_import_folder(inputs.to_string_lossy().into_owned());
    ui.update(begin);
    assert!(ui.component().get_import_busy());
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_unsaved(), 0);
    assert!(
        !ui.component()
            .get_library()
            .iter()
            .any(|e| e.label.ends_with(".obj"))
    );
    std::fs::write(&second, model)?;
    ui.update(begin);
    ui.click("cancel-import");
    assert!(!ui.component().get_import_busy());
    ui.advance_time(std::time::Duration::from_millis(150));
    assert_eq!(ui.component().get_unsaved(), 0);
    ui.update(begin);
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        ui.component()
            .get_library()
            .iter()
            .filter(|e| e.label.ends_with(".obj"))
            .count(),
        2
    );
    ui.click("all-save");
    assert_eq!(ui.component().get_unsaved(), 0);
    std::fs::remove_dir_all(&inputs)?;
    let (again, _scope) = studio::open_project(&project, false)?;
    assert_eq!(
        again
            .get_library()
            .iter()
            .filter(|e| e.label.ends_with(".obj"))
            .count(),
        2
    );
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn reference_viewer_follows_parked_drafts_and_preserves_history()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("references-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 4., 0., 0., 0.);
    app.invoke_action("copy".into());
    assert!(app.get_dirty(), "{}", app.get_notice());
    let copy = app.get_focus_id();
    assert!(copy > 4);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(app.get_scene_label().starts_with("scene"));
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    ui.click("view-references");
    assert!(
        ui.component().get_viewing_references(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_content_title(), "beacon.obj");
    assert!(!ui.component().get_input_files().is_empty());
    let rows = ui.component().get_usage_rows();
    assert_eq!(rows.iter().filter(|r| r.scene == "arena").count(), 3);
    let row = rows
        .iter()
        .find(|r| r.scene == "arena" && r.object == copy)
        .unwrap();
    ui.update(|app| app.invoke_follow_reference(999));
    assert!(ui.component().get_failed() && ui.component().get_viewing_references());
    field(&mut ui, row.slot as usize, "follow-object");
    assert!(
        ui.component().get_scene_label().starts_with("arena"),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_drawer() && !ui.component().get_viewing_references());
    assert_eq!(ui.component().get_focus_id(), copy);
    let p = ui
        .component()
        .get_points()
        .into_iter()
        .find(|p| p.chosen)
        .unwrap();
    assert!((p.screen_x - 360.).abs() < 1.0);
    assert!(ui.component().get_dirty());
    ui.click("undo");
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn shared_reimport_rejects_stale_reviews_and_publishes_complete_batch()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("impact-tools-{}", std::process::id()));
    projects::create(&dir, "patrol")?;
    let file = dir.join("assets.json");
    let second = dir.join("assets/paired.obj");
    let original = dir.join("assets/beacon.obj");
    std::fs::copy(&original, &second)?;
    let text=std::fs::read_to_string(&file)?.replacen(r#""assets": {"#,r#""assets": {"paired.obj":{"file":"assets/paired.obj","inputs":["assets/paired.obj","assets/beacon.mtl"],"revision":1},"#,1);
    std::fs::write(&file, &text)?;
    let (mut app, owner) = studio::open_project(&dir, false)?;
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("impact-view");
    let review = ui.component().get_work_data();
    assert!(
        review.review_import && review.info.contains("2 models"),
        "{} {}",
        review.info,
        ui.component().get_notice()
    );
    std::fs::write(&second, b"broken mesh")?;
    ui.click("impact-apply");
    assert!(ui.component().get_failed() && !ui.component().get_import_busy());
    ui.click("impact-view");
    ui.click("impact-apply");
    assert!(ui.component().get_import_busy());
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_unsaved(), 0);
    assert_eq!(std::fs::read_to_string(&file)?, text);
    std::fs::copy(&original, &second)?;
    ui.click("impact-view");
    ui.click("impact-apply");
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_dirty());
    ui.click("work-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let after = std::fs::read_to_string(&file)?;
    assert_eq!(after.matches("\"revision\": 2").count(), 2, "{after}");
    drop((ui, owner));
    studio::check_project(&dir, 5)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn asset_tabs_preserve_staged_edits_and_protect_pinned_or_dirty_documents()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 9., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("fx-increase");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        89.
    );
    assert!(ui.component().get_work_tabs()[0].label.contains('●'));
    ui.click("work-materials");
    ui.click("document-menu");
    ui.click("doc-pin");
    assert!(ui.component().get_work_tabs()[1].label.contains('★'));
    for index in [0, 1] {
        ui.update(|u| u.invoke_send("wb-drop".into(), index as f64, 0., 0., 0.));
        assert!(ui.component().get_failed());
    }
    ui.click("document-menu");
    ui.click("doc-prev");
    assert_eq!(ui.component().get_work_mode(), 9);
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        89.
    );
    ui.click("document-menu");
    ui.click("doc-discard");
    assert_eq!(
        ui.component().get_work_data().emitters.snapshot()[0].rate,
        84.
    );
    ui.update(|u| u.invoke_send("wb-drop".into(), 0., 0., 0., 0.));
    assert_eq!(ui.component().get_work_tabs().len(), 1);
    ui.click("document-menu");
    ui.click("doc-reopen");
    assert_eq!(ui.component().get_work_mode(), 9);
    assert!(!ui.component().get_dirty());
    Ok(())
}

#[test]
fn geometry_preflight_uses_real_static_pages_without_replacing_the_source()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("geometry");
    projects::create(&root, "arena")?;
    let file = root.join("assets/beacon.obj");
    let mut grid = String::new();
    const N: usize = 20;
    for i in 0..=N {
        for j in 0..=N {
            writeln!(grid, "v {i} 0 {j}")?;
        }
    }
    for i in 0..N {
        for j in 0..N {
            let k = i * (N + 1) + j + 1;
            writeln!(grid, "f {k} {} {}", k + 1, k + N + 1)?;
            writeln!(grid, "f {} {} {}", k + 1, k + N + 2, k + N + 1)?;
        }
    }
    std::fs::write(&file, &grid)?;
    let (mut a, _scope) = studio::open_project(&root, false)?;
    a.invoke_open_workbench();
    a.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    a.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    a.invoke_action("wb-geometry".into());
    assert!(a.get_work_data().study_pending, "{}", a.get_notice());
    for _ in 0..1000 {
        if !a.get_work_data().study_pending {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        a.invoke_action("wb-geometry-poll".into());
    }
    let rows = a.get_work_data().study_rows.snapshot();
    assert_eq!(rows.len(), 4, "{}", a.get_notice());
    assert!(rows[3].label.contains("Full resident"), "{}", rows[3].label);
    assert!(
        !rows[0].label.contains("Full resident"),
        "{}",
        rows[0].label
    );
    a.invoke_action("wb-geometry-close".into());
    assert!(!a.get_work_data().study_open);
    a.invoke_action("wb-geometry".into());
    a.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
    assert!(!a.get_work_data().study_open);
    a.invoke_action("wb-geometry".into());
    assert!(a.get_failed());
    assert_eq!(std::fs::read_to_string(&file)?, grid);
    assert!(!a.get_dirty());
    Ok(())
}

#[test]
fn project_readers_share_file_checks_and_preserve_distinct_version_policies() -> std::io::Result<()>
{
    use std::fs;
    use studio::{GameProject, ProjectDocument};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    let game = GameProject {
        game: "sample",
        validate: xrack_game::map::WorldMap::validate,
    };
    let map = xrack_game::map::WorldMap::new([16, 16], [32, 32])?;
    game.create(&root, &[("Start", map.clone())])?;
    let file = root.join("game.json");
    let original = fs::read(&file)?;
    let path = game.level(&root, None)?;
    assert_eq!(ProjectDocument::load(&root, None)?.path, path);
    let rejected = || {
        assert!(game.level(&root, None).is_err());
        assert!(ProjectDocument::load(&root, None).is_err());
    };
    for levels in [
        vec!["Start", "Start"],
        vec!["Start", "../Other"],
        vec!["Other"],
    ] {
        fs::write(
            &file,
            serde_json::to_vec(
                &serde_json::json!({"version":1,"game":"sample","entry":"Start","levels":levels}),
            )?,
        )?;
        rejected();
    }
    fs::write(&file, [original.as_slice(), &vec![b' '; 16384]].concat())?;
    rejected();
    let mut extra: serde_json::Value = serde_json::from_slice(&original)?;
    extra["requires"] = serde_json::json!(["simulation"]);
    extra["scene_schema"] = 2.into();
    fs::write(&file, serde_json::to_vec(&extra)?)?;
    assert!(game.level(&root, None).is_err());
    let linked = ProjectDocument::load(&root, None)?;
    let copy = linked.save_copy(&linked.bytes, None)?;
    let reopened = ProjectDocument::load(copy.parent().unwrap(), None)?;
    assert_eq!(reopened.requires, ["simulation"]);
    assert_eq!(reopened.schema, 2);
    assert_eq!(reopened.bytes, linked.bytes);
    #[cfg(unix)]
    {
        let real = root.join("original.json");
        fs::write(&real, original)?;
        fs::remove_file(&file)?;
        std::os::unix::fs::symlink(real, file)?;
        rejected();
    }
    Ok(())
}

#[test]
fn folder_filters_commit_selected_media_as_one_transaction()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::content::mix::Mixer;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    projects::create(&root, "empty")?;
    let folder = tmp.path().join("media");
    std::fs::create_dir_all(folder.join("nested"))?;
    let wave = folder.join("nested/ready.WAV");
    let texture = folder.join("water.png");
    let model = folder.join("prop.obj");
    let samples = Mixer::new(48000, 4, 4)?.wave(&[[0.1, 0.]; 96])?;
    std::fs::write(&wave, b"invalid audio")?;
    xrack_assets::write_rgba_png(
        std::fs::File::create(&texture)?,
        [1; 2],
        &[0, 150, 127, 255],
    )?;
    std::fs::write(&model, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    let request = |ui: &mut UiDriver<Studio>, filter: i64| -> Result<(), String> {
        ui.update(|s| {
            s.set_content_filter(filter);
            s.invoke_import_folder(folder.display().to_string());
        });
        wait_for_import(ui)
    };
    request(&mut ui, 0)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_unsaved(), 0);
    assert!(
        !ui.component()
            .get_content_items()
            .iter()
            .any(|item| matches!(item.kind, 1 | 5 | 6))
    );
    request(&mut ui, 5)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_content_caption(), "water.png");
    std::fs::write(&wave, samples)?;
    request(&mut ui, 0)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        ui.component()
            .get_content_items()
            .iter()
            .filter(|item| matches!(item.kind, 1 | 5 | 6))
            .count(),
        3
    );
    ui.update(|s| {
        s.set_content_filter(6);
        s.invoke_action("content-search".into());
    });
    assert_eq!(ui.component().get_content_caption(), "ready.WAV");
    assert_eq!(ui.component().get_content_title(), "ready.WAV.xrsound");
    assert_eq!(ui.component().get_content_duration(), 2);
    assert_eq!(
        ui.component().get_hint(),
        "Drag a sound onto an actor to attach it."
    );
    ui.click("close-drawer");
    ui.click("all-save");
    drop((ui, scope));
    std::fs::remove_dir_all(folder)?;
    let assets = studio::assets::Assets::load(&root)?;
    assert_eq!(
        (
            assets.meshes.len(),
            assets.images.len(),
            assets.sounds.len()
        ),
        (1, 1, 1)
    );
    Ok(())
}
