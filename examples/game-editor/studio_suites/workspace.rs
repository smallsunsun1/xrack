use super::*;

#[test]
fn scene_tabs_keep_drafts_history_and_entry_point() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-tabs-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let initial = ui.component().get_points()[0].x;
    ui.click("right");
    ui.click("project-tab");
    assert_eq!(ui.component().get_levels().len(), 2);
    assert!(ui.component().get_levels()[1].label.contains("•"));
    drag(&mut ui, [326., 276.], [326., 276.])?;
    assert!(ui.component().get_scene_label().starts_with("scene"));
    assert!(!ui.component().get_dirty());
    ui.click("next-level");
    assert!(ui.component().get_points()[0].x > initial);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, initial);
    ui.click("project-tab");
    ui.click("clone-level");
    assert!(ui.component().get_scene_label().starts_with("level-01"));
    ui.click("project-tab");
    ui.click("start-level");
    ui.click("close-panel");
    ui.click("save");
    let (again, _scope) = studio::open_project(&root, false)?;
    assert!(again.get_scene_label().starts_with("level-01"));
    assert_eq!(again.get_points()[0].x, initial);
    assert!(root.join("level-01.xrscene").is_file());
    std::fs::write(
        root.join("scenes.json"),
        br#"{"version":2,"entry":0,"names":["../escape"]}"#,
    )?;
    assert!(studio::open_project(&root, false).is_err());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn recovery_and_save_all_preflight_inactive_scene_conflicts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("workspace-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let file = root.join("arena.xrscene");
    let before = std::fs::read(&file)?;
    let manifest = std::fs::read(root.join("scenes.json"))?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_send("move".into(), 1., 0., 0., 0.);
    let edited = app.get_points()[0].x;
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(!app.get_dirty());
    assert_eq!(app.get_unsaved(), 1);
    app.invoke_action("start-scene".into());
    assert_eq!(app.get_unsaved(), 2);
    app.invoke_action("checkpoint".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    drop((app, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert!(app.get_recoverable());
    app.invoke_action("recover".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].x, edited);
    assert_eq!(std::fs::read(&file)?, before);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_send("move".into(), 1., 0., 0., 0.);
    let other = root.join("scene.xrscene");
    let prev = std::fs::read(&other)?;
    std::fs::write(&file, [&before[..], b" "].concat())?;
    app.invoke_action("save-all".into());
    assert!(app.get_failed());
    assert_eq!(std::fs::read(&other)?, prev);
    assert_eq!(std::fs::read(root.join("scenes.json"))?, manifest);
    std::fs::write(&file, before)?;
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_unsaved(), 0);
    assert_ne!(std::fs::read(&other)?, prev);
    let (mut reopened, _scope) = studio::open_project(&root, false)?;
    assert!(!reopened.get_recoverable());
    assert!(reopened.get_scene_label().starts_with("scene"));
    reopened.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert_eq!(reopened.get_points()[0].x, edited);
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn editor_at_map_capacity_keeps_distant_cells_addressable() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_game::map::{MapFile, WorldMap};
    let mut map = WorldMap::new([256, 128], [16, 16])?;
    for z in 0..64 {
        for x in 0..128 {
            map.place("oak", [8 + 32 * x, 8 + 32 * z])?;
        }
    }
    let extra = map.place("oak", [0, 0])?;
    assert!(map.to_tiled().is_err());
    assert!(map.remove(extra));
    let path = std::env::temp_dir().join(format!("editor-capacity-{}.xrscene", std::process::id()));
    MapFile::new(&path).save(&map)?;
    let (mut ui, _scope) = studio::open(&path, &[])?;
    assert_eq!(ui.get_tree().len(), 8192);
    ui.invoke_action("cell-focus".into());
    assert_eq!(ui.get_points().len(), 64);
    assert_eq!(ui.get_distant().len(), 508);
    let last = ui.get_distant().last().unwrap().object;
    ui.invoke_send("select".into(), last as f64, 0., 0., 0.);
    assert_eq!(ui.get_focus_id(), last);
    assert_eq!(ui.get_points().len(), 64);
    ui.invoke_send("move".into(), 1., 0., 0., 0.);
    assert!(ui.get_dirty());
    ui.invoke_action("undo".into());
    assert!(!ui.get_dirty());
    ui.invoke_action("cell-focus".into());
    assert_eq!(ui.get_points().len(), 8192);
    assert_eq!(WorldMap::from_scene(&std::fs::read(&path)?)?, map);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn project_examples_are_owned_by_the_host() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let empty = folder.path().join("empty");
    let sample = folder.path().join("sample");
    let basic = studio::GameProfile::new()?;
    assert!(basic.create_project(&sample, "arena").is_err());
    assert!(!sample.exists());
    basic.create_project(&empty, "empty")?;
    let (plain, _scope) = studio::open_project(&empty, false)?;
    assert!(plain.get_project_examples().is_empty());
    let custom = basic.with_project_templates(projects::SAMPLES)?;
    let (mut app, _scope) = studio::open_project_with_profile(&empty, false, custom)?;
    assert_eq!(
        app.get_project_examples()
            .into_iter()
            .map(|r| r.label)
            .collect::<Vec<_>>(),
        ["patrol", "arena"]
    );
    app.invoke_request_file(
        "example-arena".into(),
        sample.to_string_lossy().into_owned(),
    );
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_scene_label().starts_with("arena"));
    assert!(sample.join("assets/prism.gltf").is_file());
    assert_eq!(app.get_project_examples().len(), 2);
    assert!(projects::create(&sample, "patrol").is_err());
    assert!(sample.join("arena.xrscene").is_file());
    Ok(())
}

