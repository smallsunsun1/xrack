use super::*;

#[test]
fn prefab_channels_are_independent_and_validate_before_commit()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        effects::{Emitter, ParticleEffect},
        map::WorldMap,
        scene::SceneTransform,
    };
    let temp = tempfile::tempdir()?;
    let profile = studio::GameProfile::new()?;
    let mut source = WorldMap::new_scene()?;
    let id = source.place_3d("template", None, SceneTransform::at([64., 10., 3.]))?;
    let mut data = source.scene.components(id).unwrap().clone();
    for name in ["Animator", "MaterialGraph"] {
        profile.attach_data(&mut data, name)?;
    }
    let fx = ParticleEffect {
        layers: vec![Emitter::mist()],
    };
    data.insert(
        "ParticleEffect".into(),
        xrack_ecs::Inspection::collect(&fx).stored,
    );
    source.set_components(id, data)?;
    let index = source.capture_hierarchy("Sample".into(), id, &profile)?;
    let asset = temp.path().join("Sample.xrprefab");
    std::fs::write(&asset, source.export_prefab(index)?)?;
    let dir = temp.path().join("Scene.xrgame");
    projects::create(&dir, "empty")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("tools-open".into());
    app.set_prefab_path(asset.display().to_string());
    for action in [
        "gizmo-prefab-material",
        "gizmo-prefab-animation",
        "gizmo-prefab-effect",
    ] {
        app.invoke_action(action.into());
        assert!(!app.get_failed(), "{action} {}", app.get_notice());
    }
    app.invoke_action("undo".into());
    app.invoke_action("save".into());
    let file = dir.join("scene.xrscene");
    let before = WorldMap::from_scene(&std::fs::read(&file)?)?;
    let fields = before.scene.components(1).unwrap();
    assert!(!fields.contains_key("ParticleEffect"));
    assert!(fields.contains_key("Animator") && fields.contains_key("MaterialGraph"));
    app.invoke_action("redo".into());
    app.invoke_action("save".into());
    let saved = std::fs::read(&file)?;
    let after = WorldMap::from_scene(&saved)?;
    assert!(
        after
            .scene
            .components(1)
            .unwrap()
            .contains_key("ParticleEffect")
    );
    assert_eq!(after.transform3d(1)?, Some(SceneTransform::default()));
    assert!(after.scene.prefabs().is_empty());
    std::fs::write(&asset, b"invalid")?;
    app.invoke_action("gizmo-prefab-animation".into());
    assert!(app.get_failed());
    assert!(!app.get_dirty());
    assert_eq!(std::fs::read(&file)?, saved);
    Ok(())
}

#[test]
fn authoring_prefab_review_resolves_individual_fields_and_preserves_undo()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("review-prefab-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.emit_commit_transform(1, "yaw".into(), "15".into());
    app.invoke_action("prefab".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.emit_commit_transform(1, "yaw".into(), "90".into());
    app.emit_commit_transform(1, "scale".into(), "150".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("compare-prefab");
    assert_eq!(
        ui.component().get_review_mode(),
        1,
        "{}",
        ui.component().get_notice()
    );
    let rows = ui.component().get_review_rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(ui.component().get_review_options().len(), 3);
    let index = rows
        .iter()
        .position(|r| r.detail == "Appearance.yaw")
        .unwrap();
    assert_eq!(rows[index].before, "15");
    assert_eq!(rows[index].after, "90");
    field(&mut ui, index, "full-change");
    assert!(ui.component().get_review_detail());
    assert_eq!(ui.component().get_review_before(), "15");
    assert_eq!(ui.component().get_review_after(), "90");
    ui.click("back-to-diffs");
    field(&mut ui, index, "promote-one");
    assert_eq!(
        ui.component().get_review_rows().len(),
        1,
        "{}",
        ui.component().get_notice()
    );
    field(&mut ui, 0, "reset-one");
    assert!(ui.component().get_review_rows().is_empty());
    assert_eq!(ui.component().get_points()[0].yaw, 90.);
    assert_eq!(ui.component().get_points()[0].size_factor, 1.);
    field(&mut ui, 1, "review-pick");
    assert_eq!(ui.component().get_review_mode(), 0);
    assert_eq!(ui.component().get_focus_id(), 2);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].size_factor, 1.5);
    ui.click("undo");
    ui.click("compare-prefab");
    assert_eq!(ui.component().get_review_rows().len(), 2);
    Ok(())
}