#[test]
fn switch_workspace_validates_before_discard_and_retains_edit_sessions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-navigation-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let a = root.join("a.xrgame");
    let b = root.join("b.xrgame");
    projects::create(&a, "arena")?;
    let (mut app, _scope) = studio::open_project(&a, false)?;
    let x = app.get_points()[0].x;
    app.invoke_send("move".into(), 1., 0., 0., 0.);
    let changed = app.get_points()[0].x;
    assert_ne!(x, changed);
    app.invoke_request_file("empty".into(), b.to_string_lossy().into_owned());
    assert!(!b.exists());
    assert_eq!(app.get_pending_file(), "b.xrgame");
    app.invoke_request_file("cancel".into(), String::new());
    assert_eq!(app.get_pending_file(), "");
    app.invoke_request_file(
        "project".into(),
        root.join("missing").to_string_lossy().into_owned(),
    );
    app.invoke_request_file("discard-open".into(), String::new());
    assert!(app.get_failed());
    assert_eq!(app.get_points()[0].x, changed);
    app.invoke_request_file("cancel".into(), String::new());
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].x, x);
    app.invoke_action("redo".into());
    app.invoke_request_file("empty".into(), b.to_string_lossy().into_owned());
    app.invoke_request_file("save-open".into(), String::new());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_tree().len(), 1);
    assert_eq!(app.get_recent_files()[0].label, "a.xrgame");
    assert_eq!(app.get_unsaved(), 0);
    app.invoke_action("properties".into());
    assert!(!app.get_fields().is_empty());
    app.invoke_request_file("recent".into(), "0".into());
    assert_eq!(app.get_tree().len(), 12);
    assert_eq!(app.get_points()[0].x, changed);
    assert_eq!(app.get_unsaved(), 0);
    app.invoke_request_file("empty".into(), b.to_string_lossy().into_owned());
    assert!(app.get_failed(), "must not overwrite an existing project");
    assert_eq!(app.get_tree().len(), 12);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn studio_pins_a_world_pivot_and_exchanges_prefabs_between_projects()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("First.xrgame");
    let dest = temp.path().join("Second.xrgame");
    let asset = temp.path().join("Lookout.xrprefab");
    projects::create(&source, "empty")?;
    projects::create(&dest, "empty")?;
    let (mut a, _scope) = studio::open_project(&source, false)?;
    a.invoke_edit_transform(1, "x".into(), "6.25".into());
    a.invoke_edit_transform(1, "y".into(), "7.5".into());
    a.invoke_action("tools-open".into());
    let mut tools = UiDriver::headless(
        a.secondary_windows().unwrap()[0].mount().unwrap(),
        Size::new(598., 568.),
    );
    tools.click("show-gizmo");
    tools.click("gizmo-ground");
    assert_eq!(a.get_axes_input()[1].value, "0");
    a.invoke_action("undo".into());
    assert_eq!(a.get_axes_input()[1].value, "7.5");
    a.set_pivot_x("1.25".into());
    a.set_pivot_z("0".into());
    tools.click("gizmo-pin");
    assert_eq!(a.get_pivot_mode(), 3, "{}", a.get_notice());
    tools.click("gizmo-quarter");
    let p = a.get_points()[0].clone();
    assert!(
        (p.x - 1.25).abs() < 1e-6 && (p.z + 5.).abs() < 1e-6,
        "{}, {}",
        p.x,
        p.z
    );
    a.set_pivot_x("NaN".into());
    tools.click("gizmo-pin");
    assert!(a.get_failed());
    a.invoke_action("undo".into());
    assert_eq!(a.get_axes_input()[0].value, "6.25");
    a.set_prefab_path(asset.display().to_string());
    a.invoke_action("gizmo-prefab-export".into());
    assert!(!a.get_failed(), "{}", a.get_notice());
    let saved = std::fs::read(&asset)?;
    a.invoke_action("gizmo-prefab-export".into());
    assert!(a.get_failed());
    assert_eq!(std::fs::read(&asset)?, saved);
    assert!(!a.get_linked_prefab());
    let (mut b, _scope2) = studio::open_project(&dest, false)?;
    b.invoke_action("tools-open".into());
    b.set_prefab_path(asset.display().to_string());
    b.invoke_action("gizmo-prefab-import".into());
    assert!(!b.get_failed(), "{}", b.get_notice());
    b.invoke_send("canvas".into(), 360., 240., 420., 240.);
    assert!(
        !b.get_failed() && b.get_linked_prefab(),
        "{}",
        b.get_notice()
    );
    b.invoke_action("tools-open".into());
    b.set_variant_name("Watchpost".into());
    b.invoke_action("gizmo-variant".into());
    assert_eq!(b.get_prefab_summary(), "Watchpost", "{}", b.get_notice());
    b.invoke_action("save".into());
    let doc = xrack_game::map::WorldMap::from_scene(&std::fs::read(dest.join("scene.xrscene"))?)?;
    assert_eq!(doc.scene.prefabs().len(), 2);
    assert_eq!(doc.scene.prefabs()[1].base(), Some(0));
    Ok(())
}