#[test]
fn authoring_arrangement_preview_is_non_destructive_and_single_step()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("review-position-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("multi".into());
    for id in [2, 4, 5] {
        app.invoke_send("select".into(), id as f64, 0., 0., 0.);
    }
    assert_eq!(app.get_selected_count(), 4);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let first = ui.component().get_points();
    ui.click("arrange-group");
    ui.click("align-x");
    assert_eq!(ui.component().get_review_mode(), 2);
    assert!(
        ui.component().get_review_ready(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_review_rows().len(), 4);
    assert_eq!(ui.component().get_points(), first);
    ui.click("review-commit");
    let next = ui.component().get_points();
    assert_eq!(next[0].x, first[4].x);
    assert_eq!(next[3].x, first[4].x);
    assert!(((next[1].x - next[0].x) - (first[1].x - first[0].x)).abs() < 1e-6);
    ui.click("undo");
    assert_eq!(ui.component().get_points(), first);
    ui.click("arrange-group");
    ui.update(|app| app.set_review_param("10000".into()));
    ui.click("local-x");
    assert!(ui.component().get_failed() && !ui.component().get_review_ready());
    assert_eq!(ui.component().get_points(), first);
    ui.click("spread-x");
    ui.update(|app| app.set_review_param("20".into()));
    ui.click("review-commit");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_points(), first);
    Ok(())
}