#[test]
fn workspace_layout_and_bookmarks_survive_reopen_without_dirtying_scenes()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("camera-profiles-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let original = std::fs::read(root.join("arena.xrscene"))?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_preset(1);
    assert!(app.get_quad() && app.get_preview());
    app.invoke_preferences("save".into(), 0);
    assert!(app.get_profiles()[0].chosen, "{}", app.get_notice());
    app.invoke_nav("look".into(), 0, 38., -100., 0., 0.);
    app.invoke_nav("fly".into(), 0, 1., 0., 1., 0.1);
    let eye = app.get_eye_x();
    app.invoke_preferences("mark".into(), 1);
    assert!(app.get_camera_marks()[1].chosen);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(!app.get_camera_marks()[1].chosen);
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    app.invoke_preset(2);
    let key = app.get_content_key();
    assert!(key >= 0);
    app.invoke_preferences("star".into(), key);
    assert!(app.get_starred());
    assert!(app.get_shelf() && !app.get_quad());
    assert_eq!(app.get_unsaved(), 0);
    drop((app, scope));
    let (mut app, _scope) = studio::open_project(&root, false)?;
    assert!(app.get_shelf());
    assert!(app.get_starred());
    app.invoke_action("model".into());
    app.invoke_preferences("recall".into(), 1);
    assert!((app.get_eye_x() - eye).abs() < 1e-9);
    assert!(app.get_perspective());
    app.invoke_preferences("restore".into(), 0);
    assert!(app.get_quad() && !app.get_shelf());
    app.invoke_preferences("reset".into(), 0);
    assert!(!app.get_quad());
    assert!(app.get_profiles()[0].chosen);
    assert!(app.get_camera_marks()[1].chosen);
    assert_eq!(std::fs::read(root.join("arena.xrscene"))?, original);
    assert_eq!(app.get_unsaved(), 0);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn competing_layout_writers_cannot_clobber_each_other() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("concurrent-layout-{}", std::process::id()));
    projects::create(&root, "empty")?;
    let path = root.join(".xrack-recovery.layout");
    std::fs::write(&path, br#"["",0.55]"#)?;
    let (mut a, _a) = studio::open_project(&root, false)?;
    let (mut b, _b) = studio::open_project(&root, false)?;
    assert_eq!(a.get_stage_ratio(), 0.55);
    a.invoke_preferences("save".into(), 0);
    assert!(!a.get_failed());
    let bytes = std::fs::read(&path)?;
    b.invoke_preferences("save".into(), 1);
    assert!(b.get_failed());
    assert_eq!(std::fs::read(path)?, bytes);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn layout_picker_hides_and_reopens_panels_without_changing_history()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("pick-layout-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("layouts");
    ui.click("panel-outline");
    ui.click("panel-details");
    assert!(ui.component().get_hide_outline() && ui.component().get_hide_details());
    ui.click("close-layout");
    ui.click("layouts");
    // Four-view preset, sampled at the center of the miniature.
    drag(&mut ui, [526., 263.], [526., 263.])?;
    assert!(!ui.component().get_hide_outline() && !ui.component().get_hide_details());
    assert!(ui.component().get_quad() && ui.component().get_preview());
    ui.click("quad-layout");
    assert!(ui.component().get_projections().is_empty());
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn panel_tabs_move_between_sides_and_remember_resized_widths()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("dock-tabs-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("layouts");
    ui.click("dock-toggle");
    assert!(
        ui.component().get_tabbed() && !ui.component().get_layout_menu(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(
        (
            ui.component().get_left_active(),
            ui.component().get_right_active()
        ),
        (0, 2)
    );
    drag_payload(&mut ui, [173., 95.], [1180., 95.]);
    assert_eq!(ui.component().get_right_active(), 1);
    assert!(ui.bounds("shelf-body").x > 950.);
    assert_eq!(
        ui.component()
            .get_right_tabs()
            .iter()
            .map(|r| r.key)
            .collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
    ui.click("pop-library");
    assert!(ui.component().get_library_window());
    assert!(!ui.component().get_content_items().is_empty());
    ui.update(|app| app.invoke_toggle_library_window());
    drag_payload(&mut ui, [1010., 95.], [20., 95.]);
    assert_eq!(ui.component().get_left_active(), 2);
    assert!(ui.bounds("inspector-body").x < 2.);
    let split = ui.path("docks");
    let scene = ui.scene().clone();
    ui.update(|app| {
        assert!(app.resize_split_sizes_at(&scene, &split, &[(0, 285.), (1, 665.)]));
    });
    ui.resize(Size::new(1400., 860.));
    assert_eq!(ui.bounds("inspector-body").width, 285.);
    assert_eq!(ui.bounds("outline").width, 285.);
    ui.update(|app| app.invoke_preferences("save".into(), 0));
    assert!(!ui.component().get_dirty());
    drop((ui, scope));
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert!(ui.component().get_tabbed());
    assert_eq!(
        (
            ui.component().get_left_active(),
            ui.component().get_right_active()
        ),
        (2, 1)
    );
    assert_eq!(ui.bounds("inspector-body").width, 285.);
    ui.update(|app| app.invoke_preset(0));
    assert!(!ui.component().get_tabbed());
    ui.update(|app| app.invoke_preferences("restore".into(), 0));
    assert!(ui.component().get_tabbed());
    assert!(!ui.component().get_dirty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn pinned_tabs_restore_camera_and_draft_undo_stays_in_document()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("game");
    projects::create(&dir, "arena")?;
    let (mut app, owner) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    app.invoke_action("wb-doc-pin".into());
    app.set_work_yaw(0.76);
    app.invoke_action("wb-space-tree".into());
    app.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.);
    app.invoke_action("wb-space-split".into());
    assert_eq!(app.get_work_lines().len(), 5);
    app.invoke_send("wb-tab".into(), 4., 0., 0., 0.);
    app.invoke_send("wb-focus".into(), 0., 0., 0., 0.);
    app.invoke_action("wb-tree-undo".into());
    assert_eq!(app.get_work_lines().len(), 3);
    app.invoke_action("wb-tree-redo".into());
    assert_eq!(app.get_work_lines().len(), 5);
    app.invoke_action("wb-close".into());
    assert!(!app.get_dirty());
    drop((app, owner));
    let (mut app, _owner) = studio::open_project(&dir, false)?;
    app.invoke_open_workbench();
    assert_eq!(app.get_work_tabs().len(), 1);
    assert!(app.get_work_tabs()[0].label.contains('★'));
    app.invoke_send("wb-focus".into(), 0., 0., 0., 0.);
    assert_eq!(app.get_work_mode(), 7);
    assert_eq!(app.get_work_yaw(), 0.76);
    assert!(!app.get_work_data().tree);
    Ok(())
}

#[test]
fn floating_group_preserves_identity_drag_resize_and_layout()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("floating");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_preferences("tabs".into(), 0);
    a.invoke_dock(1, 4, 1.);
    a.invoke_dock(3, 4, 1.);
    a.invoke_dock(1, -1, 0.);
    assert_eq!(a.get_float_active(), 1, "{}", a.get_notice());
    assert_eq!(a.get_float_tabs().len(), 2);
    assert!(!a.get_content_items().is_empty());
    let mut ui = UiDriver::headless(a, Size::new(1200., 740.));
    let pane = ui.bounds("shelf-body");
    assert!(pane.x > 240. && pane.x + pane.width < 970.);
    let grip = ui.bounds("float-move");
    drag(
        &mut ui,
        [grip.x + 14., grip.y + 12.],
        [grip.x + 84., grip.y + 40.],
    )?;
    let moved = ui.bounds("shelf-body");
    assert!(
        moved.x > pane.x + 45. && moved.y > pane.y + 12.,
        "{moved:?}"
    );
    let grip = ui.bounds("float-size");
    drag(
        &mut ui,
        [grip.x + grip.width - 12., grip.y + 3.],
        [grip.x + grip.width + 28., grip.y + 28.],
    )?;
    assert!(ui.bounds("shelf-body").width > moved.width + 20.);
    let (mut r, _scope) = studio::open_project(&root, false)?;
    assert_eq!(r.get_float_active(), 1);
    assert!((r.get_float_width() - ui.component().get_float_width()).abs() < 1.);
    r.invoke_dock(1, 1, 1.);
    assert_eq!(r.get_right_active(), 1);
    assert_eq!(r.get_float_active(), 3);
    r.invoke_dock(3, 0, 1.);
    assert!(r.get_float_tabs().is_empty());
    assert!(!r.get_dirty());
    Ok(())
}

#[test]
fn nested_float_groups_collapse_and_preserve_single_ownership()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("tiles");
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_preferences("tabs".into(), 0);
    for i in [1, 3, 0] {
        app.invoke_dock(i, 4, 1.);
    }
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("float-split-x");
    assert!(
        ui.component().get_tiled_float(),
        "{}",
        ui.component().get_notice()
    );
    ui.update(|a| a.invoke_dock(3, -1, 0.));
    ui.click("float-split-y");
    assert!(ui.component().get_tile_material().shown);
    assert!(ui.component().get_tile_content().shown);
    assert!(ui.component().get_tile_tree().shown);
    let a = ui.bounds("tree-body");
    let b = ui.bounds("shelf-body");
    let c = ui.bounds("swatch-body");
    assert!(a.x > b.x && c.x == b.x && b.y < c.y);
    assert!(a.height > b.height && b.width >= 224.);
    let old = c.height;
    ui.click("float-grow");
    assert!(ui.bounds("swatch-body").height > old);
    let (mut reopened, _s) = studio::open_project(&dir, false)?;
    assert_eq!(
        reopened.get_tile_material(),
        ui.component().get_tile_material()
    );
    reopened.invoke_dock(1, 1, 0.);
    assert!(!reopened.get_tile_content().shown);
    assert_eq!(reopened.get_right_active(), 1);
    reopened.invoke_dock(3, -4, 0.);
    assert!(!reopened.get_tiled_float());
    assert_eq!(reopened.get_float_tabs().len(), 2);
    assert!(!reopened.get_dirty());
    Ok(())
}

#[test]
fn language_switch_preserves_draft_and_follows_user_between_projects()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    let settings = temp.path().join("user-settings");
    projects::create(&first, "arena")?;
    projects::create(&second, "empty")?;
    let scene = first.join("arena.xrscene");
    let saved = std::fs::read(&scene)?;
    let (mut app, _scope) = studio::open_project(&first, false)?;
    studio::configure_language(&mut app, Some(&settings));
    app.invoke_action("model".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert_eq!(ui.component().get_ui_language(), "en-US");
    let before = ui.component().get_points()[0].x;
    ui.update(|app| app.invoke_send("move".into(), 1., 0., 0., 0.));
    let moved = ui.component().get_points()[0].x;
    assert_ne!(moved, before);
    assert!(ui.component().get_dirty());
    ui.click("language-zh");
    assert_eq!(ui.node("undo").text("text"), Some("撤销"));
    assert!(display_status(ui.component()).contains("个模型"));
    assert_eq!(ui.component().get_focus_id(), 1);
    assert_eq!(ui.component().get_points()[0].x, moved);
    assert!(ui.component().get_dirty());
    assert_eq!(std::fs::read(&scene)?, saved);
    assert_eq!(
        std::fs::read_to_string(settings.join("language.txt"))?.trim(),
        "zh-CN"
    );
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, before);
    ui.click("play");
    assert!(display_status(ui.component()).contains("试玩中"));
    assert!(ui.component().get_hint().contains("点击移动"));
    ui.click("language-en");
    assert!(ui.component().get_playing());
    assert_eq!(ui.node("stop").text("text"), Some("Stop"));
    ui.click("stop");
    ui.update(|u| u.invoke_toggle_library_window());
    let windows = ui.component().secondary_windows().unwrap();
    let mut library = UiDriver::headless(windows[0].mount().unwrap(), Size::new(720., 460.));
    assert_eq!(
        library.node("place-here").text("text"),
        Some("Place in main view")
    );
    ui.click("files");
    ui.click("hub-zh");
    library.update(|_| {});
    assert_eq!(
        library.node("place-here").text("text"),
        Some("在主视图放置")
    );
    assert!(ui.component().get_hub());
    assert_eq!(ui.component().get_ui_language(), "zh-CN");
    let (mut other, _guard) = studio::open_project(&second, false)?;
    studio::configure_language(&mut other, Some(&settings));
    assert_eq!(other.get_ui_language(), "zh-CN");
    assert!(!other.get_dirty());
    other.invoke_select_language("xx-XX".into());
    assert_eq!(other.get_ui_language(), "zh-CN");
    assert_eq!(
        std::fs::read_to_string(settings.join("language.txt"))?.trim(),
        "zh-CN"
    );
    Ok(())
}

#[test]
fn invalid_preferences_do_not_prevent_session_language_changes()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let preference = temp.path().join("language.txt");
    std::fs::write(&preference, "unsupported")?;
    let mut editor = Studio::new();
    studio::configure_language(&mut editor, Some(temp.path()));
    assert_eq!(editor.get_ui_language(), "en-US");
    editor.invoke_select_language("zh-CN".into());
    assert_eq!(editor.get_ui_language(), "zh-CN");
    assert_eq!(std::fs::read_to_string(&preference)?.trim(), "zh-CN");

    // A regular file cannot be used as a settings directory.
    studio::configure_language(&mut editor, Some(&preference));
    editor.invoke_select_language("zh-CN".into());
    assert!(editor.get_failed());
    assert_eq!(editor.get_ui_language(), "zh-CN");
    assert_eq!(std::fs::read_to_string(preference)?.trim(), "zh-CN");
    Ok(())
}