#[test]
fn authoring_replace_previews_parked_models_before_committing_and_preserves_per_scene_history()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("review-model-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (app, _scope) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    ui.click("view-references");
    assert_eq!(ui.component().get_content_title(), "beacon.obj");
    field(&mut ui, 0, "dependency-hit");
    assert_eq!(
        ui.component().get_dependency_slot(),
        0,
        "{}",
        ui.component().get_notice()
    );
    assert!(
        ui.component()
            .get_dependents()
            .iter()
            .any(|v| v.name == "beacon.obj" && v.count == 4)
    );
    field(&mut ui, 0, "dependent-hit");
    assert_eq!(ui.component().get_dependency_slot(), -1);
    assert_eq!(ui.component().get_usage_rows().len(), 4);
    ui.click("replace-mesh");
    assert_eq!(ui.component().get_review_mode(), 3);
    assert_eq!(ui.component().get_review_options()[0].label, "prism.gltf");
    field(&mut ui, 0, "review-pick");
    assert_eq!(
        ui.component().get_review_rows().len(),
        1,
        "{}",
        ui.component().get_notice()
    );
    ui.click("review-scope");
    assert!(!ui.component().get_review_ready());
    field(&mut ui, 0, "review-pick");
    let rows = ui.component().get_review_rows();
    assert!(rows.iter().any(|r| r.title == "arena") && rows.iter().any(|r| r.title == "scene"));
    assert!(!ui.component().get_dirty());
    ui.click("review-commit");
    assert_eq!(ui.component().get_review_mode(), 0);
    assert_eq!(
        ui.component().get_unsaved(),
        2,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_use_count(), 0);
    ui.click("close-drawer");
    ui.click("undo");
    assert_eq!(ui.component().get_unsaved(), 1);
    ui.click("all-save");
    drop(ui);
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_open_drawer();
    assert!(app.get_use_count() > 0);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_open_drawer();
    assert_eq!(app.get_use_count(), 0);
    assert!(dir.join("assets/beacon.obj").exists());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn authoring_blueprint_extracts_typed_functions_and_finds_nested_nodes()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("functions")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    app.invoke_send("xr-select".into(), 1., 0., 0., 0.);
    app.set_xr_function("angle-for".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("xr-show-fields");
    ui.click("xr-functions-tab");
    ui.click("xr-extract");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        ui.component().get_xr_source(),
        include_str!("../samples/functions.xr")
    );
    ui.click("xr-run");
    assert!(
        ui.component().get_xr_result().contains("Rotation 48°"),
        "{}",
        ui.component().get_xr_result()
    );
    let mut native = functions_ui::ActorLogic::new();
    let yaw = std::rc::Rc::new(std::cell::Cell::new(0));
    let target = yaw.clone();
    let _connection = native.pose().connect(move |(v, _)| target.set(*v));
    native.invoke_tick(24, 45);
    assert_eq!(yaw.get(), 48);
    ui.click("xr-show-fields");
    assert_eq!(ui.component().get_xr_fields().len(), 1);
    field(&mut ui, 0, "xr-use-function");
    let two = ui.component().get_xr_source();
    assert_eq!(two.matches("root.angle-for(").count(), 2);
    ui.click("xr-show-fields");
    field(&mut ui, 0, "xr-edit-function");
    assert_eq!(ui.component().get_xr_expression(), "frame * 2 % 360");
    ui.update(|app| app.set_xr_expression("root.angle-for(frame)".into()));
    ui.click("xr-update-function");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_xr_source(), two);
    ui.update(|app| app.set_xr_expression("frame * 3".into()));
    ui.click("xr-update-function");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-nodes-tab");
    ui.click("xr-search");
    ui.fill_focused("125");
    assert_eq!(ui.component().get_xr_fields().len(), 1);
    field(&mut ui, 0, "xr-find-node");
    assert_eq!(ui.component().get_xr_key(), 4);
    ui.click("xr-run");
    assert!(ui.component().get_xr_result().contains("Rotation 72°"));
    ui.click("undo");
    assert_eq!(ui.component().get_xr_source(), two);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn authoring_extract_uses_compiler_types_for_local_dependencies_and_rejects_unsafe_source()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("locals")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    let source = studio::logic::source::EXAMPLE.replace(
        "if hp < 50",
        "let low = hp < 50;\n        let alert = low && angle > 5;\n        if alert",
    );
    app.set_xr_buffer(source.clone());
    app.invoke_action("xr-apply".into());
    app.invoke_send("xr-select".into(), 3., 0., 0., 0.);
    app.set_xr_function("alert-when".into());
    app.invoke_action("xr-extract".into());
    let text = app.get_xr_source();
    assert!(
        text.contains("private pure function alert-when(low: bool, angle: int) -> bool"),
        "{} / {text}",
        app.get_notice()
    );
    app.invoke_action("xr-preview".into());
    assert!(app.get_xr_result().contains("125%"));
    app.set_xr_buffer(text.replace("low && angle > 5", "root.alert-when(low, angle)"));
    app.invoke_action("xr-apply".into());
    assert!(app.get_failed());
    assert_eq!(app.get_xr_source(), text);
    app.set_xr_buffer(text.clone());
    app.invoke_action("save".into());
    let (mut reopened, _scope) = studio::open(&file, &[])?;
    reopened.invoke_action("play".into());
    assert!(reopened.get_playing(), "{}", reopened.get_notice());
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn authoring_uses_nested_instances_from_the_scene_hierarchy()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("author-nested-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    for id in [2., 1.] {
        app.invoke_send("select".into(), id, 0., 0., 0.);
        app.invoke_action("prefab".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    app.invoke_action("review-prefab".into());
    assert!(app.get_review_summary().contains("Nested 1"));
    app.invoke_action("review-close".into());
    app.invoke_action("save".into());
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let members = map.instantiate(1, [450, 315])?;
    assert_eq!(members.len(), 2);
    assert_eq!(map.scene.instances().len(), 4);
    let child = map.scene.instances().last().unwrap().members()[0];
    assert_eq!(map.scene.parent_id(child), Some(members[0]));
    assert_eq!(map.scene.parent(child).unwrap().prefab(), 0);
    std::fs::remove_file(file)?;
    Ok(())
}

#[test]
fn workbench_prefab_isolation_and_variant_creation_restore_the_view_and_history()
-> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("work-variant-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("prefab".into());
    app.emit_commit_transform(1, "yaw".into(), "45".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let total = ui.component().get_points().len();
    ui.click("work-launch");
    assert_eq!(ui.component().get_work_mode(), 1);
    ui.click("work-prefabs");
    assert_eq!(ui.component().get_work_rows().len(), 3);
    ui.click("variant-name");
    ui.fill_focused("Winter");
    ui.click("create-variant");
    assert!(
        ui.component().get_work_data().variant,
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_work_data().stats.contains("Winter"));
    ui.click("work-solo");
    assert!(ui.component().get_prefab_mode());
    assert_eq!(ui.component().get_points().len(), 3);
    ui.click("exit-prefab");
    assert_eq!(ui.component().get_points().len(), total);
    ui.click("undo");
    ui.click("work-launch");
    ui.click("work-prefabs");
    assert!(!ui.component().get_work_data().variant);
    ui.click("work-close");
    ui.click("redo");
    ui.click("work-launch");
    ui.click("work-prefabs");
    ui.click("work-base");
    ui.click("work-close");
    assert_eq!(ui.component().get_points()[0].yaw, 0.);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].yaw, 45.);
    Ok(())
}

#[test]
fn workbench_cross_actor_reads_are_typed_retargetable_and_aot_compatible()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-links-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    app.set_xr_palette(true);
    app.invoke_xr_category(5);
    let rows = app.get_xr_fields();
    let row = rows
        .iter()
        .find(|r| r.owner == "Skill.target → Appearance" && r.path == "yaw")
        .expect("linked target");
    assert!(!row.writable);
    app.invoke_send("xr-write".into(), row.slot as f64, 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_send("xr-read".into(), row.slot as f64, 0., 0., 0.);
    assert!(
        app.get_xr_source().contains("root.linked-read-int("),
        "{}",
        app.get_notice()
    );
    let source = include_str!("../samples/linked.xr");
    app.set_xr_buffer(source.into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("xr-preview".into());
    assert!(
        app.get_xr_result()
            .contains("Skill.target → Appearance.yaw = -28"),
        "{}",
        app.get_xr_result()
    );
    let yaw = std::rc::Rc::new(std::cell::Cell::new(0));
    let out = yaw.clone();
    let mut native = linked_ui::ActorLogic::new();
    native.on_linked_read_int(|owner, path, target, field| {
        assert_eq!(
            (
                owner.as_str(),
                path.as_str(),
                target.as_str(),
                field.as_str()
            ),
            ("Skill", "target", "Appearance", "yaw")
        );
        -28
    });
    let _connection = native.pose().connect(move |(v, _)| out.set(*v));
    native.invoke_tick(0, 100);
    for invalid in [
        source.replace("\"target\"", "\"cost\""),
        source.replace("\"yaw\"", "\"missing\""),
        source.replace("linked-read-int", "linked-write-int"),
    ] {
        app.set_xr_buffer(invalid);
        app.invoke_action("xr-apply".into());
        assert!(app.get_failed());
        assert_eq!(app.get_xr_source(), source);
    }
    app.set_xr_buffer(source.into());
    app.invoke_action("save".into());
    app.invoke_action("play".into());
    assert!(app.get_playing(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].yaw, yaw.get() as f64);
    app.invoke_action("stop".into());
    let path = dir.join("arena.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut data = map.scene.components(1).unwrap().clone();
    data.get_mut("Skill")
        .unwrap()
        .insert("target".into(), "3".into());
    map.set_components(1, data)?;
    std::fs::write(&path, map.to_scene()?)?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("play".into());
    assert_eq!(app.get_points()[0].yaw, 35., "{}", app.get_notice());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn workbench_relink_stages_valid_mesh_and_preserves_both_old_source_and_manifest_on_failure()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("work-source-{}", std::process::id()));
    let project = dir.join("work.xrgame");
    std::fs::create_dir(&dir)?;
    projects::create(&project, "patrol")?;
    let file = project.join("assets.json");
    let before = std::fs::read(&file)?;
    let (mut app, scope) = studio::open_project(&project, false)?;
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    assert_eq!(app.get_work_data().inputs, 2);
    assert_eq!(app.get_work_lines().len(), 3);
    let mesh = dir.join("replacement.obj");
    app.set_work_text(mesh.to_string_lossy().into_owned());
    app.invoke_action("wb-relink".into());
    assert!(app.get_failed());
    assert_eq!(app.get_unsaved(), 0);
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    app.invoke_action("wb-relink".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_work_data().title, "beacon.obj");
    assert_eq!(app.get_work_data().inputs, 1);
    assert_eq!(std::fs::read(&file)?, before);
    app.invoke_action("wb-close".into());
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(project.join("assets/beacon.obj").is_file());
    drop((app, scope));
    std::fs::remove_file(mesh)?;
    let (mut app, _scope) = studio::open_project(&project, false)?;
    app.invoke_open_workbench();
    app.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    assert!(app.get_work_data().info.ends_with("replacement.obj"));
    app.invoke_action("wb-references".into());
    assert_eq!(app.get_usage_rows().len(), 2);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn prefab_watch_merges_inherited_fields_and_requires_a_current_conflict_decision()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{map::WorldMap, scene::SceneTransform};
    let root = tempfile::tempdir()?;
    let dir = root.path().join("Workspace.xrgame");
    projects::create(&dir, "empty")?;
    let file = dir.join("Column.xrprefab");
    let publish = |height: f64| -> std::io::Result<()> {
        let mut source = WorldMap::new_scene()?;
        let id = source.place_3d(
            "camp",
            None,
            SceneTransform {
                scale_y: height,
                ..Default::default()
            },
        )?;
        let index = source.capture_prefab("Column".into(), &[id])?;
        std::fs::write(&file, source.export_prefab(index)?)
    };
    publish(1.)?;
    let (mut ui, _scope) = studio::open_project(&dir, false)?;
    ui.invoke_action("tools-open".into());
    ui.set_prefab_path(file.display().to_string());
    ui.invoke_action("gizmo-prefab-import".into());
    ui.invoke_send("canvas".into(), 360., 240., 410., 240.);
    assert_eq!(ui.get_linked_sources(), 1, "{}", ui.get_notice());
    let id = ui.get_focus_id();
    ui.invoke_edit_transform(id, "scale_x".into(), "1.25".into());
    publish(2.)?;
    ui.invoke_action("watch-tick".into());
    assert_eq!(ui.get_axes_input()[7].value, "2", "{}", ui.get_notice());
    assert_eq!(ui.get_axes_input()[6].value, "1.25");
    ui.invoke_edit_transform(id, "scale_y".into(), "3".into());
    ui.invoke_action("apply".into());
    ui.invoke_action("tools-open".into());
    publish(4.)?;
    ui.invoke_action("gizmo-prefab-refresh".into());
    assert!(
        ui.get_prefab_conflict().contains("scale_y"),
        "{}",
        ui.get_notice()
    );
    assert_eq!(ui.get_axes_input()[7].value, "3");
    publish(5.)?;
    ui.invoke_action("gizmo-prefab-incoming".into());
    assert!(ui.get_failed());
    ui.invoke_action("gizmo-prefab-refresh".into());
    ui.invoke_action("gizmo-prefab-incoming".into());
    assert_eq!(ui.get_axes_input()[7].value, "5", "{}", ui.get_notice());
    assert_eq!(ui.get_axes_input()[6].value, "1.25");
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_axes_input()[7].value, "3");
    ui.invoke_action("gizmo-prefab-refresh".into());
    ui.invoke_action("gizmo-prefab-local".into());
    assert_eq!(ui.get_axes_input()[7].value, "3");
    assert!(ui.get_prefab_conflict().is_empty());
    ui.invoke_action("save".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let stored = WorldMap::from_scene(&std::fs::read(dir.join("scene.xrscene"))?)?;
    assert_eq!(stored.scene.prefab_sources().count(), 1);
    publish(1.75)?;
    let (mut reopened, _second) = studio::open_project(&dir, false)?;
    reopened.invoke_action("watch-tick".into());
    reopened.invoke_send("select".into(), id as f64, 0., 0., 0.);
    assert!(reopened.get_prefab_conflict().contains("scale_y"));
    reopened.invoke_action("tools-open".into());
    reopened.invoke_action("gizmo-prefab-incoming".into());
    reopened.invoke_action("save".into());
    assert!(!reopened.get_failed(), "{}", reopened.get_notice());
    assert_eq!(reopened.get_axes_input()[7].value, "1.75");
    if let Some(out) = std::env::var_os("IRONWOOD_CAPTURE") {
        let dest = std::path::Path::new(&out).join("Linked.xrgame");
        std::fs::create_dir_all(&dest)?;
        for name in [
            "assets.json",
            "scenes.json",
            "scene.xrscene",
            "Column.xrprefab",
        ] {
            std::fs::copy(dir.join(name), dest.join(name))?;
        }
    }
    Ok(())
}
