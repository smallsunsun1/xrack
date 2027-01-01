use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn runtime_mesh_loader_updates_placement_and_keeps_the_current_import() -> TestResult {
    use model3d_asset_controls_ui::RuntimeAssetPlacementDemo;
    use std::time::{Duration, Instant};
    use xrack_runtime::Point3D;

    const SOURCE: &str = "examples/puzzle3d/model3d_asset_controls.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let live = program.create("RuntimeAssetPlacementDemo")?;
    let mut app = RuntimeAssetPlacementDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing runtime placement demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut render =
        |app: &RuntimeAssetPlacementDemo, wait_for_import: bool| -> TestResult<Vec<u8>> {
            if wait_for_import {
                let deadline = Instant::now() + Duration::from_secs(8);
                loop {
                    aot.render(&mut gpu)?;
                    interpreted.render(&mut other)?;
                    if app.get_ready() && live.get("ready")? == Value::Bool(true) {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "waiting for the mesh and camera rig"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            let png = aot.render(&mut gpu)?.to_vec();
            assert!(
                png == interpreted.render(&mut other)?,
                "runtime asset image parity"
            );
            let bounds = app.get_world_bounds();
            assert_eq!(bounds, app.get_scene_bounds());
            for (name, value) in [
                ("local-bounds", Value::Bounds3D(app.get_local_bounds())),
                ("world-bounds", Value::Bounds3D(bounds)),
                ("scene-bounds", Value::Bounds3D(bounds)),
                ("loader-position", Value::Point3D(app.get_loader_position())),
                ("rig-point", Value::ProjectedPoint3D(app.get_rig_point())),
                ("center-hit", Value::Hit3D(app.get_center_hit())),
                ("asset-hit", Value::Hit3D(app.get_asset_hit())),
                ("import-status", Value::String(app.get_import_status())),
            ] {
                assert_eq!(live.get(name)?, value, "{name}");
            }
            Ok(png)
        };
    let near = |actual: f64, expected: f64| {
        assert!(
            (actual - expected).abs() < 1e-4,
            "{actual} expected {expected}"
        );
    };
    let initial = render(&app, true)?;
    let local = app.get_local_bounds();
    let reference = app.get_reference();
    let live_reference = live.get("reference")?;
    assert!(!reference.is_empty() && live_reference != Value::String(String::new()));
    assert!(local.valid() && app.get_asset_hit().valid && app.get_rig_point().inside);
    near(local.size().x, 6.2);
    near(app.get_world_bounds().size().x, 6.2);
    let initial_camera = app.get_rig_point();

    app.set_moved(true);
    live.set("moved", Value::Bool(true))?;
    let moved = render(&app, false)?;
    assert_ne!(initial, moved);
    assert_eq!(app.get_loader_position(), Point3D::new(1.4, 0.0, 0.0));
    assert_eq!(app.get_local_bounds(), local);
    assert!(!app.get_center_hit().valid && app.get_asset_hit().valid);
    near(app.get_world_bounds().size().x, 1.526);
    near(app.get_world_bounds().size().y, 7.44);
    assert!(app.get_rig_point().inside && app.get_rig_point().point.x.0 < initial_camera.point.x.0);
    assert_eq!(app.get_reference(), reference);
    assert_eq!(live.get("reference")?, live_reference);

    app.set_instanced(true);
    live.set("instanced", Value::Bool(true))?;
    render(&app, false)?;
    assert!(app.get_world_bounds().size().y > 7.5);
    assert_eq!(app.get_reference(), reference);
    assert_eq!(live.get("reference")?, live_reference);

    app.set_shown(false);
    live.set("shown", Value::Bool(false))?;
    render(&app, false)?;
    assert_eq!(app.get_import_status(), "ready");
    assert_eq!(app.get_local_bounds(), local);
    assert!(!app.get_world_bounds().valid() && !app.get_asset_hit().valid);
    app.set_shown(true);
    live.set("shown", Value::Bool(true))?;
    render(&app, false)?;
    assert!(app.get_world_bounds().valid());
    assert_eq!(app.get_reference(), reference);
    assert_eq!(live.get("reference")?, live_reference);

    app.set_active_import(false);
    live.set("active-import", Value::Bool(false))?;
    render(&app, false)?;
    assert_eq!(app.get_import_status(), "empty");
    assert!(!app.get_local_bounds().valid() && app.get_reference().is_empty());
    app.set_active_import(true);
    live.set("active-import", Value::Bool(true))?;
    render(&app, true)?;
    assert_ne!(app.get_reference(), reference);
    assert_ne!(live.get("reference")?, live_reference);
    Ok(())
}

#[test]
fn declared_bounds_follow_geometry_and_mounted_subtrees_in_both_backends() -> TestResult {
    use spatial_transitions_ui::SpatialBoundsDemo;
    use xrack_runtime::Bounds3D;

    const SOURCE: &str = "examples/puzzle3d/spatial_transitions.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let live = program.create("SpatialBoundsDemo")?;
    let mut app = SpatialBoundsDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing spatial bounds demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;

    let mut check = |app: &SpatialBoundsDemo| -> TestResult<[Bounds3D; 5]> {
        assert!(aot.render(&mut gpu)? == interpreted.render(&mut other)?);
        let bounds = [
            app.get_model_bounds(),
            app.get_tile_world_bounds(),
            app.get_branch_bounds(),
            app.get_loaded_bounds(),
            app.get_repeated_bounds(),
        ];
        for (name, bounds) in [
            "model-bounds",
            "tile-world-bounds",
            "branch-bounds",
            "loaded-bounds",
            "repeated-bounds",
        ]
        .into_iter()
        .zip(bounds)
        {
            assert_eq!(live.get(name)?, Value::Bounds3D(bounds), "{name}");
        }
        for scene in [&aot, &interpreted] {
            let (root, _, _) = scene
                .inspect_frame()
                .ok_or("missing prepared bounds frame")?;
            let view = root
                .children
                .iter()
                .find(|node| node.element_id() == Some("view"))
                .ok_or("missing bounds viewport")?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                view.properties.get("model")
            else {
                return Err("missing bounds model".into());
            };
            if app.get_show_view() {
                assert_eq!(bounds[2], model.subtree_bounds("branch", Some(-1)));
            } else {
                assert!(!bounds[2].valid());
            }
        }
        Ok(bounds)
    };
    let near = |actual: f64, expected: f64| {
        assert!(
            (actual - expected).abs() < 1e-4,
            "{actual} expected {expected}"
        );
    };
    let [local, world, branch, loaded, repeated] = check(&app)?;
    assert!(local.valid() && world.valid() && branch.valid());
    assert_eq!(loaded, local);
    assert!(!repeated.valid());
    near(local.min().x, -0.5);
    near(local.max().x, 0.5);
    near(world.size().y, 1.0);
    near(branch.min().x, -0.5);
    near(branch.max().x, 2.575);

    app.set_widened(true);
    live.set("widened", Value::Bool(true))?;
    let [transformed_local, transformed_world, transformed_branch, ..] = check(&app)?;
    assert_eq!(transformed_local, local);
    near(transformed_world.size().x, 1.0);
    near(transformed_world.size().y, 2.0);
    near(transformed_branch.max().x, 2.575);
    near(transformed_branch.size().y, 2.0);

    app.set_loaded(false);
    live.set("loaded", Value::Bool(false))?;
    let [after_unload, _, solo, unloaded, _] = check(&app)?;
    assert_eq!(after_unload, local);
    assert!(!unloaded.valid());
    near(solo.max().x, 0.5);
    app.set_show_model(false);
    live.set("show-model", Value::Bool(false))?;
    let [hidden_local, hidden_world, hidden_branch, _, _] = check(&app)?;
    assert_eq!(hidden_local, local);
    assert!(!hidden_world.valid() && !hidden_branch.valid());

    app.set_loaded(true);
    live.set("loaded", Value::Bool(true))?;
    let [hidden_local, hidden_world, mounted, restored, _] = check(&app)?;
    assert_eq!(hidden_local, local);
    assert_eq!(restored, loaded);
    assert!(!hidden_world.valid() && mounted.valid());
    near(mounted.min().x, 1.425);
    near(mounted.max().x, 2.575);

    app.set_show_branch(false);
    live.set("show-branch", Value::Bool(false))?;
    let [hidden_local, _, hidden_branch, hidden_loaded, _] = check(&app)?;
    assert_eq!(hidden_local, local);
    assert_eq!(hidden_loaded, loaded);
    assert!(!hidden_branch.valid());

    app.set_show_view(false);
    live.set("show-view", Value::Bool(false))?;
    app.set_tile_mesh("primitive:rectangle".into());
    live.set("tile-mesh", Value::from("primitive:rectangle".to_owned()))?;
    app.set_part_mesh("primitive:rectangle".into());
    live.set("part-mesh", Value::from("primitive:rectangle".to_owned()))?;
    let [plane, hidden_world, hidden_branch, loaded_plane, _] = check(&app)?;
    assert!(plane.valid() && loaded_plane.valid());
    near(plane.size().z, 0.0);
    assert_eq!(plane, loaded_plane);
    assert!(!hidden_world.valid() && !hidden_branch.valid());

    app.set_show_view(true);
    live.set("show-view", Value::Bool(true))?;
    app.set_show_branch(true);
    live.set("show-branch", Value::Bool(true))?;
    app.set_show_loaded(false);
    live.set("show-loaded", Value::Bool(false))?;
    app.set_repeat_hidden(true);
    live.set("repeat-hidden", Value::Bool(true))?;
    let [_, _, no_world_geometry, hidden_loader, hidden_delegate] = check(&app)?;
    assert!(!no_world_geometry.valid());
    assert_eq!(hidden_loader, plane);
    assert_eq!(hidden_delegate, plane);

    app.set_hide_part_mesh(true);
    live.set("hide-part-mesh", Value::Bool(true))?;
    let [
        _,
        _,
        empty_branch,
        loader_without_draw_rows,
        delegate_without_draw_rows,
    ] = check(&app)?;
    assert!(!empty_branch.valid());
    assert_eq!(loader_without_draw_rows, plane);
    assert_eq!(delegate_without_draw_rows, plane);

    app.set_repeat_hidden(false);
    live.set("repeat-hidden", Value::Bool(false))?;
    assert!(!check(&app)?[4].valid());
    app.set_tile_mesh(String::new());
    live.set("tile-mesh", Value::from(String::new()))?;
    assert!(!check(&app)?[0].valid());
    Ok(())
}

#[test]
fn layout_dependent_scene_text_does_not_starve_mount_events() -> TestResult {
    use spatial_transitions_ui::SceneFeedbackDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_transitions.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let live = program.create("SceneFeedbackDemo")?;
    let mut app = SceneFeedbackDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing scene feedback demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut check = |app: &SceneFeedbackDemo,
                     caption: &str,
                     events: [i64; 3],
                     visible: bool|
     -> TestResult<[String; 2]> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut other)?,
            "{caption}: image parity"
        );
        for scene in [&aot, &interpreted] {
            let (root, _, _) = scene
                .inspect_frame()
                .ok_or("missing scene feedback frame")?;
            let reading = root
                .children
                .iter()
                .find(|item| item.element_id() == Some("reading"))
                .ok_or("missing scene feedback text")?;
            assert_eq!(reading.text("text"), Some(caption));
        }
        assert_eq!(app.get_caption(), caption);
        assert_eq!(app.get_center().valid, visible);
        assert_eq!(live.get("center")?, Value::Hit3D(app.get_center()));
        assert_eq!(
            [
                app.get_load_events(),
                app.get_add_events(),
                app.get_remove_events()
            ],
            events
        );
        for (name, expected) in ["load-events", "add-events", "remove-events"]
            .into_iter()
            .zip(events)
        {
            assert_eq!(live.get(name)?, Value::Int(expected), "{name}");
        }
        let Value::String(reference) = live.get("center-reference")? else {
            return Err("expected a node reference".into());
        };
        let loaded = app.get_center_reference();
        assert_eq!(loaded.is_empty(), !visible);
        assert_eq!(reference.is_empty(), !visible);
        Ok([loaded, reference])
    };

    let a = check(&app, "Hit · Loaded 1 · Rows 1/0", [1, 1, 0], true)?;
    assert_eq!(app.get_status(), "ready");
    check(&app, "Hit · Loaded 1 · Rows 1/0", [1, 1, 0], true)?;
    app.set_alternate(true);
    live.set("alternate", Value::Bool(true))?;
    let b = check(&app, "Hit · Loaded 2 · Rows 1/0", [2, 1, 0], true)?;
    for (old, new) in a.iter().zip(&b) {
        assert_ne!(
            old, new,
            "replacing a visually identical source must publish its new identity"
        );
    }
    app.set_loader_x(-2.0);
    live.set("loader-x", Value::Float(-2.0))?;
    check(&app, "Clear · Loaded 2 · Rows 1/0", [2, 1, 0], false)?;
    app.set_loader_x(0.0);
    live.set("loader-x", Value::Float(0.0))?;
    assert_eq!(
        check(&app, "Hit · Loaded 2 · Rows 1/0", [2, 1, 0], true)?,
        b
    );
    app.set_repeat_row(false);
    live.set("repeat-row", Value::Bool(false))?;
    assert_eq!(
        check(&app, "Hit · Loaded 2 · Rows 1/1", [2, 1, 1], true)?,
        b
    );
    app.set_loaded(false);
    live.set("loaded", Value::Bool(false))?;
    check(&app, "Clear · Loaded 2 · Rows 1/1", [2, 1, 1], false)?;
    assert_eq!(app.get_status(), "null");
    app.set_loaded(true);
    live.set("loaded", Value::Bool(true))?;
    app.set_repeat_row(true);
    live.set("repeat-row", Value::Bool(true))?;
    let c = check(&app, "Hit · Loaded 3 · Rows 2/1", [3, 2, 1], true)?;
    for (old, new) in b.iter().zip(&c) {
        assert_ne!(old, new, "an unloaded source must receive a fresh identity");
    }
    check(&app, "Hit · Loaded 3 · Rows 2/1", [3, 2, 1], true)?;
    Ok(())
}

#[test]
fn loader_and_repeater_group_placement_preserves_loaded_and_delegate_identity() -> TestResult {
    use spatial_transitions_ui::MountGroupDemo;
    use xrack_runtime::Point3D;

    const SOURCE: &str = "examples/puzzle3d/spatial_transitions.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let live = program.create("MountGroupDemo")?;
    let mut app = MountGroupDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing 3D mount demo")?,
    ));
    let mut preview = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut stable_references = None;
    let mut check = |app: &MountGroupDemo, mode| -> TestResult<Vec<u8>> {
        if mode == 0 {
            for _ in 0..8 {
                aot.render(&mut gpu)?;
                preview.render(&mut other)?;
                if (app.get_loaded_count(), app.get_added_count()) == (1, 2)
                    && live.get("loaded-count")? == Value::Int(1)
                    && live.get("added-count")? == Value::Int(2)
                {
                    break;
                }
            }
        }
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(image == preview.render(&mut other)?, "mode {mode}");
        let references = ["loaded-reference", "first-reference", "second-reference"];
        let stable = stable_references.get_or_insert([
            [
                app.get_loaded_reference(),
                app.get_first_reference(),
                app.get_second_reference(),
            ],
            references.map(|name| match live.get(name) {
                Ok(Value::String(reference)) => reference.to_string(),
                _ => String::new(),
            }),
        ]);
        let base = [(-2.5, 0.0), (2.0, 0.0), (4.0, 0.0)];
        let moved = [(-2.5, 1.0), (3.0, -1.5), (3.0, 1.5)];
        for (ids, scene) in stable.iter().zip([&aot, &preview]) {
            let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
            let view = root
                .children
                .iter()
                .find(|item| item.element_id() == Some("view"))
                .ok_or("missing viewport")?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                view.properties.get("model")
            else {
                return Err("missing projected group".into());
            };
            for (id, (x, y)) in ids.iter().zip(if mode == 0 { base } else { moved }) {
                assert!(
                    model.resolve_node(id) >= 0,
                    "stale node in mode {mode}: {id}"
                );
                let point = model
                    .map_position(id, "", Point3D::default())
                    .ok_or("missing mounted node position")?;
                assert!(
                    (point.x - x).abs() < 1e-4 && (point.y - y).abs() < 1e-4,
                    "{point:?}"
                );
            }
            let mut opacities: Vec<_> = model
                .objects()
                .iter()
                .map(|object| object.opacity())
                .collect();
            opacities.sort_by(f32::total_cmp);
            assert_eq!(
                opacities.as_slice(),
                match mode {
                    1 => &[0.35, 0.5, 0.5],
                    2 => &[][..],
                    _ => &[1.0; 3],
                }
            );
        }
        for (name, hit) in [
            ("loaded-hit", app.get_loaded_hit()),
            ("first-hit", app.get_first_hit()),
            ("second-hit", app.get_second_hit()),
        ] {
            assert_eq!(hit.valid, mode != 2, "{name} in mode {mode}");
            assert_eq!(live.get(name)?, Value::Hit3D(hit));
        }
        assert_eq!(app.get_loader_status(), "ready");
        assert_eq!(
            app.get_loaded_count(),
            1,
            "AOT loaded events in mode {mode}"
        );
        assert_eq!(app.get_delegate_count(), 2);
        assert_eq!(app.get_added_count(), 2, "AOT added events in mode {mode}");
        assert_eq!(app.get_removed_count(), 0);
        for (name, expected) in [
            ("loaded-count", 1),
            ("delegate-count", 2),
            ("added-count", 2),
            ("removed-count", 0),
        ] {
            assert_eq!(live.get(name)?, Value::Int(expected));
        }
        Ok(image)
    };
    check(&app, 0)?;
    app.invoke_remember();
    live.invoke("remember", &[])?;
    app.invoke_mark_selected();
    live.invoke("mark-selected", &[])?;
    assert_eq!(app.get_marks(), 1);
    app.set_mode(1);
    live.set("mode", Value::Int(1))?;
    let translucent = check(&app, 1)?;
    app.set_mode(2);
    live.set("mode", Value::Int(2))?;
    let hidden = check(&app, 2)?;
    assert_ne!(hidden, translucent);
    assert!(app.get_retained());
    assert_eq!(live.get("retained")?, Value::Bool(true));
    app.invoke_mark_selected();
    live.invoke("mark-selected", &[])?;
    app.invoke_reorder();
    live.invoke("reorder", &[])?;
    app.set_mode(3);
    live.set("mode", Value::Int(3))?;
    let visible = check(&app, 3)?;
    assert!(visible != hidden && visible != translucent);
    assert_eq!(app.get_marks(), 2);
    assert_eq!(live.get("marks")?, Value::Int(2));
    Ok(())
}

#[test]
fn mounted_opacity_multiplies_through_nested_scenes_and_panels() -> TestResult {
    use spatial_transitions_ui::MountedOpacityDemo;
    use std::time::{Duration, Instant};

    const SOURCE: &str = "examples/puzzle3d/spatial_transitions.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let live = program.create("MountedOpacityDemo")?;
    let mut app = MountedOpacityDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing mounted opacity demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let start = Instant::now();
    let mut check = |app: &MountedOpacityDemo, ms, alpha: f32| -> TestResult<[u32; 4]> {
        let now = start + Duration::from_millis(ms);
        aot.advance_at(&mut gpu, now);
        interpreted.advance_at(&mut other, now);
        let png = aot.draw_prepared(&mut gpu)?;
        assert!(
            png == interpreted.draw_prepared(&mut other)?,
            "frame at {ms} ms"
        );
        let image = xrack_assets::decode_png(png)?;
        let pixel = |x: usize, y| -> &[u8] {
            let index = (x + y * image.size[0] as usize) * 4;
            &image.rgba[index..index + 3]
        };
        let clear = pixel(180, 10);
        let contrast = [(53, 90), (233, 90), (100, 81), (280, 81)].map(|(x, y)| {
            pixel(x, y)
                .iter()
                .zip(clear)
                .map(|(&a, &b)| u32::from(a.abs_diff(b)))
                .sum()
        });

        for scene in [&aot, &interpreted] {
            let (window, layout, _) = scene.inspect_frame().ok_or("missing opacity frame")?;
            let (index, view) = window
                .children
                .iter()
                .enumerate()
                .find(|(_, node)| node.element_id() == Some("view"))
                .ok_or("missing opacity viewport")?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                view.properties.get("model")
            else {
                return Err("missing opacity scene model".into());
            };
            let mut meshes: Vec<_> = model
                .objects()
                .iter()
                .map(|object| object.opacity())
                .collect();
            meshes.sort_by(f32::total_cmp);
            let layout = layout.child_at(index).ok_or("missing opacity layout")?;
            let mut panels: Vec<_> = xrack_layout::spatial_items_for_layers(view, layout, u64::MAX)
                .iter()
                .map(|item| item.plane.opacity())
                .collect();
            panels.sort_by(f32::total_cmp);
            if alpha == 0.0 {
                assert!(
                    meshes.is_empty() && panels.is_empty(),
                    "invisible geometry at {ms} ms"
                );
            } else {
                assert_eq!(
                    meshes,
                    [0.5 * alpha * alpha, 0.5 * alpha],
                    "meshes at {ms} ms"
                );
                assert_eq!(
                    panels,
                    [0.8 * alpha * alpha, 0.8 * alpha],
                    "panels at {ms} ms"
                );
            }
        }
        for (name, hit) in [
            ("loaded-model-hit", app.get_loaded_model_hit()),
            ("repeated-model-hit", app.get_repeated_model_hit()),
            ("loaded-panel-hit", app.get_loaded_panel_hit()),
            ("repeated-panel-hit", app.get_repeated_panel_hit()),
        ] {
            let Value::Hit3D(other_hit) = live.get(name)? else {
                return Err("missing interpreted opacity hit".into());
            };
            assert_eq!(hit.valid, alpha > 0.0, "{name} at {ms} ms");
            assert_eq!(hit.valid, other_hit.valid, "{name} at {ms} ms");
            assert_eq!(hit.position, other_hit.position, "{name} at {ms} ms");
        }
        if matches!(ms, 510 | 1010) {
            let before = app.get_taps();
            for x in [113.0, 293.0] {
                let point = Point { x, y: 90.0 };
                aot.click(point);
                interpreted.click(point);
            }
            let expected = before + if alpha > 0.0 { 2 } else { 0 };
            assert_eq!(app.get_taps(), expected, "panel input at {ms} ms");
            assert_eq!(live.get("taps")?, Value::Int(expected));
        }
        Ok(contrast)
    };
    let visible = check(&app, 0, 1.0)?;
    app.set_shown(false);
    live.set("shown", Value::Bool(false))?;
    assert_eq!(check(&app, 10, 1.0)?, visible);
    let half = check(&app, 510, 0.5)?;
    assert!(
        half.into_iter()
            .zip(visible)
            .all(|(half, full)| 0 < half && half < full)
    );
    assert_eq!(check(&app, 1010, 0.0)?, [0; 4]);

    app.set_shown(true);
    live.set("shown", Value::Bool(true))?;
    assert_eq!(check(&app, 1020, 0.0)?, [0; 4]);
    assert_eq!(check(&app, 1520, 0.5)?, half);
    assert_eq!(check(&app, 2020, 1.0)?, visible);
    Ok(())
}

#[test]
fn mounted_scene_motion_survives_delegate_reorder_and_loader_unmount() -> TestResult {
    use spatial_transitions_ui::MountedMotionDemo;
    use std::time::{Duration, Instant};

    const SOURCE: &str = "examples/puzzle3d/spatial_transitions.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("MountedMotionDemo")?;
    let mut app = MountedMotionDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing mounted motion demo")?,
    ));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let start = Instant::now();
    let mut check = |app: &MountedMotionDemo, ms, expected: [bool; 3]| -> TestResult {
        let now = start + Duration::from_millis(ms);
        aot.advance_at(&mut gpu, now);
        preview.advance_at(&mut other, now);
        assert_eq!(
            aot.draw_prepared(&mut gpu)?,
            preview.draw_prepared(&mut other)?,
            "at {ms} ms"
        );
        for ((name, hit), expected) in [
            ("loader-hit", app.get_loader_hit()),
            ("first-hit", app.get_first_hit()),
            ("second-hit", app.get_second_hit()),
        ]
        .into_iter()
        .zip(expected)
        {
            assert_eq!(hit.valid, expected, "{name} at {ms} ms");
            if hit.valid && ms == 510 {
                assert!(
                    (hit.normal.x.abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-4,
                    "{name} did not sample the 45-degree orientation: {:?}",
                    hit.normal
                );
            }
            assert_eq!(dynamic.get(name)?, Value::Hit3D(hit), "{name} at {ms} ms");
        }
        Ok(())
    };
    check(&app, 0, [false, false, false])?;
    app.set_alternate(true);
    dynamic.set("alternate", Value::Bool(true))?;
    check(&app, 10, [false, false, false])?;
    check(&app, 510, [true, true, true])?;
    let reference = app.get_first_reference();
    let live_reference = dynamic.get("first-reference")?;
    assert!(!reference.is_empty());
    app.invoke_swap_rows();
    dynamic.invoke("swap-rows", &[])?;
    check(&app, 510, [true, true, true])?;
    assert_eq!(app.get_first_reference(), reference);
    assert_eq!(dynamic.get("first-reference")?, live_reference);
    app.set_show_loader(false);
    dynamic.set("show-loader", Value::Bool(false))?;
    check(&app, 510, [false, true, true])?;
    app.set_alternate(false);
    dynamic.set("alternate", Value::Bool(false))?;
    check(&app, 510, [false, true, true])?;
    check(&app, 1510, [false, false, false])?;
    app.set_show_loader(true);
    dynamic.set("show-loader", Value::Bool(true))?;
    check(&app, 1510, [false, false, false])?;
    Ok(())
}

#[test]
fn spatial_property_animations_drive_rendered_and_pickable_poses_in_both_backends() -> TestResult {
    use spatial_transitions_ui::SpatialTransitionDemo;
    use std::time::{Duration, Instant};
    use xrack_runtime::{Quaternion3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/spatial_transitions.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("SpatialTransitionDemo")?;
    let mut app = SpatialTransitionDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing spatial transitions demo")?,
    ));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let start = Instant::now();
    let mut check =
        |app: &SpatialTransitionDemo, ms, x: f64, scale: f64, degrees, hit| -> TestResult {
            let now = start + Duration::from_millis(ms);
            aot.advance_at(&mut gpu, now);
            preview.advance_at(&mut other, now);
            assert_eq!(
                aot.draw_prepared(&mut gpu)?,
                preview.draw_prepared(&mut other)?,
                "at {ms} ms"
            );
            for scene in [&aot, &preview] {
                let (root, _, _) = scene
                    .inspect_frame()
                    .ok_or("missing sampled viewport frame")?;
                let view = root
                    .children
                    .iter()
                    .find(|node| node.element_id() == Some("view"))
                    .ok_or("missing view")?;
                let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                    view.properties.get("model")
                else {
                    return Err("missing projected scene model".into());
                };
                assert!(
                    model
                        .objects()
                        .iter()
                        .any(|object| object.id.ends_with("/badge")),
                    "imported mesh at {ms} ms"
                );
            }
            let position = app.get_position();
            assert!((position.x - x).abs() < 1e-5, "at {ms} ms: {position:?}");
            assert_eq!(dynamic.get("position")?, Value::Point3D(position));
            let sampled_scale = app.get_scale();
            assert!(
                (sampled_scale.x - scale).abs() < 1e-5,
                "at {ms} ms: {sampled_scale:?}"
            );
            assert_eq!(dynamic.get("scale")?, Value::Vector3D(sampled_scale));
            let rotation = app.get_orientation();
            let axis = Vector3D::new(1.0, 0.0, 0.0);
            let actual = rotation.rotate(axis);
            let expected =
                Quaternion3D::from_axis_angle(Vector3D::new(0.0, 1.0, 0.0), degrees).rotate(axis);
            assert!(
                (actual.x - expected.x).abs() < 1e-5 && (actual.z - expected.z).abs() < 1e-5,
                "at {ms} ms: {actual:?}"
            );
            assert_eq!(dynamic.get("orientation")?, Value::Quaternion3D(rotation));
            let actual_hit = app.get_center_hit();
            assert_eq!(actual_hit.valid, hit, "at {ms} ms");
            assert_eq!(dynamic.get("center-hit")?, Value::Hit3D(actual_hit));
            Ok(())
        };
    check(&app, 0, -2.0, 1.0, 0.0, false)?;
    app.set_alternate(true);
    dynamic.set("alternate", Value::Bool(true))?;
    check(&app, 10, -2.0, 1.0, 0.0, false)?;
    check(&app, 510, 0.0, 1.5, 45.0, true)?;
    app.set_alternate(false);
    dynamic.set("alternate", Value::Bool(false))?;
    check(&app, 510, 0.0, 1.5, 45.0, true)?;
    check(&app, 1010, -1.0, 1.25, 22.5, false)?;
    check(&app, 1510, -2.0, 1.0, 0.0, false)?;
    Ok(())
}

fn check_scene_rectangle(
    compiled: [Vec<String>; 3],
    interpreted: [Value; 3],
    all: &[usize],
    visible: &[usize],
) -> TestResult {
    let strings = |value| match value {
        Value::StringList(rows) => Ok(rows.to_vec()),
        Value::StringModel(rows) => Ok(rows.snapshot()),
        _ => Err("expected node references"),
    };
    let [nodes, boxed, front] = interpreted;
    for [nodes, boxed, front] in [
        compiled,
        [strings(nodes)?, strings(boxed)?, strings(front)?],
    ] {
        for (actual, expected) in [(boxed, all), (front, visible)] {
            let expected: Vec<_> = expected
                .iter()
                .map(|&index| nodes[index].as_str())
                .collect();
            assert!(expected.iter().all(|reference| !reference.is_empty()));
            assert_eq!(actual, expected);
        }
    }
    Ok(())
}

#[test]
fn declarative_model_blend_rewinds_and_resolves_each_mount_in_both_backends() -> TestResult {
    use spatial_model_blend_ui::SpatialModelBlendDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_model_blend.xr";
    const VIEW_BYTES: usize = 560 * 238 * 4;
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("SpatialModelBlendDemo")?;
    let mut app = SpatialModelBlendDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing fragment demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;

    let mut frame = |app: &SpatialModelBlendDemo| -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut other)?, "model blend pixels");
        let hits = [
            ("left-source", app.get_left_source()),
            ("right-source", app.get_right_source()),
            ("left-landing", app.get_left_landing()),
            ("right-landing", app.get_right_landing()),
        ];
        for (name, hit) in &hits {
            assert_eq!(dynamic.get(name)?, Value::from(hit.clone()), "{name}");
        }
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.model_blend_dispatches,
            other.scene_draw_stats().model_blend_dispatches
        );
        let image = xrack_assets::decode_png(png)?;
        Ok((
            image.rgba[..VIEW_BYTES].to_vec(),
            hits.map(|(_, hit)| hit.valid),
            stats,
        ))
    };
    let start = frame(&app)?;
    assert_eq!(start.1, [true, true, false, false]);
    assert_eq!(start.2.model_blend_dispatches, 0);

    app.set_time(0.53);
    dynamic.set("time", 0.53_f64.into())?;
    let flight = frame(&app)?;
    assert!(flight.0 != start.0);
    assert!(flight.2.model_blend_dispatches > 0);

    app.set_time(1.5);
    dynamic.set("time", 1.5_f64.into())?;
    let settled = frame(&app)?;
    assert!(settled.0 != start.0 && settled.0 != flight.0);
    assert_eq!(settled.1, [false, false, true, true]);
    assert_eq!(
        settled.2.model_blend_dispatches,
        flight.2.model_blend_dispatches
    );

    app.set_left_active(false);
    dynamic.set("left-active", false.into())?;
    let unloaded = frame(&app)?;
    assert_eq!(unloaded.1, [false, false, false, true]);
    app.set_left_active(true);
    dynamic.set("left-active", true.into())?;
    assert!(frame(&app)?.0 == settled.0);

    app.set_time(0.0);
    dynamic.set("time", 0.0_f64.into())?;
    assert!(frame(&app)?.0 == start.0);
    app.set_mode("construct".into());
    dynamic.set("mode", Value::from("construct".to_owned()))?;
    let assemble = frame(&app)?;
    assert!(assemble.0 != start.0);
    assert_eq!(assemble.1, [false, false, false, false]);
    app.set_time(1.5);
    dynamic.set("time", 1.5_f64.into())?;
    let assembled = frame(&app)?;
    assert!(assembled.0 == settled.0);
    assert_eq!(assembled.1, settled.1);
    Ok(())
}

#[test]
fn stencil_exchange_preserves_msaa_coverage_and_supports_mixed_sample_counts() -> TestResult {
    use capture_input_ui::CaptureStencilExchangeDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_input.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CaptureStencilExchangeDemo")?;
    let mut app = CaptureStencilExchangeDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing stencil demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut other)?,
            "stencil mask differs across backends"
        );
        let image = xrack_assets::decode_png(png)?;
        let width = image.size[0] as usize;
        let pixel = |x, y| {
            let at = (width * y + x) * 4;
            &image.rgba[at..at + 4]
        };
        assert_eq!(
            pixel(120, 58),
            [0, 255, 0, 255],
            "the full 0xAB mask matches"
        );
        assert_eq!(pixel(50, 58), [0, 0, 0, 255]);
        let fringe = image
            .rgba
            .chunks_exact(width * 4)
            .take(116)
            .flat_map(|row| row.chunks_exact(4))
            .filter(|pixel| pixel[0] == 0 && (1..255).contains(&pixel[1]) && pixel[2] == 0)
            .count();
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.last_capture_sample_count,
            other.scene_draw_stats().last_capture_sample_count
        );
        assert_eq!(
            stats.scene_capture_stencil_gpu_copies,
            other.scene_draw_stats().scene_capture_stencil_gpu_copies
        );
        Ok((png.to_vec(), fringe, stats))
    };

    let (borrowed, fringe, read) = frame()?;
    assert!(read.scene_capture_stencil_reuses > 0);
    assert_eq!(read.scene_capture_stencil_gpu_copies, 0);
    let multisampled = read.last_capture_sample_count > 1;
    if cfg!(target_os = "macos") && std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(multisampled, "Metal supports sampled stencil at 4x");
    }
    if multisampled {
        assert!(fringe > 10);
    }

    app.set_writable(true);
    dynamic.set("writable", true.into())?;
    let (copied, copied_fringe, written) = frame()?;
    assert!(
        copied == borrowed,
        "writing a private copy preserves the original coverage"
    );
    assert_eq!(copied_fringe, fringe);
    assert!(written.scene_capture_stencil_copies > read.scene_capture_stencil_copies);
    assert_eq!(
        written.scene_capture_stencil_gpu_copies,
        u64::from(multisampled)
    );

    app.set_consumer_samples(1);
    dynamic.set("consumer-samples", 1_i64.into())?;
    let (_, fringe, one) = frame()?;
    assert_eq!(fringe, 0);
    assert_eq!(one.last_capture_sample_count, 1);
    if multisampled {
        assert!(one.scene_capture_stencil_gpu_copies > written.scene_capture_stencil_gpu_copies);
    }

    app.set_source_samples(1);
    app.set_consumer_samples(4);
    dynamic.set("source-samples", 1_i64.into())?;
    dynamic.set("consumer-samples", 4_i64.into())?;
    let (_, fringe, broadcast) = frame()?;
    assert_eq!(
        fringe, 0,
        "broadcasting a stencil sample preserves its coverage"
    );
    if multisampled {
        assert!(broadcast.scene_capture_stencil_gpu_copies > one.scene_capture_stencil_gpu_copies);
    }

    app.set_source_samples(4);
    app.set_writable(false);
    dynamic.set("source-samples", 4_i64.into())?;
    dynamic.set("writable", false.into())?;
    assert!(frame()?.0 == borrowed, "the producer remains reusable");
    let before_retention = frame()?.2;
    app.set_source_samples(1);
    app.set_consumer_samples(1);
    app.set_preserve_source_depth(true);
    dynamic.set("source-samples", 1_i64.into())?;
    dynamic.set("consumer-samples", 1_i64.into())?;
    dynamic.set("preserve-source-depth", true.into())?;
    let (_, _, retained) = frame()?;
    assert_eq!(
        retained.scene_capture_stencil_reuses, before_retention.scene_capture_stencil_reuses,
        "a consumer cannot borrow and clear retained hardware depth",
    );
    assert!(retained.scene_capture_stencil_copies > before_retention.scene_capture_stencil_copies);
    Ok(())
}

#[test]
fn capture_msaa_smooths_edges_and_preserves_ordered_transparency_and_panels() -> TestResult {
    use capture_input_ui::CaptureMultisampleDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_input.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CaptureMultisampleDemo")?;
    let mut app = CaptureMultisampleDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing MSAA demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let width = image.size[0] as usize;
        let partial_edges = image
            .rgba
            .chunks_exact(width * 4)
            .take(116)
            .flat_map(|row| row[..110 * 4].chunks_exact(4))
            .filter(|pixel| pixel[0] > 0 && pixel[0] < 255 && pixel[1] == 0 && pixel[2] == 0)
            .count();
        let pixel = |x, y| -> [u8; 4] {
            let at = (width * y + x) * 4;
            std::array::from_fn(|channel| image.rgba[at + channel])
        };
        assert_eq!(pixel(135, 48), [0, 255, 0, 255]);
        let blue = pixel(172, 58);
        assert!(blue[2] > 100 && blue[0] == 0 && blue[1] == 0, "{blue:?}");
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.last_capture_sample_count,
            other.scene_draw_stats().last_capture_sample_count
        );
        Ok((partial_edges, stats, [pixel(60, 58), pixel(100, 58)]))
    };

    app.set_samples(1);
    dynamic.set("samples", 1_i64.into())?;
    let (single, plain, _) = frame()?;
    assert_eq!(plain.last_capture_sample_count, 1);
    assert_eq!(single, 0);
    app.set_samples(4);
    dynamic.set("samples", 4_i64.into())?;
    let (edges, aa, _) = frame()?;
    assert!(matches!(aa.last_capture_sample_count, 1 | 2 | 4));
    if cfg!(target_os = "macos") && std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(aa.last_capture_sample_count > 1);
    }
    if aa.last_capture_sample_count > 1 {
        assert!(edges > 10, "the resolve smooths the slanted edge");
        assert!(aa.scene_capture_msaa_passes > plain.scene_capture_msaa_passes);
    }
    assert_eq!(frame()?.1.scene_capture_passes, aa.scene_capture_passes);

    app.set_test_stencil(true);
    dynamic.set("test-stencil", true.into())?;
    let (stencil_edges, masked, _) = frame()?;
    assert_eq!(
        masked.last_capture_depth_format,
        Some(wgpu::TextureFormat::Depth24PlusStencil8)
    );
    if masked.last_capture_sample_count > 1 {
        assert!(stencil_edges > 10);
    }

    app.set_publish_depth(true);
    dynamic.set("publish-depth", true.into())?;
    let (_, published, _) = frame()?;
    assert!(published.scene_capture_geometry_draws > masked.scene_capture_geometry_draws);
    assert_eq!(
        published.last_capture_sample_count,
        masked.last_capture_sample_count
    );
    assert_eq!(
        published.scene_capture_mrt_passes,
        masked.scene_capture_mrt_passes
    );

    app.set_publish_depth(false);
    app.set_preserve(true);
    dynamic.set("publish-depth", false.into())?;
    dynamic.set("preserve", true.into())?;
    let red = [255, 0, 0, 255];
    let black = [0, 0, 0, 255];
    assert_eq!(frame()?.2, [red, black]);
    app.set_shifted(true);
    dynamic.set("shifted", true.into())?;
    assert_eq!(
        frame()?.2,
        [red, red],
        "preserved color survives a multisampled redraw"
    );
    Ok(())
}

#[test]
fn capture_depth_precision_rebuilds_compatible_passes_in_both_backends() -> TestResult {
    use capture_input_ui::CaptureDepthPrecisionDemo;
    use wgpu::TextureFormat;

    const SOURCE: &str = "examples/puzzle3d/capture_input.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CaptureDepthPrecisionDemo")?;
    let mut app = CaptureDepthPrecisionDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing depth precision demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut frame = |format| -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let pixels: [[u8; 4]; 3] = [70, 120, 190].map(|x| {
            let at = (image.size[0] as usize * 58 + x) * 4;
            std::array::from_fn(|channel| image.rgba[at + channel])
        });
        let stats = gpu.scene_draw_stats();
        assert_eq!(stats.last_capture_depth_format, Some(format));
        assert_eq!(
            other.scene_draw_stats().last_capture_depth_format,
            Some(format)
        );
        Ok((pixels, stats))
    };
    let black = [0, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let (initial, work) = frame(TextureFormat::Depth16Unorm)?;
    assert_eq!(initial[..2], [black, blue]);
    assert!(initial[2][0] > 100);
    assert!(work.material_depth_prepass_draws > 0 && work.transparency_composites > 0);
    for (value, format) in [
        ("depth24", TextureFormat::Depth24Plus),
        ("depth32", TextureFormat::Depth32Float),
        ("depth24-stencil8", TextureFormat::Depth24PlusStencil8),
        ("auto", TextureFormat::Depth32Float),
        ("depth16", TextureFormat::Depth16Unorm),
    ] {
        app.set_precision(value.into());
        dynamic.set("precision", value.to_owned().into())?;
        assert_eq!(frame(format)?.0, initial);
    }

    app.set_test_stencil(true);
    app.set_blocked(true);
    dynamic.set("test-stencil", true.into())?;
    dynamic.set("blocked", true.into())?;
    assert_eq!(frame(TextureFormat::Depth24PlusStencil8)?.0, [black; 3]);
    app.set_test_stencil(false);
    app.set_combine(true);
    dynamic.set("test-stencil", false.into())?;
    dynamic.set("combine", true.into())?;
    let (combined, work) = frame(TextureFormat::Depth16Unorm)?;
    assert_eq!(combined, [black, blue, black]);
    assert!(
        work.scene_capture_mrt_passes > 0,
        "custom format also supports MRT"
    );
    Ok(())
}

#[test]
fn multisampled_capture_depth_resolves_nearest_covered_samples() -> TestResult {
    use capture_sampled_depth_ui::CaptureSampledDepthDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_sampled_depth.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureSampledDepthDemo")?;
    let mut app = CaptureSampledDepthDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing depth sample demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    gpu.set_viewport_statistics_enabled(true);
    other.set_viewport_statistics_enabled(true);
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let width = image.size[0] as usize;
        let viewport = image.rgba[..width * 116 * 4].to_vec();
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.scene_capture_depth_resolves,
            other.scene_draw_stats().scene_capture_depth_resolves
        );
        assert_eq!(
            stats.last_capture_depth_sample_count,
            other.scene_draw_stats().last_capture_depth_sample_count
        );
        let commands = |renderer: &Renderer| -> TestResult<u64> {
            let report = renderer
                .viewport_statistics()
                .ok_or("missing 3D command counts")?;
            let view = report
                .views
                .first()
                .ok_or("missing capture view statistics")?;
            assert!(view.commands.complete);
            Ok(view.commands.draw_calls)
        };
        let draws = commands(&gpu)?;
        assert_eq!(draws, commands(&other)?);
        Ok((viewport, stats, draws))
    };
    let check = |image: &[u8]| {
        assert_eq!(&image[..4], &[0, 0, 0, 255], "clear depth stays invalid");
        let [r, g, b, _] = depth_capture_pixel(image, 120, 58);
        assert!(
            r > 245 && g > 245 && b == 0,
            "both planes overlap at the center and use the near surface data: {r}, {g}, {b}"
        );
        let [r, g, b, _] = depth_capture_pixel(image, 142, 42);
        assert!(
            r == 0 && (1..220).contains(&g) && b == 0,
            "only the far plane is visible: {r}, {g}, {b}"
        );
        let mut fringe = 0;
        for (index, pixel) in image.chunks_exact(4).enumerate() {
            assert_eq!(
                pixel[2],
                0,
                "wrong depth at ({}, {})",
                index % 240,
                index / 240
            );
            fringe += usize::from((1..245).contains(&pixel[0]));
        }
        fringe
    };

    // Establish the same baseline on devices with single-sample depth targets.
    app.set_samples(1);
    dynamic.set("samples", 1_i64.into())?;
    let (single, before, _) = frame()?;
    assert_eq!(check(&single), 0);
    assert_eq!(before.last_capture_depth_sample_count, 1);
    assert_eq!(before.scene_capture_depth_resolves, 0);

    app.set_samples(4);
    dynamic.set("samples", 4_i64.into())?;
    let (forward, msaa, split_draws) = frame()?;
    if cfg!(target_os = "macos") && std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert_eq!(msaa.last_capture_depth_sample_count, 4);
    }
    if msaa.last_capture_depth_sample_count > 1 {
        assert_eq!(
            msaa.last_capture_depth_sample_count,
            msaa.last_capture_sample_count
        );
        assert!(
            check(&forward) > 10,
            "the slanted edge covers a subset of samples"
        );
        assert_eq!(msaa.scene_capture_depth_resolves, 1);
    }
    let (idle, reused, _) = frame()?;
    assert_eq!(idle, forward);
    assert_eq!(
        reused.scene_capture_depth_resolves,
        msaa.scene_capture_depth_resolves
    );
    assert_eq!(reused.scene_capture_passes, msaa.scene_capture_passes);

    app.set_combined(true);
    dynamic.set("combined", true.into())?;
    let (combined, merged, combined_draws) = frame()?;
    assert_eq!(
        combined, forward,
        "MRT and split captures produce the same pixels"
    );
    let multisampled_mrt = msaa.last_capture_depth_sample_count > 1
        && msaa.last_capture_depth_sample_count == msaa.last_capture_sample_count;
    if multisampled_mrt {
        assert!(
            merged.scene_capture_mrt_passes > reused.scene_capture_mrt_passes,
            "matching sample counts permit one color and depth stage",
        );
        assert_eq!(
            merged.last_capture_depth_sample_count,
            msaa.last_capture_depth_sample_count
        );
        assert_eq!(
            merged.last_capture_sample_count,
            msaa.last_capture_sample_count
        );
        assert!(
            merged.scene_capture_passes - reused.scene_capture_passes
                < msaa.scene_capture_passes - before.scene_capture_passes
        );
        assert!(
            combined_draws < split_draws,
            "MRT must reduce recorded draw calls ({combined_draws} vs {split_draws})"
        );
        if cfg!(target_os = "macos") && std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some()
        {
            assert_eq!(
                merged.scene_capture_passes - reused.scene_capture_passes,
                1,
                "one MRT stage must write color, depth, normals and all requested material outputs"
            );
        }
    }

    app.set_reverse(true);
    dynamic.set("reverse", true.into())?;
    let (reverse, _, _) = frame()?;
    assert_eq!(
        reverse, forward,
        "reverse depth selects the same nearest surface"
    );

    app.set_preserve(true);
    dynamic.set("preserve", true.into())?;
    let (retained, _, _) = frame()?;
    assert_eq!(retained, forward);
    app.set_move_near(true);
    dynamic.set("move-near", true.into())?;
    let (moved, _, _) = frame()?;
    let [_, green, blue, _] = depth_capture_pixel(&moved, 120, 58);
    assert_eq!(
        [green, blue],
        [255, 0],
        "retained depth and material outputs still agree about the near plane"
    );
    app.set_preserve(false);
    dynamic.set("preserve", false.into())?;
    let (cleared, cleared_stats, _) = frame()?;
    assert!((1..220).contains(&depth_capture_pixel(&cleared, 120, 58)[1]));

    app.set_move_near(false);
    app.set_ordered(true);
    dynamic.set("move-near", false.into())?;
    dynamic.set("ordered", true.into())?;
    let (ordered, ordered_stats, _) = frame()?;
    assert_eq!(
        ordered, forward,
        "subpasses retain both multisampled attachments"
    );
    if multisampled_mrt {
        assert_eq!(
            ordered_stats.scene_capture_mrt_passes,
            cleared_stats.scene_capture_mrt_passes + 1
        );
    }
    app.set_combined(false);
    dynamic.set("combined", false.into())?;
    let (ordered_split, _, _) = frame()?;
    assert_eq!(ordered_split, ordered);
    Ok(())
}

fn depth_capture_pixel(image: &[u8], x: usize, y: usize) -> [u8; 4] {
    let start = (y * 240 + x) * 4;
    std::array::from_fn(|channel| image[start + channel])
}

#[test]
fn capture_uniforms_inherit_by_name_and_reuse_the_shader_pipeline() -> TestResult {
    use capture_named_uniforms_ui::CaptureNamedUniformsDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_named_uniforms.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureNamedUniformsDemo")?;
    let mut app = CaptureNamedUniformsDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing uniform demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut frame = || -> TestResult<([[u8; 4]; 2], u64)> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let colors = [62, 163].map(|x| {
            let at = (image.size[0] as usize * 58 + x) * 4;
            std::array::from_fn(|channel| image.rgba[at + channel])
        });
        let pipelines = gpu.scene_draw_stats().custom_material_pipeline_builds;
        assert_eq!(
            pipelines,
            other.scene_draw_stats().custom_material_pipeline_builds
        );
        Ok((colors, pipelines))
    };
    let (initial, pipelines) = frame()?;
    assert_eq!(initial, [[137, 128, 137, 255], [225, 128, 188, 255]]);
    assert!(pipelines > 0);
    assert_eq!(frame()?, (initial, pipelines));
    app.set_brighter(true);
    dynamic.set("brighter", true.into())?;
    assert_eq!(frame()?, ([[188, 128, 137, 255], initial[1]], pipelines));
    app.set_tint_high(true);
    dynamic.set("tint-high", true.into())?;
    assert_eq!(
        frame()?,
        ([[188, 255, 137, 255], [225, 255, 188, 255]], pipelines)
    );
    app.set_disabled_tint(true);
    dynamic.set("disabled-tint", true.into())?;
    assert_eq!(
        frame()?,
        ([[0, 255, 137, 255], [0, 255, 188, 255]], pipelines)
    );
    app.set_local_uniforms(true);
    dynamic.set("local-uniforms", true.into())?;
    assert_eq!(
        frame()?,
        ([[0, 255, 137, 255], [0, 0, 165, 255]], pipelines)
    );
    Ok(())
}

#[test]
fn last_capture_pass_discards_only_transient_depth_and_stencil() -> TestResult {
    use capture_input_ui::CaptureTransientDepthDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_input.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CaptureTransientDepthDemo")?;
    let mut app = CaptureTransientDepthDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing depth demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut mode = |discard, preserve, publish, move_surface| -> TestResult {
        app.set_discard(discard);
        app.set_preserve(preserve);
        app.set_publish_stencil(publish);
        app.set_move_surface(move_surface);
        for (name, value) in [
            ("discard", discard),
            ("preserve", preserve),
            ("publish-stencil", publish),
            ("move-surface", move_surface),
        ] {
            dynamic.set(name, value.into())?;
        }
        Ok(())
    };
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let pixels = [99, 120, 190].map(|x| {
            let at = (image.size[0] as usize * 58 + x) * 4;
            std::array::from_fn(|channel| image.rgba[at + channel])
        });
        let stats = |renderer: &Renderer| {
            let work = renderer.scene_draw_stats();
            [
                work.scene_capture_depth_discards,
                work.scene_capture_stencil_discards,
            ]
        };
        let discards = stats(&gpu);
        assert_eq!(discards, stats(&other));
        Ok((pixels, discards))
    };
    let [green, blue, black, red] = [
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [0, 0, 0, 255],
        [255, 0, 0, 255],
    ];
    let initial = frame()?;
    assert_eq!(initial, ([green, blue, black], [1, 1]));
    assert_eq!(frame()?, initial, "a stable capture is reused");
    mode(false, false, false, true)?;
    assert_eq!(frame()?, initial, "storing depth changes no pixels");
    mode(true, true, false, false)?;
    assert_eq!(frame()?, initial, "cross-frame preservation wins");
    mode(true, false, true, true)?;
    assert_eq!(
        frame()?,
        ([green, blue, red], [1, 1]),
        "the next capture reads the published stencil",
    );
    mode(true, false, false, false)?;
    assert_eq!(frame()?, ([green, blue, black], [2, 2]));
    app.set_samples(4);
    app.set_publish_stencil(true);
    dynamic.set("samples", 4_i64.into())?;
    dynamic.set("publish-stencil", true.into())?;
    assert_eq!(
        frame()?,
        ([green, blue, red], [2, 2]),
        "requesting MSAA keeps published stencil valid",
    );
    Ok(())
}

#[test]
fn ordered_skybox_draws_into_shared_capture_depth_and_stencil() -> TestResult {
    use capture_input_ui::CaptureSkyboxPassDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_input.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CaptureSkyboxPassDemo")?;
    let mut app = CaptureSkyboxPassDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing skybox demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mrt = std::cell::Cell::new(0);
    let discards = std::cell::Cell::new(0);
    let mut frame = || -> TestResult<[[u8; 4]; 3]> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        mrt.set(gpu.scene_draw_stats().scene_capture_mrt_passes);
        discards.set(gpu.scene_draw_stats().scene_capture_depth_discards);
        Ok([60, 120, 199].map(|x| {
            let at = (image.size[0] as usize * 58 + x) * 4;
            std::array::from_fn(|channel| image.rgba[at + channel])
        }))
    };
    let [black, green] = [[0, 0, 0, 255], [0, 255, 0, 255]];
    let late = frame()?;
    assert_eq!(
        discards.get(),
        1,
        "the last sky pass can discard hardware depth"
    );
    assert_eq!(late[1], green, "late sky preserves opaque geometry");
    assert!(late[0][2] > 100 && late[2][2] > 100, "{late:?}");
    assert_eq!(frame()?, late);

    app.set_combine(true);
    dynamic.set("combine", true.into())?;
    assert_eq!(
        frame()?,
        late,
        "sky preserves combined color and depth outputs"
    );
    assert!(mrt.get() > 0, "opaque stages still use MRT");
    assert!(
        discards.get() > 1,
        "publishing sampled depth preserves the store optimization"
    );
    app.set_combine(false);
    dynamic.set("combine", false.into())?;

    app.set_mode(1);
    dynamic.set("mode", 1_i64.into())?;
    assert_eq!(frame()?, late, "sky first and sky last match");

    app.set_mode(2);
    dynamic.set("mode", 2_i64.into())?;
    assert_eq!(frame()?, [black, green, black]);
    app.set_mode(3);
    dynamic.set("mode", 3_i64.into())?;
    assert_eq!(
        frame()?,
        late,
        "automatic sky retains its existing behavior"
    );

    app.set_mode(0);
    app.set_reverse(true);
    app.set_clear_depth(0.75);
    dynamic.set("mode", 0_i64.into())?;
    dynamic.set("reverse", true.into())?;
    dynamic.set("clear-depth", 0.75.into())?;
    let reversed = frame()?;
    assert_eq!(reversed[1], green);
    assert!(reversed[0][2] > 100 && reversed[2][2] > 100);

    app.set_mask_sky(true);
    dynamic.set("mask-sky", true.into())?;
    assert_eq!(frame()?, [black, green, black], "sky respects the stencil");
    app.set_mask_sky(false);
    app.set_clip_sky(true);
    dynamic.set("mask-sky", false.into())?;
    dynamic.set("clip-sky", true.into())?;
    assert_eq!(
        frame()?,
        [reversed[0], green, black],
        "sky respects the scissor"
    );

    app.set_mode(4);
    dynamic.set("mode", 4_i64.into())?;
    let sky_only = frame()?;
    assert!(sky_only[0][2] > 100 && sky_only[1][2] > 100);
    assert_eq!(sky_only[2], black);
    Ok(())
}

#[test]
fn capture_item2d_stage_separates_content_and_tests_shared_depth() -> TestResult {
    use capture_input_ui::CaptureItem2DPassDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_input.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CaptureItem2DPassDemo")?;
    let mut app = CaptureItem2DPassDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing pass demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let updates = std::cell::Cell::new([0; 2]);
    let mut check =
        |mode: &str, overlay, expected_hits, expected_box: &[usize]| -> TestResult<[[u8; 4]; 3]> {
            app.set_content(mode.into());
            app.set_overlay(overlay);
            dynamic.set("content", mode.to_owned().into())?;
            dynamic.set("overlay", overlay.into())?;
            let png = aot.render(&mut gpu)?;
            assert_eq!(png, interpreted.render(&mut other)?);
            let image = xrack_assets::decode_png(png)?;
            let work = gpu.scene_draw_stats();
            updates.set([
                work.transparency_composites,
                work.scene_capture_depth_discards,
            ]);
            let panel = app.get_panel_hit();
            let anchor = app.get_mesh_anchor();
            let Value::Hit3D(other_panel) = dynamic.get("panel-hit")? else {
                return Err("expected an item hit".into());
            };
            assert_eq!(panel.valid, other_panel.valid);
            assert_eq!(panel.object_id, other_panel.object_id);
            assert_eq!(panel.position, other_panel.position);
            assert_eq!(panel.item_position(), other_panel.item_position());
            let Value::SurfaceAnchor3D(other_anchor) = dynamic.get("mesh-anchor")? else {
                return Err("expected a viewport surface anchor".into());
            };
            assert_eq!(anchor.valid, other_anchor.valid);
            assert_eq!(anchor.position, other_anchor.position);
            assert_eq!([panel.valid, anchor.valid], expected_hits);
            check_scene_rectangle(
                [
                    app.get_box_nodes(),
                    app.get_boxed(),
                    app.get_visible_boxed(),
                ],
                [
                    dynamic.get("box-nodes")?,
                    dynamic.get("boxed")?,
                    dynamic.get("visible-boxed")?,
                ],
                expected_box,
                expected_box,
            )?;
            Ok([99, 120, 190].map(|x| {
                let at = (image.size[0] as usize * 58 + x) * 4;
                std::array::from_fn(|channel| image.rgba[at + channel])
            }))
        };
    let black = [0, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let blue = [0, 0, 255, 255];
    assert_eq!(
        check("item2d", false, [true, false], &[0])?,
        [green, green, black]
    );
    let geometry = check("all-3d", false, [false, true], &[1, 2])?;
    assert_eq!(
        updates.get(),
        [1, 2],
        "weighted transparency finishes the capture"
    );
    assert_eq!(geometry[..2], [black, blue]);
    assert!(geometry[2][0] > 100 && geometry[2][1..3] == [0, 0]);
    assert_eq!(
        check("transparent-3d", false, [false, false], &[2])?,
        [black, black, geometry[2]]
    );
    assert_eq!(
        check("all-3d", true, [false, true], &[1, 2])?,
        [green, blue, geometry[2]]
    );
    assert_eq!(
        check("opaque", true, [false, true], &[1])?,
        [green, blue, black]
    );
    Ok(())
}

#[test]
fn xr_surface_anchors_and_instance_references_survive_moves_and_unavailability() -> TestResult {
    use surface_anchor_ui::SurfaceAnchorDemo;
    use xrack_runtime::{Length, Point2D, Point3D, SurfaceAnchor3D};

    const SOURCE: &str = "examples/puzzle3d/surface_anchor.xr";
    let compiled = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&compiled.module)?.create("SurfaceAnchorDemo")?;
    let mut app = SurfaceAnchorDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing anchor demo")?,
    ));
    let mut interpreter = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let dynamic = |name| -> TestResult<SurfaceAnchor3D> {
        let Value::SurfaceAnchor3D(anchor) = live.get(name)? else {
            return Err("expected a surface anchor".into());
        };
        Ok(anchor)
    };
    let same = |a: &SurfaceAnchor3D, b: &SurfaceAnchor3D| {
        assert_eq!(a.valid, b.valid);
        assert_eq!(a.position, b.position);
    };
    let mut draw = |app: &SurfaceAnchorDemo,
                    aot: &mut PreviewScene,
                    interpreter: &mut PreviewScene|
     -> TestResult {
        assert!(aot.render(&mut gpu)? == interpreter.render(&mut live_gpu)?);
        same(&app.get_tracked(), &dynamic("tracked")?);
        same(&app.get_viewport_tracked(), &dynamic("viewport-tracked")?);
        same(&app.get_tracked(), &app.get_viewport_tracked());
        for (name, value) in [
            (
                "resolved-instance",
                Value::from(app.get_resolved_instance()),
            ),
            ("instance-hit", Value::from(app.get_instance_hit())),
            ("instance-ray-hit", Value::from(app.get_instance_ray_hit())),
        ] {
            assert_eq!(live.get(name)?, value, "{name}");
        }
        Ok(())
    };
    draw(&app, &mut aot, &mut interpreter)?;
    assert!(!app.get_anchor().valid);
    let pixel = Point2D::new(Length(140.0), Length(112.0));
    assert!(app.invoke_capture(pixel));
    assert_eq!(
        live.invoke("capture", &[Value::Point2D(pixel)])?,
        Some(Value::Bool(true))
    );
    draw(&app, &mut aot, &mut interpreter)?;
    let saved = app.get_saved_instance();
    assert!(!saved.is_empty());
    assert_eq!(saved, app.get_ray_instance());
    assert_eq!(live.get("saved-instance")?, live.get("ray-instance")?);
    assert!(app.get_resolved_instance().valid);
    assert_eq!(app.get_resolved_instance().instance_index, 0);
    assert_eq!(app.get_instance_hit().instance_index, 0);
    assert_eq!(app.get_instance_ray_hit().instance_index, 0);
    let start = app.get_tracked();
    assert!(start.valid);
    assert!((start.position.x + 1.5).abs() < 1e-5);
    assert!((start.position.z - 0.5).abs() < 1e-5);

    app.invoke_reorder();
    live.invoke("reorder", &[])?;
    draw(&app, &mut aot, &mut interpreter)?;
    same(&app.get_tracked(), &start);
    assert_eq!(app.get_saved_instance(), saved);
    assert_eq!(app.get_ray_instance(), saved);
    assert_eq!(app.get_resolved_instance().instance_index, 1);
    assert_eq!(app.get_instance_hit().instance_index, 1);
    assert_eq!(app.get_instance_ray_hit().instance_index, 1);
    app.invoke_move_blue();
    live.invoke("move-blue", &[])?;
    draw(&app, &mut aot, &mut interpreter)?;
    let moved = app.get_tracked();
    assert!(moved.valid);
    assert!((moved.position.x + 0.65).abs() < 1e-5);
    assert!((moved.position.y - 0.65).abs() < 1e-5);
    assert!((moved.position.z - 0.90).abs() < 1e-5);
    let origin = app.get_resolved_instance().origin;
    assert!((origin.x + 0.65).abs() < 1e-5 && (origin.y - 0.65).abs() < 1e-5);
    assert!(!app.get_instance_hit().valid && !app.get_instance_ray_hit().valid);

    app.set_shown(false);
    live.set("shown", Value::Bool(false))?;
    draw(&app, &mut aot, &mut interpreter)?;
    assert!(!app.get_tracked().valid);
    assert_eq!(app.get_tracked().position, Point3D::default());
    assert!(!app.get_resolved_instance().valid);
    app.set_anchor(app.get_tracked());
    live.set("anchor", Value::SurfaceAnchor3D(dynamic("tracked")?))?;
    app.set_shown(true);
    live.set("shown", Value::Bool(true))?;
    draw(&app, &mut aot, &mut interpreter)?;
    same(&app.get_tracked(), &moved);
    assert!(app.get_resolved_instance().valid);

    app.invoke_remove_blue();
    live.invoke("remove-blue", &[])?;
    draw(&app, &mut aot, &mut interpreter)?;
    assert_eq!(app.get_saved_instance(), saved);
    assert!(!app.get_resolved_instance().valid);
    assert!(!app.get_tracked().valid);
    Ok(())
}

#[test]
fn scene_measurement_uses_surface_hits_and_preserves_world_distances_in_both_backends() -> TestResult
{
    use measure_scene_ui::SceneMeasureDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Length, Point2D, Point3D, PointerButton, PointerEvent};

    const SOURCE: &str = "examples/puzzle3d/measure_scene.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SceneMeasureDemo")?;
    let mut app = SceneMeasureDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &SceneMeasureDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene|
     -> TestResult {
        assert!(aot.render(&mut gpu)? == interpreted.render(&mut live_gpu)?);
        for (name, expected) in [
            ("point-count", Value::Int(app.get_point_count())),
            ("last-point", Value::Point3D(app.get_last_point())),
            ("last-point-valid", Value::Bool(app.get_last_point_valid())),
            ("distance-valid", Value::Bool(app.get_distance_valid())),
            ("segment-length", Value::Float(app.get_segment_length())),
            ("last-angle", Value::Float(app.get_last_angle())),
            ("total-distance", Value::Float(app.get_total_distance())),
            ("edits", Value::Int(app.get_edits())),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        Ok(())
    };
    let point = |(x, y)| Point { x, y };
    let local_pixel = |at: Point| {
        Point2D::new(
            Length(f64::from(at.x) - 16.0),
            Length(f64::from(at.y) - 16.0),
        )
    };
    let mouse = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let finger = PointerContact {
        id: 8,
        event: PointerEvent {
            is_touch: true,
            ..mouse.event
        },
        ..mouse
    };
    let tap = |scene: &mut PreviewScene, contact, at| {
        scene.press_contact(contact, at, false);
        scene.finish_contact(contact, at, true, false);
    };
    let left = point((176.0, 132.0));
    let middle = point((266.0, 116.0));
    let right = point((347.0, 163.0));
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, mouse, point((22.0, 23.0)));
        scene.press_contact(mouse, left, false);
        scene.move_contact(mouse, middle);
        scene.move_contact(mouse, left);
        scene.finish_contact(mouse, left, true, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_edits(), 0);

    let mut hits = Vec::new();
    for (count, (at, name, contact)) in [
        (left, "left", mouse),
        (middle, "center", finger),
        (right, "right", mouse),
    ]
    .into_iter()
    .enumerate()
    {
        let pixel = local_pixel(at);
        let hit = app.invoke_sample_at(pixel);
        let Some(Value::Hit3D(dynamic_hit)) = live.invoke("sample-at", &[Value::Point2D(pixel)])?
        else {
            return Err("expected a surface hit".into());
        };
        assert!(hit.valid && dynamic_hit.valid);
        assert_eq!(hit.object_id, name);
        assert_eq!(hit.position, dynamic_hit.position);
        hits.push(hit.position);
        for scene in [&mut aot, &mut interpreted] {
            tap(scene, contact, at);
        }
        draw(&app, &mut aot, &mut interpreted)?;
        assert_eq!(app.get_last_point(), hit.position);
        assert_eq!(app.get_point_count(), count as i64 + 1);
        if count < 2 {
            assert_eq!(app.get_last_angle(), -1.0);
        }
    }
    let distance = |a: Point3D, b: Point3D| (a.x - b.x).hypot((a.y - b.y).hypot(a.z - b.z));
    let first = distance(hits[0], hits[1]);
    let second = distance(hits[1], hits[2]);
    assert!((app.get_segment_length() - second).abs() < 1e-10);
    assert!((app.get_total_distance() - (first + second)).abs() < 1e-10);
    let across = distance(hits[0], hits[2]);
    let cosine = (first * first + second * second - across * across) / (2.0 * first * second);
    assert!((app.get_last_angle() - cosine.clamp(-1.0, 1.0).acos().to_degrees()).abs() < 1e-8);

    let annotation_nodes = |scene: &PreviewScene| -> TestResult<_> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing view")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing scene model".into());
        };
        Ok(model
            .inspection_nodes()
            .into_iter()
            .filter(|node| {
                node.visible
                    && (node.id.starts_with("point-")
                        || node.id.starts_with("segment-")
                        || matches!(node.id.as_str(), "label" | "trace" | "angle-label"))
            })
            .map(|node| (node.id, node.kind))
            .collect::<Vec<_>>())
    };
    let markers = annotation_nodes(&aot)?;
    assert_eq!(annotation_nodes(&interpreted)?, markers);
    for (id, kind) in [
        ("point-1", "Model3D"),
        ("point-2", "Model3D"),
        ("point-3", "Model3D"),
        ("trace", "Path3D"),
        ("label", "Item2D"),
        ("angle-label", "Item2D"),
    ] {
        assert!(
            markers.iter().any(|(name, ty)| name == id && *ty == kind),
            "{markers:?}"
        );
    }
    assert_eq!(app.invoke_sample_at(local_pixel(right)).object_id, "right");
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, mouse, right);
    }
    let invalid = Point3D::new(f64::NAN, 0.0, 0.0);
    assert!(!app.invoke_add_point(invalid));
    assert_eq!(
        live.invoke("add-point", &[Value::Point3D(invalid)])?,
        Some(Value::Bool(false))
    );
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_edits(), 3);

    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((219.0, 326.0)));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_point_count(), app.get_edits()), (2, 4));
    assert_eq!(app.get_last_angle(), -1.0);
    assert!((app.get_total_distance() - first).abs() < 1e-10);
    assert_eq!(annotation_nodes(&aot)?.len(), 4);

    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((90.0, 326.0)));
        tap(scene, mouse, right);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_measuring());
    assert_eq!((app.get_point_count(), app.get_edits()), (2, 4));
    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((319.0, 326.0)));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_point_count(), app.get_edits()), (0, 5));
    assert_eq!(app.get_total_distance(), 0.0);
    assert!(annotation_nodes(&aot)?.is_empty() && annotation_nodes(&interpreted)?.is_empty());

    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((90.0, 326.0)));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_measuring());
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, mouse, left);
        scene.click(point((90.0, 374.0)));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_following());
    assert_eq!((app.get_point_count(), app.get_edits()), (1, 6));
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, finger, middle);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_point_count(), app.get_edits()), (2, 7));
    assert!(app.get_last_point_valid() && app.get_distance_valid());
    let attached = app.get_last_point();
    assert!(distance(attached, hits[1]) < 1e-6);

    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((246.0, 374.0)));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let followed = app.get_last_point();
    assert!(
        distance(
            followed,
            Point3D::new(attached.x, attached.y + 0.7, attached.z)
        ) < 1e-6
    );
    assert!((app.get_total_distance() - distance(hits[0], followed)).abs() < 1e-10);
    assert_eq!(app.get_edits(), 7);

    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((406.0, 374.0)));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_last_point_valid() && !app.get_distance_valid());
    assert_eq!(app.get_segment_length(), -1.0);
    assert_eq!(annotation_nodes(&aot)?, [("point-1".into(), "Model3D")]);

    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((90.0, 374.0)));
        tap(scene, mouse, right);
    }
    let fourth = Point3D::new(3.0, -0.4, 0.9);
    assert!(app.invoke_add_point(fourth));
    assert_eq!(
        live.invoke("add-point", &[Value::Point3D(fourth)])?,
        Some(Value::Bool(true))
    );
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_point_count(), app.get_edits()), (4, 9));
    assert!(app.get_last_point_valid() && !app.get_distance_valid());
    assert_eq!(app.get_last_angle(), -1.0);
    assert!((app.get_segment_length() - distance(hits[2], fourth)).abs() < 1e-10);
    let markers = annotation_nodes(&aot)?;
    assert_eq!(annotation_nodes(&interpreted)?, markers);
    for id in ["point-1", "point-3", "point-4", "segment-4"] {
        assert!(markers.iter().any(|(name, _)| name == id), "{markers:?}");
    }
    assert_eq!(markers.len(), 4, "{markers:?}");

    for scene in [&mut aot, &mut interpreted] {
        scene.click(point((406.0, 374.0)));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_distance_valid());
    assert!(app.get_last_angle() >= 0.0);
    assert_eq!(app.get_edits(), 9);
    assert!(
        (app.get_total_distance()
            - distance(hits[0], followed)
            - distance(followed, hits[2])
            - distance(hits[2], fourth))
        .abs()
            < 1e-10
    );
    Ok(())
}

#[test]
fn world_plane_drag_follows_primary_and_capture_rays_in_both_backends() -> TestResult {
    use plane_drag_ui::PlaneDragDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Length, Point2D, PointerButton, PointerEvent, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/plane_drag.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("PlaneDragDemo")?;
    let mut app = PlaneDragDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing example")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        let adapter = device.adapter_info();
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}"
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &PlaneDragDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene|
     -> TestResult<_> {
        let generated = aot.render(&mut gpu)?.to_vec();
        let other = interpreted.render(&mut live_gpu)?;
        assert!(
            generated == other,
            "the dragged marker differs across backends"
        );
        assert_eq!(live.get("primary")?, Value::ViewRay3D(app.get_primary()));
        assert_eq!(live.get("input")?, Value::ViewRay3D(app.get_input()));
        assert_eq!(live.get("ground")?, Value::Hit3D(app.get_ground()));
        assert_eq!(
            live.get("primary-units")?,
            Value::Float(app.get_primary_units())
        );
        assert_eq!(
            live.get("input-units")?,
            Value::Float(app.get_input_units())
        );
        assert_eq!(
            live.get("marker-position")?,
            Value::Point3D(app.get_marker_position())
        );
        assert_eq!(live.get("dragging")?, Value::Bool(app.get_dragging()));
        for (name, value) in [
            ("starts", app.get_starts()),
            ("ends", app.get_ends()),
            ("moves", app.get_moves()),
            ("cancels", app.get_cancels()),
        ] {
            assert_eq!(live.get(name)?, Value::Int(value));
        }
        Ok(generated)
    };
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_input().valid && app.get_ground().valid);
    assert_eq!(app.get_primary(), app.get_input());
    assert!(app.get_primary_units() > 0.0);
    assert_eq!(app.get_primary_units(), app.get_input_units());
    let initial = app.get_ground().position;

    for lens in [1, 2] {
        app.set_lens(lens);
        live.set("lens", Value::Int(lens))?;
        draw(&app, &mut aot, &mut interpreted)?;
        assert!(app.get_input().valid && app.get_ground().valid);
        assert!((app.get_ground().position.y).abs() < 1e-6);
        assert!(app.get_primary_units() > 0.0);
        assert_eq!(app.get_primary_units(), app.get_input_units());
    }
    app.set_relay(true);
    live.set("relay", Value::Bool(true))?;
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_input().valid && app.get_ground().valid);
    assert_ne!(app.get_input().origin, app.get_primary().origin);
    assert!(app.get_input_units() > 0.0);
    assert_ne!(app.get_input_units(), app.get_primary_units());
    let relay_distance = 5.0_f64.hypot(5.3_f64.hypot(4.0));
    let relay_pixel = 2.0 * relay_distance * 25.0_f64.to_radians().tan() / 222.0;
    assert!((app.get_input_units() - relay_pixel).abs() < 1e-6);
    assert_ne!(app.get_ground().position, initial);

    let pointer = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let start = Point { x: 236.0, y: 132.0 };
    let end = Point { x: 290.0, y: 159.0 };
    let image = draw(&app, &mut aot, &mut interpreted)?;
    let anchor = app.get_marker_position();
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, start, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    assert_eq!(app.get_starts(), 1);
    assert_eq!(app.get_moves(), 0);
    assert_eq!(app.get_marker_position(), anchor);
    let grabbed = app.get_ground().position;

    for scene in [&mut aot, &mut interpreted] {
        scene.move_contact(pointer, end);
        scene.finish_contact(pointer, end, false, false);
    }
    assert_ne!(draw(&app, &mut aot, &mut interpreted)?, image);
    assert!(!app.get_dragging());
    assert_eq!(
        (app.get_moves(), app.get_ends(), app.get_cancels()),
        (1, 1, 0)
    );
    let hit = app.get_ground().position;
    let moved = app.get_marker_position();
    assert!((moved.x - anchor.x - (hit.x - grabbed.x)).abs() < 1e-6);
    assert!((moved.z - anchor.z - (hit.z - grabbed.z)).abs() < 1e-6);
    assert!((moved.y - anchor.y).abs() < 1e-6);

    app.set_grid_step(0.5);
    live.set("grid-step", Value::Float(0.5))?;
    let parallel_axis = Vector3D::new(0.0, 1.0, 0.0);
    app.set_grid_axis(parallel_axis);
    live.set("grid-axis", Value::Vector3D(parallel_axis))?;
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, start, false);
        scene.move_contact(pointer, end);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    let snapped = app.get_marker_position();
    assert_ne!(snapped, moved);
    for delta in [snapped.x - moved.x, snapped.z - moved.z] {
        assert!((delta * 2.0 - (delta * 2.0).round()).abs() < 1e-6);
    }
    assert!((snapped.y - moved.y).abs() < 1e-6);
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, end, false, true);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_dragging());
    assert_eq!(
        (app.get_starts(), app.get_ends(), app.get_cancels()),
        (2, 1, 1)
    );
    assert_eq!(app.get_marker_position(), moved);

    app.set_crop(true);
    let outside = Point2D::new(Length(31.0), Length(28.0));
    app.set_probe(outside);
    live.set("crop", Value::Bool(true))?;
    live.set("probe", Value::Point2D(outside))?;
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_primary().valid && !app.get_input().valid && !app.get_ground().valid);

    app.set_crop(false);
    live.set("crop", Value::Bool(false))?;
    app.set_axis_mode(1);
    live.set("axis-mode", Value::Int(1))?;
    app.set_max_offset(0.75);
    live.set("max-offset", Value::Float(0.75))?;
    let x_axis = Vector3D::new(5.0, 0.0, 0.0);
    app.set_axis_direction(x_axis);
    live.set("axis-direction", Value::Vector3D(x_axis))?;
    let axis_end = Point {
        x: 370.0,
        y: start.y,
    };
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, start, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    assert_eq!(app.get_marker_position(), moved);
    for scene in [&mut aot, &mut interpreted] {
        scene.move_contact(pointer, axis_end);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let limited = app.get_marker_position();
    assert_eq!(limited.x, moved.x + 0.75);
    assert_eq!((limited.y, limited.z), (moved.y, moved.z));

    let diagonal = Vector3D::new(4.0, 4.0, 0.0);
    app.set_axis_direction(diagonal);
    live.set("axis-direction", Value::Vector3D(diagonal))?;
    app.set_max_offset(4.0);
    live.set("max-offset", Value::Float(4.0))?;
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, axis_end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_dragging());
    assert_eq!(app.get_marker_position(), limited);
    assert_eq!(
        (app.get_starts(), app.get_ends(), app.get_cancels()),
        (3, 2, 1)
    );

    let touch = PointerContact {
        id: 42,
        event: PointerEvent {
            is_touch: true,
            ..pointer.event
        },
        ..pointer
    };
    let diagonal_end = Point { x: 282.0, y: 91.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(touch, start, false);
        scene.move_contact(touch, diagonal_end);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    let stepped = app.get_marker_position();
    assert_ne!(stepped, limited);
    assert_eq!(stepped.z, limited.z);
    let dx = stepped.x - limited.x;
    let dy = stepped.y - limited.y;
    assert!((dx - dy).abs() < 1e-6);
    let steps = dx * std::f64::consts::SQRT_2 * 2.0;
    assert!(steps.abs() < 8.0 && (steps - steps.round()).abs() < 1e-6);
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(touch, diagonal_end, false, true);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_dragging());
    assert_eq!(app.get_marker_position(), limited);
    assert_eq!(
        (app.get_starts(), app.get_ends(), app.get_cancels()),
        (4, 2, 2)
    );

    let sample = Point2D::new(
        Length(f64::from(start.x) - 16.0),
        Length(f64::from(start.y) - 16.0),
    );
    app.set_probe(sample);
    live.set("probe", Value::Point2D(sample))?;
    draw(&app, &mut aot, &mut interpreted)?;
    let end_on = app.get_input().direction;
    for axis in [Vector3D::default(), end_on] {
        app.set_axis_direction(axis);
        live.set("axis-direction", Value::Vector3D(axis))?;
        draw(&app, &mut aot, &mut interpreted)?;
        for scene in [&mut aot, &mut interpreted] {
            scene.press_contact(pointer, start, false);
            scene.finish_contact(pointer, start, false, false);
        }
        draw(&app, &mut aot, &mut interpreted)?;
        assert!(!app.get_dragging());
        assert_eq!(app.get_starts(), 4);
        assert_eq!(app.get_marker_position(), limited);
    }
    Ok(())
}

#[test]
fn rotation_drag_unwraps_snaps_and_recovers_around_the_pivot_in_both_backends() -> TestResult {
    use rotation_drag_ui::RotationDragDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Point3D, PointerButton, PointerEvent, Quaternion3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/rotation_drag.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("RotationDragDemo")?;
    let mut app = RotationDragDemo::new();
    let original = Quaternion3D::from_axis_angle(Vector3D::new(1.0, 0.0, 0.0), 20.0);
    app.set_committed_orientation(original);
    live.set("committed-orientation", Value::Quaternion3D(original))?;
    app.set_angular_step(15.0);
    live.set("angular-step", Value::Float(15.0))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &RotationDragDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene|
     -> TestResult<_> {
        let generated = aot.render(&mut gpu)?.to_vec();
        assert!(generated == interpreted.render(&mut live_gpu)?);
        for (name, value) in [
            ("orientation", Value::Quaternion3D(app.get_orientation())),
            ("delta-degrees", Value::Float(app.get_delta_degrees())),
            ("last-turn", Value::Float(app.get_last_turn())),
            ("dragging", Value::Bool(app.get_dragging())),
            ("starts", Value::Int(app.get_starts())),
            ("changes", Value::Int(app.get_changes())),
            ("commits", Value::Int(app.get_commits())),
            ("cancels", Value::Int(app.get_cancels())),
        ] {
            assert_eq!(live.get(name)?, value, "{name}");
        }
        Ok(generated)
    };

    fn path(scene: &PreviewScene) -> TestResult<(Point, [Point; 4], Point)> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing render frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing rotation viewport")?;
        let camera = xrack_runtime::scene3d::SceneInputView::for_view(view, [420.0, 230.0])
            .ok_or("missing rotation camera")?
            .camera;
        let project = |point| {
            let projected = camera.project(point);
            assert!(projected.inside);
            Point {
                x: projected.point.x.0 as f32 + 16.0,
                y: projected.point.y.0 as f32 + 16.0,
            }
        };
        let points = [
            Point3D::new(1.3, 0.0, 0.0),
            Point3D::new(0.0, 0.0, -1.3),
            Point3D::new(-1.3, 0.0, 0.0),
            Point3D::new(0.0, 0.0, 1.3),
        ];
        let slight = 4.0_f64.to_radians();
        Ok((
            project(Point3D::default()),
            points.map(project),
            project(Point3D::new(1.3 * slight.cos(), 0.0, -1.3 * slight.sin())),
        ))
    }

    let pointer = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let initial_frame = draw(&app, &mut aot, &mut interpreted)?;
    let (center, [east, north, west, south], slight) = path(&aot)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, center, false);
        scene.finish_contact(pointer, center, false, false);
        scene.press_contact(pointer, east, false);
        scene.move_contact(pointer, slight);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_starts(), 1);
    assert!(app.get_dragging());
    assert_eq!(app.get_orientation(), original);
    assert_eq!(app.get_delta_degrees(), 0.0);
    assert_eq!(app.get_changes(), 0);

    for (point, degrees) in [
        (north, 90.0),
        (west, 180.0),
        (south, 270.0),
        (east, 360.0),
        (north, 450.0),
    ] {
        for scene in [&mut aot, &mut interpreted] {
            scene.move_contact(pointer, point);
        }
        draw(&app, &mut aot, &mut interpreted)?;
        assert_eq!(app.get_delta_degrees(), degrees);
        assert_eq!(app.get_committed_orientation(), original);
    }
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, north, false, false);
    }
    assert_ne!(draw(&app, &mut aot, &mut interpreted)?, initial_frame);
    let committed = original.then(Quaternion3D::from_axis_angle(
        Vector3D::new(0.0, 1.0, 0.0),
        450.0,
    ));
    assert_eq!(app.get_committed_orientation(), committed);
    assert!(!app.get_dragging());
    assert_eq!(app.get_last_turn(), 450.0);
    assert_eq!((app.get_changes(), app.get_commits()), (5, 1));

    app.set_orthographic(true);
    live.set("orthographic", Value::Bool(true))?;
    draw(&app, &mut aot, &mut interpreted)?;
    let (center, [east, north, west, south], _) = path(&aot)?;
    let touch = PointerContact {
        id: 11,
        event: PointerEvent {
            is_touch: true,
            ..pointer.event
        },
        ..pointer
    };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(touch, east, false);
    }
    for (point, degrees) in [(north, 90.0), (center, 90.0), (west, 90.0), (south, 180.0)] {
        for scene in [&mut aot, &mut interpreted] {
            scene.move_contact(touch, point);
        }
        draw(&app, &mut aot, &mut interpreted)?;
        assert_eq!(app.get_delta_degrees(), degrees);
    }
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(touch, south, false, true);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_orientation(), committed);
    assert_eq!(app.get_delta_degrees(), 0.0);
    assert_eq!(
        (app.get_starts(), app.get_commits(), app.get_cancels()),
        (2, 1, 1)
    );
    Ok(())
}

#[test]
fn scale_drag_limits_uniform_and_rotated_local_axis_motion_in_both_backends() -> TestResult {
    use scale_drag_ui::ScaleDragDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Point3D, PointerButton, PointerEvent, Quaternion3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/scale_drag.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("ScaleDragDemo")?;
    let mut app = ScaleDragDemo::new();
    app.set_front(true);
    live.set("front", Value::Bool(true))?;
    app.set_factor_step(0.25);
    live.set("factor-step", Value::Float(0.25))?;
    app.set_max_factor(1.65);
    live.set("max-factor", Value::Float(1.65))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &ScaleDragDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene|
     -> TestResult<_> {
        let generated = aot.render(&mut gpu)?.to_vec();
        assert!(generated == interpreted.render(&mut live_gpu)?);
        for (name, value) in [
            ("scale-value", Value::Vector3D(app.get_scale_value())),
            ("factor", Value::Float(app.get_factor())),
            ("last-factor", Value::Float(app.get_last_factor())),
            ("dragging", Value::Bool(app.get_dragging())),
            ("starts", Value::Int(app.get_starts())),
            ("changes", Value::Int(app.get_changes())),
            ("commits", Value::Int(app.get_commits())),
            ("cancels", Value::Int(app.get_cancels())),
        ] {
            assert_eq!(live.get(name)?, value, "{name}");
        }
        Ok(generated)
    };

    let pointer = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let initial_frame = draw(&app, &mut aot, &mut interpreted)?;
    let camera = {
        let (root, _, _) = aot.inspect_frame().ok_or("missing render frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing scale viewport")?;
        xrack_runtime::scene3d::SceneInputView::for_view(view, [420.0, 230.0])
            .ok_or("missing scale camera")?
            .camera
    };
    let point = |x, y| {
        let projected = camera.project(Point3D::new(x, y, 0.0));
        assert!(projected.inside);
        Point {
            x: projected.point.x.0 as f32 + 16.0,
            y: projected.point.y.0 as f32 + 16.0,
        }
    };
    let pivot = point(0.0, 0.0);
    let start = point(1.0, 0.0);
    let original = app.get_committed_scale();
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, pivot, false);
        scene.finish_contact(pointer, pivot, false, false);
        scene.press_contact(pointer, start, false);
        scene.move_contact(pointer, point(1.08, 0.0));
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    assert_eq!(app.get_starts(), 1);
    assert_eq!(app.get_changes(), 0);
    assert_eq!(app.get_scale_value(), original);

    for scene in [&mut aot, &mut interpreted] {
        scene.move_contact(pointer, point(1.54, 0.0));
    }
    assert_ne!(draw(&app, &mut aot, &mut interpreted)?, initial_frame);
    assert_eq!(app.get_factor(), 1.5);
    assert_eq!(app.get_committed_scale(), original);
    assert_eq!(
        app.get_scale_value(),
        Vector3D::new(original.x * 1.5, original.y * 1.5, original.z * 1.5)
    );

    app.set_mode_index(1);
    live.set("mode-index", Value::Int(1))?;
    app.set_max_factor(2.25);
    live.set("max-factor", Value::Float(2.25))?;
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.move_contact(pointer, point(2.0, 0.0));
        scene.finish_contact(pointer, point(2.0, 0.0), false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let committed = Vector3D::new(original.x * 1.65, original.y * 1.65, original.z * 1.65);
    assert_eq!(app.get_committed_scale(), committed);
    assert_eq!(app.get_last_factor(), 1.65);
    assert_eq!((app.get_changes(), app.get_commits()), (2, 1));

    let mirrored = Vector3D::new(-committed.x, committed.y, committed.z);
    let turned = Quaternion3D::from_axis_angle(Vector3D::new(0.0, 0.0, 1.0), 90.0);
    app.set_committed_scale(mirrored);
    live.set("committed-scale", Value::Vector3D(mirrored))?;
    app.set_shape_orientation(turned);
    live.set("shape-orientation", Value::Quaternion3D(turned))?;
    draw(&app, &mut aot, &mut interpreted)?;
    let touch = PointerContact {
        id: 21,
        event: PointerEvent {
            is_touch: true,
            ..pointer.event
        },
        ..pointer
    };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(touch, point(0.0, -1.0), false);
    }
    for (point, factor) in [(point(0.2, -1.55), 1.5), (point(0.0, 0.4), 0.25)] {
        for scene in [&mut aot, &mut interpreted] {
            scene.move_contact(touch, point);
        }
        draw(&app, &mut aot, &mut interpreted)?;
        assert_eq!(app.get_factor(), factor);
        assert_eq!(
            app.get_scale_value(),
            Vector3D::new(mirrored.x * factor, mirrored.y, mirrored.z)
        );
    }
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(touch, pivot, false, true);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_scale_value(), mirrored);
    assert_eq!(app.get_factor(), 1.0);
    assert_eq!(
        (app.get_starts(), app.get_commits(), app.get_cancels()),
        (2, 1, 1)
    );

    app.set_mode_index(3);
    live.set("mode-index", Value::Int(3))?;
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, start, false);
        scene.move_contact(pointer, point(2.0, 0.0));
        scene.finish_contact(pointer, start, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_starts(), 2);
    assert_eq!(app.get_scale_value(), mirrored);
    Ok(())
}

#[test]
fn gizmo_picks_handles_and_preserves_a_shared_pose_in_both_backends() -> TestResult {
    use gizmo3d_ui::GizmoDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Point3D, PointerButton, PointerEvent, Quaternion3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/gizmo3d.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("GizmoDemo")?;
    let mut app = GizmoDemo::new();
    app.set_front(true);
    live.set("front", Value::Bool(true))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &GizmoDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene|
     -> TestResult<_> {
        let generated = aot.render(&mut gpu)?.to_vec();
        assert!(generated == interpreted.render(&mut live_gpu)?);
        for (name, value) in [
            ("object-position", Value::Point3D(app.get_object_position())),
            (
                "object-orientation",
                Value::Quaternion3D(app.get_object_orientation()),
            ),
            ("object-scale", Value::Vector3D(app.get_object_scale())),
            ("dragging", Value::Bool(app.get_dragging())),
            ("handle", Value::String(app.get_handle().into())),
            ("starts", Value::Int(app.get_starts())),
            ("commits", Value::Int(app.get_commits())),
            ("cancels", Value::Int(app.get_cancels())),
            ("scene-clicks", Value::Int(app.get_scene_clicks())),
            ("selected", Value::String(app.get_selected().into())),
        ] {
            assert_eq!(live.get(name)?, value, "{name}");
        }
        Ok(generated)
    };
    let initial_frame = draw(&app, &mut aot, &mut interpreted)?;
    let camera_for = |scene: &PreviewScene| -> TestResult<_> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing render frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing gizmo viewport")?;
        Ok(
            xrack_runtime::scene3d::SceneInputView::for_view(view, [468.0, 264.0])
                .ok_or("missing gizmo camera")?
                .camera,
        )
    };
    let camera = camera_for(&aot)?;
    let project = |camera: &xrack_runtime::scene3d::SceneCamera, x, y, z| {
        let sample = camera.project(Point3D::new(x, y, z));
        assert!(sample.inside);
        Point {
            x: sample.point.x.0 as f32 + 16.0,
            y: sample.point.y.0 as f32 + 16.0,
        }
    };
    let point = |x, y, z| project(&camera, x, y, z);
    let pointer = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let original_scale = app.get_object_scale();

    let miss = point(-2.0, 1.5, 0.0);
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, miss, false);
        scene.finish_contact(pointer, miss, true, false);
        scene.press_contact(pointer, point(1.4, 0.0, 0.0), false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_starts(), 1);
    assert_eq!(app.get_selected(), "reference");
    assert_eq!(app.get_scene_clicks(), 1);
    assert!(app.get_dragging());
    assert_eq!(app.get_handle(), "gizmo/x");
    let translated = point(1.9, -1.3, 0.0);

    app.set_tool(1);
    live.set("tool", Value::Int(1))?;
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.move_contact(pointer, translated);
        scene.finish_contact(pointer, translated, false, false);
    }
    assert_ne!(draw(&app, &mut aot, &mut interpreted)?, initial_frame);
    assert_eq!(app.get_object_position(), Point3D::new(0.5, 0.0, 0.0));
    assert_eq!(app.get_object_orientation(), Quaternion3D::IDENTITY);
    assert_eq!(app.get_object_scale(), original_scale);
    assert_eq!(app.get_commits(), 1);

    let ring = 1.4 * 0.95 * std::f64::consts::FRAC_1_SQRT_2;
    let start = point(0.5 + ring, ring, 0.0);
    let end = point(0.5 - ring, ring, 0.0);
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, start, false);
        scene.move_contact(pointer, end);
        scene.finish_contact(pointer, end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let turned = Quaternion3D::from_axis_angle(Vector3D::new(0.0, 0.0, 1.0), 90.0);
    assert_eq!(app.get_handle(), "gizmo/z");
    assert_eq!(app.get_object_orientation(), turned);
    assert_eq!(app.get_commits(), 2);

    app.set_tool(2);
    live.set("tool", Value::Int(2))?;
    draw(&app, &mut aot, &mut interpreted)?;
    let touch = PointerContact {
        id: 16,
        event: PointerEvent {
            is_touch: true,
            ..pointer.event
        },
        ..pointer
    };
    let bigger = point(0.5, 2.1, 0.0);
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(touch, point(0.5, 1.4, 0.0), false);
        scene.move_contact(touch, bigger);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    assert_eq!(app.get_handle(), "gizmo/x");
    assert_eq!(
        app.get_object_scale(),
        Vector3D::new(original_scale.x * 1.5, original_scale.y, original_scale.z)
    );
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(touch, bigger, false, true);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_object_scale(), original_scale);
    assert_eq!(app.get_cancels(), 1);

    let diagonal = 0.61 * 1.4;
    let uniform_start = point(0.5 - diagonal, diagonal, diagonal);
    let uniform_end = point(0.5 - diagonal * 1.25, diagonal * 1.25, diagonal);
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, uniform_start, false);
        scene.move_contact(pointer, uniform_end);
        scene.finish_contact(pointer, uniform_end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_handle(), "gizmo/uniform");
    assert_eq!(
        app.get_object_scale(),
        Vector3D::new(
            original_scale.x * 1.25,
            original_scale.y * 1.25,
            original_scale.z * 1.25
        )
    );
    assert_eq!(app.get_object_position(), Point3D::new(0.5, 0.0, 0.0));
    assert_eq!(app.get_object_orientation(), turned);
    assert_eq!(
        (app.get_starts(), app.get_commits(), app.get_cancels()),
        (4, 3, 1)
    );
    assert_eq!(app.get_scene_clicks(), 1);
    for scene in [&mut aot, &mut interpreted] {
        scene.wheel(miss, Point { x: 0.0, y: 40.0 }, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_far_camera());
    assert_eq!(live.get("far-camera")?, Value::Bool(true));

    app.set_far_camera(false);
    live.set("far-camera", Value::Bool(false))?;
    app.set_tool(0);
    live.set("tool", Value::Int(0))?;
    app.set_local_axes(true);
    live.set("local-axes", Value::Bool(true))?;
    draw(&app, &mut aot, &mut interpreted)?;

    let pad = 0.48 * 1.4;
    let near_position = |actual: Point3D, expected: Point3D| {
        assert!(
            (actual.x - expected.x).abs() < 1e-10,
            "{actual:?} != {expected:?}"
        );
        assert!(
            (actual.y - expected.y).abs() < 1e-10,
            "{actual:?} != {expected:?}"
        );
        assert!(
            (actual.z - expected.z).abs() < 1e-10,
            "{actual:?} != {expected:?}"
        );
    };
    let local_xy = point(0.5 - pad, pad, 0.0);
    let target = point(0.5 - pad + 0.42, pad - 0.32, 0.0);
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(touch, local_xy, false);
        scene.move_contact(touch, target);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    assert_eq!(app.get_handle(), "gizmo/xy");
    near_position(app.get_object_position(), Point3D::new(1.0, -0.25, 0.0));

    app.set_plane_handles(false);
    live.set("plane-handles", Value::Bool(false))?;
    app.set_tool(1);
    live.set("tool", Value::Int(1))?;
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(touch, target, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let origin = app.get_object_position();
    near_position(origin, Point3D::new(1.0, -0.25, 0.0));
    assert_eq!(app.get_object_orientation(), turned);
    assert_eq!(app.get_commits(), 4);

    app.set_tool(0);
    live.set("tool", Value::Int(0))?;
    draw(&app, &mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        let disabled_pad = point(origin.x - pad, origin.y + pad, 0.0);
        scene.press_contact(pointer, disabled_pad, false);
        scene.finish_contact(pointer, disabled_pad, true, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_scene_clicks(), 2);
    assert_eq!(app.get_starts(), 5);

    app.set_front(false);
    live.set("front", Value::Bool(false))?;
    app.set_local_axes(false);
    live.set("local-axes", Value::Bool(false))?;
    app.set_plane_handles(true);
    live.set("plane-handles", Value::Bool(true))?;
    draw(&app, &mut aot, &mut interpreted)?;

    let camera = camera_for(&aot)?;
    for (handle, start, end, snapped) in [
        (
            "gizmo/xz",
            (origin.x + pad, origin.y, pad),
            (origin.x + pad + 0.42, origin.y, pad + 0.30),
            Point3D::new(origin.x + 0.5, origin.y, 0.25),
        ),
        (
            "gizmo/yz",
            (origin.x, origin.y + pad, pad),
            (origin.x, origin.y + pad + 0.42, pad + 0.30),
            Point3D::new(origin.x, origin.y + 0.5, 0.25),
        ),
    ] {
        let start = project(&camera, start.0, start.1, start.2);
        let end = project(&camera, end.0, end.1, end.2);
        for scene in [&mut aot, &mut interpreted] {
            scene.press_contact(pointer, start, false);
            scene.move_contact(pointer, end);
        }
        draw(&app, &mut aot, &mut interpreted)?;
        assert_eq!(app.get_handle(), handle);
        assert!(app.get_dragging());
        near_position(app.get_object_position(), snapped);
        for scene in [&mut aot, &mut interpreted] {
            scene.finish_contact(pointer, end, false, true);
        }
        draw(&app, &mut aot, &mut interpreted)?;
        assert_eq!(app.get_object_position(), origin);
    }
    assert_eq!(
        (app.get_starts(), app.get_commits(), app.get_cancels()),
        (7, 4, 3)
    );
    Ok(())
}

#[test]
fn pixel_sized_gizmo_retains_size_and_pickability_when_the_camera_zooms() -> TestResult {
    use gizmo3d_ui::GizmoDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Point3D, PointerButton, PointerEvent, scene3d::SceneInputView};

    const SOURCE: &str = "examples/puzzle3d/gizmo3d.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("GizmoDemo")?;
    let mut app = GizmoDemo::new();
    app.set_screen_sized(true);
    live.set("screen-sized", Value::Bool(true))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult {
        // A published viewport camera supplies the scale for the next scene.
        aot.render_animated(&mut gpu)?;
        interpreted.render_animated(&mut live_gpu)?;
        assert!(aot.render_animated(&mut gpu)? == interpreted.render_animated(&mut live_gpu)?);
        Ok(())
    };
    let projected_tip = |scene: &PreviewScene| -> TestResult<(f64, Point)> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing gizmo scene".into());
        };
        let camera = SceneInputView::for_view(view, [468.0, 264.0])
            .ok_or("missing camera")?
            .camera;
        let origin = camera.project(Point3D::default()).point;
        let world_tip = model
            .map_position("gizmo/x", "", Point3D::default())
            .ok_or("missing X tip")?;
        let tip = camera.project(world_tip).point;
        Ok((
            (tip.x.0 - origin.x.0).hypot(tip.y.0 - origin.y.0),
            Point {
                x: tip.x.0 as f32 + 16.0,
                y: tip.y.0 as f32 + 16.0,
            },
        ))
    };
    let pointer = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    for front in [false, true] {
        app.set_front(front);
        live.set("front", Value::Bool(front))?;
        app.set_far_camera(false);
        live.set("far-camera", Value::Bool(false))?;
        draw(&mut aot, &mut interpreted)?;
        let near_units = app.get_units_per_pixel();
        let (near_span, _) = projected_tip(&aot)?;
        assert!(near_units > 0.0 && near_span > 40.0);
        assert_eq!(live.get("units-per-pixel")?, Value::Float(near_units));
        if front {
            assert!((near_span - 64.0).abs() < 0.01);
        }

        app.set_far_camera(true);
        live.set("far-camera", Value::Bool(true))?;
        draw(&mut aot, &mut interpreted)?;
        let far_units = app.get_units_per_pixel();
        let (far_span, far_tip) = projected_tip(&aot)?;
        assert_eq!(live.get("units-per-pixel")?, Value::Float(far_units));
        assert!((1.6 * near_units - far_units).abs() < 1e-6);
        assert!(
            (far_span - near_span).abs() < 0.01,
            "{near_span} vs {far_span}"
        );
        assert!(aot.next_frame_delay().is_none());
        assert!(interpreted.next_frame_delay().is_none());
        for scene in [&mut aot, &mut interpreted] {
            scene.press_contact(pointer, far_tip, false);
        }
        draw(&mut aot, &mut interpreted)?;
        assert!(app.get_dragging());
        assert_eq!(live.get("dragging")?, Value::Bool(true));
        assert_eq!(app.get_handle(), "gizmo/x");
        for scene in [&mut aot, &mut interpreted] {
            scene.finish_contact(pointer, far_tip, false, true);
        }
        draw(&mut aot, &mut interpreted)?;
        assert!(!app.get_dragging());
    }
    Ok(())
}

#[test]
fn stable_node_queries_keep_the_intended_target_across_moves_and_removal() -> TestResult {
    use scene_selection_ui::StableNodePickingDemo;

    const SOURCE: &str = "examples/puzzle3d/scene_selection.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("StableNodePickingDemo")?;
    let mut app = StableNodePickingDemo::new();
    assert!(app.get_fixed_reference().is_empty());
    assert_eq!(dynamic.get("fixed-reference")?, Value::from(String::new()));
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing node picking demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut render = |app: &StableNodePickingDemo| -> TestResult {
        let frame = aot.render(&mut gpu)?;
        assert!(
            frame == interpreted.render(&mut other)?,
            "node picking frames differ"
        );
        for (name, hit) in [
            ("nearest", app.get_nearest()),
            ("fixed-hit", app.get_fixed_hit()),
            ("record-hit", app.get_record_hit()),
            ("record-ray", app.get_record_ray()),
            ("record-nearest", app.get_record_nearest()),
        ] {
            assert_eq!(dynamic.get(name)?, Value::from(hit), "{name}");
        }
        for (name, hits) in [
            ("filtered", app.get_filtered()),
            ("filtered-ray", app.get_filtered_ray()),
        ] {
            let Value::Hit3DList(other_hits) = dynamic.get(name)? else {
                return Err(format!("{name} did not return hits").into());
            };
            assert_eq!(other_hits.snapshot(), hits, "{name}");
        }
        Ok(())
    };

    render(&app)?;
    assert_eq!(app.get_nearest().object_id, "cover");
    assert_eq!(app.get_fixed_hit().object_id, "target");
    assert!(!app.get_fixed_reference().is_empty());
    assert!(!app.get_record_hit().valid);

    app.invoke_save_targets();
    dynamic.invoke("save-targets", &[])?;
    render(&app)?;
    assert_eq!(app.get_saved_fixed(), app.get_fixed_reference());
    assert_ne!(app.get_saved_record(), app.get_saved_fixed());
    assert_eq!(dynamic.get("saved-fixed")?, dynamic.get("fixed-reference")?);
    assert_ne!(dynamic.get("saved-record")?, dynamic.get("saved-fixed")?);
    assert_eq!(app.get_record_row(), 1);
    let fixed = app.get_fixed_row();
    assert!(fixed > 1);
    assert_eq!(app.get_record_hit().row_index, 1);
    assert_eq!(app.get_record_ray().row_index, 1);
    let surface = app.get_record_nearest();
    assert!(surface.valid && (surface.position.z + 0.95).abs() < 0.001);
    for hits in [app.get_filtered(), app.get_filtered_ray()] {
        assert_eq!(
            hits.iter().map(|hit| hit.row_index).collect::<Vec<_>>(),
            [fixed, 1]
        );
        assert!(hits[0].distance < hits[1].distance);
    }

    let saved_record = app.get_saved_record();
    app.invoke_reorder_target();
    dynamic.invoke("reorder-target", &[])?;
    render(&app)?;
    assert_eq!(app.get_saved_record(), saved_record);
    assert_eq!(app.get_record_row(), 0);
    assert_eq!(app.get_record_hit().row_index, 0);
    assert_eq!(app.get_record_ray().row_index, 0);
    assert_eq!(app.get_record_nearest().row_index, 0);

    app.set_show_model_layer(false);
    dynamic.set("show-model-layer", false.into())?;
    render(&app)?;
    assert_eq!(app.get_fixed_reference(), app.get_saved_fixed());
    assert!(!app.get_fixed_hit().valid);
    assert_eq!(app.get_filtered().len(), 1);
    assert_eq!(app.get_filtered_ray().len(), 1);
    app.set_show_model_layer(true);
    dynamic.set("show-model-layer", true.into())?;
    app.set_show_fixed(false);
    dynamic.set("show-fixed", false.into())?;
    render(&app)?;
    assert!(app.get_fixed_reference().is_empty());
    assert_eq!(dynamic.get("fixed-reference")?, Value::from(String::new()));
    assert_eq!(app.get_filtered().len(), 1);

    app.set_show_fixed(true);
    dynamic.set("show-fixed", true.into())?;
    app.invoke_remove_target();
    dynamic.invoke("remove-target", &[])?;
    render(&app)?;
    assert_eq!(app.get_fixed_reference(), app.get_saved_fixed());
    assert_eq!(app.get_record_row(), -1);
    assert!(
        !app.get_record_hit().valid
            && !app.get_record_ray().valid
            && !app.get_record_nearest().valid
    );
    let remaining = app.get_filtered();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].row_index, app.get_fixed_row());
    assert_eq!(app.get_filtered_ray().len(), 1);
    assert_eq!(app.get_nearest().object_id, "cover");
    Ok(())
}

#[test]
fn scene_selection_previews_modifiers_and_keeps_references_after_reorder_in_both_backends()
-> TestResult {
    use scene_selection_ui::SceneSelectionDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{KeyModifiers, Length, Point2D, PointerButton, PointerEvent};

    const SOURCE: &str = "examples/puzzle3d/scene_selection.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SceneSelectionDemo")?;
    let app = SceneSelectionDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let resolve = |scene: &PreviewScene, references: &[String]| -> TestResult<Vec<i64>> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing prepared scene model".into());
        };
        Ok(references
            .iter()
            .map(|reference| model.resolve_node(reference))
            .collect())
    };
    let interpreted_list = |name| -> TestResult<Vec<String>> {
        match live.get(name)? {
            Value::StringList(rows) => Ok(rows),
            Value::StringModel(rows) => Ok(rows.snapshot()),
            _ => Err("expected a list of stable node references".into()),
        }
    };
    let mut draw = |aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene,
                    committed: &[i64],
                    preview: &[i64]|
     -> TestResult<Vec<u8>> {
        let frame = aot.render(&mut gpu)?.to_vec();
        assert!(frame == interpreted.render(&mut live_gpu)?);
        assert_eq!(resolve(aot, &app.get_selected())?, committed);
        assert_eq!(
            resolve(interpreted, &interpreted_list("selected")?)?,
            committed
        );
        assert_eq!(resolve(aot, &app.get_preview_selected())?, preview);
        assert_eq!(
            resolve(interpreted, &interpreted_list("preview-selected")?)?,
            preview
        );
        assert_eq!(
            live.get("marquee-active")?,
            Value::Bool(app.get_marquee_active())
        );
        assert_eq!(live.get("commits")?, Value::Int(app.get_commits()));
        assert_eq!(live.get("cancels")?, Value::Int(app.get_cancels()));
        assert_eq!(live.get("first-row")?, Value::Int(app.get_first_row()));
        Ok(frame)
    };
    let pointer = |modifiers| PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            modifiers,
            ..Default::default()
        },
    };
    let object_pixels = |frame: &[u8]| -> TestResult<[[u8; 4]; 4]> {
        let image = xrack_assets::decode_png(frame)?;
        Ok(
            [(159, 132), (250, 132), (250, 101), (341, 132)].map(|(x, y)| {
                let start = 4 * (y * image.size[0] as usize + x);
                [
                    image.rgba[start],
                    image.rgba[start + 1],
                    image.rgba[start + 2],
                    image.rgba[start + 3],
                ]
            }),
        )
    };
    let unselected = object_pixels(&draw(&mut aot, &mut interpreted, &[], &[])?)?;
    let amber = Point { x: 159.0, y: 132.0 };
    let plain = pointer(KeyModifiers::default());
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(plain, amber, false);
        scene.finish_contact(plain, amber, true, false);
    }
    let initial = draw(&mut aot, &mut interpreted, &[0], &[0])?;
    let one = object_pixels(&initial)?;
    assert_ne!(one[0], unselected[0]);
    assert_eq!(&one[1..], &unselected[1..]);
    assert_eq!(app.get_first_row(), 0);

    let additive = pointer(KeyModifiers {
        shift: true,
        ..Default::default()
    });
    // Reverse the drag: the center overlaps two rows, and the right sphere has no name.
    let start = Point { x: 360.0, y: 171.0 };
    let end = Point { x: 225.0, y: 92.0 };
    for cancel in [true, false] {
        for scene in [&mut aot, &mut interpreted] {
            scene.press_contact(additive, start, false);
            scene.move_contact(additive, end);
        }
        assert_ne!(
            draw(&mut aot, &mut interpreted, &[0], &[0, 1, 2, 3])?,
            initial
        );
        assert!(app.get_marquee_active());
        for scene in [&mut aot, &mut interpreted] {
            scene.finish_contact(additive, end, false, cancel);
        }
        let expected: &[i64] = if cancel { &[0] } else { &[0, 1, 2, 3] };
        let committed = draw(&mut aot, &mut interpreted, expected, expected)?;
        let pixels = object_pixels(&committed)?;
        if cancel {
            assert_eq!(pixels, one);
        } else {
            for (selected, before) in pixels.into_iter().zip(unselected) {
                assert_ne!(selected, before);
            }
        }
        assert!(!app.get_marquee_active());
    }

    let toggle = pointer(KeyModifiers {
        primary: true,
        ..Default::default()
    });
    let center = Point { x: 250.0, y: 132.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(toggle, center, false);
        scene.finish_contact(toggle, center, true, false);
    }
    draw(&mut aot, &mut interpreted, &[0, 2, 3], &[0, 2, 3])?;
    let subtract = pointer(KeyModifiers {
        alt: true,
        ..Default::default()
    });
    let anonymous = Point { x: 341.0, y: 132.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(subtract, anonymous, false);
        scene.finish_contact(subtract, anonymous, true, false);
    }
    let before_reorder = object_pixels(&draw(&mut aot, &mut interpreted, &[0, 2], &[0, 2])?)?;
    assert_ne!(before_reorder[0], unselected[0]);
    assert_eq!(before_reorder[1], unselected[1]);
    assert_ne!(before_reorder[2], unselected[2]);
    assert_eq!(before_reorder[3], unselected[3]);
    let authored_refs = app.get_selected();
    let preview_refs = interpreted_list("selected")?;

    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 172.0, y: 286.0 });
    }
    let after_reorder = object_pixels(&draw(&mut aot, &mut interpreted, &[3, 1], &[3, 1])?)?;
    assert_eq!(before_reorder, after_reorder);
    assert_eq!(app.get_selected(), authored_refs);
    assert_eq!(interpreted_list("selected")?, preview_refs);
    assert_eq!(app.get_first_row(), 3);
    assert_eq!((app.get_commits(), app.get_cancels()), (4, 1));

    let with_invalid_and_duplicate = |mut nodes: Vec<String>| {
        nodes.push(nodes[0].clone());
        nodes.push("missing-node".into());
        nodes
    };
    let mut authored = app.as_weak().upgrade().ok_or("missing demo")?;
    authored.set_selected(with_invalid_and_duplicate(authored_refs));
    live.set(
        "selected",
        Value::StringList(with_invalid_and_duplicate(preview_refs)),
    )?;
    let rows = &[3, 1, 3, -1];
    let unchanged = object_pixels(&draw(&mut aot, &mut interpreted, rows, rows)?)?;
    assert_eq!(unchanged, after_reorder);
    authored.set_legacy_selected("teal".into());
    live.set("legacy-selected", Value::String("teal".into()))?;
    let combined = object_pixels(&draw(&mut aot, &mut interpreted, rows, rows)?)?;
    assert_eq!(
        [combined[0], combined[2], combined[3]],
        [unchanged[0], unchanged[2], unchanged[3]]
    );
    assert_ne!(combined[1], unchanged[1]);

    let local = |x, y| Point2D::new(Length(x), Length(y));
    let mut assert_visible_rows = |start, end, expected: &[i64]| -> TestResult {
        assert_eq!(authored.invoke_visible_rows(start, end), expected);
        let actual = match live.invoke(
            "visible-rows",
            &[Value::Point2D(start), Value::Point2D(end)],
        )? {
            Some(Value::IntModel(rows)) => rows.snapshot(),
            Some(Value::IntList(rows)) => rows,
            _ => return Err("expected visible selection rows".into()),
        };
        assert_eq!(actual, expected);
        Ok(())
    };
    assert_visible_rows(local(240.0, 122.0), local(228.0, 110.0), &[0])?;
    assert_visible_rows(local(230.0, 84.0), local(238.0, 88.0), &[1])?;
    assert_visible_rows(local(230.0, 116.0), local(230.0, 120.0), &[])?;
    assert_visible_rows(local(f64::NAN, 116.0), local(250.0, 120.0), &[])?;
    assert_visible_rows(local(-10.0, -10.0), local(-1.0, -1.0), &[])?;

    let tight_start = Point { x: 244.0, y: 126.0 };
    let tight_end = Point { x: 256.0, y: 138.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 78.0, y: 341.0 });
    }
    draw(&mut aot, &mut interpreted, rows, rows)?;
    assert!(app.get_visible_only());
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(plain, tight_start, false);
        scene.move_contact(plain, tight_end);
    }
    draw(&mut aot, &mut interpreted, rows, &[0])?;
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(plain, tight_end, false, false);
    }
    draw(&mut aot, &mut interpreted, &[0], &[0])?;
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 225.0, y: 341.0 });
    }
    draw(&mut aot, &mut interpreted, &[0], &[0])?;
    assert!(app.get_show_occluder());
    assert_visible_rows(local(228.0, 110.0), local(240.0, 122.0), &[])?;
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(plain, tight_end, false);
        scene.move_contact(plain, tight_start);
        scene.finish_contact(plain, tight_start, false, false);
    }
    draw(&mut aot, &mut interpreted, &[], &[])?;
    Ok(())
}

#[test]
fn group_gizmo_transforms_selected_mirrored_members_and_restores_cancelled_edits() -> TestResult {
    use group_gizmo3d_ui::GroupGizmoDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Point3D, PointerButton, PointerEvent, Quaternion3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/group_gizmo3d.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("GroupGizmoDemo")?;
    let mut app = GroupGizmoDemo::new();
    app.set_history_limit(2);
    live.set("history-limit", Value::Int(2))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &GroupGizmoDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene|
     -> TestResult {
        assert!(aot.render(&mut gpu)? == interpreted.render(&mut live_gpu)?);
        for (name, pose) in [
            ("left-pose", app.get_left_pose()),
            ("right-pose", app.get_right_pose()),
            ("anchor-pose", app.get_anchor_pose()),
        ] {
            let Value::Record(record) = live.get(name)? else {
                return Err(format!("missing {name} record").into());
            };
            assert_eq!(
                record.field("position"),
                Some(&Value::Point3D(pose.position))
            );
            assert_eq!(
                record.field("orientation"),
                Some(&Value::Quaternion3D(pose.orientation))
            );
            assert_eq!(record.field("scale"), Some(&Value::Vector3D(pose.scale)));
        }
        assert_eq!(
            live.get("group-pivot")?,
            Value::Point3D(app.get_group_pivot())
        );
        assert_eq!(live.get("dragging")?, Value::Bool(app.get_dragging()));
        assert_eq!(live.get("commits")?, Value::Int(app.get_commits()));
        assert_eq!(live.get("cancels")?, Value::Int(app.get_cancels()));
        assert_eq!(live.get("can-undo")?, Value::Bool(app.get_can_undo()));
        assert_eq!(live.get("can-redo")?, Value::Bool(app.get_can_redo()));
        Ok(())
    };
    let pointer = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let original_left = app.get_left_pose();
    let original_right = app.get_right_pose();
    let anchor = app.get_anchor_pose();
    let near = |point: Point3D, x: f64, y: f64| {
        assert!(
            (point.x - x).abs() < 1e-6 && (point.y - y).abs() < 1e-6 && point.z.abs() < 1e-6,
            "{point:?}"
        );
    };
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_can_undo() && !app.get_can_redo());
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, Point { x: 178.0, y: 115.0 }, false);
        scene.move_contact(pointer, Point { x: 342.0, y: 175.0 });
        scene.finish_contact(pointer, Point { x: 342.0, y: 175.0 }, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let selection = app.get_selected();
    assert_eq!(selection.len(), 2);
    near(app.get_group_pivot(), 0.0, 0.0);
    let move_end = Point { x: 372.0, y: 165.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, Point { x: 349.0, y: 148.0 }, false);
        scene.move_contact(pointer, move_end);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_dragging());
    assert_eq!(app.get_handle(), "group-gizmo/x");
    near(app.get_left_pose().position, -0.75, 0.0);
    near(app.get_right_pose().position, 1.75, 0.0);
    assert_eq!(app.get_commits(), 0);
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, move_end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_commits(), 1);
    assert!(app.get_can_undo());
    near(app.get_group_pivot(), 0.5, 0.0);
    let moved = (app.get_left_pose(), app.get_right_pose());

    app.set_tool(1);
    live.set("tool", Value::Int(1))?;
    draw(&app, &mut aot, &mut interpreted)?;
    let rotation_end = Point { x: 223.0, y: 88.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, Point { x: 342.0, y: 88.0 }, false);
        scene.move_contact(pointer, rotation_end);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_handle(), "group-gizmo/z");
    near(app.get_left_pose().position, 0.5, -1.25);
    near(app.get_right_pose().position, 0.5, 1.25);
    let rotation = Quaternion3D::from_axis_angle(Vector3D::new(0.0, 0.0, 1.0), 90.0);
    assert_eq!(
        app.get_left_pose().orientation,
        original_left.orientation.then(rotation)
    );
    assert_eq!(
        app.get_right_pose().orientation,
        original_right.orientation.then(rotation)
    );
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, rotation_end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_commits(), 2);
    let rotated = (app.get_left_pose(), app.get_right_pose());
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 290.0, y: 317.0 });
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_selected(), selection);

    app.set_tool(2);
    live.set("tool", Value::Int(2))?;
    draw(&app, &mut aot, &mut interpreted)?;
    let scale_start = Point { x: 229.0, y: 94.0 };
    let scale_end = Point { x: 202.0, y: 67.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, scale_start, false);
        scene.move_contact(pointer, scale_end);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_handle(), "group-gizmo/uniform");
    near(app.get_left_pose().position, 0.5, -1.875);
    near(app.get_right_pose().position, 0.5, 1.875);
    assert_eq!(
        app.get_left_pose().scale,
        Vector3D::new(-1.125, 0.56 * 1.5, 0.61 * 1.5)
    );
    assert_eq!(
        app.get_right_pose().scale,
        Vector3D::new(1.125, 0.56 * 1.5, 0.61 * 1.5)
    );
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, scale_end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let settled = (app.get_left_pose(), app.get_right_pose());
    let shrink = Point { x: 255.0, y: 120.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, scale_start, false);
        scene.move_contact(pointer, shrink);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_ne!(app.get_left_pose(), settled.0);
    assert!(!app.get_can_undo() && !app.get_can_redo());
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, shrink, false, true);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_left_pose(), app.get_right_pose()), settled);
    assert_eq!(app.get_anchor_pose(), anchor);
    assert_eq!((app.get_commits(), app.get_cancels()), (3, 1));

    let undo = Point { x: 50.0, y: 368.0 };
    let redo = Point { x: 128.0, y: 368.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.click(undo);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_left_pose(), app.get_right_pose()), rotated);
    assert_eq!(app.get_selected(), selection);
    assert!(app.get_can_undo() && app.get_can_redo());

    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, scale_start, false);
        scene.finish_contact(pointer, scale_start, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_can_redo());
    assert_eq!((app.get_left_pose(), app.get_right_pose()), rotated);
    for scene in [&mut aot, &mut interpreted] {
        scene.click(redo);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_left_pose(), app.get_right_pose()), settled);
    assert!(!app.get_can_redo());

    for _ in 0..2 {
        for scene in [&mut aot, &mut interpreted] {
            scene.click(undo);
        }
        draw(&app, &mut aot, &mut interpreted)?;
    }
    assert_eq!((app.get_left_pose(), app.get_right_pose()), moved);
    assert!(!app.get_can_undo() && app.get_can_redo());
    for scene in [&mut aot, &mut interpreted] {
        scene.click(redo);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_left_pose(), app.get_right_pose()), rotated);
    assert!(app.get_can_redo());

    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, scale_start, false);
        scene.move_contact(pointer, shrink);
        scene.finish_contact(pointer, shrink, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    near(app.get_left_pose().position, 0.5, -0.625);
    near(app.get_right_pose().position, 0.5, 0.625);
    assert_eq!(
        app.get_left_pose().scale,
        Vector3D::new(-0.375, 0.56 * 0.5, 0.61 * 0.5)
    );
    assert!(app.get_can_undo() && !app.get_can_redo());
    assert_eq!(app.get_anchor_pose(), anchor);

    let before_plane = (app.get_left_pose(), app.get_right_pose());
    app.set_tool(0);
    live.set("tool", Value::Int(0))?;
    draw(&app, &mut aot, &mut interpreted)?;
    let plane_start = Point { x: 325.0, y: 105.0 };
    let plane_end = Point { x: 348.0, y: 94.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, plane_start, false);
        scene.move_contact(pointer, plane_end);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_handle(), "group-gizmo/xy");
    near(app.get_group_pivot(), 1.0, 0.25);
    near(app.get_left_pose().position, 1.0, -0.375);
    near(app.get_right_pose().position, 1.0, 0.875);
    assert_eq!(app.get_left_pose().scale, before_plane.0.scale);
    assert_eq!(app.get_right_pose().orientation, before_plane.1.orientation);
    for scene in [&mut aot, &mut interpreted] {
        scene.finish_contact(pointer, plane_end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_anchor_pose(), anchor);
    for scene in [&mut aot, &mut interpreted] {
        scene.click(undo);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!((app.get_left_pose(), app.get_right_pose()), before_plane);
    assert_eq!(app.get_selected(), selection);
    Ok(())
}

#[test]
fn view_cube_snaps_edges_corners_and_poles_and_orbit_resumes_in_both_backends() -> TestResult {
    use view_cube_ui::ViewCubeDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Point3D, PointerButton, PointerEvent, Quaternion3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/view_cube.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("ViewCubeDemo")?;
    let mut app = ViewCubeDemo::new();
    app.set_transition_seconds(0.0);
    live.set("transition-seconds", Value::Float(0.0))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult {
        assert!(aot.render(&mut gpu)? == interpreted.render(&mut live_gpu)?);
        for (name, value) in [
            ("orientation", Value::Quaternion3D(app.get_orientation())),
            ("direction", Value::Vector3D(app.get_direction())),
            ("camera-position", Value::Point3D(app.get_camera_position())),
            ("pivot", Value::Point3D(app.get_pivot())),
            ("distance", Value::Float(app.get_distance())),
            ("snaps", Value::Int(app.get_snaps())),
        ] {
            assert_eq!(live.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let contact = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let tap = |scene: &mut PreviewScene, point: Point| {
        scene.press_contact(contact, point, false);
        scene.finish_contact(contact, point, true, false);
    };
    let near = |actual: Vector3D, expected: Vector3D| {
        assert!(
            (actual.x - expected.x).abs() < 1e-8
                && (actual.y - expected.y).abs() < 1e-8
                && (actual.z - expected.z).abs() < 1e-8,
            "{actual:?} vs {expected:?}"
        );
    };
    let check_direction = |expected: Vector3D| {
        let direction = expected.normalized();
        near(app.get_direction(), direction);
        near(
            app.get_orientation().rotate(Vector3D::new(0.0, 0.0, 1.0)),
            direction,
        );
        let eye = app.get_camera_position();
        near(
            Vector3D::new(eye.x, eye.y, eye.z),
            Vector3D::new(direction.x * 6.5, direction.y * 6.5, direction.z * 6.5),
        );
        assert_eq!(app.get_pivot(), Point3D::default());
        assert_eq!(app.get_distance(), 6.5);
    };
    draw(&mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, Point { x: 416.0, y: 84.0 });
    }
    draw(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_snaps(), 1);
    assert_eq!(app.get_orientation(), Quaternion3D::IDENTITY);
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, Point { x: 440.0, y: 84.0 });
    }
    draw(&mut aot, &mut interpreted)?;
    check_direction(Vector3D::new(1.0, 0.0, 1.0));
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 56.0, y: 311.0 });
    }
    draw(&mut aot, &mut interpreted)?;
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, Point { x: 440.0, y: 60.0 });
    }
    draw(&mut aot, &mut interpreted)?;
    check_direction(Vector3D::new(1.0, 1.0, 1.0));
    for scene in [&mut aot, &mut interpreted] {
        tap(scene, Point { x: 416.0, y: 62.0 });
    }
    draw(&mut aot, &mut interpreted)?;
    check_direction(Vector3D::new(0.0, 1.0, 0.0));
    near(
        app.get_orientation().rotate(Vector3D::new(0.0, 1.0, 0.0)),
        Vector3D::new(0.0, 0.0, -1.0),
    );
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 243.0, y: 311.0 });
    }
    draw(&mut aot, &mut interpreted)?;
    check_direction(Vector3D::new(0.0, -1.0, 0.0));
    near(
        app.get_orientation().rotate(Vector3D::new(0.0, 1.0, 0.0)),
        Vector3D::new(0.0, 0.0, 1.0),
    );
    let bottom = app.get_orientation();
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(contact, Point { x: 194.0, y: 155.0 }, false);
        scene.move_contact(contact, Point { x: 235.0, y: 171.0 });
        scene.finish_contact(contact, Point { x: 235.0, y: 171.0 }, false, false);
    }
    draw(&mut aot, &mut interpreted)?;
    assert_ne!(app.get_orientation(), bottom);
    assert_eq!(app.get_snaps(), 6);
    assert_eq!(app.get_pivot(), Point3D::default());
    assert_eq!(app.get_distance(), 6.5);
    Ok(())
}

#[test]
fn orbit_flight_retargets_interrupts_and_frames_bounds_in_both_backends() -> TestResult {
    use view_cube_ui::ViewCubeDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{
        Point3D, PointerButton, PointerEvent, Quaternion3D, Vector3D, scene3d::SceneInputView,
    };

    const SOURCE: &str = "examples/puzzle3d/view_cube.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("ViewCubeDemo")?;
    let mut app = ViewCubeDemo::new();
    app.set_auto_view_clock(false);
    app.set_transition_seconds(0.4);
    live.set("auto-view-clock", Value::Bool(false))?;
    live.set("transition-seconds", Value::Float(0.4))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &ViewCubeDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene|
     -> TestResult {
        assert!(aot.render(&mut gpu)? == interpreted.render(&mut live_gpu)?);
        for (name, value) in [
            ("orientation", Value::Quaternion3D(app.get_orientation())),
            ("camera-position", Value::Point3D(app.get_camera_position())),
            ("pivot", Value::Point3D(app.get_pivot())),
            ("distance", Value::Float(app.get_distance())),
            ("transitioning", Value::Bool(app.get_transitioning())),
        ] {
            assert_eq!(live.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let advance = |app: &mut ViewCubeDemo, seconds| -> TestResult {
        app.invoke_advance_view(seconds);
        live.invoke("advance-view", &[Value::Float(seconds)])?;
        Ok(())
    };
    draw(&app, &mut aot, &mut interpreted)?;
    let front = app.get_orientation();
    let direction = Vector3D::new(1.0, 1.0, 1.0).normalized();
    let iso = Quaternion3D::look_rotation(
        Vector3D::new(-direction.x, -direction.y, -direction.z),
        Vector3D::new(0.0, 1.0, 0.0),
    );
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 148.0, y: 313.0 });
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_transitioning());
    assert_eq!(app.get_orientation(), front);
    advance(&mut app, 0.2)?;
    draw(&app, &mut aot, &mut interpreted)?;
    let midpoint = app.get_orientation();
    assert_eq!(midpoint, front.slerp(iso, 0.5));
    assert_eq!(app.get_distance(), 6.5);
    assert_eq!(app.get_pivot(), Point3D::default());

    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 56.0, y: 313.0 });
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_orientation(), midpoint);
    advance(&mut app, 0.1)?;
    draw(&app, &mut aot, &mut interpreted)?;
    let interrupted = app.get_orientation();
    assert_eq!(interrupted, midpoint.slerp(front, 0.15625));
    let pointer = PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let start = Point { x: 190.0, y: 155.0 };
    let end = Point { x: 215.0, y: 168.0 };
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(pointer, start, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(!app.get_transitioning());
    advance(&mut app, 1.0)?;
    assert_eq!(app.get_orientation(), interrupted);
    for scene in [&mut aot, &mut interpreted] {
        scene.move_contact(pointer, end);
        scene.finish_contact(pointer, end, false, false);
    }
    draw(&app, &mut aot, &mut interpreted)?;
    let turned = app.get_orientation();
    assert_ne!(turned, interrupted);

    let bounds = app.get_focus_bounds();
    assert!(bounds.valid());
    let original_distance = app.get_distance();
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 350.0, y: 313.0 });
    }
    draw(&app, &mut aot, &mut interpreted)?;
    assert!(app.get_transitioning());
    assert_eq!(app.get_pivot(), Point3D::default());
    advance(&mut app, 0.2)?;
    draw(&app, &mut aot, &mut interpreted)?;
    let center = bounds.center();
    assert_eq!(
        app.get_pivot(),
        Point3D::new(center.x * 0.5, center.y * 0.5, center.z * 0.5)
    );
    assert!(app.get_distance() < original_distance);
    advance(&mut app, 0.2)?;
    draw(&app, &mut aot, &mut interpreted)?;
    assert_eq!(app.get_pivot(), center);
    assert_eq!(app.get_orientation(), turned);
    assert!(!app.get_transitioning());
    let (scene, _, _) = aot.inspect_frame().ok_or("missing framed scene")?;
    let view = scene
        .children
        .iter()
        .find(|node| node.element_id() == Some("view"))
        .ok_or("missing viewport")?;
    let camera = SceneInputView::for_view(view, [468.0, 262.0])
        .ok_or("missing camera")?
        .camera;
    let low = bounds.min();
    let high = bounds.max();
    for x in [low.x, high.x] {
        for y in [low.y, high.y] {
            for z in [low.z, high.z] {
                assert!(camera.project(Point3D::new(x, y, z)).inside);
            }
        }
    }
    Ok(())
}

#[test]
fn orbit_projection_switch_preserves_scale_and_input_anchors_in_both_backends() -> TestResult {
    use view_cube_ui::ViewCubeDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{
        Length, Point2D, Point3D, PointerButton, PointerEvent,
        scene3d::{SceneCamera, SceneInputView},
    };

    const SOURCE: &str = "examples/puzzle3d/view_cube.xr";
    const VIEWPORT: [f64; 2] = [468.0, 262.0];
    let compiled = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&compiled.module)?.create("ViewCubeDemo")?;
    let mut app = ViewCubeDemo::new();
    app.set_transition_seconds(0.0);
    live.set("transition-seconds", Value::Float(0.0))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw =
        |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<SceneCamera> {
            assert!(aot.render(&mut gpu)? == interpreted.render(&mut live_gpu)?);
            assert_eq!(
                live.get("orthographic")?,
                Value::Bool(app.get_orthographic())
            );
            assert_eq!(live.get("pivot")?, Value::Point3D(app.get_pivot()));
            assert_eq!(live.get("distance")?, Value::Float(app.get_distance()));
            let (scene, _, _) = aot.inspect_frame().ok_or("missing scene")?;
            let view = scene
                .children
                .iter()
                .find(|node| node.element_id() == Some("view"))
                .ok_or("missing viewport")?;
            Ok(SceneInputView::for_view(view, VIEWPORT)
                .ok_or("missing camera")?
                .camera)
        };
    let equal_pixel = |actual: Point2D, expected: Point2D| {
        assert!(
            (actual.x.0 - expected.x.0).hypot(actual.y.0 - expected.y.0) < 0.01,
            "{actual:?} vs {expected:?}"
        );
    };
    let perspective = draw(&mut aot, &mut interpreted)?;
    let pose = (
        app.get_camera_position(),
        app.get_orientation(),
        app.get_distance(),
    );
    assert!(!perspective.is_orthographic());
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 448.0, y: 313.0 });
    }
    let orthographic = draw(&mut aot, &mut interpreted)?;
    assert!(orthographic.is_orthographic());
    assert_eq!(
        pose,
        (
            app.get_camera_position(),
            app.get_orientation(),
            app.get_distance()
        )
    );
    let far = Point3D::new(1.0, 0.8, 0.0);
    let front = Point3D::new(1.0, 0.8, 2.0);
    equal_pixel(
        perspective.project(far).point,
        orthographic.project(far).point,
    );
    equal_pixel(
        orthographic.project(far).point,
        orthographic.project(front).point,
    );
    assert!(
        (perspective.project(far).point.x.0 - perspective.project(front).point.x.0).abs() > 10.0
    );

    let cursor = Point { x: 160.0, y: 121.0 };
    let pixel = Point2D::new(Length(144.0), Length(105.0));
    for use_orthographic in [true, false] {
        if !use_orthographic {
            for scene in [&mut aot, &mut interpreted] {
                scene.click(Point { x: 448.0, y: 313.0 });
            }
        }
        let before = draw(&mut aot, &mut interpreted)?;
        assert_eq!(before.is_orthographic(), use_orthographic);
        let distance = app.get_distance();
        let pivot = app.get_pivot();
        let anchor = before
            .unproject(pixel, distance)
            .ok_or("missing zoom anchor")?;
        for scene in [&mut aot, &mut interpreted] {
            scene.wheel(cursor, Point { x: 0.0, y: -120.0 }, false);
        }
        let after = draw(&mut aot, &mut interpreted)?;
        assert!(app.get_distance() < distance);
        assert_ne!(app.get_pivot(), pivot);
        equal_pixel(after.project(anchor).point, pixel);
    }

    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 448.0, y: 313.0 });
        scene.click(Point { x: 145.0, y: 313.0 });
    }
    let before = draw(&mut aot, &mut interpreted)?;
    assert!(before.is_orthographic());
    let touch = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            is_touch: true,
            ..Default::default()
        },
    };
    let second = PointerContact {
        id: 2,
        primary: false,
        ..touch
    };
    let first_point = Point { x: 100.0, y: 120.0 };
    let second_point = Point { x: 200.0, y: 120.0 };
    let end_point = Point { x: 245.0, y: 120.0 };
    let distance = app.get_distance();
    let anchor = before
        .unproject(Point2D::new(Length(134.0), Length(104.0)), distance)
        .ok_or("missing pinch anchor")?;
    for scene in [&mut aot, &mut interpreted] {
        scene.press_contact(touch, first_point, false);
        scene.press_contact(second, second_point, false);
        scene.move_contact(second, end_point);
        scene.finish_contact(second, end_point, false, false);
        scene.finish_contact(touch, first_point, false, false);
    }
    let after = draw(&mut aot, &mut interpreted)?;
    assert!(app.get_distance() < distance);
    equal_pixel(
        after.project(anchor).point,
        Point2D::new(Length(156.5), Length(104.0)),
    );
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 350.0, y: 313.0 });
    }
    let fitted = draw(&mut aot, &mut interpreted)?;
    let bounds = app.get_focus_bounds();
    assert_eq!(app.get_pivot(), bounds.center());
    let min = bounds.min();
    let max = bounds.max();
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                assert!(fitted.project(Point3D::new(x, y, z)).inside);
            }
        }
    }
    Ok(())
}

#[test]
fn named_camera_fit_is_shared_by_both_backends_and_inherited_captures() -> TestResult {
    use named_camera_fit_ui::NamedCameraFitDemo;
    use xrack_runtime::{
        Length, Point2D,
        scene3d::{SceneInputView, inspect_scene_view},
    };

    const SOURCE: &str = "examples/puzzle3d/named_camera_fit.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("NamedCameraFitDemo")?;
    let mut app = NamedCameraFitDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing example")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        let adapter = device.adapter_info();
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}"
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &NamedCameraFitDemo,
                    aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene,
                    camera: &str,
                    fitted|
     -> TestResult<_> {
        let generated = aot.render(&mut gpu)?;
        let other = interpreted.render(&mut live_gpu)?;
        assert!(generated == other, "{camera}: camera fit pixels differ");
        let center = app.get_center();
        assert_eq!(live.get("center")?, Value::ProjectedPoint3D(center));
        assert_eq!(live.get("extent")?, Value::Bounds2D(app.get_extent()));
        assert_eq!(app.get_camera_name(), camera);
        assert_eq!(live.get("camera-name")?, Value::String(camera.into()));
        let raster = xrack_assets::decode_png(generated)?;
        let at = (127 * raster.size[0] as usize + 235) * 4;
        let rgb = &raster.rgba[at..at + 3];
        if fitted {
            assert!(
                center.inside && app.get_extent().valid(),
                "{camera}: {center:?}"
            );
            assert!(
                (center.point.x.0 - 219.0).abs() < 0.02,
                "{camera}: {center:?}"
            );
            assert!(
                (center.point.y.0 - 111.0).abs() < 0.02,
                "{camera}: {center:?}"
            );
            assert_eq!(app.get_selected(), "signal");
            assert_eq!(live.get("selected")?, Value::String("signal".into()));
            assert!(
                rgb[0] > 200 && rgb[1] > 130 && rgb[2] < 166,
                "{camera}: {rgb:?}"
            );
        }
        Ok(center)
    };
    draw(&app, &mut aot, &mut interpreted, "off-axis", true)?;
    let first_width = app.get_extent().width().0;
    app.set_margin(1.75);
    live.set("margin", Value::Float(1.75))?;
    draw(&app, &mut aot, &mut interpreted, "off-axis", true)?;
    assert!(app.get_extent().width().0 < first_width);

    for (mode, id) in [(1, "parallel"), (2, "matrix-eye")] {
        app.set_lens_mode(mode);
        live.set("lens-mode", Value::Int(mode))?;
        draw(&app, &mut aot, &mut interpreted, id, true)?;
    }
    app.set_automatic(true);
    live.set("automatic", Value::Bool(true))?;
    draw(&app, &mut aot, &mut interpreted, "off-axis", true)?;
    app.set_capture(true);
    app.set_subject_x(-2.1);
    live.set("capture", Value::Bool(true))?;
    live.set("subject-x", Value::Float(-2.1))?;
    draw(&app, &mut aot, &mut interpreted, "off-axis", true)?;
    for scene in [&aot, &interpreted] {
        let (scene, _, _) = scene.inspect_frame().ok_or("missing laid out scene")?;
        let view = scene
            .children
            .iter()
            .find(|child| child.element_id() == Some("view"))
            .ok_or("missing scene viewport")?;
        let (hit, _, _) = inspect_scene_view(
            view,
            [438.0, 222.0],
            Point2D::new(Length(219.0), Length(111.0)),
            false,
        );
        assert!(hit.valid && hit.object_id == "signal", "{hit:?}");
    }
    app.set_fit(false);
    live.set("fit", Value::Bool(false))?;
    let authored = draw(&app, &mut aot, &mut interpreted, "off-axis", false)?;
    assert!((authored.point.x.0 - 219.0).abs() > 20.0 || !authored.inside);

    app.set_fit(true);
    live.set("fit", Value::Bool(true))?;
    let original = aot.render(&mut gpu)?.to_vec();
    assert!(original == interpreted.render(&mut live_gpu)?);
    let mut selected = Vec::new();
    for scene in [&mut aot, &mut interpreted] {
        let (root, _, _) = scene.inspect_frame().ok_or("missing preview")?;
        let index = root
            .children
            .iter()
            .position(|node| node.element_id() == Some("view"))
            .ok_or("missing view")?;
        let view = &root.children[index];
        let xrack_runtime::PropertyRef::SceneObjects(model) =
            view.properties.get("model").ok_or("missing scene model")?
        else {
            return Err("expected scene model".into());
        };
        let row = model.named_row("parallel").ok_or("missing named camera")?;
        let camera = model
            .camera("parallel", [438.0, 222.0])
            .ok_or("missing camera pose")?;
        let target =
            xrack_layout::Target::from_node(vec![index], view, false, root.row_key_at(&[index]));
        let reference = model.node_reference(row);
        let bounds = model.subtree_bounds("signal", None);
        selected.push((target.clone(), camera, bounds));
        scene.set_viewport_camera(target, "parallel".into(), reference);
    }
    let looking = aot.render(&mut gpu)?.to_vec();
    assert!(looking == interpreted.render(&mut live_gpu)?);
    assert!(looking != original);
    assert_eq!(app.get_camera_name(), "parallel");
    assert_eq!(live.get("camera-name")?, Value::String("parallel".into()));
    assert!(app.get_automatic() && app.get_capture() && app.get_fit());
    assert_eq!(live.get("automatic")?, Value::Bool(true));
    assert_eq!(live.get("capture")?, Value::Bool(true));
    assert_eq!(live.get("fit")?, Value::Bool(true));
    for (scene, (target, camera, _)) in [&aot, &interpreted].into_iter().zip(&selected) {
        assert!(scene.has_viewport_camera_override());
        assert!(!scene.is_viewport_framed());
        let (root, _, _) = scene.inspect_frame().ok_or("missing camera preview")?;
        let view = root.at_path(&target.path).ok_or("missing view")?;
        let input = SceneInputView::for_view(view, [438.0, 222.0]).ok_or("missing input lens")?;
        assert!(input.camera.is_orthographic() && input.camera.reverse_depth());
        assert_eq!(input.camera.clip_rows(), camera.clip_rows());
        assert_eq!(view.text("input-capture"), Some(""));
        assert_eq!(view.text("scene-color-capture"), Some(""));
    }

    app.set_parallel_x(1.25);
    live.set("parallel-x", Value::Float(1.25))?;
    let moved = aot.render(&mut gpu)?.to_vec();
    assert!(moved == interpreted.render(&mut live_gpu)?);
    assert!(moved != looking);
    for (scene, (target, _, bounds)) in [&mut aot, &mut interpreted].into_iter().zip(selected) {
        let (root, _, _) = scene.inspect_frame().ok_or("missing moving camera")?;
        let view = root.at_path(&target.path).ok_or("missing view")?;
        let input = SceneInputView::for_view(view, [438.0, 222.0]).ok_or("missing moved lens")?;
        assert!(scene.has_viewport_camera_override());
        assert!((input.camera.eye_position()[0] - 1.25).abs() < 0.001);
        scene.set_viewport_camera_fit(target, bounds);
    }
    assert!(aot.render(&mut gpu)? == interpreted.render(&mut live_gpu)?);
    for scene in [&mut aot, &mut interpreted] {
        assert!(scene.is_viewport_framed());
        let (root, _, _) = scene.inspect_frame().ok_or("missing framed camera")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing view")?;
        assert_eq!(view.text("camera"), Some("parallel"));
        let (hit, _, _) = inspect_scene_view(
            view,
            [438.0, 222.0],
            Point2D::new(Length(219.0), Length(111.0)),
            false,
        );
        assert!(hit.valid && hit.object_id == "signal", "{hit:?}");
        assert!(scene.reset_viewport_camera());
    }
    assert!(aot.render(&mut gpu)? == original);
    assert!(interpreted.render(&mut live_gpu)? == original);
    assert_eq!(app.get_camera_name(), "off-axis");
    assert_eq!(live.get("camera-name")?, Value::String("off-axis".into()));
    Ok(())
}

#[test]
fn subtree_bounds_frame_the_selected_branch_and_follow_stable_rows() -> TestResult {
    use subtree_bounds_ui::SubtreeBoundsDemo;

    const SOURCE: &str = "examples/puzzle3d/subtree_bounds.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SubtreeBoundsDemo")?;
    let mut app = SubtreeBoundsDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing example")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        let adapter = device.adapter_info();
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}"
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &SubtreeBoundsDemo| -> TestResult<_> {
        let generated = aot.render(&mut gpu)?.to_vec();
        let other = interpreted.render(&mut live_gpu)?;
        assert!(generated == other, "branch framing differs across backends");
        assert_eq!(live.get("branch")?, Value::Bounds3D(app.get_branch()));
        assert_eq!(live.get("projected")?, Value::Bounds2D(app.get_projected()));
        assert_eq!(live.get("from-list")?, Value::Bounds3D(app.get_from_list()));
        Ok(generated)
    };
    let projected_center = |app: &SubtreeBoundsDemo| {
        let b = app.get_projected();
        assert!(b.valid());
        (b.min().x.0 + b.max().x.0) * 0.5
    };
    let all = draw(&app)?;
    let branch = app.get_branch();
    let base = app.get_from_list();
    assert!(branch.valid() && base.valid());
    assert!(projected_center(&app) < 200.0);
    assert!((branch.min().x + 3.85).abs() < 0.001);
    assert!((branch.max().x + 0.65).abs() < 0.001);
    assert!((branch.max().y - 2.175).abs() < 0.001);
    assert!((base.max().x + 1.45).abs() < 0.001);

    app.set_focus(true);
    live.set("focus", Value::Bool(true))?;
    let framed = draw(&app)?;
    assert!(framed != all);
    assert!((projected_center(&app) - 218.0).abs() < 0.01);

    app.set_attached(false);
    live.set("attached", Value::Bool(false))?;
    draw(&app)?;
    assert_eq!(app.get_branch(), base);
    app.set_layers(1);
    live.set("layers", Value::Int(1))?;
    draw(&app)?;
    assert!((app.get_branch().max().y - 0.4).abs() < 0.001);
    assert_eq!(
        app.get_branch(),
        app.get_scene().subtree_bounds("rig", None)
    );
    assert!(!app.get_scene().subtree_bounds("rig", Some(0)).valid());

    app.invoke_pin_first();
    live.invoke("pin-first", &[])?;
    assert_eq!(app.get_saved_row(), 0);
    assert_eq!(app.get_saved_branch(), app.get_branch());
    app.invoke_move_root_row();
    live.invoke("move-root-row", &[])?;
    draw(&app)?;
    assert_eq!(app.get_saved_row(), 3);
    assert_eq!(live.get("saved-row")?, Value::Int(3));
    assert_eq!(app.get_saved_branch(), app.get_branch());
    assert_eq!(
        live.get("saved-branch")?,
        Value::Bounds3D(app.get_saved_branch())
    );
    app.invoke_remove_root_row();
    live.invoke("remove-root-row", &[])?;
    draw(&app)?;
    assert!(!app.get_saved_branch().valid());
    assert_eq!(
        live.get("saved-branch")?,
        Value::Bounds3D(app.get_saved_branch())
    );
    assert_eq!(app.get_saved_row(), -1);
    assert_eq!(live.get("saved-row")?, Value::Int(-1));
    Ok(())
}

#[test]
fn projected_bounds_clip_to_the_view_and_match_canvas_in_both_backends() -> TestResult {
    use project_bounds_ui::ProjectBoundsDemo;

    const SOURCE: &str = "examples/puzzle3d/project_bounds.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("ProjectBoundsDemo")?;
    let mut app = ProjectBoundsDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing example")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        let adapter = device.adapter_info();
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}"
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &ProjectBoundsDemo| -> TestResult<_> {
        let generated = aot.render(&mut gpu)?;
        let image = interpreted.render(&mut live_gpu)?;
        assert!(generated == image, "projected outline renders differently");
        let bounds = app.get_outline();
        assert_eq!(live.get("outline")?, Value::Bounds2D(bounds));
        let raster = xrack_assets::decode_png(generated)?;
        let warm = |pixel: &[u8]| pixel[0] > 210 && pixel[1] > 128 && pixel[2] < 135;
        if bounds.valid() {
            let x = (16.0 + (bounds.min().x.0 + bounds.max().x.0) * 0.5) as usize;
            let y = (16.0 + bounds.min().y.0) as usize;
            assert!(
                ((y.saturating_sub(1))..=y + 1).any(|row| {
                    let index = (row * raster.size[0] as usize + x) * 4;
                    warm(&raster.rgba[index..index + 4])
                }),
                "outline did not reach the projected top edge: {bounds:?}"
            );
        } else {
            assert!(!raster.rgba.chunks_exact(4).any(warm));
        }
        Ok(bounds)
    };
    let near = |actual: f64, target: f64, tolerance: f64| {
        assert!((actual - target).abs() < tolerance, "{actual} != {target}");
    };

    let initial = draw(&app)?;
    assert!(initial.valid());
    near(initial.min().x.0 + initial.max().x.0, 416.0, 0.001);

    app.set_pose(1);
    live.set("pose", Value::Int(1))?;
    let clipped = draw(&app)?;
    assert!(clipped.valid());
    let expected_at_near = 0.55 * 224.0 / (2.0 * (22.5_f64.to_radians()).tan());
    near(clipped.width().0, expected_at_near, 0.01);

    app.set_pose(2);
    live.set("pose", Value::Int(2))?;
    let inside = draw(&app)?;
    near(inside.width().0, 416.0, 0.001);
    near(inside.height().0, 224.0, 0.001);

    app.set_scissor(true);
    live.set("scissor", Value::Bool(true))?;
    let scissor = draw(&app)?;
    near(scissor.min().x.0, 84.0, 0.001);
    near(scissor.min().y.0, 36.0, 0.001);
    near(scissor.max().x.0, 332.0, 0.001);
    near(scissor.max().y.0, 188.0, 0.001);

    app.set_section(true);
    live.set("section", Value::Bool(true))?;
    let section = draw(&app)?;
    near(section.min().x.0, 208.0, 0.001);
    near(section.max().x.0, 332.0, 0.001);
    near(section.height().0, 152.0, 0.001);

    for pose in [3, 4] {
        app.set_pose(pose);
        live.set("pose", Value::Int(pose))?;
        assert!(!draw(&app)?.valid());
    }

    app.set_pose(0);
    app.set_section(false);
    app.set_orthographic(true);
    live.set("pose", Value::Int(0))?;
    live.set("section", Value::Bool(false))?;
    live.set("orthographic", Value::Bool(true))?;
    let parallel = draw(&app)?;
    assert!(parallel.valid());
    near(parallel.width().0, 35.2, 0.01);
    near(parallel.height().0, 35.2, 0.01);
    Ok(())
}

#[test]
fn screen_pixel_panels_share_draw_bounds_depth_and_input_in_both_backends() -> TestResult {
    use item2d_screen_pixels_ui::Item2DScreenPixelsDemo;
    use xrack_runtime::{Length, Point2D, Point3D};

    const SOURCE: &str = "examples/puzzle3d/item2d_screen_pixels.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?
        .create("Item2DScreenPixelsDemo")?;
    let mut app = Item2DScreenPixelsDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing example")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        let adapter = device.adapter_info();
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}"
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut measure =
        |aot: &mut PreviewScene, interpreted: &mut PreviewScene, scale: f32| -> TestResult<_> {
            let generated = aot.render_scaled(&mut gpu, scale)?;
            let other = interpreted.render_scaled(&mut live_gpu, scale)?;
            assert!(generated == other, "panel differs across backends");
            let image = xrack_assets::decode_png(generated)?;
            let mut bounds: Option<[u32; 4]> = None;
            for (index, pixel) in image.rgba.chunks_exact(4).enumerate() {
                if pixel[0] > 217 && pixel[1] > 147 && pixel[2] < 130 {
                    let x = index as u32 % image.size[0];
                    let y = index as u32 / image.size[0];
                    let [left, top, right, bottom] = bounds.unwrap_or([x, y, x, y]);
                    bounds = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
                }
            }
            Ok(bounds)
        };
    let size = |bounds: Option<[u32; 4]>, multiplier: u32, tolerance: u32| -> TestResult {
        let [x, y, right, bottom] = bounds.ok_or("missing amber panel")?;
        assert!(
            (right - x + 1).abs_diff(86 * multiplier) <= tolerance,
            "{bounds:?}"
        );
        assert!(
            (bottom - y + 1).abs_diff(42 * multiplier) <= tolerance,
            "{bounds:?}"
        );
        Ok(())
    };
    let click = |app: &Item2DScreenPixelsDemo, aot: &mut PreviewScene, other: &mut PreviewScene| {
        let p = app.get_screen();
        let point = Point {
            x: 16.0 + p.x.0 as f32,
            y: 16.0 + p.y.0 as f32,
        };
        aot.click(point);
        other.click(point);
    };
    let check_contact = |app: &Item2DScreenPixelsDemo| -> TestResult {
        let generated = app.get_contact();
        let Value::Hit3D(interpreted) = live.get("contact")? else {
            return Err("expected an interpreted panel hit".into());
        };
        for hit in [&generated, &interpreted] {
            assert!(hit.valid);
            assert_eq!(hit.object_id, "rig/beacon");
            assert!(hit.item_source().starts_with("@xrack-panel/"));
            let position = hit.item_position();
            assert!((position.x.0 - 43.0).abs() < 0.001, "{position:?}");
            assert!((position.y.0 - 21.0).abs() < 0.001, "{position:?}");
        }
        assert_eq!(generated.position, interpreted.position);
        assert_eq!(generated.item_position(), interpreted.item_position());
        Ok(())
    };

    let initial = measure(&mut aot, &mut interpreted, 1.0)?;
    size(initial, 1, 1)?;
    check_contact(&app)?;
    click(&app, &mut aot, &mut interpreted);
    assert_eq!(app.get_activations(), 1);
    assert_eq!(live.get("activations")?, Value::Int(1));

    let moved_anchor = Point3D::new(1.0, 0.35, -1.5);
    app.set_anchor(moved_anchor);
    app.set_eye_distance(4.5);
    app.set_parent_scale(2.2);
    app.set_narrow(true);
    live.set("anchor", Value::Point3D(moved_anchor))?;
    live.set("eye-distance", Value::Float(4.5))?;
    live.set("parent-scale", Value::Float(2.2))?;
    live.set("narrow", Value::Bool(true))?;
    let moved = measure(&mut aot, &mut interpreted, 1.0)?;
    size(moved, 1, 1)?;
    assert_ne!(initial, moved);
    check_contact(&app)?;
    click(&app, &mut aot, &mut interpreted);
    assert_eq!(app.get_activations(), 2);
    assert_eq!(live.get("activations")?, Value::Int(2));

    app.set_ortho(true);
    live.set("ortho", Value::Bool(true))?;
    size(measure(&mut aot, &mut interpreted, 2.0)?, 2, 2)?;

    app.set_anchor(Point3D::default());
    app.set_capture(true);
    live.set("anchor", Value::Point3D(Point3D::default()))?;
    live.set("capture", Value::Bool(true))?;
    size(measure(&mut aot, &mut interpreted, 1.0)?, 1, 3)?;
    check_contact(&app)?;
    click(&app, &mut aot, &mut interpreted);
    assert_eq!(app.get_activations(), 3);
    assert_eq!(live.get("activations")?, Value::Int(3));

    app.set_blocked(true);
    live.set("blocked", Value::Bool(true))?;
    assert!(measure(&mut aot, &mut interpreted, 1.0)?.is_none());
    assert!(!app.get_contact().valid);
    assert_eq!(live.get("contact")?, Value::Hit3D(app.get_contact()));
    click(&app, &mut aot, &mut interpreted);
    assert_eq!(app.get_activations(), 3);
    assert_eq!(live.get("activations")?, Value::Int(3));

    app.set_blocked(false);
    app.set_narrow(false);
    live.set("blocked", Value::Bool(false))?;
    live.set("narrow", Value::Bool(false))?;
    for (capture, anchor, right, bottom) in [
        (false, Point3D::new(4.5, -2.1, 0.0), 449, 219),
        (true, Point3D::new(6.2, -2.95, 0.0), 406, 189),
    ] {
        app.set_capture(capture);
        app.set_cropped_feed(capture);
        app.set_anchor(anchor);
        live.set("capture", Value::Bool(capture))?;
        live.set("cropped-feed", Value::Bool(capture))?;
        live.set("anchor", Value::Point3D(anchor))?;

        app.set_clamp_panel(false);
        live.set("clamp-panel", Value::Bool(false))?;
        let [free_left, _, free_right, _] =
            measure(&mut aot, &mut interpreted, 1.0)?.ok_or("missing clipped panel")?;
        assert!(
            free_right - free_left + 1 < 60,
            "the free panel should be clipped"
        );

        app.set_clamp_panel(true);
        live.set("clamp-panel", Value::Bool(true))?;
        let fitted = measure(&mut aot, &mut interpreted, 1.0)?;
        size(fitted, 1, 3)?;
        let [left, top, fitted_right, fitted_bottom] = fitted.ok_or("missing fitted panel")?;
        assert!(fitted_right.abs_diff(right) <= 2, "{fitted:?}");
        assert!(fitted_bottom.abs_diff(bottom) <= 2, "{fitted:?}");
        let center = Point {
            x: (left + fitted_right) as f32 * 0.5,
            y: (top + fitted_bottom) as f32 * 0.5,
        };
        let pixel = Point2D::new(
            Length(f64::from(center.x) - 16.0),
            Length(f64::from(center.y) - 16.0),
        );
        let hit = app.invoke_panel_at(pixel);
        let Some(Value::Hit3D(live_hit)) = live.invoke("panel-at", &[Value::Point2D(pixel)])?
        else {
            return Err("expected an interpreted clamped panel hit".into());
        };
        assert!(hit.valid && live_hit.valid);
        assert_eq!(hit.object_id, live_hit.object_id);
        assert_eq!(hit.position, live_hit.position);
        assert_eq!(hit.item_position(), live_hit.item_position());
        assert!((hit.item_position().x.0 - 43.0).abs() <= 2.0, "{hit:?}");
        assert!((hit.item_position().y.0 - 21.0).abs() <= 2.0, "{hit:?}");
        aot.click(center);
        interpreted.click(center);
        let activations = if capture { 5 } else { 4 };
        assert_eq!(app.get_activations(), activations);
        assert_eq!(live.get("activations")?, Value::Int(activations));
    }
    Ok(())
}

#[test]
fn scene_point_visibility_shares_camera_and_opaque_depth_in_both_backends() -> TestResult {
    use scene_point_visibility_ui::ScenePointVisibilityDemo;

    const SOURCE: &str = "examples/puzzle3d/scene_point_visibility.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("ScenePointVisibilityDemo")?;
    let mut app = ScenePointVisibilityDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing example")?));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        let adapter = device.adapter_info();
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}"
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut frame = |app: &ScenePointVisibilityDemo, visible, state| -> TestResult {
        let generated = aot.render(&mut gpu)?;
        let live = interpreted.render(&mut live_gpu)?;
        assert!(
            generated == live,
            "{state}: visibility marker renders differently"
        );
        assert_eq!(app.get_anchor_visible(), visible, "{state}");
        assert_eq!(dynamic.get("anchor-visible")?, Value::Bool(visible));
        assert!(!app.get_outside_visible());
        assert_eq!(dynamic.get("outside-visible")?, Value::Bool(false));
        let image = xrack_assets::decode_png(generated)?;
        let offset = (108 * image.size[0] as usize + 158) * 4;
        let rgb = &image.rgba[offset..offset + 3];
        assert_eq!(rgb[0] > 220 && rgb[1] > 150, visible, "{state}: {rgb:?}");
        Ok(())
    };
    frame(&app, false, "opaque wall")?;
    assert!(app.get_front_visible());
    assert_eq!(dynamic.get("front-visible")?, Value::Bool(true));
    assert_eq!(app.get_picked(), "beacon");
    assert_eq!(dynamic.get("picked")?, Value::String("beacon".into()));

    app.set_glass(true);
    dynamic.set("glass", Value::Bool(true))?;
    frame(&app, true, "glass wall")?;
    app.set_glass(false);
    dynamic.set("glass", Value::Bool(false))?;
    app.set_cut(true);
    dynamic.set("cut", Value::Bool(true))?;
    frame(&app, true, "clipped wall")?;
    assert!(!app.get_front_visible());
    assert_eq!(dynamic.get("front-visible")?, Value::Bool(false));

    app.set_cut(false);
    dynamic.set("cut", Value::Bool(false))?;
    app.set_perspective(true);
    dynamic.set("perspective", Value::Bool(true))?;
    frame(&app, false, "perspective with opaque wall")?;
    app.set_layers(1);
    dynamic.set("layers", Value::Int(1))?;
    frame(&app, true, "layer excludes wall")?;
    app.set_layers(3);
    dynamic.set("layers", Value::Int(3))?;
    app.set_exclude_wall(true);
    dynamic.set("exclude-wall", Value::Bool(true))?;
    frame(&app, true, "render-models excludes wall")?;
    app.set_exclude_wall(false);
    dynamic.set("exclude-wall", Value::Bool(false))?;
    app.set_bias(1.01);
    dynamic.set("bias", Value::Float(1.01))?;
    frame(&app, true, "positive bias")?;
    app.set_bias(-0.01);
    dynamic.set("bias", Value::Float(-0.01))?;
    frame(&app, false, "invalid bias")?;
    Ok(())
}

#[test]
fn minimap_shares_layer_fit_projection_and_picking_in_both_backends() -> TestResult {
    use minimap_ui::MinimapDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Point2D, Point3D, PointerButton, PointerEvent};

    const SOURCE: &str = "examples/puzzle3d/minimap.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("MinimapDemo")?;
    let mut app = MinimapDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing minimap")?));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        let adapter = device.adapter_info();
        assert!(matches!(
            adapter.device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut frame = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let pixels = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let live = xrack_assets::decode_png(interpreted.render(&mut live_gpu)?)?;
        assert_eq!(pixels.size, live.size);
        assert!(
            pixels.rgba == live.rgba,
            "minimap pixels differ across backends"
        );
        Ok(pixels)
    };
    let viewport_point = |point: Point2D| Point {
        x: 424.0 + point.x.0 as f32,
        y: 42.0 + point.y.0 as f32,
    };
    let click = |generated: &mut PreviewScene, live: &mut PreviewScene, point: Point, touch| {
        let contact = PointerContact {
            id: if touch { 5 } else { 0 },
            primary: true,
            event: PointerEvent {
                button: PointerButton::Primary,
                is_touch: touch,
                ..Default::default()
            },
        };
        for scene in [generated, live] {
            scene.press_contact(contact, point, false);
            scene.finish_contact(contact, point, true, false);
        }
    };

    let initial = frame(&mut aot, &mut interpreted)?;
    let east = app.get_east_point();
    assert!(east.inside);
    assert!(!app.get_annex_hit().valid);
    assert_eq!(app.get_east_hit().object_id, "east-tower");
    assert_eq!(dynamic.get("east-point")?, Value::ProjectedPoint3D(east));
    assert_eq!(dynamic.get("east-hit")?, Value::Hit3D(app.get_east_hit()));
    let east_screen = viewport_point(east.point);
    let offset = (east_screen.y as usize * initial.size[0] as usize + east_screen.x as usize) * 4;
    let pixel = &initial.rgba[offset..offset + 4];
    assert!(
        pixel[0] > 180 && pixel[0] > pixel[1] && pixel[1] > pixel[2],
        "{pixel:?}"
    );

    click(&mut aot, &mut interpreted, east_screen, false);
    let selected = frame(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_map_clicks(), 1);
    assert_eq!(dynamic.get("map-clicks")?, Value::Int(1));
    assert_eq!(app.get_selection(), "east-tower");
    assert_eq!(
        dynamic.get("selection")?,
        Value::String("east-tower".into())
    );
    assert!(
        initial.rgba != selected.rgba,
        "selected mesh should change color"
    );
    let spot = app.get_map_position();
    assert!(
        (spot.x - 6.5).abs() < 2e-5 && (spot.z + 1.35).abs() < 2e-5,
        "{spot:?}"
    );
    assert_eq!(spot.y, 0.0);
    assert_eq!(dynamic.get("map-position")?, Value::Point3D(spot));

    let ground = viewport_point(app.get_ground_point().point);
    click(&mut aot, &mut interpreted, ground, true);
    frame(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_selection(), "");
    assert_eq!(app.get_map_clicks(), 2);
    assert_eq!(dynamic.get("map-clicks")?, Value::Int(2));

    app.set_interactive(false);
    dynamic.set("interactive", Value::Bool(false))?;
    frame(&mut aot, &mut interpreted)?;
    click(&mut aot, &mut interpreted, east_screen, false);
    frame(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_map_clicks(), 2);
    assert_eq!(dynamic.get("map-clicks")?, Value::Int(2));

    app.set_portrait(true);
    app.set_heading(57.0);
    app.set_ground_height(-1.5);
    app.set_east_x(7.8);
    app.set_map_layers(3);
    dynamic.set("portrait", Value::Bool(true))?;
    dynamic.set("heading", Value::Float(57.0))?;
    dynamic.set("ground-height", Value::Float(-1.5))?;
    dynamic.set("east-x", Value::Float(7.8))?;
    dynamic.set("map-layers", Value::Int(3))?;
    let rotated = frame(&mut aot, &mut interpreted)?;
    assert_ne!(initial.rgba, rotated.rgba);
    assert!(app.get_east_point().inside && app.get_annex_point().inside);
    assert_eq!(app.get_east_hit().object_id, "east-tower");
    assert_eq!(app.get_annex_hit().object_id, "annex");
    assert_eq!(dynamic.get("annex-hit")?, Value::Hit3D(app.get_annex_hit()));
    let round_trip = app.get_ground_round_trip();
    let expected = Point3D::new(4.0, -1.5, 0.75);
    assert!((round_trip.x - expected.x).abs() < 2e-5, "{round_trip:?}");
    assert_eq!(round_trip.y, expected.y);
    assert!((round_trip.z - expected.z).abs() < 2e-5, "{round_trip:?}");
    assert_eq!(
        dynamic.get("ground-round-trip")?,
        Value::Point3D(round_trip)
    );

    app.set_zoom(4.0);
    dynamic.set("zoom", Value::Float(4.0))?;
    frame(&mut aot, &mut interpreted)?;
    assert!(!app.get_annex_point().inside && !app.get_annex_hit().valid);
    assert_eq!(dynamic.get("annex-hit")?, Value::Hit3D(app.get_annex_hit()));
    Ok(())
}

#[test]
fn extruded_svg_path_keeps_fill_walls_and_async_updates_in_both_backends() -> TestResult {
    use path_geometry_ui::PathGeometryDemo;
    use std::time::{Duration, Instant};
    use xrack_runtime::Color;

    const SOURCE: &str = "examples/puzzle3d/path_geometry.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("PathGeometryDemo")?;
    let mut app = PathGeometryDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing path demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device)?;
    let compare = |generated: &xrack_assets::Raster, live: &xrack_assets::Raster| {
        assert_eq!(generated.size, live.size);
        // Allow one channel step at the antialiased 2D Path edges.
        // The 3D viewport, including every boundary of the mesh, matches exactly.
        for (i, (a, b)) in generated
            .rgba
            .chunks_exact(4)
            .zip(live.rgba.chunks_exact(4))
            .enumerate()
        {
            let (x, y) = (i % 480, i / 480);
            let tolerance = u8::from((21..129).contains(&x) && (89..163).contains(&y));
            assert!(
                a.iter()
                    .zip(b)
                    .all(|(left, right)| left.abs_diff(*right) <= tolerance),
                "pixel ({x}, {y}): {a:?} != {b:?}"
            );
        }
    };
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let generated = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let live = xrack_assets::decode_png(interpreted.render(&mut gpu)?)?;
        compare(&generated, &live);
        Ok(generated)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let offset = (y * image.size[0] as usize + x) * 4;
        let [r, g, b, _] = image.rgba[offset..offset + 4]
            .try_into()
            .unwrap_or_default();
        [r, g, b]
    };

    let initial = render(&mut aot, &mut interpreted)?;
    for (hole, fill) in [(75, 102), (309, 349)] {
        assert!(pixel(&initial, hole, 126)[1] < 90);
        assert!(pixel(&initial, fill, 126)[1] > 170);
    }
    let world = app.get_world();
    let mounted = app.get_mounted();
    let mesh = &world.objects().first().ok_or("missing badge")?.mesh;
    let declarative_mesh = &mounted.objects().first().ok_or("missing Model3D")?.mesh;
    assert!(std::ptr::eq(mesh.vertices(), declarative_mesh.vertices()));
    let slots: Vec<_> = mesh
        .material_slots()
        .iter()
        .map(|slot| slot.name.as_deref())
        .collect();
    assert_eq!(slots, [Some("front"), Some("back"), Some("side")]);
    assert_eq!(app.get_geometry_state(), "ready");
    assert!(!app.get_opening().valid);
    assert!(app.get_front_hit().normal.z > 0.99);
    assert!((app.get_front_hit().position.z - 0.34).abs() < 1e-6);
    assert!(app.get_back_hit().normal.z < -0.99);
    let inner = app.get_inner_wall();
    assert!(inner.valid && inner.normal.x < -0.98);
    assert!((inner.position.x - 0.252).abs() < 0.002);
    for (name, value) in [
        ("opening", app.get_opening()),
        ("front-hit", app.get_front_hit()),
        ("back-hit", app.get_back_hit()),
        ("inner-wall", inner),
    ] {
        assert_eq!(dynamic.get(name)?, Value::Hit3D(value));
    }

    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 46.0, y: 239.0 });
    }
    let filled = render(&mut aot, &mut interpreted)?;
    assert!(app.get_opening().valid);
    let outer_wall = app.get_inner_wall();
    assert!(outer_wall.valid && (outer_wall.position.x - 0.812).abs() < 0.002);
    assert_eq!(dynamic.get("inner-wall")?, Value::Hit3D(outer_wall));
    assert!(pixel(&filled, 75, 126)[1] > 170);
    assert!(pixel(&filled, 309, 126)[1] > 170);

    app.set_finish(Color(0x7f82f0ff));
    dynamic.set("finish", Value::Color(Color(0x7f82f0ff)))?;
    let tinted = render(&mut aot, &mut interpreted)?;
    assert!(pixel(&tinted, 309, 126)[2] > pixel(&tinted, 309, 126)[1]);
    let filled_mesh = app.get_world().objects()[0].mesh.clone();
    app.set_rotate(-36.0);
    dynamic.set("rotate", Value::Float(-36.0))?;
    let rotated = render(&mut aot, &mut interpreted)?;
    assert_ne!(rotated.rgba, tinted.rgba);
    assert!(std::ptr::eq(
        filled_mesh.vertices(),
        app.get_mounted().objects()[0].mesh.vertices()
    ));

    app.set_depth(0.0);
    dynamic.set("depth", Value::Float(0.0))?;
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_world().objects()[0].mesh.material_slots().len(), 1);
    assert_eq!(app.get_front_hit().position.z, 0.0);
    assert!(!app.get_inner_wall().valid);

    app.set_outline("M 0 0 L nonsense".into());
    dynamic.set("outline", Value::String("M 0 0 L nonsense".into()))?;
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_geometry_state(), "error");
    assert_eq!(
        app.get_geometry_error_text(),
        "Invalid SVG path for 3D geometry"
    );
    assert_eq!(
        dynamic.get("geometry-state")?,
        Value::String("error".into())
    );
    assert!(app.get_world().objects().is_empty());

    app.set_outline(String::new());
    dynamic.set("outline", Value::String(String::new()))?;
    assert_eq!(app.get_geometry_state(), "empty");
    assert_eq!(
        dynamic.get("geometry-state")?,
        Value::String("empty".into())
    );

    app.set_async_geometry(true);
    dynamic.set("async-geometry", Value::Bool(true))?;
    let obsolete = "M -48 -30 h 96 v 60 h -96 Z";
    app.set_outline(obsolete.into());
    dynamic.set("outline", Value::String(obsolete.into()))?;
    app.set_depth(0.731);
    dynamic.set("depth", Value::Float(0.731))?;
    assert_eq!(app.get_geometry_state(), "loading");
    assert_eq!(
        dynamic.get("geometry-state")?,
        Value::String("loading".into())
    );

    // Switch to an open profile. Fill closes it and restores the curved hole.
    let current = "M -48 -30 h 96 v 60 h -96 M 17 0 a 17 17 0 1 1 -34 0 a 17 17 0 1 1 34 0";
    app.set_outline(current.into());
    dynamic.set("outline", Value::String(current.into()))?;
    app.set_even_odd(true);
    dynamic.set("even-odd", Value::Bool(true))?;
    app.set_depth(0.573);
    dynamic.set("depth", Value::Float(0.573))?;
    app.set_rotate(0.0);
    dynamic.set("rotate", Value::Float(0.0))?;
    assert_eq!(app.get_geometry_state(), "loading");

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let aot_frame = aot.render(&mut gpu)?;
        let interpreted_frame = interpreted.render(&mut gpu)?;
        let status = app.get_geometry_state();
        assert_ne!(status, "error", "{}", app.get_geometry_error_text());
        if status == "ready"
            && dynamic.get("geometry-state")? == Value::String("ready".into())
            && app.get_mounted().geometry_status("badge") == "ready"
            && matches!(dynamic.get("mounted")?, Value::SceneObjects(model)
                if model.geometry_status("badge") == "ready")
        {
            let preview = xrack_assets::decode_png(aot_frame)?;
            compare(&preview, &xrack_assets::decode_png(interpreted_frame)?);
            assert!(pixel(&preview, 309, 126)[1] < 90);
            assert!(pixel(&preview, 349, 126)[2] > 170);
            break;
        }
        assert!(Instant::now() < deadline, "the newest path must finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    let final_hit = app.get_front_hit();
    assert!((final_hit.position.z - 0.573).abs() < 1e-6);
    assert_eq!(dynamic.get("front-hit")?, Value::Hit3D(final_hit));
    assert!(!app.get_opening().valid);
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn scoped_sections_clip_particle_quads_ribbons_and_models_in_both_backends() -> TestResult {
    use particle_sections_ui::ParticleSectionDemo;
    const SOURCE: &str = "examples/puzzle3d/particle_sections.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&module.module)?.create("ParticleSectionDemo")?;
    let mut app = ParticleSectionDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = || -> TestResult<_> {
        let a = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let b = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(a.size, [400, 264]);
        assert_eq!(a.size, b.size);
        assert!(a.rgba == b.rgba, "particle sections differ across backends");
        let rgb = |x: usize, y: usize| {
            let i = (y * 400 + x) * 4;
            [a.rgba[i], a.rgba[i + 1], a.rgba[i + 2]]
        };
        let background = rgb(5, 4);
        Ok([50, 110, 170].map(|y| {
            [109, 131, 269, 291].map(|x| {
                rgb(x, y)
                    .into_iter()
                    .zip(background)
                    .map(|(channel, background)| u32::from(channel.abs_diff(background)))
                    .sum::<u32>()
                    > 45
            })
        }))
    };

    let local = [[false, true, true, true]; 3];
    assert_eq!(render()?, local);
    app.set_trimmed(false);
    dynamic.set("trimmed", Value::Bool(false))?;
    assert_eq!(render()?, [[true; 4]; 3]);

    app.set_trimmed(true);
    dynamic.set("trimmed", Value::Bool(true))?;
    app.set_oriented(true);
    dynamic.set("oriented", Value::Bool(true))?;
    assert_eq!(render()?, local);

    app.set_use_capture(true);
    dynamic.set("use-capture", Value::Bool(true))?;
    assert_eq!(render()?, local);

    app.set_global_clip(true);
    dynamic.set("global-clip", Value::Bool(true))?;
    assert_eq!(render()?, [[false, true, false, false]; 3]);
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn shadow_depth_tracks_scoped_sections_and_ignores_cap_recoloring() -> TestResult {
    use section_shadows_ui::SectionShadowDemo;
    use xrack_runtime::Color;

    const SOURCE: &str = "examples/puzzle3d/section_shadows.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&module.module)?.create("SectionShadowDemo")?;
    let mut app = SectionShadowDemo::new();
    app.set_debug(true);
    dynamic.set("debug", Value::Bool(true))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;

    let mut render = || -> TestResult<_> {
        let a = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let b = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(a.size, [400, 280]);
        assert_eq!(a.size, b.size);
        assert!(a.rgba == b.rgba, "section shadows differ across backends");
        let passes = gpu.scene_shadow_passes();
        assert_eq!(passes, live_gpu.scene_shadow_passes());
        // Ground points centered under the two blocks at world Z=0.
        let mask = [146, 254].map(|x| a.rgba[(118 * 400 + x) * 4]);
        Ok((mask, passes))
    };
    let dark = |value| value < 32;
    let light = |value| value > 224;

    let (sealed, first) = render()?;
    assert!(sealed.into_iter().all(dark), "{sealed:?}");
    assert_eq!(render()?, (sealed, first));

    app.set_seal(Color(0xef90dfff));
    dynamic.set("seal", Value::Color(Color(0xef90dfff)))?;
    assert_eq!(
        render()?,
        (sealed, first),
        "cap color does not change its shadow"
    );

    app.set_seal(Color(0));
    dynamic.set("seal", Value::Color(Color(0)))?;
    let (open, opened) = render()?;
    assert!(light(open[0]) && dark(open[1]), "{open:?}");
    assert!(opened > first);

    // With an open cut, changing the equation leaves the meshes and their
    // instance order unchanged. The shadow cache must still update.
    app.set_cut_height(1.7);
    dynamic.set("cut-height", Value::Float(1.7))?;
    let (restored, moved) = render()?;
    assert_eq!(restored, sealed);
    assert!(moved > opened);

    app.set_cut_height(0.25);
    dynamic.set("cut-height", Value::Float(0.25))?;
    let (removed, cut) = render()?;
    assert_eq!(removed, open);
    assert!(cut > moved);
    assert_eq!(render()?, (removed, cut));

    app.set_capture(true);
    dynamic.set("capture", Value::Bool(true))?;
    let (captured, _) = render()?;
    assert!(captured[0] > captured[1] + 80, "{captured:?}");
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn section_plane_scopes_its_parent_across_loaded_scenes_and_attachments() -> TestResult {
    use scoped_sections_ui::ScopedSectionDemo;
    const SOURCE: &str = "examples/puzzle3d/scoped_sections.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("ScopedSectionDemo")?;
    let mut app = ScopedSectionDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = || -> TestResult<_> {
        let a = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let b = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(a.size, [368, 248]);
        assert_eq!(a.size, b.size);
        assert!(a.rgba == b.rgba, "scoped sections differ across backends");
        Ok(a)
    };
    let color = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let i = (y * image.size[0] as usize + x) * 4;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
    };
    let check = |name, hit: xrack_runtime::Hit3D, index, z: f64| -> TestResult {
        assert!(hit.valid, "{name}");
        assert_eq!(hit.section_plane_index, index, "{name}");
        assert!((hit.position.z - z).abs() < 1e-4, "{name}: {hit:?}");
        assert_eq!(dynamic.get(name)?, Value::Hit3D(hit));
        Ok(())
    };
    const CYAN: [u8; 3] = [84, 213, 252];
    const AMBER: [u8; 3] = [239, 164, 107];
    const GREEN: [u8; 3] = [144, 199, 165];
    const VIOLET: [u8; 3] = [178, 131, 232];
    const BACKGROUND: [u8; 3] = [21, 36, 56];

    let initial = render()?;
    for x in [86, 140] {
        assert_eq!(color(&initial, x, 101), CYAN);
    }
    for x in [228, 282] {
        assert_eq!(color(&initial, x, 101), AMBER);
    }
    assert_eq!(color(&initial, 113, 46), GREEN);
    assert_eq!(color(&initial, 113, 145), BACKGROUND);
    assert_eq!(color(&initial, 113, 175), GREEN);
    check("left-body", app.get_left_body(), 0, 0.0)?;
    check("left-attachment", app.get_left_attachment(), 0, 0.0)?;
    check("right-body", app.get_right_body(), 1, 0.0)?;
    check("left-label", app.get_left_label(), -1, 0.5)?;
    check("nearest", app.get_nearest(), 0, 0.0)?;
    assert_eq!(app.get_left_selection(), 2);
    assert_eq!(dynamic.get("left-selection")?, Value::Int(2));

    app.set_use_capture(true);
    dynamic.set("use-capture", Value::Bool(true))?;
    let captured = render()?;
    assert_eq!(
        &captured.rgba[..368 * 202 * 4],
        &initial.rgba[..368 * 202 * 4]
    );

    app.set_left_depth(0.45);
    dynamic.set("left-depth", Value::Float(0.45))?;
    let panel = render()?;
    assert_eq!(color(&panel, 113, 145), VIOLET);
    assert_eq!(color(&panel, 255, 145), BACKGROUND);
    check("left-attachment", app.get_left_attachment(), 0, 0.45)?;

    app.set_left_depth(-1.0);
    dynamic.set("left-depth", Value::Float(-1.0))?;
    let cleared = render()?;
    assert_eq!(color(&cleared, 86, 101), BACKGROUND);
    assert_eq!(color(&cleared, 140, 101), BACKGROUND);
    assert_eq!(color(&cleared, 228, 101), AMBER);
    assert_eq!(color(&cleared, 113, 46), GREEN);
    assert!(!app.get_left_body().valid && !app.get_left_attachment().valid);
    assert_eq!(app.get_left_selection(), 0);
    assert_eq!(dynamic.get("left-selection")?, Value::Int(0));
    check("right-body", app.get_right_body(), 1, 0.0)?;

    app.set_left_active(false);
    dynamic.set("left-active", Value::Bool(false))?;
    let unloaded = render()?;
    assert_eq!(color(&unloaded, 113, 46), BACKGROUND);
    assert_eq!(color(&unloaded, 228, 101), AMBER);
    assert_eq!(color(&unloaded, 282, 101), AMBER);
    check("right-body", app.get_right_body(), 0, 0.0)?;
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn reflection_captures_sections_and_freezes_planes_between_sliced_faces() -> TestResult {
    use section_reflections_ui::SectionReflectionDemo;
    use xrack_runtime::Color;
    const SOURCE: &str = "examples/puzzle3d/section_reflections.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&module.module)?.create("SectionReflectionDemo")?;
    let mut app = SectionReflectionDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing section reflection demo")?,
    ));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = || -> TestResult<([[u8; 3]; 2], u64)> {
        let a = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let b = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(a.size, [384, 224]);
        assert_eq!(a.size, b.size);
        assert!(
            a.rgba == b.rgba,
            "AOT and interpreter reflection pixels differ"
        );
        let faces = gpu.scene_draw_stats().reflection_capture_faces;
        assert_eq!(faces, live_gpu.scene_draw_stats().reflection_capture_faces);
        let center = [96usize, 288].map(|x| {
            let i = (80 * 384 + x) * 4;
            [a.rgba[i], a.rgba[i + 1], a.rgba[i + 2]]
        });
        Ok((center, faces))
    };
    let (initial, faces) = render()?;
    let [removed, uncut] = initial;
    assert_ne!(removed, uncut);
    assert!(
        removed[2] > removed[0] && uncut[0] > uncut[2],
        "{initial:?}"
    );
    assert_eq!(faces, 12);
    assert_eq!(render()?, (initial, faces));

    app.set_cut_depth(2.0);
    dynamic.set("cut-depth", Value::Float(2.0))?;
    let ([cap, right], faces) = render()?;
    assert!(cap[1] > cap[0] && cap[2] > cap[0], "{cap:?}");
    assert_ne!(cap, removed);
    assert_eq!(right, uncut);
    assert_eq!(faces, 18);

    app.set_record_sections(true);
    dynamic.set("record-sections", Value::Bool(true))?;
    assert_eq!(render()?, ([cap, cap], 18));

    app.set_seal(Color(0xea7cd0ff));
    dynamic.set("seal", Value::Color(Color(0xea7cd0ff)))?;
    let ([recolored, matching], faces) = render()?;
    assert_ne!(recolored, cap);
    assert_eq!(recolored, matching);
    assert!([24, 30].contains(&faces));
    assert_eq!(render()?, ([recolored, recolored], faces));

    app.set_plane_layers(2);
    dynamic.set("plane-layers", Value::Int(2))?;
    let (unsectioned, clean_faces) = render()?;
    assert_eq!(unsectioned, [uncut, uncut]);
    app.set_cut_depth(1.0);
    dynamic.set("cut-depth", Value::Float(1.0))?;
    assert_eq!(render()?, ([uncut, uncut], clean_faces));

    app.set_record_sections(false);
    dynamic.set("record-sections", Value::Bool(false))?;
    app.set_seal(Color(0x54d5fcff));
    dynamic.set("seal", Value::Color(Color(0x54d5fcff)))?;
    app.set_slicing("individual-faces".into());
    dynamic.set("slicing", Value::String("individual-faces".into()))?;
    app.set_plane_layers(-1);
    dynamic.set("plane-layers", Value::Int(-1))?;
    let (waiting, started) = render()?;
    let previous = waiting[0];
    assert!([uncut, recolored].contains(&previous));
    assert_eq!(waiting[1], uncut);
    assert_eq!(started, clean_faces + 1);

    // Update after face 0. The capture must publish the frozen cut before the
    // scheduler starts another six faces with the new resolved planes.
    app.set_cut_depth(2.0);
    dynamic.set("cut-depth", Value::Float(2.0))?;
    let mut saw_frozen = false;
    for _ in 0..24 {
        let (sample, faces) = render()?;
        if sample == [cap, uncut] {
            assert!(
                saw_frozen,
                "the capture must publish all six old faces first"
            );
            assert_eq!(faces, started + 11);
            assert!(dynamic.take_error().is_none());
            return Ok(());
        }
        if sample == [removed, uncut] {
            saw_frozen = true;
        } else {
            assert_eq!(
                sample,
                [uncut, uncut],
                "a partially clipped cube was published"
            );
        }
    }
    Err("updated reflection did not publish".into())
}

#[test]
fn declared_section_follows_mounted_transform_and_pass_layers() -> TestResult {
    use declared_section_ui::DeclaredSectionDemo;
    const SOURCE: &str = "examples/puzzle3d/declared_section.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&module.module)?.create("DeclaredSectionDemo")?;
    let mut app = DeclaredSectionDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing declared section demo")?,
    ));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut cap_pixels = || -> TestResult<usize> {
        let a = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let b = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(a.size, [344, 232]);
        assert_eq!(a.size, b.size);
        assert!(a.rgba == b.rgba, "declarative section rendering differs");
        Ok(a.rgba
            .chunks_exact(4)
            .filter(|p| p[..3] == [84, 213, 252])
            .count())
    };
    let check = |name: &str, hit: xrack_runtime::Hit3D, index: i64, x: f64| -> TestResult {
        assert!(hit.valid);
        assert_eq!(hit.section_plane_index, index);
        assert!((hit.position.x - x).abs() < 0.0001);
        assert_eq!(dynamic.get(name)?, Value::Hit3D(hit));
        Ok(())
    };

    assert!(cap_pixels()? > 100);
    let hit = app.get_near_hit();
    // The outward cap normal is -normalize(inverse-transpose × (1, 1, 0)).
    assert!((hit.normal.x + 1.0 / 5.0_f64.sqrt()).abs() < 0.0001);
    assert!((hit.normal.y + 2.0 / 5.0_f64.sqrt()).abs() < 0.0001);
    check("near-hit", hit, 0, -0.4)?;

    app.set_show_capture(true);
    dynamic.set("show-capture", Value::Bool(true))?;
    assert_eq!(cap_pixels()?, 0);
    app.set_plane_layers(2);
    dynamic.set("plane-layers", Value::Int(2))?;
    assert!(cap_pixels()? > 100);

    app.set_slide(0.35);
    dynamic.set("slide", Value::Float(0.35))?;
    app.set_show_capture(false);
    dynamic.set("show-capture", Value::Bool(false))?;
    assert_eq!(cap_pixels()?, 0);
    check("near-hit", app.get_near_hit(), -1, -1.2)?;
    app.set_plane_layers(1);
    dynamic.set("plane-layers", Value::Int(1))?;
    assert!(cap_pixels()? > 100);
    check("near-hit", app.get_near_hit(), 0, 0.35)?;

    app.set_rotated(true);
    dynamic.set("rotated", Value::Bool(true))?;
    assert!(cap_pixels()? > 100);
    check("far-hit", app.get_far_hit(), 0, 0.35)?;

    app.set_mounted(false);
    dynamic.set("mounted", Value::Bool(false))?;
    assert_eq!(cap_pixels()?, 0);
    check("far-hit", app.get_far_hit(), -1, 1.2)?;
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn section_planes_keep_individual_colors_and_report_the_face_identity() -> TestResult {
    use section_styles_ui::SectionStylesDemo;
    const SOURCE: &str = "examples/puzzle3d/section_styles.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SectionStylesDemo")?;
    let app = SectionStylesDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing section styles demo")?,
    ));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, live: &mut PreviewScene| -> TestResult<_> {
        let image = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let interpreted = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(image.size, [344, 232]);
        assert_eq!(image.size, interpreted.size);
        assert!(
            image.rgba == interpreted.rgba,
            "AOT and interpreter cap colors differ"
        );
        Ok(image)
    };
    let pixel = |image: &xrack_assets::Raster, position: xrack_runtime::ProjectedPoint3D| {
        assert!(position.valid && position.inside);
        let x = position.point.x.0.round() as usize;
        let y = position.point.y.0.round() as usize;
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let hit = |name| -> TestResult<xrack_runtime::Hit3D> {
        match dynamic.get(name)? {
            Value::Hit3D(hit) => Ok(hit),
            _ => Err("expected hit3d".into()),
        }
    };
    let click = |aot: &mut PreviewScene, live: &mut PreviewScene, x| {
        let point = Point { x, y: 207.0 };
        aot.click(point);
        live.click(point);
    };

    let colored = render(&mut aot, &mut live)?;
    let orange = [255, 165, 80];
    let cyan = [100, 201, 239];
    let pink = [232, 148, 226];
    assert_eq!(pixel(&colored, app.get_front_sample()), orange);
    assert_eq!(pixel(&colored, app.get_side_sample()), cyan);
    assert_eq!(pixel(&colored, app.get_top_sample()), pink);

    for (name, native, index) in [
        ("front-ray", app.get_front_ray(), 0),
        ("side-ray", app.get_side_ray(), 1),
        ("top-ray", app.get_top_ray(), 2),
        ("front-hit", app.get_front_hit(), 0),
        ("side-hit", app.get_side_hit(), 1),
        ("top-hit", app.get_top_hit(), 2),
        ("nearest-side", app.get_nearest_side(), 1),
        ("source-hit", app.get_source_hit(), -1),
    ] {
        assert!(native.valid, "{name}");
        assert_eq!(native.object_id, "body");
        assert_eq!(native.section_plane_index, index, "{name}");
        assert_eq!(native, hit(name)?);
    }
    for (name, native, expected) in [
        ("front-index", app.get_front_index(), 0),
        ("side-index", app.get_side_index(), 1),
        ("top-index", app.get_top_index(), 2),
        ("nearest-index", app.get_nearest_index(), 1),
        ("source-index", app.get_source_index(), -1),
    ] {
        assert_eq!(native, expected, "{name}");
        assert_eq!(dynamic.get(name)?, Value::Int(expected));
    }

    click(&mut aot, &mut live, 58.0);
    let opened_side = render(&mut aot, &mut live)?;
    assert_ne!(pixel(&opened_side, app.get_side_sample()), cyan);
    assert_eq!(pixel(&opened_side, app.get_front_sample()), orange);
    assert_eq!(pixel(&opened_side, app.get_top_sample()), pink);
    assert_eq!(app.get_side_index(), -1);
    assert_eq!(dynamic.get("side-index")?, Value::Int(-1));
    assert!((app.get_side_ray().position.x - 1.5).abs() < 1e-6);
    assert_eq!(app.get_side_ray(), hit("side-ray")?);

    click(&mut aot, &mut live, 169.0);
    let only_top = render(&mut aot, &mut live)?;
    assert_ne!(pixel(&only_top, app.get_front_sample()), orange);
    assert_eq!(app.get_front_index(), -1);
    assert_eq!(dynamic.get("front-index")?, Value::Int(-1));
    assert_eq!(pixel(&only_top, app.get_top_sample()), pink);
    assert_eq!(app.get_top_index(), 2);

    click(&mut aot, &mut live, 58.0);
    click(&mut aot, &mut live, 280.0);
    let alternate = render(&mut aot, &mut live)?;
    let pictured = |color: [u8; 3]| {
        alternate
            .rgba
            .chunks_exact(4)
            .filter(|pixel| pixel[..3] == color)
            .count()
    };
    assert!(pictured(cyan) > 80 && pictured(pink) > 80);
    assert_eq!(pictured(orange), 0);
    assert_eq!(app.get_side_index(), 1);
    assert_eq!(app.get_top_index(), 2);
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn section_planes_intersect_for_caps_depth_and_mutable_queries() -> TestResult {
    use section_volume_ui::SectionVolumeDemo;
    const SOURCE: &str = "examples/puzzle3d/section_volume.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("SectionVolumeDemo")?;
    let app = SectionVolumeDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing section volume demo")?,
    ));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, live: &mut PreviewScene| -> TestResult<_> {
        let image = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let interpreted = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(image.size, [320, 222]);
        assert_eq!(image.size, interpreted.size);
        assert!(
            image.rgba == interpreted.rgba,
            "AOT and interpreter section volumes differ"
        );
        Ok(image)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let hit = |name| -> TestResult<xrack_runtime::Hit3D> {
        match dynamic.get(name)? {
            Value::Hit3D(hit) => Ok(hit),
            _ => Err("expected hit3d".into()),
        }
    };
    let click = |aot: &mut PreviewScene, live: &mut PreviewScene, x| {
        let point = Point { x, y: 197.0 };
        aot.click(point);
        live.click(point);
    };
    let sky = [20, 35, 55];
    let orange = |pixel: [u8; 3]| pixel[0] > 235 && pixel[2] < 110;
    let green = |pixel: [u8; 3]| pixel[1] > pixel[0] && pixel[1] > pixel[2];

    let capped = render(&mut aot, &mut live)?;
    assert_eq!(pixel(&capped, 120, 90), sky);
    assert_eq!(pixel(&capped, 190, 48), sky);
    assert!(orange(pixel(&capped, 200, 90)));
    assert!(green(pixel(&capped, 211, 5)));
    assert!(!green(pixel(&capped, 120, 5)));
    for (name, aot_hit) in [
        ("left-miss", app.get_left_miss()),
        ("top-miss", app.get_top_miss()),
        ("above-miss", app.get_above_miss()),
    ] {
        assert!(!aot_hit.valid && !hit(name)?.valid, "{name}");
    }
    assert_eq!(app.get_left_rows(), 0);
    assert_eq!(app.get_top_rows(), 0);
    assert_eq!(dynamic.get("left-rows")?, Value::Int(0));
    assert_eq!(dynamic.get("top-rows")?, Value::Int(0));
    let front = app.get_front_cap();
    let side = app.get_side_cap();
    let top = app.get_top_cap();
    for (name, sample) in [
        ("front-cap", &front),
        ("side-cap", &side),
        ("top-cap", &top),
    ] {
        assert_eq!(sample.object_id, "body", "{name}");
        assert_eq!(&hit(name)?, sample);
    }
    assert!((front.position.z - 0.4).abs() < 2e-5 && front.normal.z > 0.99);
    assert!((side.position.x + 0.2).abs() < 2e-5 && side.normal.x < -0.99);
    assert!((top.position.y - 0.6).abs() < 2e-5 && top.normal.y > 0.99);
    let corner = app.get_corner();
    assert!(corner.valid && (corner.position.x + 0.2).abs() < 2e-5);
    assert!((corner.position.y - 0.6).abs() < 2e-5 && (corner.position.z - 0.4).abs() < 2e-5);
    assert_eq!(corner, hit("corner")?);
    let solid = app.get_solid();
    assert!(solid.valid && (solid.position.z - 0.8).abs() < 1e-5);
    assert_eq!(solid, hit("solid")?);

    assert!(app.get_narrow_hit().valid && hit("narrow-hit")?.valid);
    click(&mut aot, &mut live, 156.0);
    let narrowed = render(&mut aot, &mut live)?;
    assert_eq!(pixel(&narrowed, 165, 90), sky);
    assert!(!app.get_narrow_hit().valid && !hit("narrow-hit")?.valid);
    let first = app
        .get_cuts()
        .into_iter()
        .next()
        .ok_or("missing side plane")?;
    assert!((first.point.x - 0.35).abs() < 1e-6);
    assert!((app.get_side_cap().position.x - 0.35).abs() < 2e-5);
    assert_eq!(hit("side-cap")?, app.get_side_cap());

    click(&mut aot, &mut live, 256.0);
    let alternate = render(&mut aot, &mut live)?;
    assert_eq!(pixel(&alternate, 152, 90), sky);
    assert!(
        orange(pixel(&alternate, 165, 90)),
        "alternate camera must share the narrower volume"
    );
    click(&mut aot, &mut live, 58.0);
    let open = render(&mut aot, &mut live)?;
    assert!(!orange(pixel(&open, 165, 90)) && !green(pixel(&open, 211, 5)));
    assert_eq!(hit("solid")?, solid);
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn section_caps_close_opaque_contours_and_preserve_source_hits() -> TestResult {
    use section_caps_ui::SectionCapsDemo;
    const SOURCE: &str = "examples/puzzle3d/section_caps.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("SectionCapsDemo")?;
    let mut app = SectionCapsDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing section cap demo")?,
    ));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, live: &mut PreviewScene| -> TestResult<_> {
        let image = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let interpreted = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(image.size, [320, 222]);
        assert_eq!(image.size, interpreted.size);
        assert!(
            image.rgba == interpreted.rgba,
            "AOT and interpreter caps differ"
        );
        Ok(image)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let hit = |name| -> TestResult<xrack_runtime::Hit3D> {
        match dynamic.get(name)? {
            Value::Hit3D(hit) => Ok(hit),
            _ => Err("expected hit3d".into()),
        }
    };
    let cap_color = |pixel: [u8; 3]| pixel[0] > 235 && pixel[2] < 110;
    let capped = render(&mut aot, &mut live)?;
    assert!(
        cap_color(pixel(&capped, 82, 87)),
        "ring did not receive a cap"
    );
    assert!(
        cap_color(pixel(&capped, 211, 76)),
        "instanced box did not receive a cap"
    );
    assert_eq!(
        pixel(&capped, 110, 87),
        [20, 35, 55],
        "ring hole was filled"
    );
    assert!(!app.get_hole_hit().valid && !hit("hole-hit")?.valid);
    let ring = app.get_ring_hit();
    let ring_ray = app.get_ring_ray();
    let nearest = app.get_ring_near();
    let box_hit = app.get_box_hit();
    assert_eq!(ring.object_id, "ring");
    assert_eq!(box_hit.object_id, "blocks");
    assert_eq!(box_hit.instance_index, 0);
    assert_eq!(app.get_box_instance(), box_hit);
    let root = dynamic.try_render()?;
    let view = root
        .children
        .iter()
        .find(|node| node.kind == xrack_runtime::ItemKind::SceneView3D)
        .ok_or("missing section viewport")?;
    let inspection = xrack_runtime::scene3d::inspect_scene_instances(
        view,
        [320.0, 174.0],
        u32::try_from(box_hit.row_index)?,
        Some([box_hit.mesh_node_index, box_hit.instance_index]),
    )
    .ok_or("missing source instance for cap")?;
    assert_eq!(inspection.count, 1);
    assert_eq!(inspection.instance.instance_index, 0);
    for (name, sample) in [
        ("ring-hit", &ring),
        ("ring-ray", &ring_ray),
        ("ring-near", &nearest),
        ("box-hit", &box_hit),
        ("box-instance", &box_hit),
    ] {
        assert_eq!(&hit(name)?, sample, "{name}");
        assert!(
            (sample.position.z - 0.35).abs() < 2e-5,
            "{name}: {sample:?}"
        );
        assert!(sample.normal.z > 0.99, "{name}: {sample:?}");
        assert!(
            (sample.local_position.z
                - if sample.object_id == "ring" {
                    0.35
                } else {
                    0.25
                })
            .abs()
                < 2e-5
        );
    }
    let original = app.get_physical_ring();
    assert!((original.position.z - 0.9).abs() < 1e-5);
    assert_eq!(hit("physical-ring")?, original);
    let depth = pixel(&capped, 68, 5);
    assert!(
        depth[1] > depth[0] && depth[1] > depth[2],
        "named depth misses cap: {depth:?}"
    );
    let open_sheet = pixel(&capped, 248, 145);
    assert!(open_sheet[1] > 170 && open_sheet[0] < 150, "{open_sheet:?}");

    app.set_alternate(true);
    dynamic.set("alternate", Value::Bool(true))?;
    let alternate = render(&mut aot, &mut live)?;
    assert!(
        cap_color(pixel(&alternate, 68, 87)),
        "alternate view dropped cap"
    );
    assert_eq!(
        pixel(&alternate, 96, 87),
        [20, 35, 55],
        "alternate filled the hole"
    );

    app.set_height_of_cut(0.08);
    dynamic.set("height-of-cut", Value::Float(0.08))?;
    let moved = render(&mut aot, &mut live)?;
    assert!(cap_color(pixel(&moved, 68, 87)));
    let depth = pixel(&moved, 68, 5);
    assert!(
        depth[2] > depth[1],
        "named depth did not move with cap: {depth:?}"
    );
    assert!((app.get_ring_ray().position.z - 0.08).abs() < 2e-5);
    assert_eq!(hit("ring-ray")?, app.get_ring_ray());

    app.set_height_of_cut(0.35);
    dynamic.set("height-of-cut", Value::Float(0.35))?;
    app.set_caps(false);
    app.set_alternate(false);
    dynamic.set("caps", Value::Bool(false))?;
    dynamic.set("alternate", Value::Bool(false))?;
    let open = render(&mut aot, &mut live)?;
    assert!(!cap_color(pixel(&open, 82, 87)));
    assert_eq!(
        pixel(&open, 248, 145),
        open_sheet,
        "open sheet changed when sealing"
    );
    assert!(app.get_ring_hit().position.z.abs() < 1e-5);
    assert_eq!(hit("ring-hit")?, app.get_ring_hit());
    assert_eq!(hit("physical-ring")?, original);
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn world_section_agrees_across_main_geometry_capture_depth_and_input() -> TestResult {
    use scene_section_ui::SceneSectionDemo;
    const SOURCE: &str = "examples/puzzle3d/scene_section.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("SceneSectionDemo")?;
    let mut app = SceneSectionDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing section demo")?,
    ));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, live: &mut PreviewScene| -> TestResult<_> {
        let image = xrack_assets::decode_png(aot.render(&mut gpu)?)?;
        let interpreted = xrack_assets::decode_png(live.render(&mut live_gpu)?)?;
        assert_eq!(image.size, [280, 226]);
        assert_eq!(image.size, interpreted.size);
        assert!(
            image.rgba == interpreted.rgba,
            "AOT and interpreter frames differ"
        );
        Ok(image)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let hit = |name| -> TestResult<xrack_runtime::Hit3D> {
        match dynamic.get(name)? {
            Value::Hit3D(hit) => Ok(hit),
            _ => Err("expected hit3d".into()),
        }
    };
    let click = |aot: &mut PreviewScene, live: &mut PreviewScene, x| {
        aot.click(Point { x, y: 104.0 });
        live.click(Point { x, y: 104.0 });
    };

    let initial = render(&mut aot, &mut live)?;
    let sky = [23, 36, 55];
    for point in [(102, 48), (107, 104), (108, 25), (105, 142)] {
        assert_eq!(pixel(&initial, point.0, point.1), sky, "{point:?}");
    }
    let [r, g, b] = pixel(&initial, 174, 48);
    assert!(b > 220 && g > r + 70, "{r}, {g}, {b}");
    assert!(
        pixel(&initial, 174, 25)[0] > 170,
        "transparent geometry remains"
    );
    let [left, right] = [pixel(&initial, 109, 6), pixel(&initial, 174, 6)];
    assert!(
        left[0] > left[1] && right[1] > right[0],
        "named depth: {left:?}, {right:?}"
    );

    assert!(!app.get_left_visible() && app.get_right_visible());
    assert_eq!(dynamic.get("left-visible")?, Value::Bool(false));
    assert_eq!(dynamic.get("right-visible")?, Value::Bool(true));
    assert_eq!(app.get_left_rows(), 0);
    assert_eq!(dynamic.get("left-rows")?, Value::Int(0));
    assert!(!app.get_left_hit().valid && !hit("left-hit")?.valid);
    assert_eq!(app.get_right_hit().object_id, "case-model");
    assert_eq!(app.get_right_hit(), hit("right-hit")?);
    assert!(pixel(&initial, 170, 142)[1] > 190, "wide line remains");
    assert!(
        pixel(&initial, 138, 153)[0] > 230,
        "visible point crosses the section edge"
    );
    assert!(!app.get_left_guide_hit().valid && !hit("left-guide-hit")?.valid);
    assert_eq!(app.get_right_guide_hit().object_id, "guide");
    assert_eq!(app.get_right_guide_hit(), hit("right-guide-hit")?);
    assert_eq!(app.get_marker_edge_hit().object_id, "marker");
    assert_eq!(app.get_marker_edge_hit(), hit("marker-edge-hit")?);
    let onward = app.get_onward_hit();
    assert_eq!(onward.object_id, "case-model");
    assert!((onward.position.x - 1.5).abs() < 1e-5);
    assert_eq!(onward, hit("onward-hit")?);

    let nearest = app.get_closest_section();
    let original = app.get_closest_world();
    assert_eq!(nearest.object_id, "case-model");
    assert!(nearest.position.x.abs() < 1e-6);
    assert!((nearest.position.y - 0.55).abs() < 1e-5);
    assert!((nearest.position.z - 0.225).abs() < 1e-5);
    assert!(nearest.normal.z > 0.99 && (nearest.u - 0.5).abs() < 1e-5);
    assert!((nearest.distance - 0.65_f64.hypot(0.675)).abs() < 1e-5);
    assert!((original.position.x + 0.65).abs() < 1e-5);
    assert!((original.distance - 0.675).abs() < 1e-5);
    assert_eq!(app.get_closest_row(), nearest);
    assert_eq!(hit("closest-row")?, nearest);
    assert_eq!(hit("closest-section")?, nearest);
    assert_eq!(hit("closest-world")?, original);
    let nearby = app.get_closest_band();
    let case_only = app.get_closest_case_row();
    assert_eq!(nearby.object_id, "inspection-band");
    assert_eq!(case_only.object_id, "case-model");
    assert!(nearby.position.x.abs() < 1e-6 && case_only.position.x.abs() < 1e-6);
    assert!(nearby.distance < case_only.distance);
    assert_eq!(hit("closest-band")?, nearby);
    assert_eq!(hit("closest-case-row")?, case_only);
    assert!(!app.get_closest_tight().valid && !hit("closest-tight")?.valid);
    assert_eq!(pixel(&initial, 13, 211), [64, 222, 112]);
    assert_eq!(pixel(&initial, 154, 211), [220, 115, 95]);
    for (name, native, expected) in [
        ("panel-left", app.get_panel_left(), false),
        ("panel-right", app.get_panel_right(), true),
        ("panel-ray-left", app.get_panel_ray_left(), false),
        ("panel-ray-right", app.get_panel_ray_right(), true),
    ] {
        let interpreted = hit(name)?;
        assert_eq!(native.valid, expected, "{name}");
        assert_eq!(interpreted.valid, expected, "{name}");
        assert_eq!(native.item_position(), interpreted.item_position());
    }

    for x in [107.0, 158.0] {
        click(&mut aot, &mut live, x);
    }
    assert_eq!(app.get_presses(), 1);
    assert_eq!(dynamic.get("presses")?, Value::Int(1));

    app.set_show_capture(true);
    dynamic.set("show-capture", Value::Bool(true))?;
    let alternate = render(&mut aot, &mut live)?;
    assert_eq!(pixel(&alternate, 107, 48), sky);
    assert!(pixel(&alternate, 131, 48)[2] > 220);
    assert_ne!(pixel(&alternate, 131, 48), pixel(&initial, 131, 48));
    assert!(!hit("panel-left")?.valid && hit("panel-right")?.valid);
    click(&mut aot, &mut live, 107.0);
    click(&mut aot, &mut live, 151.0);
    assert_eq!(app.get_presses(), 2);
    assert_eq!(dynamic.get("presses")?, Value::Int(2));

    app.set_section_x(0.8);
    dynamic.set("section-x", Value::Float(0.8))?;
    let moved = render(&mut aot, &mut live)?;
    assert_eq!(pixel(&moved, 131, 48), sky);
    let depth_strip = pixel(&moved, 137, 6);
    assert!(
        depth_strip[0] > depth_strip[1],
        "moving section invalidated named depth"
    );
    let depth_strip = pixel(&moved, 167, 6);
    assert!(
        depth_strip[1] > depth_strip[0],
        "retained geometry still writes depth"
    );
    assert!(!app.get_panel_ray_right().valid && !hit("panel-ray-right")?.valid);
    let moved_nearest = app.get_closest_section();
    assert!((moved_nearest.position.x - 0.8).abs() < 1e-5);
    assert_eq!(hit("closest-section")?, moved_nearest);
    assert_eq!(hit("closest-world")?, original);

    app.set_cutting(false);
    app.set_show_capture(false);
    dynamic.set("cutting", Value::Bool(false))?;
    dynamic.set("show-capture", Value::Bool(false))?;
    let whole = render(&mut aot, &mut live)?;
    assert!(pixel(&whole, 102, 48)[2] > 220);
    assert!(app.get_left_visible() && app.get_left_hit().valid);
    assert_eq!(app.get_left_rows(), 1);
    assert_eq!(dynamic.get("left-rows")?, Value::Int(1));
    assert!(app.get_panel_left().valid && hit("panel-left")?.valid);
    assert_eq!(app.get_closest_section(), original);
    assert_eq!(hit("closest-section")?, original);
    assert!(app.get_closest_tight().valid && hit("closest-tight")?.valid);
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn named_capture_input_matches_its_camera_region_and_draw_selection() -> TestResult {
    use capture_input_ui::CaptureInputDemo;

    const SOURCE: &str = "examples/puzzle3d/capture_input.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("CaptureInputDemo")?;
    let mut app = CaptureInputDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing capture demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let image = aot.render(&mut gpu)?;
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        Ok(xrack_assets::decode_png(image)?)
    };
    let click = |aot: &mut PreviewScene, interpreted: &mut PreviewScene, x, y| {
        let point = Point { x, y };
        aot.click(point);
        interpreted.click(point);
    };
    let hit = |name| -> TestResult<xrack_runtime::Hit3D> {
        match dynamic.get(name)? {
            Value::Hit3D(hit) => Ok(hit),
            _ => Err("unexpected hit type".into()),
        }
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let initial = render(&mut aot, &mut interpreted)?;
    let frame = aot.inspect_frame().ok_or("missing capture frame")?;
    let view = frame
        .0
        .children
        .iter()
        .find(|node| node.element_id() == Some("view"))
        .ok_or("missing capture viewport")?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing capture model".into());
    };
    let display_row = model.named_row("display").ok_or("missing display row")?;
    let int_rows = |name| -> TestResult<Vec<i64>> {
        match dynamic.get(name)? {
            Value::IntModel(rows) => Ok(rows.snapshot()),
            Value::IntList(rows) => Ok(rows),
            _ => Err("expected capture selection rows".into()),
        }
    };
    assert_eq!(app.get_visible_rows(), [display_row]);
    assert_eq!(int_rows("visible-rows")?, [display_row]);
    assert!(app.get_clipped_rows().is_empty() && int_rows("clipped-rows")?.is_empty());
    let [r, _, b] = pixel(&initial, 49, 66);
    assert!(b > r.saturating_add(65));
    let [r, g, _] = pixel(&initial, 182, 66);
    assert!(g > r.saturating_add(50));
    assert_eq!(app.get_display_hit().item_source(), "console");
    assert_eq!(hit("display-hit")?, app.get_display_hit());
    assert_eq!(app.get_card_hit().object_id, "card");
    assert_eq!(
        hit("card-hit")?.item_position(),
        app.get_card_hit().item_position()
    );
    assert!(!app.get_clipped_hit().valid && !hit("clipped-hit")?.valid);
    for x in [38.0, 57.0, 159.0, 204.0] {
        click(&mut aot, &mut interpreted, x, 80.0);
    }
    render(&mut aot, &mut interpreted)?;
    assert_eq!((app.get_card_clicks(), app.get_display_clicks()), (1, 1));
    assert_eq!(dynamic.get("card-clicks")?, Value::Int(1));
    assert_eq!(dynamic.get("display-clicks")?, Value::Int(1));

    app.set_opaque_only(true);
    dynamic.set("opaque-only", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    assert!(!app.get_card_hit().valid && !hit("card-hit")?.valid);
    assert!(app.get_display_hit().valid && hit("display-hit")?.valid);
    click(&mut aot, &mut interpreted, 57.0, 80.0);
    click(&mut aot, &mut interpreted, 159.0, 80.0);
    render(&mut aot, &mut interpreted)?;
    assert_eq!((app.get_card_clicks(), app.get_display_clicks()), (1, 2));

    app.set_input_active(false);
    dynamic.set("input-active", Value::Bool(false))?;
    render(&mut aot, &mut interpreted)?;
    assert!(!app.get_display_hit().valid && !hit("display-hit")?.valid);
    assert!(app.get_visible_rows().is_empty() && int_rows("visible-rows")?.is_empty());
    click(&mut aot, &mut interpreted, 159.0, 80.0);
    assert_eq!(app.get_display_clicks(), 2);
    assert_eq!(dynamic.get("display-clicks")?, Value::Int(2));
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn controller_rays_route_contacts_to_the_correct_loaded_item2d() -> TestResult {
    use spatial_controller_ui::SpatialControllerDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_controller.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("SpatialControllerDemo")?;
    let mut app = SpatialControllerDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing controller demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult {
        let image = aot.render(&mut gpu)?;
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        Ok(())
    };
    let send = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| {
        let point = Point { x: 65.0, y: 175.0 };
        aot.click(point);
        interpreted.click(point);
    };

    render(&mut aot, &mut interpreted)?;
    let left = app.get_left_ray();
    let right = app.get_right_ray();
    assert!(left.valid && right.valid);
    assert_eq!(left.object_id, "panel");
    assert_eq!(right.object_id, "panel");
    assert_ne!(left.item_source(), right.item_source());
    assert_eq!(left.item_source(), app.get_left_screen().item_source());
    assert!((left.item_position().x.0 - 30.0).abs() < 0.01);
    assert!((left.item_position().y.0 - 24.0).abs() < 0.01);
    assert!(left.normal.z > 0.99);
    let hit = |property| -> TestResult<xrack_runtime::Hit3D> {
        match dynamic.get(property)? {
            Value::Hit3D(hit) => Ok(hit),
            _ => Err("unexpected controller query type".into()),
        }
    };
    let dynamic_left = hit("left-ray")?;
    let dynamic_screen = hit("left-screen")?;
    let dynamic_right = hit("right-ray")?;
    assert_eq!(dynamic_left.item_position(), left.item_position());
    assert_eq!(dynamic_left.item_source(), dynamic_screen.item_source());
    assert_ne!(dynamic_left.item_source(), dynamic_right.item_source());
    assert!(dynamic_left.valid && dynamic_right.valid);

    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_presses(), 0);
    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_presses(), 1);
    assert_eq!(dynamic.get("presses")?, Value::Int(1));

    send(&mut aot, &mut interpreted);
    app.set_use_right(true);
    app.set_contact_pressed(true);
    dynamic.set("use-right", Value::Bool(true))?;
    dynamic.set("contact-pressed", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_presses(), 1);
    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_presses(), 2);
    assert_eq!(dynamic.get("presses")?, Value::Int(2));

    app.set_covered(true);
    dynamic.set("covered", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    assert!(!app.get_right_ray().valid);
    assert_eq!(dynamic.get("right-ray")?, Value::Hit3D(Default::default()));

    app.set_use_pad(true);
    app.set_use_right(false);
    dynamic.set("use-pad", Value::Bool(true))?;
    dynamic.set("use-right", Value::Bool(false))?;
    render(&mut aot, &mut interpreted)?;
    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_downs(), 1);
    assert_eq!(dynamic.get("downs")?, Value::Int(1));
    app.set_accepts_controller(false);
    dynamic.set("accepts-controller", Value::Bool(false))?;
    render(&mut aot, &mut interpreted)?;
    assert_eq!((app.get_cancels(), app.get_ups()), (1, 0));
    assert_eq!(dynamic.get("cancels")?, Value::Int(1));
    assert_eq!(dynamic.get("ups")?, Value::Int(0));
    assert!(!app.get_left_ray().valid && !app.get_left_screen().valid);

    app.set_accepts_controller(true);
    app.set_contact_pressed(true);
    dynamic.set("accepts-controller", Value::Bool(true))?;
    dynamic.set("contact-pressed", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_downs(), 2);
    assert_eq!(dynamic.get("downs")?, Value::Int(2));

    app.set_accepts_picking(false);
    dynamic.set("accepts-picking", Value::Bool(false))?;
    render(&mut aot, &mut interpreted)?;
    assert_eq!((app.get_cancels(), app.get_ups()), (2, 0));
    assert_eq!(dynamic.get("cancels")?, Value::Int(2));
    assert_eq!(dynamic.get("ups")?, Value::Int(0));
    assert!(!app.get_left_ray().valid && !app.get_left_screen().valid);
    assert!(!hit("left-ray")?.valid && !hit("left-screen")?.valid);
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn unified_scene_hits_follow_depth_and_route_only_item_contacts_in_both_backends() -> TestResult {
    use viewport_ui_depth_ui::UnifiedSceneHitDemo;

    const SOURCE: &str = "examples/puzzle3d/viewport_ui_depth.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("UnifiedSceneHitDemo")?;
    let mut app = UnifiedSceneHitDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing unified hit demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene,
                      interpreted: &mut PreviewScene,
                      app: &UnifiedSceneHitDemo,
                      kind: &str,
                      id: &str|
     -> TestResult {
        assert!(
            aot.render(&mut gpu)? == interpreted.render(&mut other)?,
            "{kind} {id}"
        );
        for (name, hit) in [
            ("screen-hit", app.get_screen_hit()),
            ("world-hit", app.get_world_hit()),
        ] {
            let Value::Hit3D(live_hit) = dynamic.get(name)? else {
                return Err(format!("{name} did not return a hit").into());
            };
            for result in [hit, live_hit] {
                assert_eq!(result.hit_kind(), kind, "{name}");
                assert_eq!(result.object_id, id, "{name}");
                if result.item_input() {
                    if id == "screen" {
                        assert_eq!(result.item_source(), "unified-console");
                    } else {
                        assert!(result.item_source().starts_with("@xrack-panel/"));
                    }
                } else {
                    assert!(result.item_source().is_empty());
                }
                if kind == "item" {
                    assert!((result.item_position().x.0 - 45.0).abs() < 0.001);
                    assert!((result.item_position().y.0 - 30.0).abs() < 0.001);
                }
            }
        }
        assert_eq!(
            dynamic.get("panel-clicks")?,
            Value::Int(app.get_panel_clicks())
        );
        assert_eq!(
            dynamic.get("display-clicks")?,
            Value::Int(app.get_display_clicks())
        );
        Ok(())
    };
    let send = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| {
        let button = Point { x: 281.0, y: 238.0 };
        aot.click(button);
        interpreted.click(button);
    };
    let check_hits = |app: &UnifiedSceneHitDemo,
                      screen: &[(&str, &str)],
                      world: &[(&str, &str)]|
     -> TestResult {
        for (name, hits, expected) in [
            ("screen-hits", app.get_screen_hits(), screen),
            ("world-hits", app.get_world_hits(), world),
        ] {
            let Value::Hit3DList(live_hits) = dynamic.get(name)? else {
                return Err(format!("{name} did not return a hit list").into());
            };
            let live_hits = live_hits.snapshot();
            assert_eq!(hits.len(), expected.len(), "{name}");
            assert_eq!(live_hits.len(), expected.len(), "{name}");
            for ((compiled, interpreted), &(kind, id)) in hits.iter().zip(&live_hits).zip(expected)
            {
                for hit in [compiled, interpreted] {
                    assert_eq!(
                        (hit.hit_kind(), hit.object_id.as_str()),
                        (kind, id),
                        "{name}"
                    );
                }
                assert_eq!(compiled.distance, interpreted.distance, "{name} {id}");
                assert_eq!(compiled.position, interpreted.position, "{name} {id}");
                assert_eq!(compiled.normal, interpreted.normal, "{name} {id}");
                assert_eq!(
                    compiled.item_child_id(),
                    interpreted.item_child_id(),
                    "{name} {id}"
                );
                assert_eq!(
                    compiled.item_child_kind(),
                    interpreted.item_child_kind(),
                    "{name} {id}"
                );
                assert_eq!(
                    compiled.item_child_position(),
                    interpreted.item_child_position(),
                    "{name} {id}"
                );
                assert_eq!(
                    compiled.item_input(),
                    interpreted.item_input(),
                    "{name} {id}"
                );
                assert_eq!(
                    compiled.item_position(),
                    interpreted.item_position(),
                    "{name} {id}"
                );
                let source = compiled.item_source();
                if source.starts_with("@xrack-panel/") {
                    // The mount token names a panel in its own component instance.
                    assert!(interpreted.item_source().starts_with("@xrack-panel/"));
                } else {
                    assert_eq!(source, interpreted.item_source(), "{name} {id}");
                }
            }
            assert!(
                hits.windows(2)
                    .all(|pair| pair[0].distance < pair[1].distance)
            );
        }
        Ok(())
    };
    let check_child = |app: &UnifiedSceneHitDemo, id, kind, [x, y]: [f64; 2]| -> TestResult {
        for (name, hit) in [
            ("screen-hit", app.get_screen_hit()),
            ("world-hit", app.get_world_hit()),
        ] {
            let Value::Hit3D(live_hit) = dynamic.get(name)? else {
                return Err(format!("{name} did not return a hit").into());
            };
            for result in [hit, live_hit] {
                assert_eq!(result.item_child_id(), id, "{name}");
                assert_eq!(result.item_child_kind(), kind, "{name} {id}");
                let local = result.item_child_position();
                assert!((local.x.0 - x).abs() < 0.001, "{name} {id}: {local:?}");
                assert!((local.y.0 - y).abs() < 0.001, "{name} {id}: {local:?}");
            }
        }
        assert_eq!(
            app.get_child_position(),
            app.get_screen_hit().item_child_position()
        );
        assert_eq!(
            dynamic.get("child-position")?,
            Value::Point2D(app.get_child_position())
        );
        Ok(())
    };
    render(&mut aot, &mut interpreted, &app, "item", "panel")?;
    let front_panel = [("item", "panel"), ("geometry", "body")];
    check_hits(&app, &front_panel, &front_panel)?;
    let check_box = |app: &UnifiedSceneHitDemo, all, visible| -> TestResult {
        check_scene_rectangle(
            [
                app.get_box_nodes(),
                app.get_boxed(),
                app.get_visible_boxed(),
            ],
            [
                dynamic.get("box-nodes")?,
                dynamic.get("boxed")?,
                dynamic.get("visible-boxed")?,
            ],
            all,
            visible,
        )
    };
    check_box(&app, &[0, 1], &[1])?;
    let (start, end) = (app.get_rect_start(), app.get_rect_end());
    app.set_rect_start(end);
    dynamic.set("rect-start", Value::Point2D(end))?;
    check_box(&app, &[], &[])?;
    app.set_rect_end(start);
    dynamic.set("rect-end", Value::Point2D(start))?;
    check_box(&app, &[0, 1], &[1])?;
    check_child(&app, "unified-panel-button", "Button", [35.0, 20.0])?;
    for (probe, id, kind, position) in [
        (1, "panel-note", "Text", [11.0, 10.0]),
        (2, "rounded-frame", "Rectangle", [1.0, 1.0]),
        (3, "unified-panel-button", "Button", [35.0, 20.0]),
        (0, "unified-panel-button", "Button", [35.0, 20.0]),
    ] {
        app.set_child_probe(probe);
        dynamic.set("child-probe", Value::Int(probe))?;
        render(&mut aot, &mut interpreted, &app, "item", "panel")?;
        check_child(&app, id, kind, position)?;
        check_hits(&app, &front_panel, &front_panel)?;
    }
    for _ in 0..2 {
        send(&mut aot, &mut interpreted);
        render(&mut aot, &mut interpreted, &app, "item", "panel")?;
    }
    assert_eq!((app.get_panel_clicks(), app.get_display_clicks()), (1, 0));

    let check_input = |app: &UnifiedSceneHitDemo, expected| -> TestResult {
        assert_eq!(app.get_screen_input(), expected);
        assert_eq!(dynamic.get("screen-input")?, Value::Bool(expected));
        for (name, actual) in [
            ("input-hit", app.get_input_hit()),
            ("ray-input-hit", app.get_ray_input_hit()),
        ] {
            let Value::Hit3D(live_hit) = dynamic.get(name)? else {
                return Err(format!("{name} did not return a hit").into());
            };
            assert_eq!(actual.valid, expected, "{name}");
            assert_eq!(live_hit.valid, expected, "{name}");
        }
        assert_eq!(app.get_world_hit().item_input(), expected);
        assert_eq!(app.get_screen_hits()[0].item_input(), expected);
        assert_eq!(app.get_world_hits()[0].item_input(), expected);
        Ok(())
    };
    check_input(&app, true)?;
    app.set_controller_enabled(false);
    dynamic.set("controller-enabled", Value::Bool(false))?;
    render(&mut aot, &mut interpreted, &app, "item", "panel")?;
    check_hits(&app, &front_panel, &front_panel)?;
    check_input(&app, false)?;
    check_child(&app, "unified-panel-button", "Button", [35.0, 20.0])?;
    send(&mut aot, &mut interpreted);
    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted, &app, "item", "panel")?;
    assert_eq!((app.get_panel_clicks(), app.get_display_clicks()), (1, 0));

    app.set_controller_enabled(true);
    app.set_texture_enabled(false);
    dynamic.set("controller-enabled", Value::Bool(true))?;
    dynamic.set("texture-enabled", Value::Bool(false))?;
    render(&mut aot, &mut interpreted, &app, "item", "panel")?;
    check_hits(&app, &front_panel, &front_panel)?;
    check_input(&app, false)?;
    check_box(&app, &[0, 1], &[1])?;
    app.set_panel_pickable(false);
    dynamic.set("panel-pickable", Value::Bool(false))?;
    render(&mut aot, &mut interpreted, &app, "geometry", "body")?;
    check_hits(&app, &front_panel[1..], &front_panel[1..])?;
    check_box(&app, &[0], &[0])?;
    app.set_panel_pickable(true);
    app.set_texture_enabled(true);
    dynamic.set("panel-pickable", Value::Bool(true))?;
    dynamic.set("texture-enabled", Value::Bool(true))?;

    app.set_mode(1);
    dynamic.set("mode", Value::Int(1))?;
    render(&mut aot, &mut interpreted, &app, "geometry", "cover")?;
    let depth = [
        ("geometry", "cover"),
        ("item", "panel"),
        ("item", "screen"),
        ("geometry", "body"),
        ("item", "rear-panel"),
    ];
    check_hits(&app, &depth, &depth)?;
    check_box(&app, &[0, 1, 2, 3, 4], &[2])?;
    app.set_cover_pickable(false);
    dynamic.set("cover-pickable", Value::Bool(false))?;
    render(&mut aot, &mut interpreted, &app, "geometry", "screen")?;
    check_box(&app, &[0, 1, 3, 4], &[])?;
    app.set_cover_pickable(true);
    dynamic.set("cover-pickable", Value::Bool(true))?;
    render(&mut aot, &mut interpreted, &app, "geometry", "cover")?;
    app.set_ray_limit(4.5);
    dynamic.set("ray-limit", Value::Float(4.5))?;
    check_hits(&app, &depth, &depth[..1])?;
    app.set_ray_limit(10.0);
    dynamic.set("ray-limit", Value::Float(10.0))?;
    // A nearer opaque mesh blocks the panel and has no 2D input target.
    send(&mut aot, &mut interpreted);
    send(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted, &app, "geometry", "cover")?;
    assert_eq!((app.get_panel_clicks(), app.get_display_clicks()), (1, 0));

    // Selecting a deeper list entry explicitly routes to its own texture.
    app.set_hit_index(2);
    dynamic.set("hit-index", Value::Int(2))?;
    for _ in 0..2 {
        send(&mut aot, &mut interpreted);
        render(&mut aot, &mut interpreted, &app, "geometry", "cover")?;
    }
    assert_eq!((app.get_panel_clicks(), app.get_display_clicks()), (1, 1));
    app.set_hit_index(-1);
    dynamic.set("hit-index", Value::Int(-1))?;

    app.set_mode(2);
    dynamic.set("mode", Value::Int(2))?;
    render(&mut aot, &mut interpreted, &app, "item", "screen")?;
    let display = [("item", "screen"), ("geometry", "body")];
    check_hits(&app, &display, &display)?;
    check_child(&app, "unified-display-button", "Button", [35.0, 20.0])?;
    for _ in 0..2 {
        send(&mut aot, &mut interpreted);
        render(&mut aot, &mut interpreted, &app, "item", "screen")?;
    }
    assert_eq!((app.get_panel_clicks(), app.get_display_clicks()), (1, 2));

    app.set_texture_enabled(false);
    dynamic.set("texture-enabled", false.into())?;
    render(&mut aot, &mut interpreted, &app, "geometry", "screen")?;
    let geometry = [("geometry", "screen"), ("geometry", "body")];
    check_hits(&app, &geometry, &geometry)?;
    app.set_mode(3);
    dynamic.set("mode", Value::Int(3))?;
    render(&mut aot, &mut interpreted, &app, "miss", "")?;
    check_hits(&app, &[], &[])?;
    check_box(&app, &[], &[])?;
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn blended_instances_and_mounted_panels_share_depth_and_pointer_capture() -> TestResult {
    use viewport_ui_depth_ui::ViewportUiDepthDemo;
    use xrack_renderer_wgpu::preview::PointerContact;
    use xrack_runtime::{Length, Node, Point2D, PointerButton, PointerEvent, scene3d};

    const SOURCE: &str = "examples/puzzle3d/viewport_ui_depth.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("ViewportUiDepthDemo")?;
    let mut app = ViewportUiDepthDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing viewport demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let image = aot.render(&mut gpu)?;
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        Ok(xrack_assets::decode_png(image)?)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let i = (y * image.size[0] as usize + x) * 4;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
    };
    let counts = |app: &ViewportUiDepthDemo, card, display| -> TestResult {
        assert_eq!(
            (app.get_panel_clicks(), app.get_display_clicks()),
            (card, display)
        );
        assert_eq!(dynamic.get("panel-clicks")?, Value::Int(card));
        assert_eq!(dynamic.get("display-clicks")?, Value::Int(display));
        Ok(())
    };
    let left = Point { x: 82.0, y: 80.0 };
    let right = Point { x: 178.0, y: 80.0 };
    let in_front = render(&mut aot, &mut interpreted)?;
    fn current_view(preview: &PreviewScene) -> TestResult<&Node> {
        let (root, _, _) = preview.inspect_frame().ok_or("missing instance frame")?;
        root.children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or_else(|| "missing instance viewport".into())
    }
    let local = Point2D::new(Length(82.0), Length(80.0));
    let [anchor_aot, anchor_interpreted] = [&aot, &interpreted].map(|scene| -> TestResult<_> {
        scene3d::inspect_scene_surface_anchor(current_view(scene)?, [260.0, 160.0], local)
            .ok_or_else(|| "missing left instance surface".into())
    });
    let (anchor_aot, original_point) = anchor_aot?;
    let (anchor_interpreted, live_point) = anchor_interpreted?;
    assert_eq!(original_point, live_point);
    let resolve = |scene: &PreviewScene, anchor| -> TestResult<_> {
        Ok(
            scene3d::resolve_scene_surface_anchors(current_view(scene)?, [260.0, 160.0], &[anchor])
                [0],
        )
    };
    assert!(pixel(&in_front, 50, 59)[1] > 150);
    assert!(app.get_left_visible() && app.get_controller_visible());
    assert_eq!(dynamic.get("left-visible")?, Value::Bool(true));
    assert_eq!(dynamic.get("controller-visible")?, Value::Bool(true));
    assert_eq!((app.get_left_instance(), app.get_right_instance()), (0, 1));
    assert_eq!(dynamic.get("left-instance")?, Value::Int(0));
    assert_eq!(dynamic.get("right-instance")?, Value::Int(1));
    let inspect = |preview: &PreviewScene, index| -> TestResult<_> {
        let (root, layout, _) = preview.inspect_frame().ok_or("missing frame")?;
        let slot = root
            .children
            .iter()
            .position(|node| node.element_id() == Some("view"))
            .ok_or("missing viewport")?;
        let view = &root.children[slot];
        let layout = layout.at_path(&[slot]).ok_or("missing viewport layout")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing prepared model".into());
        };
        let row = u32::try_from(model.named_row("displays").ok_or("missing batch")?)?;
        xrack_runtime::scene3d::inspect_scene_instances(
            view,
            [layout.bounds.width.into(), layout.bounds.height.into()],
            row,
            Some([-1, index]),
        )
        .ok_or_else(|| "missing drawable instance".into())
    };
    for index in [0, 1] {
        let compiled = inspect(&aot, index)?;
        let dynamic = inspect(&interpreted, index)?;
        assert_eq!(compiled.instance, dynamic.instance);
        assert_eq!(compiled.anchor, dynamic.anchor);
        assert_eq!((compiled.count, dynamic.count), (2, 2));
    }
    for point in [left, right] {
        aot.click(point);
        interpreted.click(point);
    }
    counts(&app, 0, 2)?;

    // These copies share the same scene row and source control.
    aot.begin_pointer(left);
    interpreted.begin_pointer(left);
    aot.release_pointer(right, true);
    interpreted.release_pointer(right, true);
    counts(&app, 0, 2)?;

    aot.begin_pointer(left);
    interpreted.begin_pointer(left);
    app.set_display_front(false);
    dynamic.set("display-front", Value::Bool(false))?;
    let behind = render(&mut aot, &mut interpreted)?;
    let moved_point = resolve(&aot, &anchor_aot)?.ok_or("lost translated instance")?;
    assert_eq!(
        resolve(&interpreted, &anchor_interpreted)?,
        Some(moved_point)
    );
    assert!((original_point.z - moved_point.z - 1.6).abs() < 1e-5);
    assert_eq!(pixel(&behind, 50, 59), [40, 110, 220]);
    assert_eq!(pixel(&behind, 149, 59), pixel(&in_front, 149, 59));
    aot.release_pointer(left, true);
    interpreted.release_pointer(left, true);
    counts(&app, 0, 2)?;
    assert!(!app.get_left_visible() && !app.get_controller_visible());
    assert_eq!(dynamic.get("left-visible")?, Value::Bool(false));
    assert_eq!(dynamic.get("controller-visible")?, Value::Bool(false));
    assert_eq!(app.get_right_instance(), 1);
    assert_eq!(dynamic.get("right-instance")?, Value::Int(1));
    for point in [left, right] {
        aot.click(point);
        interpreted.click(point);
    }
    counts(&app, 1, 3)?;

    app.set_display_front(true);
    dynamic.set("display-front", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    let original_row = app.get_left_row();
    aot.begin_pointer(left);
    interpreted.begin_pointer(left);
    app.set_insert_spacer(true);
    dynamic.set("insert-spacer", Value::Bool(true))?;
    app.invoke_reorder();
    dynamic.invoke("reorder", &[])?;
    render(&mut aot, &mut interpreted)?;
    assert_eq!(resolve(&aot, &anchor_aot)?, Some(original_point));
    assert_eq!(
        resolve(&interpreted, &anchor_interpreted)?,
        Some(original_point)
    );
    assert_eq!(app.get_left_row(), original_row + 1);
    assert_eq!(dynamic.get("left-row")?, Value::Int(original_row + 1));
    assert_eq!(app.get_left_instance(), 1);
    assert_eq!(dynamic.get("left-instance")?, Value::Int(1));
    aot.release_pointer(left, true);
    interpreted.release_pointer(left, true);
    counts(&app, 1, 4)?;

    aot.begin_pointer(left);
    interpreted.begin_pointer(left);
    app.invoke_replace_placement(1);
    dynamic.invoke("replace-placement", &[Value::Int(1)])?;
    render(&mut aot, &mut interpreted)?;
    assert!(resolve(&aot, &anchor_aot)?.is_none());
    assert!(resolve(&interpreted, &anchor_interpreted)?.is_none());
    assert_eq!(app.get_left_instance(), 1);
    assert_eq!(dynamic.get("left-instance")?, Value::Int(1));
    aot.release_pointer(left, true);
    interpreted.release_pointer(left, true);
    counts(&app, 1, 4)?;
    aot.click(left);
    interpreted.click(left);
    counts(&app, 1, 5)?;

    let send_hit = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| {
        let point = Point { x: 72.0, y: 205.0 };
        aot.click(point);
        interpreted.click(point);
    };
    send_hit(&mut aot, &mut interpreted);
    app.set_hit_right(true);
    dynamic.set("hit-right", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    send_hit(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    counts(&app, 1, 5)?;

    send_hit(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    send_hit(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    counts(&app, 1, 6)?;

    send_hit(&mut aot, &mut interpreted);
    app.set_hit_miss(true);
    app.set_hit_pressed(true);
    dynamic.set("hit-miss", Value::Bool(true))?;
    dynamic.set("hit-pressed", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    send_hit(&mut aot, &mut interpreted);
    app.set_hit_miss(false);
    dynamic.set("hit-miss", Value::Bool(false))?;
    render(&mut aot, &mut interpreted)?;
    send_hit(&mut aot, &mut interpreted);
    render(&mut aot, &mut interpreted)?;
    counts(&app, 1, 6)?;

    app.set_display_front(false);
    dynamic.set("display-front", Value::Bool(false))?;
    let opaque_card = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&opaque_card, 50, 59), [40, 110, 220]);
    assert!(!app.get_left_visible() && !app.get_controller_visible());
    aot.begin_pointer(left);
    interpreted.begin_pointer(left);
    app.set_panel_pickable(false);
    dynamic.set("panel-pickable", Value::Bool(false))?;
    let pass_through = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&pass_through, 50, 59), [40, 110, 220]);
    assert!(app.get_left_visible() && app.get_controller_visible());
    assert_eq!(dynamic.get("left-visible")?, Value::Bool(true));
    assert_eq!(dynamic.get("controller-visible")?, Value::Bool(true));
    aot.release_pointer(left, true);
    interpreted.release_pointer(left, true);
    counts(&app, 1, 6)?;

    let finger = PointerContact {
        id: 23,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            is_touch: true,
            ..Default::default()
        },
    };
    for scene in [&mut aot, &mut interpreted] {
        scene.click(left);
        scene.press_contact(finger, left, false);
        scene.finish_contact(finger, left, true, false);
    }
    counts(&app, 1, 8)?;

    app.set_panel_pickable(true);
    dynamic.set("panel-pickable", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    aot.click(left);
    interpreted.click(left);
    counts(&app, 2, 8)?;
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn viewport_selection_keeps_pointer_texture_queries_and_contacts_in_sync() -> TestResult {
    use filtered_viewport_input_ui::FilteredViewportInputDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/filtered_viewport_input.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("FilteredViewportInputDemo")?;
    let mut app = FilteredViewportInputDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing viewport demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let bytes = aot.render(&mut gpu)?;
        assert_eq!(bytes, interpreted.render(&mut preview_gpu)?);
        Ok(xrack_assets::decode_png(bytes)?)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let i = (y * image.size[0] as usize + x) * 4;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
    };
    let source_active = |preview: &PreviewScene| -> TestResult<bool> {
        let (root, layout, _) = preview.inspect_frame().ok_or("missing frame")?;
        let slot = root
            .children
            .iter()
            .position(|node| node.element_id() == Some("console"))
            .ok_or("missing console")?;
        Ok(xrack_layout::scene_texture_source_active(
            root,
            layout,
            &[slot],
            "console",
        ))
    };
    let left = Point { x: 76.0, y: 80.0 };
    let right = Point { x: 204.0, y: 80.0 };
    let blocked = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&blocked, 44, 59), pixel(&blocked, 170, 59));
    assert!(!app.get_screen_hit() && !app.get_world_hit());
    assert_eq!(dynamic.get("screen-hit")?, Value::Bool(false));
    assert_eq!(dynamic.get("world-hit")?, Value::Bool(false));
    for point in [left, right] {
        aot.click(point);
        interpreted.click(point);
    }
    assert_eq!((app.get_planar_clicks(), app.get_texture_clicks()), (0, 0));
    assert_eq!(dynamic.get("planar-clicks")?, Value::Int(0));
    assert_eq!(dynamic.get("texture-clicks")?, Value::Int(0));

    app.set_mode(1);
    dynamic.set("mode", Value::Int(1))?;
    let revealed = render(&mut aot, &mut interpreted)?;
    let [r, _, b] = pixel(&revealed, 44, 59);
    assert!(b > r.saturating_add(80));
    let [r, g, _] = pixel(&revealed, 170, 59);
    assert!(g > r.saturating_add(80));
    assert!(app.get_screen_hit() && app.get_world_hit());
    assert_eq!(dynamic.get("screen-hit")?, Value::Bool(true));
    assert_eq!(dynamic.get("world-hit")?, Value::Bool(true));
    assert_eq!(app.get_full_scene_hit(), "shields/right");
    assert_eq!(
        dynamic.get("full-scene-hit")?,
        Value::from("shields/right".to_owned())
    );
    assert!(source_active(&aot)? && source_active(&interpreted)?);
    for point in [left, right] {
        aot.click(point);
        interpreted.click(point);
    }
    assert_eq!((app.get_planar_clicks(), app.get_texture_clicks()), (1, 1));
    assert_eq!(dynamic.get("planar-clicks")?, Value::Int(1));
    assert_eq!(dynamic.get("texture-clicks")?, Value::Int(1));

    let contact = Point { x: 186.0, y: 177.0 };
    aot.click(contact);
    interpreted.click(contact);
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_contact_downs(), 1);
    assert_eq!(dynamic.get("contact-downs")?, Value::Int(1));
    app.set_mode(2);
    dynamic.set("mode", Value::Int(2))?;
    let hidden = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&hidden, 170, 59), pixel(&hidden, 154, 15));
    assert!(!app.get_screen_hit() && !app.get_world_hit());
    assert_eq!(dynamic.get("screen-hit")?, Value::Bool(false));
    assert_eq!(dynamic.get("world-hit")?, Value::Bool(false));
    assert!(!source_active(&aot)? && !source_active(&interpreted)?);
    assert_eq!((app.get_contact_cancels(), app.get_contact_ups()), (1, 0));
    assert_eq!(dynamic.get("contact-cancels")?, Value::Int(1));
    assert_eq!(dynamic.get("contact-ups")?, Value::Int(0));
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn item2d_billboards_anchor_render_and_pick_with_each_camera() -> TestResult {
    use item2d_billboards_ui::Item2DBillboardsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/item2d_billboards.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("Item2DBillboardsDemo")?;
    let mut app = Item2DBillboardsDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing billboard demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let image = aot.render(&mut gpu)?;
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        Ok(xrack_assets::decode_png(image)?)
    };
    let pixel = |image: &xrack_assets::Raster, x, y| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [image.rgba[offset], image.rgba[offset + 2]]
    };
    let blue = |[r, b]: [u8; 2]| b > r.saturating_add(100);
    let orange = |[r, b]: [u8; 2]| r > b.saturating_add(100);

    let front = render(&mut aot, &mut interpreted)?;
    assert!(blue(pixel(&front, 56, 50)));
    assert!(orange(pixel(&front, 242, 50)));
    for point in [Point { x: 106.0, y: 70.0 }, Point { x: 194.0, y: 70.0 }] {
        aot.click(point);
        interpreted.click(point);
    }
    assert_eq!((app.get_radio_presses(), app.get_route_presses()), (1, 1));
    assert_eq!(dynamic.get("radio-presses")?, Value::Int(1));
    assert_eq!(dynamic.get("route-presses")?, Value::Int(1));

    app.set_oblique(true);
    dynamic.set("oblique", Value::Bool(true))?;
    let oblique = render(&mut aot, &mut interpreted)?;
    assert!(blue(pixel(&oblique, 73, 37)));
    assert!(orange(pixel(&oblique, 225, 72)));
    for point in [Point { x: 115.0, y: 55.0 }, Point { x: 186.0, y: 88.0 }] {
        aot.click(point);
        interpreted.click(point);
    }
    assert_eq!((app.get_radio_presses(), app.get_route_presses()), (2, 2));
    assert_eq!(dynamic.get("radio-presses")?, Value::Int(2));
    assert_eq!(dynamic.get("route-presses")?, Value::Int(2));

    app.set_oblique(false);
    dynamic.set("oblique", Value::Bool(false))?;
    app.set_capture(true);
    dynamic.set("capture", Value::Bool(true))?;
    let captured = render(&mut aot, &mut interpreted)?;
    assert!(blue(pixel(&captured, 73, 37)));
    assert!(orange(pixel(&captured, 225, 72)));
    assert!(!blue(pixel(&captured, 56, 50)));

    app.set_capture(false);
    dynamic.set("capture", Value::Bool(false))?;
    app.set_billboard(false);
    dynamic.set("billboard", Value::Bool(false))?;
    let edge = render(&mut aot, &mut interpreted)?;
    assert!(!blue(pixel(&edge, 56, 50)));
    assert!(!orange(pixel(&edge, 242, 50)));
    let point = Point { x: 106.0, y: 70.0 };
    aot.click(point);
    interpreted.click(point);
    assert_eq!(app.get_radio_presses(), 2);
    assert_eq!(dynamic.get("radio-presses")?, Value::Int(2));
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn mounted_item2d_planes_share_live_controls_and_resolve_per_mount() -> TestResult {
    use mounted_spatial_items_ui::MountedSpatialItemsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/mounted_spatial_items.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("MountedSpatialItemsDemo")?;
    let mut app = MountedSpatialItemsDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing panel demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let image = aot.render(&mut gpu)?;
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        Ok(xrack_assets::decode_png(image)?)
    };
    let pixel = |image: &xrack_assets::Raster, x, y| {
        let index = (y * image.size[0] as usize + x) * 4;
        [image.rgba[index], image.rgba[index + 2]]
    };
    let blue = |[r, b]: [u8; 2]| b > r.saturating_add(70);
    let warm = |[r, b]: [u8; 2]| r > b.saturating_add(70);
    let left = Point { x: 48.0, y: 67.0 };
    let right = Point { x: 160.0, y: 67.0 };
    let both = render(&mut aot, &mut interpreted)?;
    assert!(
        blue(pixel(&both, 26, 58)),
        "left panel: {:?}",
        pixel(&both, 26, 58)
    );
    assert_eq!(pixel(&both, 26, 58), pixel(&both, 138, 58));

    aot.click(left);
    interpreted.click(left);
    assert_eq!(app.get_presses(), 1);
    assert_eq!(dynamic.get("presses")?, Value::Int(1));
    let changed = render(&mut aot, &mut interpreted)?;
    assert!(warm(pixel(&changed, 26, 58)));
    assert_eq!(pixel(&changed, 26, 58), pixel(&changed, 138, 58));

    app.set_covered(true);
    dynamic.set("covered", Value::Bool(true))?;
    let covered = render(&mut aot, &mut interpreted)?;
    assert_ne!(pixel(&covered, 138, 58), pixel(&changed, 138, 58));
    aot.click(right);
    interpreted.click(right);
    assert_eq!(app.get_presses(), 1);
    assert_eq!(dynamic.get("presses")?, Value::Int(1));

    app.set_covered(false);
    dynamic.set("covered", Value::Bool(false))?;
    app.set_right_moving(true);
    dynamic.set("right-moving", Value::Bool(true))?;
    let moved = render(&mut aot, &mut interpreted)?;
    assert!(!warm(pixel(&moved, 138, 58)));
    assert_eq!(pixel(&moved, 26, 58), pixel(&moved, 184, 58));
    let moved_right = Point { x: 206.0, y: 67.0 };
    aot.click(moved_right);
    interpreted.click(moved_right);
    assert_eq!(app.get_presses(), 2);
    assert_eq!(dynamic.get("presses")?, Value::Int(2));

    app.set_capture(true);
    dynamic.set("capture", Value::Bool(true))?;
    let capture = render(&mut aot, &mut interpreted)?;
    assert!(blue(pixel(&capture, 26, 58)), "selected left panel");
    assert!(
        !blue(pixel(&capture, 184, 58)),
        "other mount excluded from capture"
    );
    app.set_capture(false);
    dynamic.set("capture", Value::Bool(false))?;

    aot.begin_pointer(moved_right);
    interpreted.begin_pointer(moved_right);
    app.set_loaded(false);
    dynamic.set("loaded", Value::Bool(false))?;
    let unloaded = render(&mut aot, &mut interpreted)?;
    assert!(!blue(pixel(&unloaded, 26, 58)));
    aot.release_pointer(moved_right, true);
    interpreted.release_pointer(moved_right, true);
    assert_eq!(app.get_presses(), 2);
    assert_eq!(dynamic.get("presses")?, Value::Int(2));
    assert!(dynamic.take_error().is_none());
    Ok(())
}

#[test]
fn spatial_nodes_draw_and_pick_live_2d_content() -> TestResult {
    use spatial_items_ui::SpatialItemsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/spatial_items.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SpatialItemsDemo")?;
    let native = SpatialItemsDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing spatial demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let image = aot.render(&mut gpu)?;
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        assert_eq!(gpu.scene_draw_stats().item_texture_captures, 0);
        Ok(xrack_assets::decode_png(image)?)
    };
    let pixel = |image: &xrack_assets::Raster, x, y| -> [u8; 4] {
        let index = (y * image.size[0] as usize + x) * 4;
        image.rgba[index..index + 4].try_into().unwrap()
    };
    let initial = render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_selected_camera(), "eye");
    assert_eq!(
        dynamic.get("selected-camera")?,
        Value::from("eye".to_owned())
    );
    let panel = pixel(&initial, 85, 105);
    assert!(panel[2] > panel[0].saturating_add(35), "{panel:?}");
    let cover = pixel(&initial, 145, 84);
    assert!(cover[0] > cover[2], "{cover:?}");
    aot.click(Point { x: 145.0, y: 84.0 });
    interpreted.click(Point { x: 145.0, y: 84.0 });
    assert_eq!(app.get_presses(), 0);
    assert_eq!(dynamic.get("presses")?, Value::Int(0));
    app.set_covered(false);
    dynamic.set("covered", Value::Bool(false))?;
    let revealed = render(&mut aot, &mut interpreted)?;
    assert_ne!(pixel(&revealed, 145, 84), cover);
    aot.click(Point { x: 145.0, y: 84.0 });
    interpreted.click(Point { x: 145.0, y: 84.0 });
    assert_eq!(app.get_presses(), 1);
    assert_eq!(dynamic.get("presses")?, Value::Int(1));
    app.set_shifted(true);
    dynamic.set("shifted", Value::Bool(true))?;
    let moved = render(&mut aot, &mut interpreted)?;
    assert_ne!(
        pixel(&moved, 85, 105),
        panel,
        "the parent moves the entire panel"
    );
    assert_eq!(pixel(&moved, 109, 105), panel);
    app.set_tilted(true);
    dynamic.set("tilted", Value::Bool(true))?;
    let tilted = render(&mut aot, &mut interpreted)?;
    assert_ne!(
        pixel(&tilted, 190, 100),
        pixel(&moved, 190, 100),
        "rotation projects the child plane"
    );

    Ok(())
}

#[test]
fn spatial_items_reach_named_captures_and_reflection_faces() -> TestResult {
    use spatial_items_ui::SpatialItemsDemo;
    use xrack_renderer_wgpu::{RenderDevice, SceneDrawStats};

    const SOURCE: &str = "examples/puzzle3d/spatial_items.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SpatialItemsDemo")?;
    let native = SpatialItemsDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing spatial demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = || -> TestResult<(xrack_assets::Raster, SceneDrawStats)> {
        let bytes = aot.render(&mut gpu)?;
        assert_eq!(bytes, interpreted.render(&mut preview_gpu)?);
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.reflection_capture_faces,
            preview_gpu.scene_draw_stats().reflection_capture_faces,
        );
        Ok((xrack_assets::decode_png(bytes)?, stats))
    };
    let pixel = |image: &xrack_assets::Raster, x, y| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let blue = |[r, _, b]: [u8; 3]| b > r.saturating_add(30);
    let warm = |[r, _, b]: [u8; 3]| r > b.saturating_add(30);

    app.set_mode(1);
    dynamic.set("mode", Value::Int(1))?;
    let (image, captured) = render()?;
    assert!(blue(pixel(&image, 85, 105)), "{:?}", pixel(&image, 85, 105));
    assert!(warm(pixel(&image, 145, 84)), "{:?}", pixel(&image, 145, 84));
    assert_eq!(captured.scene_capture_passes, 1);
    assert_eq!(render()?.1.scene_capture_passes, 1);

    app.set_warm(true);
    dynamic.set("warm", Value::Bool(true))?;
    let (image, changed) = render()?;
    assert!(warm(pixel(&image, 85, 105)), "{:?}", pixel(&image, 85, 105));
    assert_eq!(changed.scene_capture_passes, 2);
    app.set_capture_layers(1);
    dynamic.set("capture-layers", Value::Int(1))?;
    assert!(
        !warm(pixel(&render()?.0, 85, 105)),
        "the layer mask excludes Item2D"
    );

    app.set_mode(3);
    dynamic.set("mode", Value::Int(3))?;
    app.set_capture_layers(3);
    dynamic.set("capture-layers", Value::Int(3))?;
    let published = render()?.0;
    assert!(
        warm(pixel(&published, 85, 105)),
        "published panel: {:?}",
        pixel(&published, 85, 105)
    );

    app.set_covered(false);
    dynamic.set("covered", Value::Bool(false))?;
    app.set_warm(false);
    dynamic.set("warm", Value::Bool(false))?;
    app.set_mode(2);
    dynamic.set("mode", Value::Int(2))?;
    let (image, faces) = render()?;
    let center = [120, 80];
    let reflected = |image: &xrack_assets::Raster| pixel(image, center[0], center[1]);
    assert!(
        blue(reflected(&image)),
        "reflected blue panel: {:?}",
        reflected(&image)
    );
    assert_eq!(faces.reflection_capture_faces, 6);
    assert_eq!(faces.reflection_last_face_size, 64);
    assert_eq!(render()?.1.reflection_capture_faces, 6);

    app.set_warm(true);
    dynamic.set("warm", Value::Bool(true))?;
    let (image, changed) = render()?;
    assert!(
        warm(reflected(&image)),
        "reflected warm panel: {:?}",
        reflected(&image)
    );
    assert_eq!(changed.reflection_capture_faces, 12);

    app.set_sliced(true);
    dynamic.set("sliced", Value::Bool(true))?;
    app.set_warm(false);
    dynamic.set("warm", Value::Bool(false))?;
    let (_, first_face) = render()?;
    assert_eq!(first_face.reflection_capture_faces, 13);
    app.set_warm(true);
    dynamic.set("warm", Value::Bool(true))?;
    let mut completed = None;
    for _ in 0..64 {
        let (image, stats) = render()?;
        if stats.reflection_cubemap_updates > first_face.reflection_cubemap_updates {
            completed = Some(image);
            break;
        }
    }
    let completed =
        completed.ok_or("no completed cubemap after setting the panel color mid-capture")?;
    assert!(
        blue(reflected(&completed)),
        "all six faces retain the original panel: {:?}",
        reflected(&completed)
    );
    Ok(())
}

#[test]
fn glass_composites_with_spatial_controls_in_both_backends() -> TestResult {
    use spatial_items_ui::SpatialItemsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/spatial_items.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&prepared.module)?.create("SpatialItemsDemo")?;
    let native = SpatialItemsDemo::new();
    let weak = native.as_weak();
    let mut native_view = PreviewScene::new(Box::new(native));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing spatial demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let adapter = device.adapter_info();
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}",
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = |aot: &mut PreviewScene, preview: &mut PreviewScene| -> TestResult<_> {
        let bytes = aot.render(&mut gpu)?;
        assert_eq!(bytes, preview.render(&mut preview_gpu)?);
        Ok(xrack_assets::decode_png(bytes)?)
    };
    let pixel = |frame: &xrack_assets::Raster, x, y| -> [u8; 4] {
        let offset = (y * frame.size[0] as usize + x) * 4;
        frame.rgba[offset..offset + 4].try_into().unwrap()
    };
    app.set_covered(false);
    dynamic.set("covered", Value::Bool(false))?;
    app.set_glass(-1);
    dynamic.set("glass", Value::Int(-1))?;
    app.set_lamp_on(true);
    dynamic.set("lamp-on", Value::Bool(true))?;
    let behind = draw(&mut native_view, &mut preview)?;
    let (scene, _, _) = native_view.inspect_frame().ok_or("missing spatial frame")?;
    let view = &scene.children[0];
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing typed scene".into());
    };
    let lights = xrack_runtime::scene3d::viewport_lighting(view, Some(model), u64::MAX)
        .0
        .ok_or("missing typed light")?;
    assert!(matches!(
        lights.first().map(|light| light.source),
        Some(xrack_runtime::scene3d::SceneLightSource::Point { position, .. })
            if position == [-1.0, 0.4, 2.0]
    ));

    app.set_glass(1);
    dynamic.set("glass", Value::Int(1))?;
    let front = draw(&mut native_view, &mut preview)?;
    let at_panel = |frame| pixel(frame, 106, 84);
    let [_, rear_green, _, _] = at_panel(&behind);
    let [_, front_green, _, _] = at_panel(&front);
    assert!(
        front_green > rear_green,
        "glass in front must tint the panel: {:?} {:?}",
        at_panel(&behind),
        at_panel(&front)
    );
    let pointer = Point { x: 106.0, y: 84.0 };
    native_view.click(pointer);
    preview.click(pointer);
    assert_eq!(app.get_presses(), 1);
    assert_eq!(dynamic.get("presses")?, Value::Int(1));

    app.set_extra_panel(true);
    dynamic.set("extra-panel", Value::Bool(true))?;
    app.set_weighted(true);
    dynamic.set("weighted", Value::Bool(true))?;
    draw(&mut native_view, &mut preview)?;
    native_view.click(pointer);
    preview.click(pointer);
    assert_eq!(app.get_top_presses(), 1);
    assert_eq!(dynamic.get("top-presses")?, Value::Int(1));
    assert_eq!(app.get_presses(), 1);

    app.set_camera_turned(true);
    dynamic.set("camera-turned", Value::Bool(true))?;
    let turned = draw(&mut native_view, &mut preview)?;
    assert_ne!(
        turned.rgba, front.rgba,
        "camera rotation changes the rendered frame"
    );
    let rotated_pointer = Point { x: 126.0, y: 84.0 };
    native_view.click(rotated_pointer);
    preview.click(rotated_pointer);
    assert_eq!(app.get_top_presses(), 2);
    assert_eq!(dynamic.get("top-presses")?, Value::Int(2));
    app.set_camera_turned(false);
    dynamic.set("camera-turned", Value::Bool(false))?;

    app.set_mode(1);
    dynamic.set("mode", Value::Int(1))?;
    let capture = draw(&mut native_view, &mut preview)?;
    app.set_glass(-1);
    dynamic.set("glass", Value::Int(-1))?;
    let capture_rear = draw(&mut native_view, &mut preview)?;
    assert_ne!(at_panel(&capture), at_panel(&capture_rear));

    app.set_extra_panel(false);
    dynamic.set("extra-panel", Value::Bool(false))?;
    app.set_mode(2);
    dynamic.set("mode", Value::Int(2))?;
    let reflection_rear = draw(&mut native_view, &mut preview)?;
    app.set_glass(1);
    dynamic.set("glass", Value::Int(1))?;
    let reflection_front = draw(&mut native_view, &mut preview)?;
    assert!(
        pixel(&reflection_front, 120, 80)[1] > pixel(&reflection_rear, 120, 80)[1],
        "front glass must tint the reflected panel"
    );
    Ok(())
}

#[test]
fn mounted_attachments_inherit_lod_fades_and_recursive_capture_selection() -> TestResult {
    use attachment_lod_capture_ui::AttachmentLodCaptureDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{SceneCamera, SceneLodFade, effect::CaptureModels};

    const SOURCE: &str = "examples/puzzle3d/attachment_lod_capture.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance = xrack_interpreter::Program::from_module(&preview.module)?
        .create("AttachmentLodCaptureDemo")?;
    let app = AttachmentLodCaptureDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing attachment LOD demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "attachment LOD frames differ"
        );
        Ok(xrack_assets::decode_png(&png)?)
    };
    fn pixel(frame: &xrack_assets::Raster, x: usize, y: usize) -> [u8; 3] {
        let start = 4 * (400 * y + x);
        [
            frame.rgba[start],
            frame.rgba[start + 1],
            frame.rgba[start + 2],
        ]
    }
    let warm = |[r, _, b]: [u8; 3]| r > b.saturating_add(40);
    let cool = |[r, _, b]: [u8; 3]| b > r.saturating_add(40);
    let green = |[r, g, b]: [u8; 3]| g > r.saturating_add(30) && g > b.saturating_add(30);
    fn active(
        view: &PreviewScene,
    ) -> TestResult<(
        &xrack_runtime::scene3d::SceneModel,
        SceneCamera,
        SceneLodFade,
    )> {
        let (root, _, _) = view.inspect_frame().ok_or("missing attachment LOD frame")?;
        let node = root
            .children
            .iter()
            .find(|child| child.element_id() == Some("front"))
            .ok_or("missing main viewport")?;
        let camera = SceneCamera::for_view(node, [200.0, 182.0]).ok_or("missing main camera")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = node.properties.get("model")
        else {
            return Err("missing attached LOD scene".into());
        };
        Ok((scene, camera, SceneLodFade::from_node(node)))
    }
    let expect_pick = |app: &AttachmentLodCaptureDemo, expected: &str| -> TestResult {
        assert_eq!(app.get_center_hit(), expected);
        assert_eq!(
            instance.get("center-hit")?,
            Value::String(expected.to_owned())
        );
        Ok(())
    };

    let first = draw(&mut aot, &mut interpreted)?;
    assert!(warm(pixel(&first, 100, 91)));
    assert!(cool(pixel(&first, 300, 91)));
    assert!(green(pixel(&first, 32, 91)));
    let background = pixel(&first, 390, 15);
    assert_eq!(
        pixel(&first, 232, 91),
        background,
        "capture excludes an unrelated node"
    );
    expect_pick(&app, "near-signal")?;
    let (scene, camera, _) = active(&aot)?;
    for (id, expected) in [("near-signal", true), ("far-signal", false)] {
        let nodes = scene.inspection_nodes_for_camera(&camera);
        let node = nodes
            .iter()
            .find(|node| node.id == id)
            .ok_or("missing attached LOD tree node")?;
        assert_eq!(node.visible, expected, "{id}");
    }
    let detail = scene.named_row("detail").ok_or("missing capture parent")?;
    let reference = scene.node_reference(detail);
    assert!(!reference.is_empty());
    let selection = CaptureModels::new(vec![reference], vec![], true, 1.0);
    let includes = scene.capture_model_filter(&selection);
    let geometry = scene.geometry(&camera);
    let selected: Vec<_> = geometry
        .objects()
        .iter()
        .filter(|object| includes(object))
        .map(|object| object.id.as_str())
        .collect();
    assert_eq!(selected, ["near-signal"]);

    app.set_distance(12.0);
    instance.set("distance", Value::Float(12.0))?;
    let far = draw(&mut aot, &mut interpreted)?;
    assert!(cool(pixel(&far, 100, 91)));
    assert_eq!(pixel(&far, 300, 91), pixel(&first, 300, 91));
    expect_pick(&app, "far-signal")?;
    let (scene, camera, _) = active(&aot)?;
    let nodes = scene.inspection_nodes_for_camera(&camera);
    assert!(
        nodes
            .iter()
            .any(|node| node.id == "far-signal" && node.visible)
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.id == "near-signal" && !node.visible)
    );

    app.set_recursive(false);
    instance.set("recursive", Value::Bool(false))?;
    let exact = draw(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&exact, 300, 91), background);
    assert!(cool(pixel(&exact, 100, 91)));
    app.set_recursive(true);
    instance.set("recursive", Value::Bool(true))?;
    app.set_exclude_detail(true);
    instance.set("exclude-detail", Value::Bool(true))?;
    let excluded = draw(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&excluded, 300, 91), background);
    assert!(
        green(pixel(&excluded, 232, 91)),
        "capture still draws the unrelated node"
    );

    app.set_exclude_detail(false);
    instance.set("exclude-detail", Value::Bool(false))?;
    app.set_fade(2.0);
    instance.set("fade", Value::Float(2.0))?;
    app.set_distance(8.15);
    instance.set("distance", Value::Float(8.15))?;
    let transition = draw(&mut aot, &mut interpreted)?;
    let (scene, camera, fade) = active(&aot)?;
    let geometry = scene.render_geometry(&camera, fade);
    let find_coverage = |name| -> TestResult<u8> {
        let object = geometry
            .objects()
            .iter()
            .find(|object| object.id == name)
            .ok_or("missing fading attachment")?;
        Ok(object.lod_coverage())
    };
    let near = find_coverage("near-signal")?;
    let far = find_coverage("far-signal")?;
    assert_ne!(far, 0);
    assert_eq!(near, far | 128);
    let samples = (80..120).flat_map(|x| (73..109).map(move |y| (x, y)));
    let near_pixels = samples
        .clone()
        .filter(|&(x, y)| warm(pixel(&transition, x, y)))
        .count();
    let far_pixels = samples
        .filter(|&(x, y)| cool(pixel(&transition, x, y)))
        .count();
    assert!(
        near_pixels > 50 && far_pixels > 50,
        "{near_pixels}, {far_pixels}"
    );
    expect_pick(&app, "far-signal")?;
    Ok(())
}

#[test]
fn declarative_scene_bindings_follow_gltf_and_resolved_physics_frames() -> TestResult {
    use node_scene_attachment_ui::NodeSceneAttachmentDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{
        Point3D, Vector3D,
        scene3d::{SceneModel, sphere_cast},
    };

    const SOURCE: &str = "examples/puzzle3d/node_scene_attachment.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("NodeSceneAttachmentDemo")?;
    let app = NodeSceneAttachmentDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak
        .upgrade()
        .ok_or("missing declarative attachment demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<_> {
        let frame = aot.render(&mut gpu)?.to_vec();
        assert!(
            frame == interpreted.render(&mut preview_gpu)?,
            "attachment frames differ"
        );
        Ok((frame, gpu.scene_mesh_uploads()))
    };
    let read = |scene: &SceneModel, name: &str| -> TestResult<(String, [f32; 3])> {
        let nodes = scene.inspection_nodes();
        let parent = nodes
            .iter()
            .find(|node| {
                node.id == name
                    && nodes
                        .iter()
                        .any(|child| child.id == "beacon" && child.parent == Some(node.row))
            })
            .ok_or("missing scene binding parent")?;
        let beacon = nodes
            .iter()
            .find(|node| node.id == "beacon" && node.parent == Some(parent.row))
            .ok_or("missing bound beacon")?;
        let parent_reference = scene.node_reference(i64::from(parent.row));
        assert!(!parent_reference.is_empty());
        let expected = scene
            .map_position(&parent_reference, "", Point3D::new(0.25, 0.2, 0.4))
            .ok_or("missing resolved binding pose")?;
        for (got, expected) in beacon
            .world_position
            .into_iter()
            .zip([expected.x, expected.y, expected.z])
        {
            assert!(
                (f64::from(got) - expected).abs() < 1.0e-5,
                "{name}: {got} vs {expected}"
            );
        }
        let cast = sphere_cast(
            scene,
            Point3D::new(expected.x, expected.y, 4.0),
            Vector3D::new(0.0, 0.0, -1.0),
            10.0,
            0.04,
            None,
        );
        assert!(cast.valid && cast.object_id == "beacon", "{name}: {cast:?}");
        assert_eq!(cast.row_index, i64::from(beacon.row));
        let reference = scene.node_reference(i64::from(beacon.row));
        assert!(!reference.is_empty());
        let bounds = scene.subtree_bounds(&parent_reference, None);
        let attached = scene.subtree_bounds(&reference, None);
        assert!(bounds.valid() && attached.valid());
        let lower = bounds.min();
        let upper = bounds.max();
        let attached_min = attached.min();
        let attached_max = attached.max();
        for (outer, inner) in [
            ([lower.x, upper.x], [attached_min.x, attached_max.x]),
            ([lower.y, upper.y], [attached_min.y, attached_max.y]),
            ([lower.z, upper.z], [attached_min.z, attached_max.z]),
        ] {
            assert!(
                outer[0] <= inner[0] && outer[1] >= inner[1],
                "{name}: {bounds:?}"
            );
        }
        Ok((reference, beacon.world_position))
    };
    let interpreted_scene = || -> TestResult<_> {
        let Value::SceneObjects(model) = instance.get("snapshot")? else {
            return Err("missing interpreted scene binding snapshot".into());
        };
        Ok(model)
    };
    let reads = |model: &SceneModel| -> TestResult<_> {
        Ok((
            read(model, "panel/socket-frame")?,
            read(model, "runner/carrier")?,
        ))
    };
    let initial = draw()?;
    let (socket, carrier) = reads(&app.get_snapshot())?;
    let first_dynamic = interpreted_scene()?;
    let (socket_dynamic, carrier_dynamic) = reads(&first_dynamic)?;
    assert_eq!(socket.1, socket_dynamic.1);
    assert_eq!(carrier.1, carrier_dynamic.1);
    assert_ne!(socket.0, carrier.0);
    assert_ne!(socket_dynamic.0, carrier_dynamic.0);
    assert_eq!(app.get_load_count(), 1);
    assert_eq!(instance.get("load-count")?, Value::Int(1));

    app.set_clip_time(0.5);
    instance.set("clip-time", Value::Float(0.5))?;
    let animated = draw()?;
    assert!(animated.0 != initial.0);
    let (animated_socket, static_carrier) = reads(&app.get_snapshot())?;
    let (animated_dynamic, static_dynamic) = reads(interpreted_scene()?.as_ref())?;
    assert_ne!(animated_socket.1, socket.1);
    assert_eq!(animated_socket.0, socket.0);
    assert_eq!(animated_dynamic.0, socket_dynamic.0);
    assert_eq!(animated_socket.1, animated_dynamic.1);
    assert_eq!(static_carrier, carrier);
    assert_eq!(static_dynamic, carrier_dynamic);

    app.invoke_drop_carrier();
    instance.invoke("drop-carrier", &[])?;
    let fallen = draw()?;
    let (same_socket, fallen_carrier) = reads(&app.get_snapshot())?;
    let (same_dynamic, fallen_dynamic) = reads(interpreted_scene()?.as_ref())?;
    assert!(fallen.0 != animated.0 && fallen.1 == animated.1);
    assert_eq!(same_socket, animated_socket);
    assert_eq!(same_dynamic, animated_dynamic);
    assert_eq!(fallen_carrier.0, carrier.0);
    assert_eq!(fallen_dynamic.0, carrier_dynamic.0);
    assert_eq!(fallen_carrier.1, fallen_dynamic.1);
    assert!(fallen_carrier.1[1] < carrier.1[1] - 0.08);

    app.set_socket("#invalid".into());
    instance.set("socket", Value::String("#invalid".into()))?;
    draw()?;
    assert_eq!(app.get_snapshot().resolve_node(&socket.0), -1);
    assert_eq!(
        read(app.get_snapshot().as_ref(), "runner/carrier")?,
        fallen_carrier
    );
    app.set_socket("#2".into());
    instance.set("socket", Value::String("#2".into()))?;
    draw()?;
    assert_eq!(
        read(app.get_snapshot().as_ref(), "panel/socket-frame")?,
        same_socket
    );
    assert_eq!(app.get_load_count(), 1);

    app.set_include_alias(true);
    instance.set("include-alias", Value::Bool(true))?;
    draw()?;
    let with_alias = app.get_snapshot();
    assert_eq!(
        with_alias
            .inspection_nodes()
            .iter()
            .filter(|node| node.id == "runner/carrier")
            .count(),
        2
    );
    assert_eq!(read(&with_alias, "runner/carrier")?, fallen_carrier);
    assert_eq!(
        read(interpreted_scene()?.as_ref(), "runner/carrier")?,
        fallen_dynamic
    );

    app.set_loaded(false);
    instance.set("loaded", Value::Bool(false))?;
    draw()?;
    assert!(
        !app.get_snapshot()
            .objects()
            .iter()
            .any(|object| object.id == "beacon")
    );
    assert!(
        !interpreted_scene()?
            .objects()
            .iter()
            .any(|object| object.id == "beacon")
    );
    Ok(())
}

#[test]
fn live_scene_attachments_follow_the_parent_and_preserve_loader_identity() -> TestResult {
    use dynamic_scene_attachment_ui::DynamicSceneAttachmentDemo;
    use std::sync::Arc;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{
        Point3D, Vector3D,
        scene3d::{SceneModel, sphere_cast},
    };

    const SOURCE: &str = "examples/puzzle3d/dynamic_scene_attachment.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance = xrack_interpreter::Program::from_module(&preview.module)?
        .create("DynamicSceneAttachmentDemo")?;
    let app = DynamicSceneAttachmentDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing attachment demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<_> {
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(
            image == interpreted.render(&mut preview_gpu)?,
            "attachment images differ"
        );
        Ok((image, gpu.scene_mesh_uploads()))
    };

    let inspect = |scene: &SceneModel, parent: &str, origin: [f32; 3]| -> TestResult<String> {
        let nodes = scene.inspection_nodes();
        let parent = nodes
            .iter()
            .find(|node| node.id == parent)
            .ok_or("missing attachment anchor")?;
        let child = nodes
            .iter()
            .find(|node| node.id == "payload" && node.parent == Some(parent.row))
            .ok_or("missing attached payload in the scene tree")?;
        for (actual, expected) in child.world_position.into_iter().zip(origin) {
            assert!((actual - expected).abs() < 1e-5, "{actual} vs {expected}");
        }
        let hit = sphere_cast(
            scene,
            Point3D::new(f64::from(origin[0]), f64::from(origin[1]), 4.0),
            Vector3D::new(0.0, 0.0, -1.0),
            10.0,
            0.05,
            None,
        );
        assert!(hit.valid && hit.object_id == "payload" && hit.row_index == i64::from(child.row));
        let reference = scene.node_reference(i64::from(child.row));
        assert!(!reference.is_empty());
        assert_eq!(scene.resolve_node(&reference), i64::from(child.row));
        Ok(reference)
    };
    let interpreted_scene = || -> TestResult<Arc<SceneModel>> {
        match instance.get("assembled")? {
            Value::SceneObjects(scene) => Ok(scene),
            _ => Err("missing interpreted assembled scene".into()),
        }
    };
    let state = |app: &DynamicSceneAttachmentDemo, tracked, marks, loads| -> TestResult {
        assert_eq!(app.get_tracked(), tracked);
        assert_eq!(app.get_marks(), marks);
        assert_eq!(app.get_load_count(), loads);
        assert_eq!(instance.get("tracked")?, Value::Bool(tracked));
        assert_eq!(instance.get("marks")?, Value::Int(marks));
        assert_eq!(instance.get("load-count")?, Value::Int(loads));
        Ok(())
    };

    let initial = draw()?;
    let first = app.get_assembled();
    let reference = inspect(&first, "boom/tip", [0.15, 0.0, 0.0])?;
    let first_interpreted = interpreted_scene()?;
    let interpreted_reference = inspect(&first_interpreted, "boom/tip", [0.15, 0.0, 0.0])?;
    state(&app, false, -1, 1)?;
    draw()?;
    assert!(Arc::ptr_eq(&first, &app.get_assembled()));
    assert!(Arc::ptr_eq(&first_interpreted, &interpreted_scene()?));

    app.invoke_mark();
    instance.invoke("mark", &[])?;
    assert!(draw()?.0 != initial.0);
    state(&app, true, 1, 1)?;
    app.invoke_move_boom(true);
    instance.invoke("move-boom", &[Value::Bool(true)])?;
    assert_eq!(draw()?.1, initial.1);
    assert_eq!(
        inspect(&app.get_assembled(), "boom/tip", [-1.2, 1.35, 0.0])?,
        reference
    );
    assert_eq!(
        inspect(interpreted_scene()?.as_ref(), "boom/tip", [-1.2, 1.35, 0.0])?,
        interpreted_reference
    );
    state(&app, true, 1, 1)?;

    app.set_duplicate(true);
    instance.set("duplicate", Value::Bool(true))?;
    assert_eq!(draw()?.1, initial.1);
    let twins = app.get_assembled();
    let spare = inspect(&twins, "stand", [2.4, 0.0, 0.0])?;
    assert_ne!(spare, reference);
    assert_eq!(inspect(&twins, "boom/tip", [-1.2, 1.35, 0.0])?, reference);
    let twins = interpreted_scene()?;
    assert_ne!(
        inspect(&twins, "stand", [2.4, 0.0, 0.0])?,
        interpreted_reference
    );
    assert_eq!(
        inspect(&twins, "boom/tip", [-1.2, 1.35, 0.0])?,
        interpreted_reference
    );

    app.invoke_set_tip(false);
    instance.invoke("set-tip", &[Value::Bool(false)])?;
    draw()?;
    let only_spare = app.get_assembled();
    assert_eq!(only_spare.objects().len(), 1);
    assert_eq!(only_spare.resolve_node(&reference), -1);
    assert_eq!(inspect(&only_spare, "stand", [2.4, 0.0, 0.0])?, spare);
    state(&app, true, 1, 1)?;

    app.invoke_set_tip(true);
    instance.invoke("set-tip", &[Value::Bool(true)])?;
    app.set_attached(false);
    instance.set("attached", Value::Bool(false))?;
    draw()?;
    assert_eq!(app.get_assembled().objects().len(), 1);
    app.set_attached(true);
    instance.set("attached", Value::Bool(true))?;
    draw()?;
    assert_eq!(
        inspect(&app.get_assembled(), "boom/tip", [-1.2, 1.35, 0.0])?,
        reference
    );
    state(&app, true, 1, 1)?;

    app.set_load_payload(false);
    instance.set("load-payload", Value::Bool(false))?;
    draw()?;
    assert!(app.get_assembled().objects().is_empty());
    assert!(interpreted_scene()?.objects().is_empty());
    state(&app, false, -1, 1)?;
    app.set_load_payload(true);
    instance.set("load-payload", Value::Bool(true))?;
    draw()?;
    state(&app, false, -1, 2)?;
    assert_ne!(
        inspect(&app.get_assembled(), "boom/tip", [-1.2, 1.35, 0.0])?,
        reference
    );

    app.set_use_repeater(true);
    instance.set("use-repeater", Value::Bool(true))?;
    draw()?;
    for scene in [app.get_assembled(), interpreted_scene()?] {
        let nodes = scene.inspection_nodes();
        let stand = nodes
            .iter()
            .find(|node| node.id == "stand")
            .ok_or("missing stand")?;
        let child = nodes
            .iter()
            .find(|node| node.id == "delegate-payload")
            .ok_or("missing attached delegate")?;
        assert_eq!(child.parent, Some(stand.row));
        assert!((child.world_position[0] - 2.25).abs() < 1.0e-5);
        assert_eq!(scene.objects().len(), 2);
    }
    Ok(())
}

#[test]
fn composed_scene_placements_preserve_nested_identity_in_both_backends() -> TestResult {
    use dynamic_scene_attachment_ui::ComposedPlacementDemo;
    use xrack_runtime::{Length, Point2D, scene3d::SceneModel};

    const SOURCE: &str = "examples/puzzle3d/dynamic_scene_attachment.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?
        .create("ComposedPlacementDemo")?;
    let mut app = ComposedPlacementDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(matches!(
            device.adapter_info().device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ));
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &ComposedPlacementDemo| -> TestResult<_> {
        let actual = aot.render(&mut gpu)?.to_vec();
        assert!(actual == interpreted.render(&mut live_gpu)?);
        let Value::SceneObjects(model) = live.get("scene")? else {
            return Err("missing interpreted scene".into());
        };
        Ok([app.get_scene(), model])
    };
    let inspect = |scene: &SceneModel, x: f32, y: f32, parent_id: Option<&str>| -> TestResult<_> {
        let nodes = scene.inspection_nodes();
        let tile = nodes
            .iter()
            .find(|node| {
                node.visible
                    && node.id == "tile"
                    && (node.world_position[0] - x).abs() < 1e-5
                    && (node.world_position[1] - y).abs() < 1e-5
            })
            .ok_or_else(|| format!("missing tile at ({x}, {y})"))?;
        let parent = tile
            .parent
            .and_then(|row| nodes.iter().find(|node| node.row == row));
        assert_eq!(parent.map(|node| node.id.as_str()), parent_id);
        let row = i64::from(tile.row);
        let reference = scene.node_reference(row);
        assert!(!reference.is_empty());
        assert_eq!(scene.resolve_node(&reference), row);
        Ok((row, reference))
    };
    let views = draw(&app)?;
    let mut source_refs = Vec::new();
    for scene in &views {
        assert_eq!(scene.objects().len(), 3);
        let left = inspect(scene, -0.3, 0.0, Some("socket"))?;
        let right = inspect(scene, 1.3, 0.0, None)?;
        assert_ne!(left.1, right.1);
        source_refs.push([left, right]);
    }
    let point = Point2D::new(Length(228.0 - 0.3 * 47.5), Length(114.0));
    let fallback = xrack_runtime::Point3D::new(-99.0, -99.0, -99.0);
    assert_eq!(app.invoke_world_position("tile".into()), fallback);
    assert_eq!(
        live.invoke("world-position", &[Value::String("tile".into())])?,
        Some(Value::Point3D(fallback))
    );
    let position = app.invoke_world_position(source_refs[0][0].1.clone());
    assert!((position.x + 0.3).abs() < 1e-6);
    assert_eq!(
        live.invoke(
            "world-position",
            &[Value::String(source_refs[1][0].1.clone().into())]
        )?,
        Some(Value::Point3D(position))
    );
    let hit = app.invoke_pick_at(point);
    assert!(hit.valid && hit.object_id == "tile");
    assert!((hit.position.x + 0.3).abs() < 1e-5 && hit.position.y.abs() < 1e-5);
    assert_eq!(
        live.invoke("pick-at", &[Value::Point2D(point)])?,
        Some(Value::Hit3D(hit))
    );

    app.set_reversed(true);
    live.set("reversed", Value::Bool(true))?;
    for (scene, refs) in draw(&app)?.iter().zip(&source_refs) {
        let left = inspect(scene, -0.3, 0.0, Some("socket"))?;
        let right = inspect(scene, 1.3, 0.0, None)?;
        assert_ne!(left.0, refs[0].0);
        assert_eq!([left.1, right.1], [refs[0].1.clone(), refs[1].1.clone()]);
    }

    app.set_turned(true);
    live.set("turned", Value::Bool(true))?;
    for (scene, refs) in draw(&app)?.iter().zip(&source_refs) {
        assert_eq!(inspect(scene, 0.3, -0.6, Some("socket"))?.1, refs[0].1);
        assert_eq!(inspect(scene, 0.3, 1.0, None)?.1, refs[1].1);
    }
    app.set_active(false);
    live.set("active", Value::Bool(false))?;
    for (scene, refs) in draw(&app)?.iter().zip(&source_refs) {
        assert!(scene.objects().is_empty());
        assert_eq!(scene.resolve_node(&refs[0].1), -1);
    }
    app.set_active(true);
    live.set("active", Value::Bool(true))?;
    for (scene, refs) in draw(&app)?.iter().zip(&source_refs) {
        assert_eq!(inspect(scene, 0.3, -0.6, Some("socket"))?.1, refs[0].1);
    }

    let mut repeated_refs = Vec::new();
    for mode in [1, 2] {
        app.set_mode(mode);
        live.set("mode", Value::Int(mode))?;
        let models = draw(&app)?;
        repeated_refs.clear();
        for scene in &models {
            assert_eq!(scene.objects().len(), 6);
            let upper = inspect(scene, -0.75, 1.0, Some("socket"))?;
            let lower = inspect(scene, -0.75, -1.0, Some("socket"))?;
            assert_ne!(upper.1, lower.1);
            inspect(scene, 1.25, 1.0, None)?;
            inspect(scene, 1.25, -1.0, None)?;
            repeated_refs.push([upper, lower]);
        }
    }
    app.invoke_reverse_racks();
    live.invoke("reverse-racks", &[])?;
    for (scene, refs) in draw(&app)?.iter().zip(&repeated_refs) {
        let upper = inspect(scene, -0.75, 1.0, Some("socket"))?;
        let lower = inspect(scene, -0.75, -1.0, Some("socket"))?;
        assert_eq!(upper.0, refs[1].0);
        assert_eq!(lower.0, refs[0].0);
        assert_eq!(upper.1, refs[0].1);
        assert_eq!(lower.1, refs[1].1);
    }

    for (mode, right_parent) in [(3, None), (4, Some("carrier"))] {
        app.set_mode(mode);
        live.set("mode", Value::Int(mode))?;
        app.set_reversed(false);
        live.set("reversed", Value::Bool(false))?;
        let before = draw(&app)?;
        let mut references = Vec::new();
        for scene in &before {
            let left = inspect(scene, -0.45, 0.0, Some("socket"))?;
            let right = inspect(scene, 1.55, 0.0, right_parent)?;
            assert_ne!(left.1, right.1);
            references.push([left, right]);
        }
        let point = Point2D::new(Length(228.0 - 0.45 * 47.5), Length(114.0));
        app.invoke_select_at(point);
        live.invoke("select-at", &[Value::Point2D(point)])?;
        assert_eq!(app.get_selected(), references[0][0].1);
        assert_eq!(
            live.get("selected")?,
            Value::String(references[1][0].1.clone().into())
        );

        app.set_reversed(true);
        live.set("reversed", Value::Bool(true))?;
        for (scene, refs) in draw(&app)?.iter().zip(&references) {
            let left = inspect(scene, -0.45, 0.0, Some("socket"))?;
            let right = inspect(scene, 1.55, 0.0, right_parent)?;
            assert_ne!(left.0, refs[0].0);
            assert_eq!(left.1, refs[0].1);
            assert_eq!(right.1, refs[1].1);
        }
    }
    Ok(())
}

#[test]
fn model3d_controls_sorted_transparency_and_motion_history_after_mounting() -> TestResult {
    use spatial_render_controls_ui::SpatialRenderControlsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/spatial_render_controls.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance = xrack_interpreter::Program::from_module(&preview.module)?
        .create("SpatialRenderControlsDemo")?;
    let app = SpatialRenderControlsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing render control demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = |scope| -> TestResult<_> {
        gpu.set_scene_observation(scope, false);
        preview_gpu.set_scene_observation(scope, false);
        let before = gpu.scene_draw_stats();
        let image = aot.render_animated(&mut gpu)?.to_vec();
        assert!(
            image == interpreted.render_animated(&mut preview_gpu)?,
            "scope {scope}"
        );
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&image)?,
            [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
            after.temporal_reprojections - before.temporal_reprojections,
            after.motion_vector_draws - before.motion_vector_draws,
        ))
    };
    fn pixel(image: &xrack_assets::Raster, x: usize, y: usize) -> [u8; 4] {
        let start = 4 * (580 * y + x);
        std::array::from_fn(|channel| image.rgba[start + channel])
    }
    let changed =
        |a: &xrack_assets::Raster, b: &xrack_assets::Raster, columns: std::ops::Range<usize>| {
            (8..186)
                .flat_map(|y| columns.clone().map(move |x| (x, y)))
                .filter(|&(x, y)| pixel(a, x, y) != pixel(b, x, y))
                .count()
        };

    let mut draw_bias = |app: &mut SpatialRenderControlsDemo, bias, weighted| -> TestResult<_> {
        app.set_red_bias(bias);
        instance.set("red-bias", Value::Float(bias))?;
        app.set_weighted(weighted);
        instance.set("weighted", Value::Bool(weighted))?;
        draw(1)
    };
    let (in_front, front_uploads, ..) = draw_bias(&mut app, 0.0, false)?;
    let front_hit = app.get_front_hit();
    assert!(
        front_hit.valid && front_hit.object_id == "red",
        "{front_hit:?}"
    );
    assert_eq!(instance.get("front-hit")?, Value::Hit3D(front_hit.clone()));
    let (behind, behind_uploads, ..) = draw_bias(&mut app, 1.3, false)?;
    assert_eq!(front_uploads, behind_uploads);
    let [front_red, _, front_blue, _] = pixel(&in_front, 122, 97);
    let [back_red, _, back_blue, _] = pixel(&behind, 122, 97);
    assert!(
        front_red > back_red && front_blue < back_blue,
        "{front_red}, {front_blue} vs {back_red}, {back_blue}"
    );
    assert_eq!(app.get_front_hit(), front_hit);
    assert_eq!(instance.get("front-hit")?, Value::Hit3D(front_hit));
    let Value::SceneObjects(panes) = instance.get("pane-model")? else {
        return Err("missing interpreted panes".into());
    };
    for model in [app.get_pane_model(), panes] {
        let red = model
            .objects()
            .iter()
            .find(|row| row.id == "red")
            .ok_or("missing red pane")?;
        assert_eq!(red.depth_bias(), 1.3);
    }
    let (weighted_behind, ..) = draw_bias(&mut app, 1.3, true)?;
    let (weighted_front, ..) = draw_bias(&mut app, 0.0, true)?;
    assert_eq!(changed(&weighted_behind, &weighted_front, 0..244), 0);

    let set_motion = |app: &mut SpatialRenderControlsDemo, angle, vectors, scale| -> TestResult {
        app.set_angle(angle);
        instance.set("angle", Value::Float(angle))?;
        app.set_vectors(vectors);
        instance.set("vectors", Value::Bool(vectors))?;
        app.set_vector_scale(scale);
        instance.set("vector-scale", Value::Float(scale))?;
        Ok(())
    };
    let mut replay =
        |app: &mut SpatialRenderControlsDemo, scope, vectors, scale| -> TestResult<_> {
            set_motion(app, 0.0, vectors, scale)?;
            for index in 0..8 {
                let (.., reprojections, draws) = draw(scope)?;
                assert_eq!(reprojections, u64::from(index != 0));
                assert!(draws > 0);
            }
            set_motion(app, 3.0, vectors, scale)?;
            let (image, uploads, reprojections, draws) = draw(scope)?;
            assert_eq!(reprojections, 1);
            assert!(draws > 0);
            Ok((image, uploads))
        };
    let (warm, _) = replay(&mut app, 10, true, 1.0)?;
    let (masked, _) = replay(&mut app, 12, false, 1.0)?;
    let (scaled, uploads) = replay(&mut app, 13, true, 0.0)?;
    let Value::SceneObjects(interpreted_motion) = instance.get("motion-model")? else {
        return Err("missing interpreted motion scene".into());
    };
    for model in [app.get_motion_model(), interpreted_motion] {
        let bar = model
            .objects()
            .iter()
            .find(|row| row.id == "cross/bar")
            .ok_or("missing bar")?;
        let wings = model
            .objects()
            .iter()
            .find(|row| row.id == "wings")
            .ok_or("missing wings")?;
        assert!(bar.motion_vector_enabled());
        assert_eq!(bar.motion_vector_scale(), 0.0);
        assert!(wings.motion_vector_enabled());
        assert_eq!(wings.motion_vector_scale(), 1.0);
    }
    set_motion(&mut app, 3.0, true, 0.5)?;
    let (_, changed_scale, ..) = draw(13)?;
    assert_eq!(
        changed_scale, uploads,
        "motion control reuses color buffers"
    );
    set_motion(&mut app, 3.0, true, 1.0)?;
    let (cold, _, reprojections, _) = draw(11)?;
    assert_eq!(reprojections, 0);
    let left_bar = 259..402;
    let wings = 448..573;
    assert!(
        changed(&warm, &cold, wings.clone()) > 5,
        "history affects the wings"
    );
    assert!(
        changed(&warm, &cold, left_bar.clone()) > 5,
        "history affects the bar"
    );
    assert_eq!(
        changed(&masked, &cold, left_bar.clone()),
        0,
        "disabled bar uses current color"
    );
    assert!(
        changed(&scaled, &warm, left_bar) > 5,
        "scale changes reprojection"
    );
    assert_eq!(
        changed(&warm, &masked, wings.clone()),
        0,
        "unrelated surfaces keep their history"
    );
    assert_eq!(changed(&warm, &scaled, wings), 0);
    Ok(())
}

#[test]
fn collision_debug_draws_published_proxies_and_reuses_the_outline_on_camera_changes() -> TestResult
{
    use spatial_colliders_ui::SpatialCollidersDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/spatial_colliders.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SpatialCollidersDemo")?;
    let app = SpatialCollidersDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing collider demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;

    let mut draw = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let before = gpu.scene_draw_stats();
        let frame = aot.render(&mut gpu)?.to_vec();
        assert_eq!(frame, interpreted.render(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(after.physics_debug_draws, 0);
        let pixels = xrack_assets::decode_png(&frame)?.rgba[..442 * 183 * 4].to_vec();
        Ok((
            pixels,
            after.collision_debug_lines - before.collision_debug_lines,
            after.collision_debug_uploads - before.collision_debug_uploads,
        ))
    };

    let base = draw(&mut aot, &mut interpreted)?;
    assert_eq!((base.1, base.2), (0, 0));
    let baseline = app.get_sphere_hit();

    app.set_debug(true);
    instance.set("debug", Value::Bool(true))?;
    let enabled = draw(&mut aot, &mut interpreted)?;
    assert_ne!(enabled.0, base.0);
    assert!(enabled.1 > 12);
    assert_eq!(enabled.2, 1);
    assert_eq!(app.get_sphere_hit(), baseline);

    let model = app.get_snapshot();
    let lines = model
        .collision_debug_lines(1)
        .ok_or("missing collision outline")?;
    let solids = lines
        .vertices()
        .iter()
        .filter(|vertex| vertex.color == [92, 232, 193, 230]);
    assert_eq!(solids.clone().count(), 24);
    let minimum_x = solids
        .map(|vertex| vertex.position[0])
        .fold(f32::INFINITY, f32::min);
    assert!((minimum_x - 0.85).abs() < 1.0e-5);
    assert!(
        lines
            .vertices()
            .iter()
            .any(|vertex| vertex.color == [200, 148, 255, 242])
    );
    assert!(model.collision_debug_lines(2).is_none());

    app.set_camera_x(0.3);
    instance.set("camera-x", Value::Float(0.3))?;
    let camera = draw(&mut aot, &mut interpreted)?;
    assert_ne!(camera.0, enabled.0);
    assert_eq!((camera.1, camera.2), (enabled.1, 0));

    app.set_proxy_visible(false);
    instance.set("proxy-visible", Value::Bool(false))?;
    let sensor_only = draw(&mut aot, &mut interpreted)?;
    assert_eq!((sensor_only.1, sensor_only.2), (enabled.1 - 12, 1));
    assert!(!app.get_sphere_hit().valid);

    app.set_mask(2);
    instance.set("mask", Value::Int(2))?;
    let filtered = draw(&mut aot, &mut interpreted)?;
    assert_eq!((filtered.1, filtered.2), (0, 0));
    app.set_mask(1);
    instance.set("mask", Value::Int(1))?;
    let restored = draw(&mut aot, &mut interpreted)?;
    assert_eq!((restored.1, restored.2), (sensor_only.1, 0));

    app.set_debug(false);
    instance.set("debug", Value::Bool(false))?;
    let disabled = draw(&mut aot, &mut interpreted)?;
    assert_eq!((disabled.1, disabled.2), (0, 0));
    assert_ne!(restored.0, disabled.0);
    app.set_camera_x(0.0);
    instance.set("camera-x", Value::Float(0.0))?;
    assert_eq!(draw(&mut aot, &mut interpreted)?.0, base.0);
    Ok(())
}

#[test]
fn spatial_collision_proxies_follow_loaded_transforms_and_published_views() -> TestResult {
    use spatial_colliders_ui::SpatialCollidersDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::SceneModel;

    const SOURCE: &str = "examples/puzzle3d/spatial_colliders.xr";
    let path = std::fs::canonicalize(SOURCE)?;
    let filename = path.to_str().ok_or("invalid collider fixture path")?;
    let source_text = std::fs::read_to_string(&path)?;
    let preview = xrack_compiler::prepare_preview(&source_text, filename, Default::default())?;
    let instance =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SpatialCollidersDemo")?;
    let app = SpatialCollidersDemo::new();
    assert!(app.get_snapshot().objects().is_empty());
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing collider demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let frame = aot.render(&mut gpu)?.to_vec();
        assert_eq!(frame, interpreted.render(&mut preview_gpu)?);
        let pixels = xrack_assets::decode_png(&frame)?.rgba[..442 * 183 * 4].to_vec();
        Ok((pixels, gpu.scene_mesh_uploads()))
    };
    let check = |app: &SpatialCollidersDemo,
                 sphere: Option<f64>,
                 visual: bool,
                 sensors: i64|
     -> TestResult {
        let shell_hit = app.get_sphere_hit();
        let capsule_hit = app.get_capsule_hit();
        let visual_hit = app.get_visual_hit();
        assert_eq!(visual_hit.valid, visual);
        assert_eq!(app.get_sensor_overlaps(), sensors);
        assert_eq!(instance.get("sensor-overlaps")?, Value::Int(sensors));
        for (name, hit) in [
            ("sphere-hit", shell_hit.clone()),
            ("capsule-hit", capsule_hit.clone()),
            ("visual-hit", visual_hit),
        ] {
            assert_eq!(instance.get(name)?, Value::Hit3D(hit), "{name}");
        }
        for hit in [&shell_hit, &capsule_hit] {
            assert_eq!(hit.valid, sphere.is_some(), "{hit:?}");
            if let Some(distance) = sphere {
                assert_eq!(hit.object_id, "yard/barrier");
                assert!((hit.distance - distance).abs() < 1.0e-4, "{hit:?}");
            }
        }
        Ok(())
    };
    fn has_model(scene: &SceneModel) -> bool {
        scene
            .objects()
            .iter()
            .any(|object| object.id == "yard/barrier")
    }

    let initial = draw(&mut aot, &mut interpreted)?;
    check(&app, Some(3.4), false, 1)?;
    assert!(has_model(&app.get_snapshot()));
    assert_eq!(app.get_snapshot().objects().len(), 1);
    let Value::SceneObjects(snapshot) = instance.get("snapshot")? else {
        return Err("missing interpreted prepared scene".into());
    };
    assert!(has_model(&snapshot));

    let inspect =
        |model: &SceneModel, expected_source: Option<&str>, visible: bool| -> TestResult {
            let owner = model
                .inspection_nodes()
                .into_iter()
                .find(|row| row.id == "yard/barrier")
                .ok_or("missing mounted barrier")?;
            let details = owner.details.ok_or("missing collider inspection data")?;
            assert_eq!(details.colliders.len(), 1);
            let shape = &details.colliders[0];
            assert_eq!(shape.name, "proxy");
            assert_eq!(shape.shape, "box");
            assert_eq!(shape.size, xrack_runtime::Vector3D::new(0.6, 1.2, 0.9));
            assert_eq!(shape.visible, visible);
            assert_eq!(
                shape.source.as_ref().map(|source| source.file.as_ref()),
                expected_source
            );
            if let Some(source) = &shape.source {
                let declaration = source_text
                    .lines()
                    .nth(usize::try_from(source.line - 1)?)
                    .ok_or("missing collider source line")?;
                assert_eq!(
                    declaration.trim_start().split_whitespace().next(),
                    Some("proxy")
                );
                assert_eq!(
                    usize::try_from(source.column)?,
                    declaration.len() - declaration.trim_start().len() + 1
                );
            }
            Ok(())
        };
    inspect(&app.get_snapshot(), None, true)?;
    inspect(&snapshot, Some(filename), true)?;

    app.set_rotated(true);
    instance.set("rotated", Value::Bool(true))?;
    assert!(
        initial == draw(&mut aot, &mut interpreted)?,
        "collider rotation must preserve pixels"
    );
    check(&app, Some(3.55), false, 1)?;

    app.set_proxy_visible(false);
    instance.set("proxy-visible", Value::Bool(false))?;
    assert!(initial == draw(&mut aot, &mut interpreted)?);
    check(&app, None, false, 1)?;
    inspect(&app.get_snapshot(), None, false)?;
    let Value::SceneObjects(snapshot) = instance.get("snapshot")? else {
        return Err("missing interpreted scene with hidden collider".into());
    };
    inspect(&snapshot, Some(filename), false)?;
    app.set_probe_x(0.0);
    instance.set("probe-x", Value::Float(0.0))?;
    check(&app, None, true, 1)?;
    app.set_proxy_visible(true);
    instance.set("proxy-visible", Value::Bool(true))?;
    draw(&mut aot, &mut interpreted)?;
    check(&app, None, true, 1)?;

    app.set_shift(0.68);
    instance.set("shift", Value::Float(0.68))?;
    app.set_probe_x(1.83);
    instance.set("probe-x", Value::Float(1.83))?;
    let moved = draw(&mut aot, &mut interpreted)?;
    assert!(moved.0 != initial.0 && moved.1 == initial.1);
    check(&app, Some(3.55), false, 1)?;

    app.set_mask(2);
    instance.set("mask", Value::Int(2))?;
    draw(&mut aot, &mut interpreted)?;
    check(&app, None, false, 0)?;
    app.set_mask(1);
    instance.set("mask", Value::Int(1))?;
    app.set_solid(false);
    instance.set("solid", Value::Bool(false))?;
    app.set_trigger_visible(false);
    instance.set("trigger-visible", Value::Bool(false))?;
    assert!(moved == draw(&mut aot, &mut interpreted)?);
    check(&app, None, false, 0)?;

    app.set_solid(true);
    instance.set("solid", Value::Bool(true))?;
    app.set_camera_valid(false);
    instance.set("camera-valid", Value::Bool(false))?;
    draw(&mut aot, &mut interpreted)?;
    check(&app, Some(3.55), false, 0)?;
    assert!(has_model(&app.get_snapshot()));

    app.set_viewport_visible(false);
    instance.set("viewport-visible", Value::Bool(false))?;
    draw(&mut aot, &mut interpreted)?;
    check(&app, None, false, 0)?;
    assert!(app.get_snapshot().objects().is_empty());
    Ok(())
}

#[test]
fn declarative_lightmaps_survive_spatial_mounts_and_keep_atlas_uploads() -> TestResult {
    use spatial_lightmaps_ui::SpatialLightmapsDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{BakeRole, LightmapResolution, SceneModel};

    const SOURCE: &str = "examples/puzzle3d/spatial_lightmaps.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("SpatialLightmapsDemo")?;
    let app = SpatialLightmapsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing lightmap demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;

    fn model<'a>(scene: &'a PreviewScene, viewport: &str) -> TestResult<&'a SceneModel> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing lightmap frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some(viewport))
            .ok_or("missing lightmap viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing declared model".into());
        };
        Ok(model)
    }
    let pixel = |view: &[u8], x: usize| -> [u8; 3] {
        let start = 4 * (98 * 398 + x);
        [view[start], view[start + 1], view[start + 2]]
    };
    let check_model = |viewport: &str,
                       aot: &PreviewScene,
                       interpreted: &PreviewScene,
                       swap: bool,
                       mapped: Option<(f32, f32)>|
     -> TestResult {
        for scene in [aot, interpreted] {
            let model = model(scene, viewport)?;
            for (id, role, resolution, tile) in [
                (
                    "panels/left",
                    BakeRole::Receiver,
                    LightmapResolution::Size(16),
                    Some(if swap { 0.5 } else { 0.0 }),
                ),
                (
                    "panels/right",
                    BakeRole::Receiver,
                    LightmapResolution::TexelsPerUnit(12.0),
                    Some(if swap { 0.0 } else { 0.5 }),
                ),
                (
                    "reflector",
                    BakeRole::Contributor,
                    LightmapResolution::Inherit,
                    None,
                ),
                (
                    "moving",
                    BakeRole::Excluded,
                    LightmapResolution::Inherit,
                    None,
                ),
            ] {
                let object = model
                    .objects()
                    .iter()
                    .find(|object| object.id == id)
                    .ok_or_else(|| format!("missing declared model {id} in {viewport}"))?;
                assert_eq!(object.bake_role, role);
                assert_eq!(object.lightmap_resolution, resolution);
                assert_eq!(
                    object.lightmap.as_ref().map(|atlas| atlas.instance_words()),
                    tile.zip(mapped)
                        .map(|(u, (gain, mode))| [u, 0.0, 0.5, 1.0, gain, mode, 0.0, 0.0]),
                    "{id}",
                );
            }
        }
        Ok(())
    };
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        let stats = gpu.scene_draw_stats();
        let pixels = xrack_assets::decode_png(&image)?.rgba[..398 * 196 * 4].to_vec();
        Ok((
            pixels,
            (stats.lightmap_uploads, gpu.scene_mesh_uploads()),
            stats.lightmapped_draws - before.lightmapped_draws,
            stats.color_draws - before.color_draws,
        ))
    };
    let initial = render(&mut aot, &mut interpreted)?;
    assert_eq!(initial.1.0, 1);
    assert_eq!(initial.2, 1, "the atlas regions share a batched draw");
    check_model("direct", &aot, &interpreted, false, Some((2.6, 1.0)))?;
    let warm = pixel(&initial.0, 114);
    let cool = pixel(&initial.0, 284);
    assert!(warm[0] > warm[2].saturating_add(25), "{warm:?}");
    assert!(cool[2] > cool[0].saturating_add(25), "{cool:?}");

    app.set_swap_tiles(true);
    instance.set("swap-tiles", Value::Bool(true))?;
    let swapped = render(&mut aot, &mut interpreted)?;
    assert_eq!(swapped.1, initial.1);
    assert_eq!(swapped.2, 1);
    check_model("direct", &aot, &interpreted, true, Some((2.6, 1.0)))?;
    let cool = pixel(&swapped.0, 114);
    let warm = pixel(&swapped.0, 284);
    assert!(warm[0] > warm[2].saturating_add(25), "{warm:?}");
    assert!(cool[2] > cool[0].saturating_add(25), "{cool:?}");

    app.set_use_mounted(true);
    instance.set("use-mounted", Value::Bool(true))?;
    let mounted = render(&mut aot, &mut interpreted)?;
    assert_eq!(mounted.0, swapped.0, "the same rig appears after mounting");
    assert_eq!(mounted.1, initial.1);
    assert_eq!(mounted.2, 1);
    check_model("mounted", &aot, &interpreted, true, Some((2.6, 1.0)))?;

    app.set_gain(0.0);
    instance.set("gain", Value::Float(0.0))?;
    let live = render(&mut aot, &mut interpreted)?;
    assert!((live.0 != mounted.0) && live.2 == 0 && live.3 > 0);
    assert_eq!(live.1, initial.1);
    check_model("mounted", &aot, &interpreted, true, None)?;

    app.set_gain(2.6);
    instance.set("gain", Value::Float(2.6))?;
    app.set_mode("mixed".into());
    instance.set("mode", Value::String("mixed".into()))?;
    app.set_fill_strength(0.72);
    instance.set("fill-strength", Value::Float(0.72))?;
    let mixed = render(&mut aot, &mut interpreted)?;
    assert_ne!(mixed.0, mounted.0);
    assert_eq!(mixed.1, initial.1);
    assert_eq!(mixed.2, 1);
    check_model("mounted", &aot, &interpreted, true, Some((2.6, 2.0)))?;

    app.set_baked(false);
    instance.set("baked", Value::Bool(false))?;
    let unbound = render(&mut aot, &mut interpreted)?;
    assert_eq!(unbound.2, 0);
    assert_ne!(unbound.0, mixed.0);
    check_model("mounted", &aot, &interpreted, true, None)?;
    Ok(())
}

#[test]
fn sliced_instance_tables_retain_delegate_state_and_gpu_source_indices() -> TestResult {
    use spatial_instance_windows_ui::SpatialInstanceWindowsDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{
        Point2D,
        scene3d::{SceneCamera, SceneModel},
    };

    const SOURCE: &str = "examples/puzzle3d/spatial_instance_windows.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance = xrack_interpreter::Program::from_module(&preview.module)?
        .create("SpatialInstanceWindowsDemo")?;
    let app = SpatialInstanceWindowsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing instance window demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        assert_eq!(aot.render(&mut gpu)?, interpreted.render(&mut preview_gpu)?);
        Ok(gpu.scene_mesh_uploads())
    };
    let compare = |app: &SpatialInstanceWindowsDemo,
                   count: i64,
                   added: i64,
                   removed: i64,
                   selected: Option<(i64, i64)>|
     -> TestResult {
        let (source, pulses) = selected.unwrap_or((-1, -1));
        for (name, actual, expected) in [
            ("count", app.get_count(), count),
            ("additions", app.get_additions(), added),
            ("removals", app.get_removals(), removed),
            ("tracked-source", app.get_tracked_source(), source),
            ("tracked-pulses", app.get_tracked_pulses(), pulses),
        ] {
            assert_eq!(actual, expected, "{name}");
            assert_eq!(instance.get(name)?, Value::Int(expected), "{name}");
        }
        assert_eq!(app.get_tracked_mounted(), selected.is_some());
        assert_eq!(
            instance.get("tracked-mounted")?,
            Value::Bool(selected.is_some())
        );
        Ok(())
    };
    let uploads = render(&mut aot, &mut interpreted)?;
    compare(&app, 3, 3, 0, None)?;
    assert_eq!(app.get_first().instance_index, 1);
    assert_eq!(instance.get("first")?, Value::Instance3D(app.get_first()));
    let addresses = |model: &SceneModel| {
        (0..model.objects().len())
            .map(|row| model.node_reference(row as i64))
            .collect::<Vec<_>>()
    };
    app.invoke_select(1);
    instance.invoke("select", &[Value::Int(1)])?;
    assert_eq!(render(&mut aot, &mut interpreted)?, uploads);
    compare(&app, 3, 3, 0, Some((2, 1)))?;
    // The pulse changes the delegate's own exported part list. Measure scene
    // identity from this point to isolate changes to the instance window.
    let original = addresses(&app.get_beacons());
    assert_eq!(original.len(), 3);
    assert!(original.iter().all(|key| !key.is_empty()));

    app.set_visible_count(4);
    instance.set("visible-count", Value::Int(4))?;
    assert_eq!(render(&mut aot, &mut interpreted)?, uploads);
    compare(&app, 4, 4, 0, Some((2, 1)))?;
    let grown = addresses(&app.get_beacons());
    assert_eq!(grown[..3], original);

    app.set_first_index(2);
    instance.set("first-index", Value::Int(2))?;
    assert_eq!(render(&mut aot, &mut interpreted)?, uploads);
    compare(&app, 4, 5, 1, Some((2, 1)))?;
    let moved = app.get_beacons();
    assert_eq!(moved.resolve_node(&original[1]), 0);
    assert_eq!(moved.resolve_node(&original[0]), -1);
    assert_eq!(app.get_removed_source(), 1);
    assert_eq!(instance.get("removed-source")?, Value::Int(1));

    app.set_use_hardware(true);
    instance.set("use-hardware", Value::Bool(true))?;
    let hardware_uploads = render(&mut aot, &mut interpreted)?;
    let (frame, _, _) = aot.inspect_frame().ok_or("missing instance frame")?;
    let view = frame
        .children
        .iter()
        .find(|node| node.element_id() == Some("view"))
        .ok_or("missing instance viewport")?;
    let camera = SceneCamera::for_view(view, [436.0, 183.0]).ok_or("missing instance camera")?;
    let first = app.get_first();
    assert!(first.valid);
    assert_eq!(first.instance_index, 2);
    let point: Point2D = camera.project(first.origin).point;
    app.set_probe(point);
    instance.set("probe", Value::Point2D(point))?;
    let hit = app.get_picked();
    assert_eq!(hit.object_id, "hardware");
    assert_eq!(hit.instance_index, 2);
    assert_eq!(instance.get("picked")?, Value::Hit3D(hit));

    app.set_first_index(3);
    instance.set("first-index", Value::Int(3))?;
    app.set_visible_count(3);
    instance.set("visible-count", Value::Int(3))?;
    assert_eq!(render(&mut aot, &mut interpreted)?, hardware_uploads);
    compare(&app, 3, 5, 2, None)?;
    assert_eq!(app.get_removed_source(), 2);
    assert_eq!(app.get_removed_pulses(), 1);
    assert_eq!(instance.get("removed-pulses")?, Value::Int(1));

    app.set_visible_count(0);
    instance.set("visible-count", Value::Int(0))?;
    assert_eq!(render(&mut aot, &mut interpreted)?, hardware_uploads);
    compare(&app, 0, 5, 5, None)?;
    assert!(app.get_window().is_loaded() && app.get_window().is_empty());
    assert!(!app.get_first().valid);
    let center = camera.project(xrack_runtime::Point3D::default()).point;
    app.set_probe(center);
    instance.set("probe", Value::Point2D(center))?;
    assert!(!app.get_picked().valid);
    assert_eq!(instance.get("picked")?, Value::Hit3D(app.get_picked()));

    app.set_first_index(2);
    instance.set("first-index", Value::Int(2))?;
    app.set_visible_count(1);
    instance.set("visible-count", Value::Int(1))?;
    assert_eq!(render(&mut aot, &mut interpreted)?, hardware_uploads);
    compare(&app, 1, 6, 5, None)?;
    app.invoke_select(0);
    instance.invoke("select", &[Value::Int(0)])?;
    compare(&app, 1, 6, 5, Some((2, 1)))?;
    Ok(())
}

#[test]
fn declared_random_instances_preserve_sample_indices_in_loaded_scenes() -> TestResult {
    use spatial_random_instances_ui::SpatialRandomInstancesDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{
        Node, Point2D, Point3D,
        scene3d::{SceneCamera, SceneModel},
    };

    const SOURCE: &str = "examples/puzzle3d/spatial_random_instances.xr";
    const OBJECT: &str = "anchor/scatter";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let program = xrack_interpreter::Program::from_module(&preview.module)?;
    let instance = program.create("SpatialRandomInstancesDemo")?;
    let app = SpatialRandomInstancesDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing random instances demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    fn view(scene: &PreviewScene) -> TestResult<&Node> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing render frame")?;
        root.children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or_else(|| "missing seeded viewport".into())
    }
    fn model(scene: &PreviewScene) -> TestResult<&SceneModel> {
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            view(scene)?.properties.get("model")
        else {
            return Err("missing seeded scene".into());
        };
        Ok(model)
    }
    fn project(scene: &PreviewScene, world: Point3D) -> TestResult<Point2D> {
        let camera =
            SceneCamera::for_view(view(scene)?, [426.0, 191.0]).ok_or("missing seeded camera")?;
        Ok(camera.project(world).point)
    }
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "seeded frames differ"
        );
        let count = |scene: &PreviewScene| {
            Ok::<_, Box<dyn std::error::Error>>(
                model(scene)?
                    .objects()
                    .iter()
                    .filter(|object| object.id == OBJECT)
                    .count(),
            )
        };
        let visible = count(aot)?;
        assert_eq!(visible, count(interpreted)?);
        Ok((visible, gpu.scene_mesh_uploads()))
    };

    let first_frame = render(&mut aot, &mut interpreted)?;
    assert_eq!(first_frame.0, 4);
    let table = app.get_reference_table();
    assert_eq!(
        instance.get("reference-table")?,
        Value::InstanceTable3D(table.clone())
    );
    let sample = table.instance(0);
    assert!(sample.valid);
    let point = project(&aot, sample.origin)?;
    app.set_probe(point);
    instance.set("probe", Value::Point2D(point))?;
    let picked = app.get_picked();
    assert_eq!(picked.object_id, OBJECT);
    assert_eq!(picked.instance_index, 0);
    assert_eq!(instance.get("picked")?, Value::Hit3D(picked.clone()));
    let row = picked.row_index;
    let initial: Vec<_> = (0..4)
        .map(|i| model(&aot).map(|model| model.instance([row, -1, i])))
        .collect::<Result<_, _>>()?;
    for (index, rendered) in initial.iter().enumerate() {
        let sampled = table.instance(index as i64);
        assert!(rendered.valid);
        assert_eq!(rendered.origin, sampled.origin);
        assert_eq!(rendered.color, sampled.color);
        assert_eq!(
            [
                rendered.data_x,
                rendered.data_y,
                rendered.data_z,
                rendered.data_w
            ],
            [
                sampled.data_x,
                sampled.data_y,
                sampled.data_z,
                sampled.data_w
            ],
        );
        assert_eq!(
            *rendered,
            model(&interpreted)?.instance([row, -1, index as i64])
        );
    }

    app.set_count(6);
    instance.set("count", Value::Int(6))?;
    let expanded = render(&mut aot, &mut interpreted)?;
    assert_eq!(expanded.0, 6);
    assert_eq!(expanded.1, first_frame.1);
    for (index, saved) in initial.iter().enumerate() {
        assert_eq!(*saved, model(&aot)?.instance([row, -1, index as i64]));
    }

    app.set_first_index(2);
    instance.set("first-index", Value::Int(2))?;
    app.set_draw_limit(2);
    instance.set("draw-limit", Value::Int(2))?;
    let windowed = render(&mut aot, &mut interpreted)?;
    assert_eq!(windowed.0, 2);
    let window = model(&aot)?;
    assert!(!window.instance([row, -1, 0]).valid);
    assert_eq!(window.instance([row, -1, 2]), initial[2]);
    assert_eq!(window.instance([row, -1, 3]), initial[3]);
    assert!(!window.instance([row, -1, 4]).valid);
    let point = project(&aot, initial[2].origin)?;
    app.set_probe(point);
    instance.set("probe", Value::Point2D(point))?;
    assert_eq!(app.get_picked().instance_index, 2);
    assert_eq!(instance.get("picked")?, Value::Hit3D(app.get_picked()));

    app.set_seed(19);
    instance.set("seed", Value::Int(19))?;
    assert_eq!(render(&mut aot, &mut interpreted)?.0, 2);
    let new_sample = model(&aot)?.instance([row, -1, 2]);
    assert_ne!(new_sample, initial[2]);
    app.set_shift(0.46);
    instance.set("shift", Value::Float(0.46))?;
    render(&mut aot, &mut interpreted)?;
    let shifted = model(&aot)?.instance([row, -1, 2]);
    assert!((shifted.origin.x - new_sample.origin.x - 0.46).abs() < 1e-5);
    assert_eq!(shifted.data_w, new_sample.data_w);

    app.set_first_index(0);
    instance.set("first-index", Value::Int(0))?;
    app.set_draw_limit(-1);
    instance.set("draw-limit", Value::Int(-1))?;
    app.set_use_manual(true);
    instance.set("use-manual", Value::Bool(true))?;
    assert_eq!(render(&mut aot, &mut interpreted)?.0, 1);
    let explicit = model(&aot)?.instance([row, -1, 0]);
    assert!(explicit.valid && (explicit.origin.y - 0.72).abs() < 1e-5);

    app.set_use_manual(false);
    instance.set("use-manual", Value::Bool(false))?;
    app.set_count(0);
    instance.set("count", Value::Int(0))?;
    assert_eq!(render(&mut aot, &mut interpreted)?.0, 0);

    app.set_generated(false);
    instance.set("generated", Value::Bool(false))?;
    assert_eq!(render(&mut aot, &mut interpreted)?.0, 1);
    let original = model(&aot)?.instance([row, -1, -1]);
    assert!(original.valid && (original.origin.x - 0.46).abs() < 1e-5);
    Ok(())
}

#[test]
fn declared_random_instance_settings_validate_nested_channels() -> TestResult {
    let source = r#"struct Channels { x: float, y: float, z: float }
    struct Scatter { count: int, data-min: Channels }
    export component Invalid inherits Window {
        SceneView3D { Model3D { random-instances: Scatter {
            count: 1, data-min: Channels { x: 0, y: 0, z: 0 },
        }; } }
    }"#;
    let Err(error) = xrack_compiler::prepare_preview(source, "invalid.xr", Default::default())
    else {
        return Err("accepted random instance data without channel w".into());
    };
    let message = error.to_string();
    assert!(
        message.contains("data-min") && message.contains("field `w` requires type float"),
        "{message}"
    );
    Ok(())
}

#[test]
fn mounted_model3d_prototypes_share_meshes_and_keep_instance_data_and_picks() -> TestResult {
    use spatial_instancing_ui::SpatialInstancingDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Length, Point2D, Point3D, scene3d::SceneModel};

    const SOURCE: &str = "examples/puzzle3d/spatial_instancing.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("SpatialInstancingDemo")?;
    let app = SpatialInstancingDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing instance demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "instance frames differ"
        );
        Ok((xrack_assets::decode_png(&png)?, gpu.scene_mesh_uploads()))
    };
    fn model(scene: &PreviewScene) -> TestResult<&SceneModel> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing mounted model".into());
        };
        Ok(model)
    }
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let bounds = |model: &SceneModel| {
        model
            .objects()
            .iter()
            .find(|object| object.id == "anchor/batch")
            .and_then(|object| object.instance_shadow_bounds().map(|bounds| **bounds))
            .ok_or("missing explicit shadow bounds")
    };

    let initial = render(&mut aot, &mut interpreted)?;
    let background = pixel(&initial.0, 210, 30);
    assert_eq!(
        pixel(&initial.0, 239, 95),
        background,
        "the prototype is a template"
    );
    let red = pixel(&initial.0, 146, 78);
    let blue = pixel(&initial.0, 293, 78);
    assert!(red[0] > red[1].saturating_add(100), "{red:?}");
    assert!(blue[2] > blue[0].saturating_add(100), "{blue:?}");
    let hit = app.get_picked();
    assert_eq!(hit.object_id, "left-copy");
    assert_eq!(instance.get("picked")?, Value::Hit3D(hit.clone()));
    for scene in [&aot, &interpreted] {
        let model = model(scene)?;
        let copy = model.instance([hit.row_index, hit.mesh_node_index, hit.instance_index]);
        assert!(copy.valid);
        assert_eq!(copy.data_x, 1.0);
        assert!((copy.origin.x + 1.0).abs() < 1e-5);
        let row = model
            .map_position("left-copy", "", Point3D::default())
            .ok_or("missing copy transform")?;
        assert!((row.x + 1.45).abs() < 1e-5);
        let actual = bounds(model)?;
        let nominal = [[-0.7, -1.0, -0.45], [0.7, -0.3, 0.45]];
        for axis in 0..3 {
            assert!(actual[0][axis] <= nominal[0][axis] && actual[1][axis] >= nominal[1][axis]);
            assert!((actual[0][axis] - nominal[0][axis]).abs() < 1e-5);
            assert!((actual[1][axis] - nominal[1][axis]).abs() < 1e-5);
        }
    }

    let point = Point2D::new(Length(188.0), Length(139.0));
    app.set_probe(point);
    instance.set("probe", Value::Point2D(point))?;
    let hit = app.get_picked();
    assert_eq!(hit.object_id, "anchor/batch");
    assert_eq!(hit.instance_index, 0);
    assert_eq!(instance.get("picked")?, Value::Hit3D(hit.clone()));
    let batch = model(&aot)?.instance([hit.row_index, hit.mesh_node_index, hit.instance_index]);
    assert!(batch.valid && (batch.origin.x + 0.35).abs() < 1e-5);

    app.set_green(true);
    instance.set("green", Value::Bool(true))?;
    let tinted = render(&mut aot, &mut interpreted)?;
    let green = pixel(&tinted.0, 146, 78);
    assert!(green[1] > green[0].saturating_add(100), "{green:?}");
    assert_eq!(pixel(&tinted.0, 293, 78), blue);
    assert_eq!(tinted.1, initial.1, "the shared mesh stays resident");

    app.set_shift(0.7);
    instance.set("shift", Value::Float(0.7))?;
    let moved = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&moved.0, 146, 78), background);
    assert_eq!(pixel(&moved.0, 191, 78), green);
    assert_eq!(pixel(&moved.0, 337, 78), blue);
    for scene in [&aot, &interpreted] {
        let bounds = bounds(model(scene)?)?;
        assert!(bounds[0][0].abs() < 1e-5);
        assert!((bounds[1][0] - 1.4).abs() < 1e-5);
    }
    let point = Point2D::new(Length(191.0), Length(78.0));
    app.set_probe(point);
    instance.set("probe", Value::Point2D(point))?;
    assert_eq!(app.get_picked().object_id, "left-copy");

    app.set_limited(true);
    instance.set("limited", Value::Bool(true))?;
    let limited = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&limited.0, 191, 78), background);
    assert_eq!(pixel(&limited.0, 337, 78), blue);
    assert!(!app.get_picked().valid);
    assert_eq!(instance.get("picked")?, Value::Hit3D(app.get_picked()));

    app.set_anchor_visible(false);
    instance.set("anchor-visible", Value::Bool(false))?;
    let hidden = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&hidden.0, 337, 78), background);
    assert!(model(&aot)?.objects().is_empty());
    Ok(())
}

#[test]
fn declared_instance_data_requires_all_four_float_channels() -> TestResult {
    let source = r#"struct Channels { x: float, y: float, z: float }
    export component Invalid inherits Window {
        SceneView3D { Model3D { instance-data: Channels { x: 0, y: 0, z: 0 }; } }
    }"#;
    let Err(error) = xrack_compiler::prepare_preview(source, "invalid.xr", Default::default())
    else {
        return Err("accepted a record without instance channel w".into());
    };
    assert!(
        error.to_string().contains("field `w` requires type float"),
        "{error}"
    );
    Ok(())
}

#[test]
fn mounted_spatial_lod_applies_to_views_captures_picking_and_fog() -> TestResult {
    use spatial_lod_ui::SpatialLodDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{SceneCamera, SceneLodFade};

    const SOURCE: &str = "examples/puzzle3d/spatial_lod.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let program = xrack_interpreter::Program::from_module(&preview.module)?;
    let instance = program.create("SpatialLodDemo")?;
    let app = SpatialLodDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing declared LOD demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "LOD frames differ between backends"
        );
        Ok(xrack_assets::decode_png(&png)?)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let offset = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    const NEAR: &str = "detail/near/high-detail";
    const FAR: &str = "detail/far/low-detail";

    let first = render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_detail_hit(), NEAR);
    assert_eq!(instance.get("detail-hit")?, Value::from(NEAR.to_owned()));
    assert_eq!(app.get_trim_hit(), "trim");
    assert_eq!(instance.get("trim-hit")?, Value::from("trim".to_owned()));
    let near_color = pixel(&first, 124, 72);
    let far_color = pixel(&first, 184 + 124, 72);
    assert!(
        near_color[0] > near_color[2] && far_color[2] > far_color[0],
        "{near_color:?} {far_color:?}"
    );
    let near_fog = pixel(&first, 124, 109);
    let far_fog = pixel(&first, 184 + 124, 109);
    assert!(
        near_fog[0] > near_fog[2] && far_fog[2] > far_fog[0],
        "{near_fog:?} {far_fog:?}"
    );

    app.set_display_z(12.0);
    instance.set("display-z", Value::Float(12.0))?;
    let distant = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&distant, 124, 72), far_color);
    // The HDR capture and the viewport can round the fog color differently.
    let distant_fog = pixel(&distant, 124, 109);
    assert!(
        distant_fog
            .into_iter()
            .zip(far_fog)
            .all(|(a, b)| a.abs_diff(b) <= 2),
        "{distant_fog:?} {far_fog:?}",
    );
    assert_eq!(app.get_detail_hit(), FAR);
    assert_eq!(instance.get("detail-hit")?, Value::from(FAR.to_owned()));
    assert_eq!(app.get_trim_hit(), "");
    assert_eq!(instance.get("trim-hit")?, Value::from(String::new()));

    app.set_display_z(4.0);
    instance.set("display-z", Value::Float(4.0))?;
    app.set_reference("selector".to_owned());
    instance.set("reference", Value::from("selector".to_owned()))?;
    let reference = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&reference, 124, 72), far_color);
    assert_eq!(app.get_detail_hit(), FAR);
    assert_eq!(app.get_trim_hit(), "trim");

    app.set_selector_bias(0.0);
    instance.set("selector-bias", Value::Float(0.0))?;
    let biased = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&biased, 124, 72), near_color);
    assert_eq!(pixel(&biased, 184 + 124, 72), near_color);
    assert_eq!(app.get_detail_hit(), NEAR);

    app.set_projected_level(true);
    instance.set("projected-level", Value::Bool(true))?;
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_trim_hit(), "");
    assert_eq!(instance.get("trim-hit")?, Value::from(String::new()));

    app.set_reference(String::new());
    instance.set("reference", Value::from(String::new()))?;
    app.set_display_z(8.0);
    instance.set("display-z", Value::Float(8.0))?;
    app.set_fade(4.0);
    instance.set("fade", Value::Float(4.0))?;
    let blended = render(&mut aot, &mut interpreted)?;
    for scene in [&aot, &interpreted] {
        let (root, _, _) = scene.inspect_frame().ok_or("missing fade frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("main-view"))
            .ok_or("missing LOD viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing mounted LOD model".into());
        };
        let camera = SceneCamera::for_view(view, [184.0, 144.0]).ok_or("missing display camera")?;
        let geometry = model.render_geometry(&camera, SceneLodFade::from_node(view));
        assert!(geometry.objects().iter().any(|object| object.id == NEAR));
        assert!(geometry.objects().iter().any(|object| object.id == FAR));
    }
    assert_eq!(pixel(&blended, 184 + 124, 72), far_color);
    Ok(())
}

#[test]
fn loaded_model3d_uses_gltf_variants_and_imported_node_overrides() -> TestResult {
    use model3d_asset_controls_ui::Model3DAssetControls;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{SceneCamera, SceneLightSource};

    const SOURCE: &str = "examples/puzzle3d/model3d_asset_controls.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("Model3DAssetControls")?;
    let app = Model3DAssetControls::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing model asset demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    fn view(scene: &PreviewScene) -> TestResult<&xrack_runtime::Node> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing preview frame")?;
        root.children
            .iter()
            .find(|child| child.element_id() == Some("view"))
            .ok_or_else(|| "missing asset viewport".into())
    }
    fn lamp(scene: &PreviewScene) -> TestResult<Option<xrack_runtime::scene3d::SceneLight>> {
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            view(scene)?.properties.get("model")
        else {
            return Err("missing asset scene".into());
        };
        Ok(model.imported_lights().and_then(|lights| {
            lights.iter().find_map(|light| {
                matches!(light.source, SceneLightSource::Point { .. }).then_some(*light)
            })
        }))
    }
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "imported asset frames differ"
        );
        let light = lamp(aot)?;
        assert_eq!(light, lamp(interpreted)?);
        Ok((png, gpu.scene_mesh_uploads(), light))
    };

    let baseline = render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_shell_hit(), "model-asset");
    assert_eq!(
        instance.get("shell-hit")?,
        Value::from("model-asset".to_owned())
    );
    let radiance = baseline.2.ok_or("missing imported point light")?.radiance;

    app.set_variant("Copper".to_owned());
    instance.set("variant", Value::from("Copper".to_owned()))?;
    let copper = render(&mut aot, &mut interpreted)?;
    assert!(copper.0 != baseline.0);
    assert_eq!(copper.1, baseline.1);
    app.set_variant("#0".to_owned());
    instance.set("variant", Value::from("#0".to_owned()))?;
    assert!(render(&mut aot, &mut interpreted)?.0 == copper.0);
    app.set_variant("Cutout".to_owned());
    instance.set("variant", Value::from("Cutout".to_owned()))?;
    assert!(render(&mut aot, &mut interpreted)?.0 != copper.0);
    assert_eq!(app.get_shell_hit(), "wall");
    assert_eq!(instance.get("shell-hit")?, Value::from("wall".to_owned()));

    app.set_lamp_strength(0.22);
    instance.set("lamp-strength", Value::Float(0.22))?;
    let dimmed = render(&mut aot, &mut interpreted)?;
    let dim_radiance = dimmed.2.ok_or("missing dimmed point light")?.radiance;
    for (bright, dim) in radiance.into_iter().zip(dim_radiance) {
        assert!((bright * 0.22 - dim).abs() < 0.0001);
    }
    app.set_lamp_linear_fade(0.45);
    instance.set("lamp-linear-fade", Value::Float(0.45))?;
    let attenuated = render(&mut aot, &mut interpreted)?
        .2
        .ok_or("missing imported point light")?;
    assert_eq!(attenuated.falloff.coefficients(), [0.0, 0.45, 1.0]);
    assert_eq!(attenuated.radiance, dim_radiance);
    app.set_lamp_enabled(false);
    instance.set("lamp-enabled", Value::Bool(false))?;
    assert_eq!(render(&mut aot, &mut interpreted)?.2, None);

    app.set_use_imported_camera(true);
    instance.set("use-imported-camera", Value::Bool(true))?;
    let before_lens = render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_active_camera(), "lens-rig/Hero");
    assert_eq!(
        instance.get("active-camera")?,
        Value::from("lens-rig/Hero".to_owned())
    );
    let before_projection = app.get_guide();
    assert!(before_projection.valid);

    app.set_camera_culls(false);
    instance.set("camera-culls", false.into())?;
    assert!(render(&mut aot, &mut interpreted)?.0 == before_lens.0);
    for scene in [&aot, &interpreted] {
        let viewport = view(scene)?;
        let camera =
            SceneCamera::for_view(viewport, [634.0, 324.0]).ok_or("missing imported camera")?;
        assert!(!camera.frustum_culling(viewport));
    }

    app.set_fov(82.0);
    instance.set("fov", Value::Float(82.0))?;
    app.set_reverse_depth(true);
    instance.set("reverse-depth", Value::Bool(true))?;
    assert!(render(&mut aot, &mut interpreted)?.0 != before_lens.0);
    let after_projection = app.get_guide();
    assert!(
        (after_projection.point.x.0 - 317.0).abs() < (before_projection.point.x.0 - 317.0).abs()
    );
    assert_eq!(
        instance.get("guide")?,
        Value::ProjectedPoint3D(after_projection)
    );
    for scene in [&aot, &interpreted] {
        assert!(
            SceneCamera::for_view(view(scene)?, [634.0, 324.0])
                .is_some_and(|camera| camera.reverse_depth())
        );
    }
    app.set_camera_enabled(false);
    instance.set("camera-enabled", Value::Bool(false))?;
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_active_camera(), "");
    assert_eq!(instance.get("active-camera")?, Value::from(String::new()));
    Ok(())
}

#[test]
fn model3d_imported_overrides_validate_the_record_shape() -> TestResult {
    let invalid = r#"struct Lamp { node: string, enabled: int }
        export component Invalid inherits Window {
            SceneView3D { Model3D {
                imported-light-overrides: [Lamp { node: "Bulb", enabled: 1 }];
            } }
        }"#;
    let Err(error) = xrack_compiler::prepare_preview(invalid, "invalid.xr", Default::default())
    else {
        return Err("accepted an imported light override with an invalid field type".into());
    };
    let message = error.to_string();
    assert!(
        message.contains("enabled") && message.contains("bool"),
        "{message}"
    );
    Ok(())
}

#[test]
fn loaded_fog_follows_transforms_and_each_pass_layer_mask() -> TestResult {
    use spatial_fog_ui::SpatialFogDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{FogVolume3D, SceneCamera, viewport_fog_volumes};

    const SOURCE: &str = "examples/puzzle3d/spatial_fog.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let program = xrack_interpreter::Program::from_module(&preview.module)?;
    let instance = program.create("SpatialFogDemo")?;
    let app = SpatialFogDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing fog demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    fn main_fog(scene: &PreviewScene) -> TestResult<Vec<FogVolume3D>> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let viewport = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("main-view"))
            .ok_or("missing main viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            viewport.properties.get("model")
        else {
            return Err("missing mounted fog scene".into());
        };
        let camera = SceneCamera::for_view(viewport, [184.0, 140.0]).ok_or("missing camera")?;
        Ok(viewport_fog_volumes(viewport, &camera, Some(model), None)
            .into_iter()
            .map(std::borrow::Cow::into_owned)
            .collect())
    }
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "fog frames differ between backends"
        );
        let volumes = main_fog(aot)?;
        assert_eq!(volumes, main_fog(interpreted)?);
        Ok((xrack_assets::decode_png(&png)?, volumes))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize| {
        let offset = (70 * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let first = render(&mut aot, &mut interpreted)?;
    let [warm, cool] = first.1.as_slice() else {
        return Err("expected two loaded fog volumes".into());
    };
    assert!(!warm.ellipsoid && cool.ellipsoid);
    assert!(warm.center[0] < 0.0 && cool.center[0] > 0.0);
    assert!(cool.height.is_some());
    let right_fog = cool.clone();
    let warm_pixel = pixel(&first.0, 40);
    let direct_cool = pixel(&first.0, 144);
    let capture_cool = pixel(&first.0, 184 + 144);
    let capture_blank = pixel(&first.0, 184 + 40);
    assert!(warm_pixel[0] > warm_pixel[2], "{warm_pixel:?}");
    assert!(
        direct_cool[2] > pixel(&first.0, 92)[2].saturating_add(25),
        "{direct_cool:?}"
    );
    assert!(
        capture_cool[2] > capture_blank[2].saturating_add(25),
        "{capture_cool:?}, {capture_blank:?}"
    );

    app.set_warm_active(false);
    instance.set("warm-active", Value::Bool(false))?;
    let unloaded = render(&mut aot, &mut interpreted)?;
    assert_eq!(unloaded.1, [right_fog]);
    assert_ne!(pixel(&unloaded.0, 40), warm_pixel);
    assert_eq!(pixel(&unloaded.0, 144), direct_cool);
    assert_eq!(pixel(&unloaded.0, 184 + 144), capture_cool);

    app.set_cool_x(0.35);
    instance.set("cool-x", Value::Float(0.35))?;
    app.set_cool_roll(42.0);
    instance.set("cool-roll", Value::Float(42.0))?;
    app.set_cool_noise(0.55);
    instance.set("cool-noise", Value::Float(0.55))?;
    let moved = render(&mut aot, &mut interpreted)?;
    let [volume] = moved.1.as_slice() else {
        return Err("missing moved fog volume".into());
    };
    assert!((volume.center[0] - 0.35).abs() < 1e-5);
    assert!(volume.transformed && volume.noise.is_some());
    let moved_direct = pixel(&moved.0, 112);
    let moved_capture = pixel(&moved.0, 184 + 112);
    assert_ne!(moved_direct, pixel(&unloaded.0, 112));
    assert_ne!(moved_capture, pixel(&unloaded.0, 184 + 112));

    app.set_view_layers(1);
    instance.set("view-layers", Value::Int(1))?;
    let filtered = render(&mut aot, &mut interpreted)?;
    assert!(filtered.1.is_empty());
    assert_ne!(pixel(&filtered.0, 112), moved_direct);
    assert_eq!(pixel(&filtered.0, 184 + 112), moved_capture);

    app.set_cool_density(0.0);
    instance.set("cool-density", Value::Float(0.0))?;
    let clear = render(&mut aot, &mut interpreted)?;
    assert_eq!(pixel(&clear.0, 184 + 112), capture_blank);
    Ok(())
}

#[test]
fn mounted_reflection_probes_reuse_surviving_cubemaps_and_refresh_independently() -> TestResult {
    use spatial_reflections_ui::SpatialReflectionsDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Color, scene3d::viewport_reflections};

    const SOURCE: &str = "examples/puzzle3d/spatial_reflections.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let program = xrack_interpreter::Program::from_module(&preview.module)?;
    let instance = program.create("SpatialReflectionsDemo")?;
    let app = SpatialReflectionsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing reflection demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut preview_renderer = Renderer::with_device(device)?;

    fn probes(
        scene: &PreviewScene,
    ) -> TestResult<std::sync::Arc<[xrack_runtime::scene3d::ReflectionProbe]>> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing reflection frame")?;
        let viewport = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            viewport.properties.get("model")
        else {
            return Err("missing reflection scene".into());
        };
        Ok(viewport_reflections(viewport, Some(model), None, u64::MAX, true).unwrap_or_default())
    }
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_renderer)?,
            "mounted probe frames differ"
        );
        let resolved = probes(aot)?;
        let positions = |probes: &[xrack_runtime::scene3d::ReflectionProbe]| {
            probes
                .iter()
                .map(|probe| probe.position)
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&resolved), positions(&probes(interpreted)?));
        let stats = renderer.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&png)?,
            resolved,
            stats.reflection_capture_faces,
            stats.reflection_cubemap_updates,
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize| {
        let offset = (105 * image.size[0] as usize + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let first = render(&mut aot, &mut interpreted)?;
    let [left, right] = first.1.as_ref() else {
        return Err("expected two instances of the same authored probe".into());
    };
    assert_ne!(left.capture_id(), right.capture_id());
    assert!(first.2 >= 12 && first.3 >= 2);
    assert!(left.position[0] < 0.0 && right.position[0] > 0.0);
    let right_id = right.capture_id();
    let left_pixel = pixel(&first.0, 102);
    let right_pixel = pixel(&first.0, 290);
    assert!(
        left_pixel[0] > left_pixel[2] && right_pixel[2] > right_pixel[0],
        "{left_pixel:?} {right_pixel:?}"
    );

    app.set_left_active(false);
    instance.set("left-active", Value::Bool(false))?;
    let unloaded = render(&mut aot, &mut interpreted)?;
    let [right] = unloaded.1.as_ref() else {
        return Err("expected just the surviving right probe".into());
    };
    assert_eq!(right.capture_id(), right_id);
    assert_eq!((unloaded.2, unloaded.3), (first.2, first.3));
    assert_eq!(pixel(&unloaded.0, 290), right_pixel);
    assert_ne!(pixel(&unloaded.0, 102), left_pixel);

    let green = Color(0x6fef9aff);
    app.set_right_color(green);
    instance.set("right-color", Value::Color(green))?;
    app.set_right_revision(1);
    instance.set("right-revision", Value::Int(1))?;
    let refreshed = render(&mut aot, &mut interpreted)?;
    assert_eq!(refreshed.1[0].capture_id(), right_id);
    assert_eq!(refreshed.3, unloaded.3 + 1);
    let green_pixel = pixel(&refreshed.0, 290);
    assert!(green_pixel[1] > green_pixel[2], "{green_pixel:?}");

    app.set_right_x(1.48);
    instance.set("right-x", Value::Float(1.48))?;
    let moved = render(&mut aot, &mut interpreted)?;
    assert_eq!(moved.1[0].capture_id(), right_id);
    assert_eq!(moved.3, refreshed.3 + 1);
    assert_eq!(pixel(&moved.0, 317), green_pixel);
    Ok(())
}

#[test]
fn declarative_nodes_publish_the_prepared_world_pose_in_both_backends() -> TestResult {
    use node_world_pose_ui::NodeWorldPoseDemo;
    use xrack_runtime::{Point3D, Transform3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/node_world_pose.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("NodeWorldPoseDemo")?;
    let mut app = NodeWorldPoseDemo::new();
    assert!(!app.get_pose_ready());
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing pose example")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let near = |actual: [f64; 3], expected: [f64; 3]| {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 0.0001, "{actual} vs {expected}");
        }
    };
    let vector = |value: Vector3D| [value.x, value.y, value.z];
    let point = |value: Point3D| [value.x, value.y, value.z];
    let mut frame = |app: &NodeWorldPoseDemo| -> TestResult<_> {
        // The first layout publishes the snapshot. The second paints its readout.
        aot.render(&mut gpu)?;
        interpreted.render(&mut other)?;
        let image = aot.render(&mut gpu)?;
        assert_eq!(image, interpreted.render(&mut other)?);
        for (name, value) in [
            ("pose-ready", app.get_pose_ready().into()),
            ("origin", app.get_origin().into()),
            ("rotation", app.get_rotation().into()),
            ("scale-world", app.get_scale_world().into()),
            ("basis-x", app.get_basis_x().into()),
            ("basis-y", app.get_basis_y().into()),
            ("basis-z", app.get_basis_z().into()),
            ("facing", app.get_facing().into()),
            ("lateral", app.get_lateral().into()),
            ("vertical", app.get_vertical().into()),
            ("mapped-point", app.get_mapped_point().into()),
            ("local-point", app.get_local_point().into()),
            ("point-in-rig", app.get_point_in_rig().into()),
            ("mapped-vector", app.get_mapped_vector().into()),
            ("local-vector", app.get_local_vector().into()),
            ("mapped-direction", app.get_mapped_direction().into()),
            ("local-direction", app.get_local_direction().into()),
            ("live-transform", app.get_live_transform().into()),
            ("stored-origin", app.get_stored_origin().into()),
            ("stored-basis-z", app.get_stored_basis_z().into()),
            ("reconstructed", app.get_reconstructed().into()),
            ("rig-transform", app.get_rig_transform().into()),
            ("signed-volume", app.get_signed_volume().into()),
            ("affine-point", app.get_affine_point().into()),
            ("affine-round-trip", app.get_affine_round_trip().into()),
            ("shifted-point", app.get_shifted_point().into()),
            ("affine-vector", app.get_affine_vector().into()),
            ("surface-normal", app.get_surface_normal().into()),
            ("singular-invertible", app.get_singular_invertible().into()),
            ("singular-inverse", app.get_singular_inverse().into()),
            ("saved-transform", app.get_saved_transform().into()),
            ("saved-point", app.get_saved_point().into()),
        ] {
            assert_eq!(dynamic.get(name)?, value, "{name}");
        }
        Ok(image.to_vec())
    };
    let initial = frame(&app)?;
    assert!(app.get_pose_ready());
    near(point(app.get_origin()), [0.0, 7.0, 13.0]);
    near(vector(app.get_scale_world()), [4.0, 3.0, 2.0]);
    near(vector(app.get_basis_x()), [0.0, 0.0, -4.0]);
    near(vector(app.get_basis_y()), [0.0, 3.0, 0.0]);
    near(vector(app.get_basis_z()), [-2.0, 0.0, 0.0]);
    near(vector(app.get_facing()), [-1.0, 0.0, 0.0]);
    near(vector(app.get_lateral()), [0.0, 0.0, -1.0]);
    near(vector(app.get_vertical()), [0.0, 1.0, 0.0]);
    near(point(app.get_mapped_point()), [-2.5, 1.0, 11.0]);
    near(point(app.get_point_in_rig()), [2.25, 0.0, 2.75]);
    near(point(app.get_local_point()), [0.5, -2.0, 1.25]);
    near(vector(app.get_mapped_vector()), [-2.5, -6.0, -2.0]);
    near(vector(app.get_local_vector()), [0.5, -2.0, 1.25]);
    near(vector(app.get_mapped_direction()), [-2.0, 0.0, 0.0]);
    near(vector(app.get_local_direction()), [0.0, 0.0, -2.0]);

    assert_eq!(app.get_live_transform(), app.get_reconstructed());
    assert_eq!(app.get_stored_origin(), app.get_origin());
    assert_eq!(app.get_stored_basis_z(), app.get_basis_z());
    near(point(app.get_rig_transform().origin()), [2.0, 1.0, 0.0]);
    near(vector(app.get_rig_transform().basis_x()), [-2.0, 0.0, 0.0]);
    assert!((app.get_signed_volume() + 24.0).abs() < 0.0001);
    near(point(app.get_affine_point()), [-2.5, 1.0, 11.0]);
    near(point(app.get_affine_round_trip()), [0.5, -2.0, 1.25]);
    near(point(app.get_shifted_point()), [-1.5, -1.0, 14.0]);
    near(vector(app.get_affine_vector()), [-2.5, -6.0, -2.0]);
    assert!(!app.get_singular_invertible());
    assert_eq!(
        app.get_singular_inverse().origin(),
        Point3D::new(1.0, -2.0, 3.0)
    );
    assert_eq!(app.get_saved_transform(), Transform3D::IDENTITY);
    app.invoke_save_transform();
    dynamic.invoke("save-transform", &[])?;
    let saved = app.get_saved_transform();
    assert_eq!(saved, app.get_live_transform());

    app.set_heading(90.0);
    dynamic.set("heading", Value::Float(90.0))?;
    assert_ne!(frame(&app)?, initial);
    near(point(app.get_origin()), [-4.0, -1.0, 13.0]);
    near(vector(app.get_facing()), [0.0, -1.0, 0.0]);
    near(vector(app.get_vertical()), [-1.0, 0.0, 0.0]);
    near(vector(app.get_basis_z()), [0.0, -2.0, 0.0]);
    near(point(app.get_mapped_point()), [2.0, -3.5, 11.0]);
    near(point(app.get_affine_point()), [2.0, -3.5, 11.0]);
    near(point(app.get_saved_point()), [-2.5, 1.0, 11.0]);
    assert_eq!(app.get_saved_transform(), saved);
    assert_ne!(app.get_live_transform(), saved);
    near(point(app.get_point_in_rig()), [2.25, 0.0, 2.75]);
    app.invoke_sample_point();
    dynamic.invoke("sample-point", &[])?;
    assert_eq!(app.get_sampled_point(), app.get_mapped_point());
    assert_eq!(
        dynamic.get("sampled-point")?,
        Value::Point3D(app.get_sampled_point())
    );

    app.set_joint_angle(45.0);
    dynamic.set("joint-angle", Value::Float(45.0))?;
    let skewed = frame(&app)?;
    near(point(app.get_local_point()), [0.5, -2.0, 1.25]);
    near(vector(app.get_local_vector()), [0.5, -2.0, 1.25]);
    near(vector(app.get_local_direction()), [0.0, 0.0, -2.0]);
    let x = app.get_basis_x();
    let z = app.get_basis_z();
    assert!((x.x * z.x + x.y * z.y + x.z * z.z + 6.0).abs() < 0.001);
    let normal = app.get_surface_normal();
    assert!(normal.dot(app.get_basis_y()).abs() < 0.0001);
    assert!(normal.dot(z).abs() < 0.0001);
    assert!((normal.dot(normal) - 1.0).abs() < 0.0001);
    near(point(app.get_affine_round_trip()), [0.5, -2.0, 1.25]);
    app.set_show_rig(false);
    dynamic.set("show-rig", Value::Bool(false))?;
    assert_ne!(frame(&app)?, skewed);
    assert!(
        !app.get_pose_ready(),
        "hidden nodes release their old pose observation"
    );
    assert_eq!(app.get_origin(), Point3D::default());
    assert_eq!(app.get_mapped_point(), Point3D::new(-100.0, -100.0, -100.0));
    assert_eq!(app.get_local_point(), app.get_mapped_point());
    assert_eq!(app.get_mapped_vector(), Vector3D::new(0.5, -2.0, 1.25));
    assert_eq!(app.get_mapped_direction(), Vector3D::new(0.0, 0.0, -2.0));
    app.set_show_rig(true);
    dynamic.set("show-rig", Value::Bool(true))?;
    assert_eq!(frame(&app)?, skewed);
    assert!(app.get_pose_ready());
    app.set_target_scale_x(0.0);
    dynamic.set("target-scale-x", Value::Float(0.0))?;
    frame(&app)?;
    assert!(!app.get_pose_ready());
    assert_eq!(app.get_mapped_point(), Point3D::new(-100.0, -100.0, -100.0));
    Ok(())
}

#[test]
fn punctual_light_falloff_changes_both_backends_and_reuses_shadows() -> TestResult {
    use light_falloff_ui::LightFalloffDemo;

    const SOURCE: &str = "examples/puzzle3d/light_falloff.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("LightFalloffDemo")?;
    let mut app = LightFalloffDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing light demo")?,
    ));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut render = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreter.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let width = image.size[0] as usize;
        let signal = [104, 320].map(|x| image.rgba[(86 * width + x) * 4 + 1]);
        let shadows = gpu.scene_shadow_passes();
        let uploads = gpu.scene_draw_stats().light_buffer_uploads;
        assert_eq!(shadows, other.scene_shadow_passes());
        Ok((signal, shadows, uploads))
    };

    let (quadratic, shadows, uploads) = render()?;
    assert!(shadows > 0);
    app.set_mode(1);
    dynamic.set("mode", 1_i64.into())?;
    let (linear, after_linear, uploads_after_linear) = render()?;
    app.set_mode(0);
    dynamic.set("mode", 0_i64.into())?;
    let (constant, after_constant, uploads_after_constant) = render()?;
    for index in 0..2 {
        assert!(
            quadratic[index] > 0
                && quadratic[index] < linear[index]
                && linear[index] < constant[index],
            "point and spot light must brighten in order: {quadratic:?}, {linear:?}, {constant:?}"
        );
    }
    assert_eq!(after_linear, shadows);
    assert_eq!(after_constant, shadows);
    assert!(uploads_after_constant > uploads_after_linear && uploads_after_linear > uploads);

    app.set_mode(2);
    dynamic.set("mode", 2_i64.into())?;
    assert_eq!(render()?, (quadratic, shadows, uploads_after_constant));

    app.set_mode(0);
    app.set_limited(true);
    dynamic.set("mode", 0_i64.into())?;
    dynamic.set("limited", true.into())?;
    assert_eq!(render()?.0, [0; 2], "range still bounds constant falloff");
    Ok(())
}

#[test]
fn spatial_lights_keep_shadows_and_local_scopes_across_scene_mounts() -> TestResult {
    use spatial_lights_ui::SpatialLightsDemo;
    use std::sync::Arc;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{
        LightBakeMode, SceneLight, ShadowFilter, ShadowMapPrecision, ShadowRadius,
        ShadowSamplePattern, viewport_lighting,
    };

    const SOURCE: &str = "examples/puzzle3d/spatial_lights.xr";
    let text = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&text, SOURCE, Default::default())?;
    let program = xrack_interpreter::Program::from_module(&preview.module)?;
    let instance = program.create("SpatialLightsDemo")?;
    let app = SpatialLightsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing spatial lighting example")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut preview_renderer = Renderer::with_device(device)?;

    fn lights(scene: &PreviewScene) -> TestResult<Arc<[SceneLight]>> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = root
            .children
            .iter()
            .find(|child| child.element_id() == Some("view"))
            .ok_or("missing viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing combined scene".into());
        };
        Ok(viewport_lighting(view, Some(model), u64::MAX)
            .0
            .unwrap_or_default())
    }
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_renderer)?,
            "mounted lights render differently"
        );
        let sources = lights(aot)?;
        assert_eq!(sources, lights(interpreted)?);
        Ok((
            png,
            sources,
            renderer.scene_shadow_passes(),
            renderer.scene_mesh_uploads(),
        ))
    };

    let hard = render(&mut aot, &mut interpreted)?;
    let [light] = hard.1.as_ref() else {
        return Err("expected a light from the active loaded rig".into());
    };
    assert!(
        hard.2 > 0,
        "the mounted directional light must cast a shadow"
    );
    assert_eq!(light.scope.packed(), 0);
    assert_eq!(light.shadow.filter, ShadowFilter::Hard);
    assert_eq!(light.shadow.radius, ShadowRadius::World(0.08));
    assert_eq!(light.shadow.bias, Some(0.001));
    assert_eq!(light.bake_mode, LightBakeMode::Indirect);
    let projection = light.shadow_projection;
    assert_eq!(projection.far, Some(10.0));
    assert_eq!(projection.resolution, Some(128));
    assert_eq!(projection.precision, Some(ShadowMapPrecision::Depth16));
    assert_eq!(projection.cascades, Some(2));
    assert_eq!(projection.splits, [Some(0.5), None, None]);
    assert_eq!(projection.lock_texels, Some(false));

    app.set_soft(true);
    instance.set("soft", Value::Bool(true))?;
    app.set_strength(0.35);
    instance.set("strength", Value::Float(0.35))?;
    let softer = render(&mut aot, &mut interpreted)?;
    assert!(
        hard.0 != softer.0,
        "receiver sampling must change the rendered shadow"
    );
    assert_eq!(softer.1[0].shadow.filter, ShadowFilter::Pcf16);
    assert_eq!(softer.1[0].shadow.strength, 0.35);
    assert_eq!(
        softer.2, hard.2,
        "receiver sampling must reuse the existing shadow depths"
    );
    assert_eq!(softer.3, hard.3);

    app.set_sampling("blue-noise".into());
    instance.set("sampling", Value::String("blue-noise".into()))?;
    let rotated = render(&mut aot, &mut interpreted)?;
    assert_eq!(rotated.1[0].shadow.pattern, ShadowSamplePattern::BlueNoise);
    assert!(
        softer.0 != rotated.0,
        "blue noise must change the PCF penumbra"
    );
    assert_eq!(rotated.2, softer.2);
    assert_eq!(rotated.3, softer.3);

    app.set_map_size(256);
    instance.set("map-size", Value::Int(256))?;
    let resized = render(&mut aot, &mut interpreted)?;
    assert_eq!(resized.1[0].shadow_projection.resolution, Some(256));
    assert!(resized.2 > softer.2);
    assert_eq!(resized.3, softer.3);

    app.set_light_scope("ground".to_owned());
    instance.set("light-scope", Value::from("ground".to_owned()))?;
    let scoped = render(&mut aot, &mut interpreted)?;
    assert_ne!(scoped.1[0].scope.packed(), 0);
    assert!(scoped.0 != resized.0);

    app.set_right_active(true);
    instance.set("right-active", Value::Bool(true))?;
    let two = render(&mut aot, &mut interpreted)?;
    let [left, right] = two.1.as_ref() else {
        return Err("expected independent lights from both mounts".into());
    };
    let right_start = right.scope.packed() as u16;
    let left_end = (left.scope.packed() >> 16) as u16;
    assert_ne!(right_start, 0);
    assert!(
        left_end < right_start,
        "same-named scopes share a rank: {left:?}, {right:?}"
    );
    assert_ne!(left.node_rank, right.node_rank);

    app.set_left_active(false);
    instance.set("left-active", Value::Bool(false))?;
    let remaining = render(&mut aot, &mut interpreted)?.1;
    let [right] = remaining.as_ref() else {
        return Err("unloading the left rig must leave the right light active".into());
    };
    assert!(!right.casts_shadow);
    assert_ne!(right.scope.packed(), 0);
    Ok(())
}

#[test]
fn main_and_capture_cameras_select_their_own_frustum_culling_policy() -> TestResult {
    use spatial_camera_lenses_ui::CameraCullingDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_camera_lenses.xr";
    const ROW_BYTES: usize = 480 * 4;
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("CameraCullingDemo")?;
    let mut app = CameraCullingDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing culling demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut draw = |app: &CameraCullingDemo, expected: [u64; 2]| -> TestResult<Vec<u8>> {
        // Each comparison measures actual draws, including the named feed.
        let mut gpu = Renderer::with_device(device.clone())?;
        let mut other = Renderer::with_device(device.clone())?;
        let frame = aot.render(&mut gpu)?;
        assert!(
            frame == interpreted.render(&mut other)?,
            "culling frame differs"
        );
        for stats in [gpu.scene_draw_stats(), other.scene_draw_stats()] {
            assert_eq!(stats.scene_capture_passes, 1);
            assert_eq!([stats.color_instances, stats.culled_instances], expected);
        }
        assert_eq!(app.get_selected(), "center-model");
        assert_eq!(
            dynamic.get("selected")?,
            Value::from("center-model".to_owned())
        );
        let pixels = xrack_assets::decode_png(frame)?;
        let rows = pixels.rgba.chunks_exact(ROW_BYTES);
        let main = rows.clone().take(210).flat_map(|row| &row[..300 * 4]);
        let feed = rows
            .skip(28)
            .take(112)
            .flat_map(|row| &row[310 * 4..470 * 4]);
        Ok(main.chain(feed).copied().collect())
    };

    // Main camera opts out. The record-based feed camera opts in.
    let baseline = draw(&app, [4, 2])?;
    app.set_viewport_culls(false);
    dynamic.set("viewport-culls", false.into())?;
    app.set_main_culls(true);
    dynamic.set("main-culls", true.into())?;
    assert!(draw(&app, [2, 4])? == baseline);

    app.set_feed_culls(false);
    dynamic.set("feed-culls", false.into())?;
    assert!(draw(&app, [4, 2])? == baseline);

    // A camera without an override follows the viewport in both directions.
    app.set_inherited_camera(true);
    dynamic.set("inherited-camera", true.into())?;
    assert!(draw(&app, [6, 0])? == baseline);
    app.set_viewport_culls(true);
    dynamic.set("viewport-culls", true.into())?;
    assert!(draw(&app, [4, 2])? == baseline);
    Ok(())
}

#[test]
fn camera_viewport_mapping_round_trips_each_lens_and_tracks_layout() -> TestResult {
    use spatial_camera_lenses_ui::CameraViewportMappingDemo;
    use xrack_runtime::{Length, Point3D};

    const SOURCE: &str = "examples/puzzle3d/spatial_camera_lenses.xr";
    const FALLBACK: Point3D = Point3D::new(-100.0, -100.0, -100.0);
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CameraViewportMappingDemo")?;
    let mut app = CameraViewportMappingDemo::new();
    assert_eq!(app.get_wide_viewport(), Point3D::default());
    assert_eq!(
        dynamic.get("wide-viewport")?,
        Value::from(Point3D::default())
    );
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing camera mapping demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut render = |app: &CameraViewportMappingDemo| -> TestResult {
        let frame = aot.render(&mut gpu)?;
        assert!(
            frame == interpreted.render(&mut other)?,
            "camera mapping frames differ"
        );
        for (property, actual) in [
            ("wide-viewport", app.get_wide_viewport()),
            ("wide-world", app.get_wide_world()),
            ("shifted-viewport", app.get_shifted_viewport()),
            ("shifted-world", app.get_shifted_world()),
            ("ortho-viewport", app.get_ortho_viewport()),
            ("ortho-world", app.get_ortho_world()),
            ("custom-viewport", app.get_custom_viewport()),
            ("custom-world", app.get_custom_world()),
        ] {
            assert_eq!(dynamic.get(property)?, Value::from(actual), "{property}");
        }
        Ok(())
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 0.0002, "{actual} != {expected}");
    };
    let near_point = |actual: Point3D, expected: Point3D| {
        near(actual.x, expected.x);
        near(actual.y, expected.y);
        near(actual.z, expected.z);
    };
    let agrees_with_rendered = |app: &CameraViewportMappingDemo| {
        let projected = app.get_rendered_point();
        assert!(projected.inside);
        let normalized = app.get_active_viewport();
        near(normalized.x * app.get_view_width().0, projected.point.x.0);
        near(normalized.y * 174.0, projected.point.y.0);
    };

    render(&app)?;
    let world = app.get_world();
    let initial_wide = app.get_wide_viewport();
    let initial_shifted = app.get_shifted_viewport();
    near(initial_wide.z, f64::sqrt(25.0 + 0.25 + 0.0625) * 0.8);
    near(app.get_ortho_viewport().z, 4.0);
    near(app.get_custom_viewport().x, 0.375);
    for point in [
        app.get_wide_world(),
        app.get_shifted_world(),
        app.get_ortho_world(),
        app.get_custom_world(),
    ] {
        near_point(point, world);
    }
    assert_ne!(initial_wide.x, initial_shifted.x);
    agrees_with_rendered(&app);

    app.set_view_width(Length(402.0));
    dynamic.set("view-width", Length(402.0).into())?;
    render(&app)?;
    agrees_with_rendered(&app);
    assert!(app.get_wide_viewport().x < initial_wide.x);
    near_point(app.get_wide_world(), world);
    near_point(app.get_shifted_viewport(), initial_shifted);

    app.set_use_shifted(true);
    dynamic.set("use-shifted", true.into())?;
    app.set_reversed(true);
    dynamic.set("reversed", true.into())?;
    render(&app)?;
    agrees_with_rendered(&app);
    near_point(app.get_shifted_viewport(), initial_shifted);
    near_point(app.get_custom_world(), world);

    for z in [4.5, 6.0] {
        let behind_clip = Point3D::new(0.5, 0.25, z);
        app.set_world(behind_clip);
        dynamic.set("world", behind_clip.into())?;
        render(&app)?;
        assert!(app.get_wide_viewport().z < 0.0 && app.get_shifted_viewport().z < 0.0);
        near_point(app.get_wide_world(), behind_clip);
        near_point(app.get_shifted_world(), behind_clip);
    }

    app.set_shifted_visible(false);
    dynamic.set("shifted-visible", false.into())?;
    let eye = Point3D::new(0.0, 0.0, 5.0);
    app.set_world(eye);
    dynamic.set("world", eye.into())?;
    render(&app)?;
    assert_eq!(app.get_wide_viewport(), Point3D::default());
    assert_eq!(app.get_shifted_viewport(), Point3D::default());
    assert_eq!(app.get_shifted_world(), FALLBACK);
    Ok(())
}

#[test]
fn animated_lenses_drive_rendering_projection_and_picking_in_mounted_views() -> TestResult {
    use spatial_camera_lenses_ui::AnimatedCameraLenses;
    use std::time::{Duration, Instant};

    const SOURCE: &str = "examples/puzzle3d/spatial_camera_lenses.xr";
    let compiled = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let program = xrack_interpreter::Program::from_module(&compiled.module)?;
    let instance = program.create("AnimatedCameraLenses")?;
    let mut app = AnimatedCameraLenses::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak()
            .upgrade()
            .ok_or("missing animated lens demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let start = Instant::now();
    let mut mesh_uploads = None;
    let mut check = |app: &AnimatedCameraLenses, ms, mix: f64| -> TestResult<Vec<u8>> {
        let time = start + Duration::from_millis(ms);
        aot.advance_at(&mut gpu, time);
        interpreted.advance_at(&mut other, time);
        let png = aot.draw_prepared(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.draw_prepared(&mut other)?,
            "frame at {ms} ms"
        );
        let uploads = gpu.scene_mesh_uploads();
        if let Some(previous) = mesh_uploads {
            assert_eq!(previous, uploads, "camera animation reuploaded geometry");
        }
        mesh_uploads = Some(uploads);
        let perspective = 60.0 + 12.0 / ((45.0 + 45.0 * mix).to_radians() * 0.5).tan();
        let orthographic = 60.0 + 120.0 / (3.0 + 3.0 * mix);
        let shifted = 84.0 - 60.0 * mix;
        for (name, marker, expected) in [
            ("direct-marker", app.get_direct_marker(), perspective),
            ("loaded-marker", app.get_loaded_marker(), orthographic),
            ("repeated-marker", app.get_repeated_marker(), shifted),
        ] {
            assert!(marker.inside, "{name} at {ms} ms: {marker:?}");
            assert!(
                (marker.point.x.0 - expected).abs() < 0.002,
                "{name} at {ms} ms: {marker:?}, expected {expected}"
            );
            assert_eq!(instance.get(name)?, Value::ProjectedPoint3D(marker));
        }
        for (name, hit) in [
            ("direct-hit", app.get_direct_hit()),
            ("loaded-hit", app.get_loaded_hit()),
            ("repeated-hit", app.get_repeated_hit()),
        ] {
            assert_eq!(hit.valid, mix == 0.5, "{name} at {ms} ms: {hit:?}");
            assert_eq!(instance.get(name)?, Value::Hit3D(hit));
        }
        assert_eq!(
            app.get_clip_probe_visible(),
            mix < 0.8,
            "near clip at {ms} ms"
        );
        assert_eq!(
            instance.get("clip-probe-visible")?,
            Value::Bool(app.get_clip_probe_visible())
        );
        Ok(png)
    };

    let start = check(&app, 0, 0.0)?;
    app.set_zoomed(true);
    instance.set("zoomed", Value::Bool(true))?;
    assert!(start == check(&app, 10, 0.0)?);
    let middle = check(&app, 510, 0.5)?;
    assert!(start != middle, "animated lenses did not change the pixels");
    app.set_zoomed(false);
    instance.set("zoomed", Value::Bool(false))?;
    assert!(
        middle == check(&app, 510, 0.5)?,
        "interruption caused a jump"
    );
    assert!(start == check(&app, 1510, 0.0)?);
    app.set_zoomed(true);
    instance.set("zoomed", Value::Bool(true))?;
    check(&app, 1520, 0.0)?;
    let wide = check(&app, 2520, 1.0)?;
    assert!(wide != start && wide != middle);
    Ok(())
}

#[test]
fn declarative_camera_lenses_share_render_projection_and_pick() -> TestResult {
    use spatial_camera_lenses_ui::SpatialCameraLenses;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Point2D, scene3d::SceneCamera};

    const SOURCE: &str = "examples/puzzle3d/spatial_camera_lenses.xr";
    const VIEWPORT: [f64; 2] = [360.0, 192.0];
    let text = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&text, SOURCE, Default::default())?;
    let program = xrack_interpreter::Program::from_module(&preview.module)?;
    let instance = program.create("SpatialCameraLenses")?;
    let app = SpatialCameraLenses::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing camera lens example")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "camera frames differ"
        );
        Ok((png, gpu.scene_mesh_uploads()))
    };
    fn camera(scene: &PreviewScene) -> TestResult<Option<SceneCamera>> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = root
            .children
            .iter()
            .find(|child| child.element_id() == Some("view"))
            .ok_or("missing lens viewport")?;
        Ok(SceneCamera::for_view(view, VIEWPORT))
    }

    let mut pictures = Vec::new();
    let mut uploads = None;
    let perspective_x = 180.0 * (1.0 + (60.0_f64.to_radians() * 0.5).tan().recip() / 4.0);
    for (mode, expected_x) in [perspective_x, 225.0, 180.0, 180.0].into_iter().enumerate() {
        let mode = mode as i64;
        app.set_mode(mode);
        instance.set("mode", Value::Int(mode))?;
        let (png, current_uploads) = render(&mut aot, &mut interpreted)?;
        assert!(
            pictures.iter().all(|previous| previous != &png),
            "lens {mode} did not change pixels"
        );
        pictures.push(png);
        if let Some(previous) = uploads {
            assert_eq!(
                previous, current_uploads,
                "changing lenses must reuse the scene meshes"
            );
        }
        uploads = Some(current_uploads);

        let projected = app.get_marker_point();
        assert!(projected.inside, "lens {mode}");
        assert!(
            (projected.point.x.0 - expected_x).abs() < 0.002,
            "{projected:?}"
        );
        assert!((projected.point.y.0 - 96.0).abs() < 0.002, "{projected:?}");
        assert_eq!(
            instance.get("marker-point")?,
            Value::ProjectedPoint3D(projected)
        );
        app.set_sample(projected.point);
        instance.set("sample", Value::Point2D(projected.point))?;
        assert_eq!(app.get_selected(), "marker");
        assert_eq!(instance.get("selected")?, Value::from("marker".to_owned()));
    }
    app.set_reversed(true);
    instance.set("reversed", Value::Bool(true))?;
    let (reverse, _) = render(&mut aot, &mut interpreted)?;
    assert_eq!(pictures.last(), Some(&reverse));
    for scene in [&aot, &interpreted] {
        assert!(camera(scene)?.is_some_and(|camera| camera.reverse_depth()));
    }
    assert_eq!(app.get_selected(), "marker");

    app.set_invalid(true);
    instance.set("invalid", Value::Bool(true))?;
    assert!(reverse != render(&mut aot, &mut interpreted)?.0);
    assert!(camera(&aot)?.is_none() && camera(&interpreted)?.is_none());
    assert!(!app.get_marker_point().inside);
    assert_eq!(app.get_selected(), "");
    assert_eq!(instance.get("selected")?, Value::from(String::new()));
    app.set_invalid(false);
    instance.set("invalid", Value::Bool(false))?;
    assert!(reverse == render(&mut aot, &mut interpreted)?.0);

    app.set_mode(0);
    instance.set("mode", Value::Int(0))?;
    app.set_reversed(false);
    instance.set("reversed", Value::Bool(false))?;
    let untilted = render(&mut aot, &mut interpreted)?.0;
    let probe = app.get_probe_point();
    assert!(probe.inside);
    assert_eq!(instance.get("probe-point")?, Value::ProjectedPoint3D(probe));
    let sample: Point2D = probe.point;
    app.set_sample(sample);
    instance.set("sample", Value::Point2D(sample))?;
    assert_eq!(app.get_selected(), "clip-probe");
    app.set_tilt(true);
    instance.set("tilt", Value::Bool(true))?;
    assert!(untilted != render(&mut aot, &mut interpreted)?.0);
    for scene in [&aot, &interpreted] {
        assert!(camera(scene)?.is_some_and(|camera| camera.has_oblique_depth()));
    }
    assert!(!app.get_probe_point().inside);
    assert_eq!(
        instance.get("probe-point")?,
        Value::ProjectedPoint3D(app.get_probe_point())
    );
    assert_eq!(app.get_selected(), "");
    assert_eq!(instance.get("selected")?, Value::from(String::new()));
    Ok(())
}

#[test]
fn declarative_camera_matrix_requires_all_sixteen_float_fields() -> TestResult {
    let invalid = r#"struct Matrix { m11: float }
        export component Invalid inherits Window {
            SceneView3D { Camera3D {
                camera-kind: "custom";
                camera-projection: Matrix { m11: 1 };
            } }
        }"#;
    let Err(error) = xrack_compiler::prepare_preview(invalid, "invalid.xr", Default::default())
    else {
        return Err("incomplete camera projection was accepted".into());
    };
    assert!(
        error.to_string().contains("float field named `m12`"),
        "{error}"
    );
    Ok(())
}

#[test]
fn declared_look_at_tracks_an_animated_socket_for_cameras_lights_and_children() -> TestResult {
    use spatial_look_at_ui::SpatialLookAtDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Node, Point3D, Vector3D, scene3d};

    const SOURCE: &str = "examples/puzzle3d/spatial_look_at.xr";
    const VIEWPORT: [f64; 2] = [390.0, 224.0];
    const MARKER: &str = "pointer/tip";
    const TARGET: &str = "rig/beacon";
    const FORWARD: Vector3D = Vector3D::new(0.0, 0.0, -1.0);
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("SpatialLookAtDemo")?;
    let app = SpatialLookAtDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing look-at demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut render_aot = Renderer::with_device(device.clone())?;
    let mut render_interpreter = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreter: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut render_aot)?.to_vec();
        assert!(
            png == interpreter.render(&mut render_interpreter)?,
            "look-at frame differs"
        );
        Ok(png)
    };
    fn view(preview: &PreviewScene) -> TestResult<&Node> {
        let (window, _, _) = preview.inspect_frame().ok_or("missing frame")?;
        window
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing view".into())
    }
    fn model(preview: &PreviewScene) -> TestResult<&scene3d::SceneModel> {
        match view(preview)?.properties.get("model") {
            Some(xrack_runtime::PropertyRef::SceneObjects(model)) => Ok(model),
            _ => Err("missing prepared scene".into()),
        }
    }
    fn world(model: &scene3d::SceneModel, node: &str) -> TestResult<Point3D> {
        model
            .map_position(node, "", Point3D::default())
            .ok_or_else(|| format!("missing {node}").into())
    }
    fn points_at(origin: Point3D, target: Point3D, forward: Vector3D) {
        let [x, y, z] = [
            target.x - origin.x,
            target.y - origin.y,
            target.z - origin.z,
        ];
        let length = (x * x + y * y + z * z).sqrt();
        assert!(length > 0.0);
        for (axis, expected) in [forward.x, forward.y, forward.z].into_iter().zip([x, y, z]) {
            assert!(
                (axis - expected / length).abs() < 0.0002,
                "{forward:?}, {origin:?}, {target:?}"
            );
        }
    }
    fn aimed(preview: &PreviewScene) -> TestResult<Point3D> {
        let model = model(preview)?;
        let target = world(model, TARGET)?;
        let eye = model
            .camera("eye", VIEWPORT)
            .ok_or("missing tracking camera")?;
        let projected = eye.project(target);
        assert!(projected.inside);
        assert!((projected.point.x.0 - VIEWPORT[0] / 2.0).abs() < 0.002);
        assert!((projected.point.y.0 - VIEWPORT[1] / 2.0).abs() < 0.002);
        let forward = model
            .map_direction("pointer", "", FORWARD)
            .ok_or("missing pointer direction")?;
        points_at(world(model, "pointer")?, target, forward);
        let lights = scene3d::viewport_lighting(view(preview)?, Some(model), u64::MAX)
            .0
            .ok_or("missing prepared light")?;
        let [
            scene3d::SceneLight {
                source: scene3d::SceneLightSource::Spot { toward_light, .. },
                ..
            },
        ] = lights.as_ref()
        else {
            return Err("expected one scene spotlight".into());
        };
        let [x, y, z] = toward_light.map(|axis| -f64::from(axis));
        points_at(world(model, "light")?, target, Vector3D::new(x, y, z));
        let tip = world(model, MARKER)?;
        let hit =
            scene3d::ray_hit_model(model, Point3D::new(tip.x, tip.y, 5.0), FORWARD, 10.0, None);
        assert_eq!(hit.object_id, MARKER);
        Ok(tip)
    }

    let initial = render(&mut aot, &mut interpreter)?;
    let first_tip = aimed(&aot)?;
    assert_eq!(first_tip, aimed(&interpreter)?);
    app.set_clip_time(0.5);
    instance.set("clip-time", Value::Float(0.5))?;
    let moved = render(&mut aot, &mut interpreter)?;
    assert!(initial != moved);
    let moved_tip = aimed(&aot)?;
    assert_ne!(moved_tip, first_tip);
    assert_eq!(moved_tip, aimed(&interpreter)?);

    app.set_follow_view(true);
    instance.set("follow-view", Value::Bool(true))?;
    assert!(render(&mut aot, &mut interpreter)? != moved);
    app.set_show_beacon(false);
    instance.set("show-beacon", Value::Bool(false))?;
    render(&mut aot, &mut interpreter)?;
    for preview in [&aot, &interpreter] {
        let model = model(preview)?;
        assert_eq!(model.map_direction("pointer", "", FORWARD), Some(FORWARD));
        assert_eq!(model.map_direction("eye", "", FORWARD), Some(FORWARD));
    }
    app.set_target(MARKER.to_owned());
    instance.set("target", Value::from(MARKER.to_owned()))?;
    render(&mut aot, &mut interpreter)?;
    for preview in [&aot, &interpreter] {
        let model = model(preview)?;
        assert_eq!(model.map_direction("pointer", "", FORWARD), Some(FORWARD));
        let target = world(model, MARKER)?;
        let eye = model.camera("eye", VIEWPORT).ok_or("missing camera")?;
        let projected = eye.project(target);
        assert!(projected.inside);
        assert!((projected.point.x.0 - VIEWPORT[0] / 2.0).abs() < 0.002);
    }
    Ok(())
}

#[test]
fn look_at_point_aligns_cameras_lights_children_and_placed_scenes_in_both_backends() -> TestResult {
    use spatial_look_at_ui::SpatialPointAimDemo;
    use xrack_runtime::{Node, Point3D, Vector3D, scene3d};

    const SOURCE: &str = "examples/puzzle3d/spatial_look_at.xr";
    const FORWARD: Vector3D = Vector3D::new(0.0, 0.0, -1.0);
    const VIEWPORT: [f64; 2] = [420.0, 239.0];
    const BEACON: Point3D = Point3D::new(-0.95, 0.15, 0.0);
    const EYE: Point3D = Point3D::new(0.0, 0.6, 5.0);
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("SpatialPointAimDemo")?;
    let mut app = SpatialPointAimDemo::new();
    let mut aot = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing point aim demo")?,
    ));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other_gpu = Renderer::with_device(device)?;

    fn view_model(scene: &PreviewScene) -> TestResult<(&Node, &scene3d::SceneModel)> {
        let (window, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = window
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing view")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing prepared scene".into());
        };
        Ok((view, model))
    }

    fn points_toward(origin: Point3D, target: Point3D, direction: Vector3D) {
        let expected = [
            target.x - origin.x,
            target.y - origin.y,
            target.z - origin.z,
        ];
        let expected_length = expected.iter().map(|axis| axis * axis).sum::<f64>().sqrt();
        let actual = [direction.x, direction.y, direction.z];
        let actual_length = actual.iter().map(|axis| axis * axis).sum::<f64>().sqrt();
        assert!(expected_length > 0.0 && actual_length > 0.0);
        for (axis, wanted) in actual.into_iter().zip(expected) {
            assert!(
                (axis / actual_length - wanted / expected_length).abs() < 0.0002,
                "{direction:?} from {origin:?} toward {target:?}",
            );
        }
    }

    fn camera_centers(model: &scene3d::SceneModel, target: Point3D) -> TestResult {
        let camera = model.camera("eye", VIEWPORT).ok_or("missing camera")?;
        let projected = camera.project(target);
        assert!(projected.inside);
        assert!((projected.point.x.0 - VIEWPORT[0] / 2.0).abs() < 0.002);
        assert!((projected.point.y.0 - VIEWPORT[1] / 2.0).abs() < 0.002);
        Ok(())
    }

    let mut render = |aot: &mut PreviewScene, interpreter: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreter.render(&mut other_gpu)?,
            "point aim frame differs"
        );
        Ok(png)
    };
    let check = |scene: &PreviewScene, target: Point3D, subject: Point3D| -> TestResult {
        let (view, model) = view_model(scene)?;
        camera_centers(model, target)?;
        let position = |name: &str| {
            model
                .node_position(name)
                .ok_or_else(|| format!("missing {name}"))
        };
        let forward = |name: &str| {
            model
                .map_direction(name, "", FORWARD)
                .ok_or_else(|| format!("missing direction for {name}"))
        };
        points_toward(position("eye")?, target, forward("eye")?);
        points_toward(
            position("record-pointer")?,
            subject,
            forward("record-pointer")?,
        );
        // The payload target stays in scene coordinates, including for nested nodes.
        const PAYLOAD: &str = "payload-rig/payload-pointer";
        let payload_forward = forward(PAYLOAD)?;
        points_toward(
            position(PAYLOAD)?,
            Point3D::new(1.91, 0.56, 0.0),
            payload_forward,
        );
        let payload_up = model
            .map_direction(PAYLOAD, "", Vector3D::new(0.0, 1.0, 0.0))
            .ok_or("missing mounted up direction")?;
        // Mounting turns the authored +Y up into -X. The solved up is its
        // projection onto the plane perpendicular to the new sight line.
        points_toward(
            Point3D::default(),
            Point3D::new(
                -1.0 + payload_forward.x * payload_forward.x,
                payload_forward.x * payload_forward.y,
                payload_forward.x * payload_forward.z,
            ),
            payload_up,
        );
        let transform = model
            .node_transform("mirror/pointer")
            .ok_or("missing pointer")?;
        assert!(
            transform.determinant() < 0.0,
            "aim must preserve the reflection"
        );
        assert!((transform.determinant() + 1.35 * 0.85 * 1.25).abs() < 0.0002);
        let tip = position("mirror/pointer/tip")?;
        let pivot = transform.origin();
        points_toward(
            pivot,
            target,
            Vector3D::new(tip.x - pivot.x, tip.y - pivot.y, tip.z - pivot.z),
        );
        let lights = scene3d::viewport_lighting(view, Some(model), u64::MAX)
            .0
            .ok_or("missing spotlight")?;
        let [
            scene3d::SceneLight {
                source: scene3d::SceneLightSource::Spot { toward_light, .. },
                ..
            },
        ] = lights.as_ref()
        else {
            return Err("expected one spotlight".into());
        };
        let [x, y, z] = toward_light.map(|axis| -f64::from(axis));
        points_toward(position("spot")?, target, Vector3D::new(x, y, z));
        Ok(())
    };

    let subject = app.get_subject();
    let initial = render(&mut aot, &mut interpreter)?;
    for scene in [&aot, &interpreter] {
        check(scene, BEACON, subject)?;
    }
    let initial_forward = app.get_camera_forward();
    assert_eq!(dynamic.get("camera-forward")?, Value::from(initial_forward));

    app.set_show_beacon(false);
    dynamic.set("show-beacon", false.into())?;
    let hidden = render(&mut aot, &mut interpreter)?;
    assert!(hidden != initial);
    for scene in [&aot, &interpreter] {
        check(scene, subject, subject)?;
    }
    assert_ne!(app.get_camera_forward(), initial_forward);

    let moved = Point3D::new(0.3, -0.55, 0.0);
    app.set_subject(moved);
    dynamic.set("subject", moved.into())?;
    app.set_use_tracking_camera(true);
    dynamic.set("use-tracking-camera", true.into())?;
    assert!(render(&mut aot, &mut interpreter)? != hidden);
    for scene in [&aot, &interpreter] {
        check(scene, moved, moved)?;
    }

    // A target below the camera needs the camera's pose. Drop that cycle's
    // named dependency while retaining the independent point binding.
    app.set_target_id("eye/eye-marker".into());
    dynamic.set("target-id", Value::from("eye/eye-marker".to_owned()))?;
    render(&mut aot, &mut interpreter)?;
    for scene in [&aot, &interpreter] {
        camera_centers(view_model(scene)?.1, moved)?;
    }

    app.set_target_id("missing".into());
    dynamic.set("target-id", Value::from("missing".to_owned()))?;
    app.set_subject(EYE);
    dynamic.set("subject", EYE.into())?;
    render(&mut aot, &mut interpreter)?;
    for scene in [&aot, &interpreter] {
        assert_eq!(
            view_model(scene)?.1.map_direction("eye", "", FORWARD),
            Some(FORWARD)
        );
    }
    assert_eq!(app.get_camera_forward(), FORWARD);
    assert_eq!(dynamic.get("camera-forward")?, Value::from(FORWARD));
    Ok(())
}

#[test]
fn model3d_attachments_follow_the_same_pose_for_drawing_and_input() -> TestResult {
    use model3d_attachments_ui::Model3DAttachments;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Point3D, Vector3D, scene3d};

    const SOURCE: &str = "examples/puzzle3d/model3d_attachments.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("Model3DAttachments")?;
    let app = Model3DAttachments::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing attachment demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |native: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = native.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "attachment frame differs"
        );
        Ok(png)
    };

    fn model(scene: &PreviewScene) -> TestResult<&scene3d::SceneModel> {
        let (window, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        let view = window
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing viewport")?;
        match view.properties.get("model") {
            Some(xrack_runtime::PropertyRef::SceneObjects(model)) => Ok(model),
            _ => Err("missing attachment scene".into()),
        }
    }
    fn location(model: &scene3d::SceneModel, name: &str) -> TestResult<Point3D> {
        model
            .map_position(name, "", Point3D::default())
            .ok_or_else(|| format!("missing {name}").into())
    }
    fn pick(model: &scene3d::SceneModel, point: Point3D) -> String {
        scene3d::ray_hit_model(
            model,
            Point3D::new(point.x, point.y, 4.0),
            Vector3D::new(0.0, 0.0, -1.0),
            8.0,
            None,
        )
        .object_id
        .clone()
    }
    fn badge_center(model: &scene3d::SceneModel) -> TestResult<Point> {
        let camera = model
            .camera("overview", [340.0, 210.0])
            .ok_or("missing overview")?;
        let world = model
            .map_position(
                "panel/badge",
                "",
                Point3D::new(33.0 * 0.012, -13.0 * 0.012, 0.0),
            )
            .ok_or("missing badge")?;
        let point = camera.project(world).point;
        Ok(Point {
            x: point.x.0 as f32,
            y: point.y.0 as f32,
        })
    }

    const MARKER: &str = "panel/socket-frame/marker";
    const FOLLOWER: &str = "panel/follow";
    let initial = render(&mut aot, &mut interpreted)?;
    let original = location(model(&aot)?, MARKER)?;
    let first_badge = badge_center(model(&aot)?)?;
    assert_eq!(pick(model(&aot)?, original), MARKER);

    app.set_clip_time(0.5);
    instance.set("clip-time", Value::Float(0.5))?;
    let animated = render(&mut aot, &mut interpreted)?;
    assert!(animated != initial, "clip must move visible geometry");
    let moved = location(model(&aot)?, MARKER)?;
    assert!(moved.x > original.x + 0.9);
    for preview in [&aot, &interpreted] {
        let model = model(preview)?;
        assert_eq!(location(model, MARKER)?, moved);
        assert_eq!(location(model, FOLLOWER)?.x, moved.x);
        assert_eq!(pick(model, moved), MARKER);
        assert_eq!(pick(model, original), "");
    }
    let moved_badge = badge_center(model(&aot)?)?;
    assert!(moved_badge.x > first_badge.x + 60.0);
    for preview in [&mut aot, &mut interpreted] {
        preview.click(first_badge);
        preview.click(moved_badge);
    }
    let pressed = render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_presses(), 1);
    assert_eq!(instance.get("presses")?, Value::Int(1));

    app.set_socket("missing".to_owned());
    instance.set("socket", Value::from("missing".to_owned()))?;
    let hidden = render(&mut aot, &mut interpreted)?;
    assert!(hidden != pressed, "an unresolved attachment must disappear");
    for preview in [&mut aot, &mut interpreted] {
        let model = model(preview)?;
        assert_eq!(pick(model, moved), "");
        assert!(model.camera(FOLLOWER, [340.0, 210.0]).is_none());
        preview.click(moved_badge);
    }
    render(&mut aot, &mut interpreted)?;
    assert_eq!(app.get_presses(), 1);
    assert_eq!(instance.get("presses")?, Value::Int(1));

    app.set_socket(String::new());
    instance.set("socket", Value::from(String::new()))?;
    render(&mut aot, &mut interpreted)?;
    for preview in [&aot, &interpreted] {
        let model = model(preview)?;
        let attached = location(model, MARKER)?;
        assert_eq!(attached.x, -1.0);
        assert_eq!(pick(model, attached), MARKER);
    }
    Ok(())
}

#[test]
fn spatial_mesh_attachment_requires_a_string_and_a_direct_model_parent() -> TestResult {
    for (source, expected) in [
        (
            r##"export component Invalid inherits Window {
                SceneView3D { Node3D { Item2D { parent-node: "#2"; } } }
            }"##,
            "parent-node requires a direct Model3D parent",
        ),
        (
            "export component Invalid inherits Window {
                SceneView3D { Model3D { Camera3D { parent-node: 2; } } }
            }",
            "string",
        ),
    ] {
        let Err(error) = xrack_compiler::prepare_preview(source, "invalid.xr", Default::default())
        else {
            return Err(format!("expected {expected}").into());
        };
        assert!(error.to_string().contains(expected), "{error}");
    }
    Ok(())
}

#[test]
fn model3d_deformation_uses_the_same_pose_for_rendering_and_picking() -> TestResult {
    use model3d_deformation_ui::Model3DDeformation;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Length, Node, Point2D, Point3D, Vector3D, scene3d};

    const SOURCE: &str = "examples/puzzle3d/model3d_deformation.xr";
    let text = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&text, SOURCE, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("Model3DDeformation")?;
    let app = Model3DDeformation::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut app = weak.upgrade().ok_or("missing deformation example")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;

    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        Ok(png)
    };
    fn viewport(scene: &PreviewScene) -> TestResult<&Node> {
        let (node, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        node.children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or_else(|| "missing viewport".into())
    }
    fn model(scene: &PreviewScene) -> TestResult<&scene3d::SceneModel> {
        match viewport(scene)?.properties.get("model") {
            Some(xrack_runtime::PropertyRef::SceneObjects(model)) => Ok(model),
            _ => Err("missing prepared scene".into()),
        }
    }
    fn ribbon_hit(scene: &PreviewScene, point: Point3D) -> TestResult<String> {
        Ok(scene3d::ray_hit_model(
            model(scene)?,
            point,
            Vector3D::new(0.0, 0.0, -1.0),
            10.0,
            None,
        )
        .object_id
        .clone())
    }

    let initial = render(&mut aot, &mut interpreted)?;
    let rest = model(&aot)?.scene_node("panel", "#2");
    assert!(rest.valid());
    let across = Point3D::new(1.9, 0.0, 4.0);
    let above = Point3D::new(1.1, 0.8, 4.0);
    let ribbon = ribbon_hit(&aot, across)?;
    assert!(ribbon.ends_with("rig/ribbon"), "{ribbon:?}");
    assert_eq!(ribbon_hit(&interpreted, across)?, ribbon);
    assert_eq!(ribbon_hit(&aot, above)?, "");
    let select_ribbon = |scene: &PreviewScene| -> TestResult<_> {
        scene3d::inspect_scene_surface_anchor(
            viewport(scene)?,
            [420.0, 216.0],
            Point2D::new(Length(346.8), Length(108.0)),
        )
        .ok_or_else(|| "missing authored skinned ribbon surface".into())
    };
    let (aot_anchor, aot_point) = select_ribbon(&aot)?;
    let (live_anchor, live_point) = select_ribbon(&interpreted)?;
    assert_eq!(aot_point, live_point);
    assert!((aot_point.x - across.x).abs() < 1e-5);

    app.set_layer_time(0.5);
    instance.set("layer-time", Value::Float(0.5))?;
    let sampled = render(&mut aot, &mut interpreted)?;
    let layer_pose = model(&aot)?.scene_node("panel", "#2");
    assert_ne!(layer_pose, rest);
    assert_eq!(layer_pose, model(&interpreted)?.scene_node("panel", "#2"));
    assert_ne!(sampled, initial);

    app.set_joint_angle(75.0);
    instance.set("joint-angle", Value::Float(75.0))?;
    let overridden = render(&mut aot, &mut interpreted)?;
    let override_pose = model(&aot)?.scene_node("panel", "#2");
    assert_ne!(override_pose, layer_pose);
    assert_eq!(
        override_pose,
        model(&interpreted)?.scene_node("panel", "#2")
    );
    assert_ne!(overridden, sampled);

    app.set_rig_angle(90.0);
    instance.set("rig-angle", Value::Float(90.0))?;
    let bent = render(&mut aot, &mut interpreted)?;
    assert_ne!(bent, overridden);
    let bent_points = [(&aot, &aot_anchor), (&interpreted, &live_anchor)].map(
        |(scene, anchor)| -> TestResult<_> {
            scene3d::resolve_scene_surface_anchors(viewport(scene)?, [420.0, 216.0], &[anchor])[0]
                .ok_or_else(|| "lost the skinned ribbon anchor".into())
        },
    );
    let [compiled, dynamic] = bent_points;
    let compiled = compiled?;
    assert_eq!(compiled, dynamic?);
    assert!(
        (compiled.x - above.x).abs() < 1e-5 && (compiled.y - above.y).abs() < 1e-5,
        "{compiled:?}"
    );
    for scene in [&aot, &interpreted] {
        assert_eq!(ribbon_hit(scene, across)?, "");
        assert_eq!(ribbon_hit(scene, above)?, ribbon);
    }
    Ok(())
}

#[test]
fn model3d_deformation_rejects_invalid_layer_and_joint_schemas() -> TestResult {
    const SOURCE: &str = "examples/puzzle3d/model3d_deformation.xr";
    let valid = std::fs::read_to_string(SOURCE)?;
    for (source, expected) in [
        (
            valid.replace("clip:", "other:"),
            "animation-layers field `clip`",
        ),
        (
            valid.replace("skin-joints: [Joint { node: \"rig/hinge\" }];", ""),
            "skin-weights requires vertices and skin-joints",
        ),
        (
            valid.replace("skin-weights:", "other:"),
            "skin-joints requires geometry.skin-weights",
        ),
    ] {
        let Err(error) = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())
        else {
            return Err(format!("expected a diagnostic containing {expected}").into());
        };
        assert!(error.to_string().contains(expected), "{error}");
    }
    Ok(())
}

#[test]
fn declared_models_share_geometry_instancing_and_environment_across_backends() -> TestResult {
    use model3d_features_ui::Model3DFeatures;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Color, Node, scene3d::SceneModel};

    const SOURCE: &str = "examples/puzzle3d/model3d_features.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("Model3DFeatures")?;
    let app = Model3DFeatures::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut handle = weak.upgrade().ok_or("missing Model3D example")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;

    fn view<'a>(scene: &'a PreviewScene, id: &str) -> TestResult<&'a Node> {
        let (node, _, _) = scene.inspect_frame().ok_or("missing frame")?;
        node.children
            .iter()
            .find(|node| node.element_id() == Some(id))
            .ok_or_else(|| format!("missing {id}").into())
    }
    fn model(scene: &PreviewScene) -> TestResult<&SceneModel> {
        match view(scene, "main-view")?.properties.get("model") {
            Some(xrack_runtime::PropertyRef::SceneObjects(model)) => Ok(model),
            _ => Err("missing prepared scene".into()),
        }
    }
    fn render(
        aot: &mut PreviewScene,
        interpreted: &mut PreviewScene,
        gpu: &mut Renderer,
        preview_gpu: &mut Renderer,
    ) -> TestResult<Vec<u8>> {
        let first = aot.render(gpu)?.to_vec();
        assert_eq!(first, interpreted.render(preview_gpu)?);
        Ok(first)
    }

    let initial = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    let initial_count = model(&aot)?.objects().len();
    assert_eq!(initial_count, model(&interpreted)?.objects().len());
    let triangle = model(&aot)?
        .objects()
        .iter()
        .find(|object| object.id == "stage/triangle")
        .ok_or("authored geometry missing")?;
    assert_eq!(triangle.mesh.vertices().len(), 3);
    assert!(matches!(
        view(&aot, "main-view")?.properties.get("environment"),
        Some(xrack_runtime::PropertyRef::SceneEnvironment(Some(_)))
    ));
    for scene in [&aot, &interpreted] {
        assert_eq!(
            view(scene, "main-view")?.color("scene-background"),
            Some(Color(0x223147ff))
        );
        assert_eq!(
            view(scene, "auxiliary-view")?.color("scene-background"),
            Some(Color(0x34382cff))
        );
        assert_eq!(
            view(scene, "main-view")?.number("scene-exposure"),
            Some(0.8)
        );
        assert_eq!(
            view(scene, "auxiliary-view")?.number("scene-exposure"),
            Some(1.25)
        );
    }

    handle.set_copies(1);
    instance.set("copies", Value::Int(1))?;
    let fewer = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert_eq!(model(&aot)?.objects().len() + 1, initial_count);
    assert_ne!(fewer, initial);

    handle.set_time(0.5);
    instance.set("time", Value::Float(0.5))?;
    let animated = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert_ne!(fewer, animated, "the authored clip advances");

    handle.set_morph(0.85);
    instance.set("morph", Value::Float(0.85))?;
    let morphed = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert_ne!(
        animated, morphed,
        "explicit weights deform the authored node"
    );

    handle.set_exposure(1.5);
    instance.set("exposure", Value::Float(1.5))?;
    let brightened = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert_ne!(morphed, brightened);
    assert_eq!(view(&aot, "main-view")?.number("scene-exposure"), Some(1.5));
    assert_eq!(
        view(&aot, "auxiliary-view")?.number("scene-exposure"),
        Some(1.25)
    );
    Ok(())
}

#[test]
fn declared_physics_reconciles_displayed_bodies_and_joints_across_backends() -> TestResult {
    use spatial_physics_ui::SpatialPhysicsDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{PhysicsBodySpec, PhysicsShapeSpec, PhysicsWorld3D, Point3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/spatial_physics.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SpatialPhysicsDemo")?;
    let native = SpatialPhysicsDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing physics example")?;
    let aot_world = app.get_world();
    let Value::PhysicsWorld3D(preview_world) = dynamic.get("world")? else {
        return Err("missing interpreted physics world".into());
    };
    let worlds: [&PhysicsWorld3D; 2] = [&aot_world, &preview_world];
    for world in worlds {
        assert_eq!(world.body_by_id("ball"), 0);
        assert!(world.sync_bodies(
            vec![PhysicsBodySpec {
                id: "external-floor".into(),
                kind: "fixed".into(),
                position: Point3D::new(0.0, -12.0, 0.0),
                rotation: Vector3D::default(),
                orientation: None,
                collision: None,
                axis_locks: None,
                shapes: vec![PhysicsShapeSpec {
                    shape: "box".into(),
                    position: Point3D::default(),
                    size: Vector3D::new(3.0, 1.0, 2.0),
                    angles: [0.0; 3],
                    mesh: String::new(),
                }],
                mass: 1.0,
                friction: 0.5,
                restitution: 0.0,
            }],
            |_| None,
        ));
    }

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |aot: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        Ok(image)
    };
    let initial = render(&mut aot, &mut interpreted)?;
    let handles = worlds.map(|world| world.body_by_id("ball"));
    let joints = worlds.map(|world| world.joint_by_id("tether"));
    let external = worlds.map(|world| world.body_by_id("external-floor"));
    assert!(
        handles
            .into_iter()
            .chain(joints)
            .chain(external)
            .all(|id| id != 0),
        "bodies={handles:?}, joints={joints:?}, external bodies={external:?}"
    );
    assert_eq!(app.get_ball_handle(), handles[0]);
    assert_eq!(dynamic.get("ball-handle")?, Value::Int(handles[1]));

    let start = aot_world.position(handles[0]);
    assert!(app.get_ball_pose_ready());
    assert_eq!(dynamic.get("ball-pose-ready")?, Value::Bool(true));
    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    let advanced = render(&mut aot, &mut interpreted)?;
    assert_ne!(initial, advanced);
    for ((world, handle), scene) in worlds.into_iter().zip(handles).zip([&aot, &interpreted]) {
        let moved = world.position(handle);
        assert!(moved.y < start.y - 0.04, "{start:?} -> {moved:?}");
        let (node, _, _) = scene.inspect_frame().ok_or("missing physics frame")?;
        let view = node
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing physics viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing prepared physics model".into());
        };
        let visual = model
            .map_position("ball/visual", "", Point3D::default())
            .ok_or("missing physical visual")?;
        assert!(
            (visual.y - moved.y).abs() < 0.002,
            "{visual:?} vs {moved:?}"
        );
    }
    let visual_pose = app.get_ball_world_position();
    assert!((visual_pose.y - aot_world.position(handles[0]).y).abs() < 0.002);
    assert_eq!(
        dynamic.get("ball-world-position")?,
        Value::Point3D(visual_pose)
    );
    assert_eq!(worlds.map(|world| world.body_by_id("ball")), handles);
    assert_eq!(worlds.map(|world| world.joint_by_id("tether")), joints);

    app.set_show_ball(false);
    dynamic.set("show-ball", Value::Bool(false))?;
    assert_ne!(render(&mut aot, &mut interpreted)?, advanced);
    assert_eq!(worlds.map(|world| world.body_by_id("ball")), [0, 0]);
    assert!(!app.get_ball_pose_ready());
    assert_eq!(dynamic.get("ball-pose-ready")?, Value::Bool(false));
    assert_eq!(worlds.map(|world| world.joint_by_id("tether")), [0, 0]);
    assert_eq!(
        worlds.map(|world| world.body_by_id("external-floor")),
        external
    );

    app.set_show_ball(true);
    dynamic.set("show-ball", Value::Bool(true))?;
    assert_eq!(render(&mut aot, &mut interpreted)?, initial);
    for (world, handle) in worlds.into_iter().zip(handles) {
        assert!(world.body_by_id("ball") > handle);
        assert_ne!(world.joint_by_id("tether"), 0);
    }
    app.set_show_view(false);
    dynamic.set("show-view", Value::Bool(false))?;
    render(&mut aot, &mut interpreted)?;
    for (world, external) in worlds.into_iter().zip(external) {
        assert_eq!(world.body_by_id("floor"), 0);
        assert_eq!(world.body_by_id("ball"), 0);
        assert_eq!(world.joint_by_id("tether"), 0);
        assert_eq!(world.body_by_id("external-floor"), external);
    }
    Ok(())
}

#[test]
fn rigid_body_dynamics_bindings_keep_the_running_body_and_joint() -> TestResult {
    use spatial_physics_ui::RigidBodyDynamicsDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_physics.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("RigidBodyDynamicsDemo")?;
    let mut app = RigidBodyDynamicsDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<Vec<u8>> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render(&mut other)?);
        Ok(png)
    };

    let initial = draw()?;
    let body = app.get_cart_handle();
    let joint = app.get_joint_handle();
    assert_ne!(body, 0);
    assert_ne!(joint, 0);
    let same_handles = |app: &RigidBodyDynamicsDemo| -> TestResult {
        assert_eq!(app.get_cart_handle(), body);
        assert_eq!(app.get_joint_handle(), joint);
        assert_eq!(dynamic.get("cart-handle")?, Value::Int(body));
        assert_eq!(dynamic.get("joint-handle")?, Value::Int(joint));
        Ok(())
    };
    same_handles(&app)?;

    let starting_y = app.get_cart_position().y;
    app.invoke_kick();
    dynamic.invoke("kick", &[])?;
    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    assert_ne!(draw()?, initial);
    let free = app.get_cart_position();
    assert!((free.y - starting_y).abs() < 1e-5);
    assert!(free.x > -0.9 && free.z > 0.05, "{free:?}");
    assert!(app.get_spin().y > 1.5);

    app.set_use_gravity(true);
    app.set_translation_lock(1);
    app.set_rotation_lock(2);
    app.set_translation_damping(5.0);
    app.set_rotation_damping(8.0);
    dynamic.set("use-gravity", Value::Bool(true))?;
    dynamic.set("translation-lock", Value::Int(1))?;
    dynamic.set("rotation-lock", Value::Int(2))?;
    dynamic.set("translation-damping", Value::Float(5.0))?;
    dynamic.set("rotation-damping", Value::Float(8.0))?;
    draw()?;
    same_handles(&app)?;
    assert_eq!(app.get_cart_position(), free);
    assert!(app.get_velocity().x.abs() < 1e-6);
    assert!(app.get_spin().y.abs() < 1e-6);
    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    draw()?;
    let locked = app.get_cart_position();
    let velocity = app.get_velocity();
    let spin = app.get_spin();
    assert!(
        (locked.x - free.x).abs() < 1e-5 && locked.y < free.y - 0.01,
        "{locked:?}"
    );
    assert!(velocity.z > 0.2 && velocity.z < 0.9, "{velocity:?}");
    assert!(
        spin.z > 0.1 && spin.z < 0.8 && spin.y.abs() < 1e-6,
        "{spin:?}"
    );
    assert_eq!(dynamic.get("cart-position")?, Value::Point3D(locked));
    assert_eq!(dynamic.get("velocity")?, Value::Vector3D(velocity));
    assert_eq!(dynamic.get("spin")?, Value::Vector3D(spin));

    app.set_gravity_factor(-1.0);
    app.set_translation_lock(0);
    app.set_rotation_lock(0);
    app.set_translation_damping(0.0);
    app.set_rotation_damping(0.0);
    dynamic.set("gravity-factor", Value::Float(-1.0))?;
    dynamic.set("translation-lock", Value::Int(0))?;
    dynamic.set("rotation-lock", Value::Int(0))?;
    dynamic.set("translation-damping", Value::Float(0.0))?;
    dynamic.set("rotation-damping", Value::Float(0.0))?;
    draw()?;
    app.invoke_kick();
    dynamic.invoke("kick", &[])?;
    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    draw()?;
    same_handles(&app)?;
    let final_position = app.get_cart_position();
    assert!(final_position.x > locked.x + 0.1 && final_position.y > locked.y + 0.03);
    assert_eq!(
        dynamic.get("cart-position")?,
        Value::Point3D(final_position)
    );
    assert_eq!(
        dynamic.get("velocity")?,
        Value::Vector3D(app.get_velocity())
    );
    assert!(app.get_spin().y > 1.5);
    Ok(())
}

#[test]
fn authored_mass_modes_update_a_retained_rigid_body() -> TestResult {
    use spatial_physics_ui::RigidBodyMassModesDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_physics.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&prepared.module)?
        .create("RigidBodyMassModesDemo")?;
    let mut app = RigidBodyMassModesDemo::new();
    app.set_mode("density".into());
    dynamic.set("mode", Value::String("density".into()))?;
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut draw = |app: &RigidBodyMassModesDemo| -> TestResult {
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(image.as_slice() == preview.render(&mut other)?);
        for (name, value) in [
            ("load-handle", Value::Int(app.get_load_handle())),
            ("tether-handle", Value::Int(app.get_tether_handle())),
            ("measured-mass", Value::Float(app.get_measured_mass())),
            ("measured-center", Value::Point3D(app.get_measured_center())),
            ("body-position", Value::Point3D(app.get_body_position())),
            ("inertia-x", Value::Vector3D(app.get_inertia_x())),
            ("inertia-y", Value::Vector3D(app.get_inertia_y())),
            ("inertia-z", Value::Vector3D(app.get_inertia_z())),
        ] {
            assert_eq!(dynamic.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let near = |actual: f64, expected: f64| {
        assert!(
            (actual - expected).abs() < 1e-4,
            "{actual} expected {expected}"
        );
    };

    draw(&app)?;
    let body = app.get_load_handle();
    let joint = app.get_tether_handle();
    let initial_position = app.get_body_position();
    assert!(body != 0 && joint != 0);
    near(app.get_measured_mass(), 9.0);
    near(app.get_measured_center().x, -0.3);
    app.invoke_kick();
    dynamic.invoke("kick", &[])?;
    let world = app.get_world();
    let started = world.velocity(body);
    near(started.x, 1.2 / 9.0);

    app.set_density_value(5.0);
    dynamic.set("density-value", Value::Float(5.0))?;
    draw(&app)?;
    near(app.get_measured_mass(), 15.0);
    assert_eq!(world.velocity(body), started);
    assert_eq!(app.get_load_handle(), body);
    assert_eq!(app.get_tether_handle(), joint);

    app.set_mode("default-density".into());
    dynamic.set("mode", Value::String("default-density".into()))?;
    draw(&app)?;
    near(app.get_measured_mass(), 3.0);
    app.invoke_set_world_density(4.0);
    dynamic.invoke("set-world-density", &[Value::Float(4.0)])?;
    draw(&app)?;
    near(app.get_measured_mass(), 12.0);

    app.set_mode("inertia-tensor".into());
    dynamic.set("mode", Value::String("inertia-tensor".into()))?;
    draw(&app)?;
    near(app.get_measured_mass(), 2.0);
    near(app.get_measured_center().x, 0.25);
    near(app.get_measured_center().y, 0.2);
    near(app.get_inertia_x().x, 5.0);
    near(app.get_inertia_y().y, 2.0);
    near(app.get_inertia_z().z, 7.0);

    app.set_mode("inertia-matrix".into());
    dynamic.set("mode", Value::String("inertia-matrix".into()))?;
    draw(&app)?;
    near(app.get_inertia_x().x, 4.0);
    near(app.get_inertia_x().y, 1.0);
    near(app.get_inertia_y().y, 3.0);
    near(app.get_measured_center().x, 0.25);

    app.set_invalid_matrix(true);
    app.set_total_mass(6.0);
    dynamic.set("invalid-matrix", Value::Bool(true))?;
    dynamic.set("total-mass", Value::Float(6.0))?;
    draw(&app)?;
    near(app.get_measured_mass(), 2.0);
    near(app.get_inertia_x().y, 1.0);
    assert_eq!(app.get_load_handle(), body);
    assert_eq!(app.get_tether_handle(), joint);

    app.set_invalid_matrix(false);
    dynamic.set("invalid-matrix", Value::Bool(false))?;
    draw(&app)?;
    near(app.get_measured_mass(), 6.0);
    near(app.get_inertia_x().y, 1.0);
    app.set_mode("mass".into());
    dynamic.set("mode", Value::String("mass".into()))?;
    draw(&app)?;
    app.invoke_set_world_density(8.0);
    dynamic.invoke("set-world-density", &[Value::Float(8.0)])?;
    draw(&app)?;
    near(app.get_measured_mass(), 6.0);
    near(app.get_measured_center().x, -0.3);
    assert_eq!(app.get_load_handle(), body);
    assert_eq!(app.get_tether_handle(), joint);
    assert_eq!(app.get_body_position(), initial_position);
    assert_eq!(world.velocity(body), started);
    Ok(())
}

#[test]
fn declarative_body_settings_keep_handles_and_update_contacts_in_both_backends() -> TestResult {
    use spatial_physics_ui::PhysicsBodySettingsDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_physics.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&prepared.module)?
        .create("PhysicsBodySettingsDemo")?;
    let mut app = PhysicsBodySettingsDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut draw = |app: &PhysicsBodySettingsDemo| -> TestResult {
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(image.as_slice() == preview.render(&mut other)?);
        for (name, value) in [
            ("payload-handle", Value::Int(app.get_payload_handle())),
            ("anchor-handle", Value::Int(app.get_anchor_handle())),
            ("walker-handle", Value::Int(app.get_walker_handle())),
            ("tether-handle", Value::Int(app.get_tether_handle())),
            ("ray-body", Value::Int(app.get_ray_body())),
            ("trigger-trace", Value::String(app.get_trigger_trace())),
            (
                "payload-position",
                Value::Point3D(app.get_payload_position()),
            ),
            ("walker-position", Value::Point3D(app.get_walker_position())),
            ("measured-mass", Value::Float(app.get_measured_mass())),
            ("friction-reading", Value::Float(app.get_friction_reading())),
        ] {
            assert_eq!(dynamic.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let step = |app: &mut PhysicsBodySettingsDemo| -> TestResult {
        app.invoke_advance();
        dynamic.invoke("advance", &[])?;
        Ok(())
    };

    draw(&app)?;
    let payload = app.get_payload_handle();
    let anchor = app.get_anchor_handle();
    let walker = app.get_walker_handle();
    let joint = app.get_tether_handle();
    assert!(
        [payload, anchor, walker, joint]
            .into_iter()
            .all(|handle| handle > 0)
    );
    assert_eq!(app.get_ray_body(), payload);
    let world = app.get_world();
    step(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "E");

    app.set_grippy(true);
    dynamic.set("grippy", Value::Bool(true))?;
    draw(&app)?;
    for body in [payload, anchor] {
        assert!((world.static_friction(body) - 1.1).abs() < 1e-6);
        assert_eq!(world.dynamic_friction(body), 0.75);
        assert!((world.restitution(body) - 0.8).abs() < 1e-6);
    }
    assert_eq!(app.get_payload_handle(), payload);
    assert_eq!(app.get_anchor_handle(), anchor);
    assert_eq!(app.get_tether_handle(), joint);

    app.set_ignore_load(true);
    dynamic.set("ignore-load", Value::Bool(true))?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "E");
    step(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EX");
    app.set_ignore_load(false);
    dynamic.set("ignore-load", Value::Bool(false))?;
    draw(&app)?;
    step(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EXE");

    app.invoke_kick();
    dynamic.invoke("kick", &[])?;
    step(&mut app)?;
    draw(&app)?;
    let payload_before_pause = app.get_payload_position();
    let walker_before_pause = app.get_walker_position();
    assert!(payload_before_pause.x > 0.09 && walker_before_pause.x > -3.0);
    let velocity = world.velocity(payload);

    app.set_participating(false);
    dynamic.set("participating", Value::Bool(false))?;
    draw(&app)?;
    assert_eq!(app.get_ray_body(), 0);
    assert_eq!(app.get_measured_mass(), 1.0);
    step(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EXEX");
    assert_eq!(app.get_payload_position(), payload_before_pause);
    assert_eq!(app.get_walker_position(), walker_before_pause);
    assert_eq!(world.velocity(payload), velocity);

    app.set_load_mass(3.0);
    dynamic.set("load-mass", Value::Float(3.0))?;
    draw(&app)?;
    assert_eq!(app.get_measured_mass(), 3.0);
    step(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_measured_mass(), 3.0);

    app.set_participating(true);
    dynamic.set("participating", Value::Bool(true))?;
    draw(&app)?;
    assert_eq!(app.get_ray_body(), payload);
    step(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EXEXE");
    assert!(app.get_payload_position().x > payload_before_pause.x + 0.09);
    assert!(app.get_walker_position().x > walker_before_pause.x + 0.04);
    assert_eq!(app.get_payload_handle(), payload);
    assert_eq!(app.get_walker_handle(), walker);
    assert_eq!(app.get_tether_handle(), joint);
    assert_eq!(app.get_measured_mass(), 3.0);
    Ok(())
}

#[test]
fn mounted_kinematic_pivot_and_release_match_between_backends() -> TestResult {
    use loader_physics_ui::KinematicPivotDemo;

    const SOURCE: &str = "examples/puzzle3d/loader_physics.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&prepared.module)?.create("KinematicPivotDemo")?;
    let mut app = KinematicPivotDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut draw = |app: &KinematicPivotDemo| -> TestResult {
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(image.as_slice() == preview.render(&mut other)?);
        for (name, value) in [
            ("arm-handle", Value::Int(app.get_arm_handle())),
            ("tether-handle", Value::Int(app.get_tether_handle())),
            ("arm-kinematic", Value::Bool(app.get_arm_kinematic())),
            ("arm-position", Value::Point3D(app.get_arm_position())),
            ("arm-velocity", Value::Vector3D(app.get_arm_velocity())),
            ("arm-spin", Value::Vector3D(app.get_arm_spin())),
        ] {
            assert_eq!(dynamic.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let near = |actual: f64, expected: f64| {
        assert!(
            (actual - expected).abs() < 1e-4,
            "{actual} expected {expected}"
        );
    };

    draw(&app)?;
    let arm = app.get_arm_handle();
    let tether = app.get_tether_handle();
    assert!(arm > 0 && tether > 0);
    assert!(!app.get_arm_kinematic());
    near(app.get_arm_position().x, 0.75);
    near(app.get_arm_position().z, 1.5);

    app.set_mount_x(1.25);
    app.set_take_control(true);
    dynamic.set("mount-x", Value::Float(1.25))?;
    dynamic.set("take-control", Value::Bool(true))?;
    draw(&app)?;
    assert!(app.get_arm_kinematic());
    near(app.get_arm_position().x, 1.25);
    near(app.get_arm_position().z, 1.5);

    for degrees in [45.0, 90.0] {
        app.set_degrees(degrees);
        dynamic.set("degrees", Value::Float(degrees))?;
        draw(&app)?;
        near(app.get_arm_position().x, 1.25);
        near(app.get_arm_position().z, 1.5);
    }
    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    draw(&app)?;
    let committed = app.get_arm_position();
    near(committed.x, 2.25);
    near(committed.y, 0.2);
    near(committed.z, 0.5);
    let velocity = app.get_arm_velocity();
    let spin = app.get_arm_spin();
    near(velocity.x, 10.0);
    near(velocity.z, -10.0);
    near(spin.y, std::f64::consts::FRAC_PI_2 * 10.0);

    app.set_degrees(135.0);
    dynamic.set("degrees", Value::Float(135.0))?;
    draw(&app)?;
    app.set_take_control(false);
    dynamic.set("take-control", Value::Bool(false))?;
    draw(&app)?;
    assert!(!app.get_arm_kinematic());
    assert_eq!(app.get_arm_handle(), arm);
    assert_eq!(app.get_tether_handle(), tether);
    assert_eq!(app.get_arm_position(), committed);
    assert_eq!(app.get_arm_velocity(), velocity);
    assert_eq!(app.get_arm_spin(), spin);

    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    draw(&app)?;
    near(app.get_arm_position().x, committed.x + 1.0);
    near(app.get_arm_position().z, committed.z - 1.0);
    assert_eq!(app.get_arm_handle(), arm);
    assert_eq!(app.get_tether_handle(), tether);
    Ok(())
}

#[test]
fn directed_contact_and_trigger_reports_match_between_backends() -> TestResult {
    use spatial_physics_ui::PhysicsReportsDemo;

    const SOURCE: &str = "examples/puzzle3d/spatial_physics.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&prepared.module)?.create("PhysicsReportsDemo")?;
    let mut app = PhysicsReportsDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut draw = |app: &PhysicsReportsDemo| -> TestResult {
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(image.as_slice() == preview.render(&mut other)?);
        for (name, value) in [
            ("payload-handle", Value::Int(app.get_payload_handle())),
            ("floor-handle", Value::Int(app.get_floor_handle())),
            ("occupants", Value::Int(app.get_occupants())),
            ("trigger-trace", Value::String(app.get_trigger_trace())),
            ("payload-trace", Value::String(app.get_payload_trace())),
            ("contact-body", Value::Int(app.get_contact_body())),
            ("reports", Value::Int(app.get_reports())),
            ("samples", Value::Int(app.get_samples())),
            ("largest-report", Value::Int(app.get_largest_report())),
            ("normal-y", Value::Float(app.get_normal_y())),
            ("impulse", Value::Float(app.get_impulse())),
        ] {
            assert_eq!(dynamic.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let step = |app: &mut PhysicsReportsDemo| -> TestResult {
        app.invoke_step();
        dynamic.invoke("step", &[])?;
        Ok(())
    };
    let fall = |app: &mut PhysicsReportsDemo| -> TestResult {
        app.invoke_fall();
        dynamic.invoke("fall", &[])?;
        Ok(())
    };
    let reset = |app: &mut PhysicsReportsDemo| -> TestResult {
        app.invoke_reset_pose();
        dynamic.invoke("reset-pose", &[])?;
        step(app)
    };

    draw(&app)?;
    let payload = app.get_payload_handle();
    let floor = app.get_floor_handle();
    assert!(payload > 0 && floor > 0);
    assert_eq!(app.get_occupants(), 0);
    step(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "E");
    assert_eq!(app.get_payload_trace(), "E");
    assert_eq!(app.get_occupants(), 1);

    // Changes made during an overlap only affect the next stay.
    app.set_send_to_trigger(false);
    app.set_receive_from_trigger(false);
    dynamic.set("send-to-trigger", Value::Bool(false))?;
    dynamic.set("receive-from-trigger", Value::Bool(false))?;
    draw(&app)?;
    assert_eq!(app.get_occupants(), 1);
    fall(&mut app)?;
    let contacts = app.get_world().contacts(payload);
    assert!(!contacts.is_empty());
    for _ in 0..20 {
        draw(&app)?;
        if app.get_samples() == i64::try_from(contacts.len())? {
            break;
        }
    }
    assert_eq!(app.get_trigger_trace(), "EX");
    assert_eq!(app.get_payload_trace(), "EX");
    assert_eq!(app.get_occupants(), 0);
    assert_eq!(app.get_contact_body(), floor);
    assert_eq!(app.get_samples(), i64::try_from(contacts.len())?);
    assert!(app.get_reports() > 1 && app.get_largest_report() > 1);
    assert!(app.get_impulse() > 0.1 && app.get_normal_y() > 0.95);
    let reports = app.get_reports();

    app.set_send_contacts(false);
    dynamic.set("send-contacts", Value::Bool(false))?;
    draw(&app)?;
    reset(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_occupants(), 0);
    app.set_send_to_trigger(true);
    app.set_receive_from_trigger(true);
    dynamic.set("send-to-trigger", Value::Bool(true))?;
    dynamic.set("receive-from-trigger", Value::Bool(true))?;
    draw(&app)?;
    fall(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EX");
    assert_eq!(app.get_payload_trace(), "EX");
    assert_eq!(app.get_reports(), reports);

    app.set_receive_from_trigger(false);
    dynamic.set("receive-from-trigger", Value::Bool(false))?;
    draw(&app)?;
    reset(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EXE");
    assert_eq!(app.get_payload_trace(), "EX");
    assert_eq!(app.get_occupants(), 1);
    fall(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EXEX");

    app.set_send_to_trigger(false);
    app.set_receive_from_trigger(true);
    app.set_send_contacts(true);
    app.set_receive_contacts(false);
    dynamic.set("send-to-trigger", Value::Bool(false))?;
    dynamic.set("receive-from-trigger", Value::Bool(true))?;
    dynamic.set("send-contacts", Value::Bool(true))?;
    dynamic.set("receive-contacts", Value::Bool(false))?;
    draw(&app)?;
    reset(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EXEX");
    assert_eq!(app.get_payload_trace(), "EXE");
    assert_eq!(app.get_occupants(), 0);
    fall(&mut app)?;
    draw(&app)?;
    assert_eq!(app.get_trigger_trace(), "EXEX");
    assert_eq!(app.get_payload_trace(), "EXEX");
    assert_eq!(app.get_reports(), reports);
    assert!(app.get_world().contacts(payload).is_empty());
    assert_eq!(app.get_payload_handle(), payload);
    Ok(())
}

#[test]
fn loader3d_moves_physics_with_each_mount_and_retires_only_the_removed_instance() -> TestResult {
    use loader_physics_ui::LoaderPhysicsDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{PhysicsWorld3D, Point3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/loader_physics.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("LoaderPhysicsDemo")?;
    let app = LoaderPhysicsDemo::new();
    let weak = app.as_weak();
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing Loader3D physics demo")?;
    let native_world = app.get_world();
    let Value::PhysicsWorld3D(preview_world) = dynamic.get("world")? else {
        return Err("missing interpreted physics world".into());
    };
    let worlds = [&native_world, &preview_world];
    let hit = |world: &PhysicsWorld3D, x| {
        world
            .ray_cast(
                Point3D::new(x, 0.0, 4.0),
                Vector3D::new(0.0, 0.0, -1.0),
                8.0,
                i64::from(u32::MAX),
                0,
                false,
            )
            .body
    };

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |native: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        Ok((
            native.render_animated(&mut gpu)?.to_vec(),
            interpreted.render_animated(&mut preview_gpu)?.to_vec(),
        ))
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let initial = loop {
        let (first, second) = render(&mut native, &mut interpreted)?;
        if app.get_loads() == 2
            && dynamic.get("loads")? == Value::Int(2)
            && worlds
                .iter()
                .all(|world| hit(world, -1.6) != 0 && hit(world, 1.6) != 0)
        {
            assert!(
                first == second,
                "AOT and interpreted frames differ at first"
            );
            break first;
        }
        if Instant::now() >= deadline {
            let visible = |preview: &PreviewScene| {
                preview.inspect_frame().and_then(|(node, _, _)| {
                    let viewport = node
                        .children
                        .iter()
                        .find(|node| node.element_id() == Some("view"))?;
                    let xrack_runtime::PropertyRef::SceneObjects(model) =
                        viewport.properties.get("model")?
                    else {
                        return None;
                    };
                    Some(
                        model
                            .objects()
                            .iter()
                            .map(|row| (row.id.clone(), row.transform_rows().map(|axis| axis[3])))
                            .collect::<Vec<_>>(),
                    )
                })
            };
            let handles = worlds.map(|world| [hit(world, -1.6), hit(world, 1.6)]);
            panic!(
                "mounts never published colliders: loads={:?}, ray hits={handles:?}, native={:?}, preview={:?}",
                (app.get_loads(), dynamic.get("loads")?),
                visible(&native),
                visible(&interpreted)
            );
        }
    };
    let ids = worlds.map(|world| (hit(world, -1.6), hit(world, 1.6)));
    for (world, (left, right)) in worlds.into_iter().zip(ids) {
        assert_ne!(left, right);
        assert_eq!(world.body_by_id("payload"), 0);
        assert!(world.set_linear_velocity(left, Vector3D::new(1.25, 0.0, 0.0)));
        assert_eq!(world.advance(0.08, 8), 8);
    }
    let (stepped, second) = render(&mut native, &mut interpreted)?;
    assert!(
        stepped == second,
        "AOT and interpreted frames differ at stepped"
    );
    assert_ne!(stepped, initial);

    let before = std::array::from_fn::<_, 2, _>(|i| {
        let (left, right) = ids[i];
        (
            worlds[i].position(left),
            worlds[i].position(right),
            worlds[i].velocity(left),
        )
    });
    app.set_reversed(true);
    dynamic.set("reversed", Value::Bool(true))?;
    let (reordered, second) = render(&mut native, &mut interpreted)?;
    assert!(reordered == second);
    for ((world, (left, right)), (old_left, old_right, old_velocity)) in
        worlds.into_iter().zip(ids).zip(before)
    {
        assert_eq!(hit(world, -1.6), left);
        assert_eq!(hit(world, 1.6), right);
        assert_eq!(world.position(left), old_left);
        assert_eq!(world.position(right), old_right);
        assert_eq!(world.velocity(left), old_velocity);
    }

    app.set_left_x(-2.4);
    app.set_left_yaw(90.0);
    dynamic.set("left-x", Value::Float(-2.4))?;
    dynamic.set("left-yaw", Value::Float(90.0))?;
    let (moved, second) = render(&mut native, &mut interpreted)?;
    assert!(
        moved == second,
        "AOT and interpreted frames differ at moved"
    );
    assert_ne!(moved, stepped);
    for ((world, (left, right)), (old_left, old_right, old_velocity)) in
        worlds.into_iter().zip(ids).zip(before)
    {
        assert_eq!(hit(world, -1.6), 0);
        assert_eq!(hit(world, -2.4), left);
        assert_eq!(hit(world, 1.6), right);
        assert_eq!(world.position(right), old_right);
        let position = world.position(left);
        let velocity = world.velocity(left);
        assert!((position.y - old_left.y).abs() < 0.0002);
        assert!((position.z + old_left.x + 1.6).abs() < 0.0002);
        assert!((velocity.z + old_velocity.x).abs() < 0.0002);
        assert!((velocity.y - old_velocity.y).abs() < 0.0002);
    }

    app.set_right_x(2.4);
    dynamic.set("right-x", Value::Float(2.4))?;
    let (both_moved, second) = render(&mut native, &mut interpreted)?;
    assert!(
        both_moved == second,
        "AOT and interpreted frames differ at both_moved"
    );
    assert_ne!(both_moved, moved);
    for ((world, (left, right)), scene) in worlds.into_iter().zip(ids).zip([&native, &interpreted])
    {
        assert_eq!(hit(world, -2.4), left);
        assert_eq!(hit(world, 1.6), 0);
        assert_eq!(hit(world, 2.4), right);
        let (root, _, _) = scene.inspect_frame().ok_or("missing staged scene")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing host viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing prepared model".into());
        };
        let centers: Vec<_> = model
            .objects()
            .iter()
            .filter(|object| object.id == "payload/shell")
            .map(|object| object.transform_rows().map(|row| f64::from(row[3])))
            .collect();
        assert_eq!(centers.len(), 2);
        for handle in [left, right] {
            let Point3D { x, y, z } = world.position(handle);
            assert!(centers.iter().any(|center| (center[0] - x).abs() < 0.0002
                && (center[1] - y).abs() < 0.0002
                && (center[2] - z).abs() < 0.0002));
        }
    }

    app.set_left_active(false);
    dynamic.set("left-active", Value::Bool(false))?;
    let (unloaded, second) = render(&mut native, &mut interpreted)?;
    assert!(
        unloaded == second,
        "AOT and interpreted frames differ at unloaded"
    );
    assert_ne!(unloaded, both_moved);
    let surviving_joints = worlds.map(|world| world.joint_by_id("leash"));
    for ((world, (_, right)), joint) in worlds.into_iter().zip(ids).zip(surviving_joints) {
        assert_eq!(hit(world, -2.4), 0);
        assert_eq!(hit(world, 2.4), right);
        assert_eq!(world.body_by_id("payload"), right);
        assert_ne!(joint, 0);
    }
    assert_eq!(app.get_loads(), 2);
    assert_eq!(dynamic.get("loads")?, Value::Int(2));
    for (world, (_, right)) in worlds.into_iter().zip(ids) {
        let previous = world.position(right).y;
        assert!(world.step());
        assert!(world.position(right).y < previous);
    }
    let (continued, second) = render(&mut native, &mut interpreted)?;
    assert!(
        continued == second && unloaded != continued,
        "surviving mount stopped updating"
    );
    assert_eq!(
        worlds.map(|world| world.joint_by_id("leash")),
        surviving_joints
    );
    drop(native);
    drop(interpreted);
    for world in worlds {
        assert_eq!(hit(world, 2.4), 0);
        assert_eq!(world.joint_by_id("leash"), 0);
    }
    Ok(())
}

#[test]
fn spatial_particle_systems_keep_local_clocks_and_followers_when_loaded() -> TestResult {
    use particle_systems_ui::ParticleSystemsDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{ParticleAffector, ParticleEmitter};

    fn inputs(preview: &PreviewScene) -> Option<(&[ParticleEmitter], &[ParticleAffector])> {
        let (window, _, _) = preview.inspect_frame()?;
        let view = window
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))?;
        let xrack_runtime::PropertyRef::SceneParticleEmitters(emitters) =
            view.properties.get("particle-emitters")?
        else {
            return None;
        };
        let xrack_runtime::PropertyRef::SceneParticleAffectors(affectors) =
            view.properties.get("particle-affectors")?
        else {
            return None;
        };
        Some((emitters, affectors))
    }
    fn check(preview: &PreviewScene, expected: &[(f32, f64)]) -> TestResult {
        let (emitters, affectors) = inputs(preview).ok_or("missing particle system inputs")?;
        assert_eq!(emitters.len(), 1 + expected.len() * 2);
        assert_eq!(affectors.len(), expected.len());
        let (root, _, _) = preview.inspect_frame().ok_or("missing inspected frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing particle viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing particle scene model".into());
        };
        assert_eq!(
            model
                .inspection_nodes()
                .iter()
                .filter(|node| node.kind == "ParticleEmitter3D")
                .count(),
            expected.len() * 2
        );
        let primary = emitters
            .iter()
            .filter(|emitter| emitter.emitter_id.ends_with("/source"));
        let mut clocks: Vec<_> = primary
            .map(|emitter| {
                let x = emitter
                    .motion
                    .as_ref()
                    .and_then(|motion| motion.placement)
                    .map_or(f32::NAN, |rows| rows[0][3]);
                (x, emitter.time_in_viewport(0.8))
            })
            .collect();
        clocks.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(clocks.len(), expected.len());
        for ((x, time), &(expected_x, expected_time)) in clocks.into_iter().zip(expected) {
            assert!((x - expected_x).abs() < 0.0001);
            assert!((time - expected_time).abs() < 0.000001);
        }
        let legacy = emitters
            .iter()
            .find(|emitter| emitter.emitter_id.is_empty())
            .ok_or("missing viewport emitter")?;
        assert_eq!(legacy.time_in_viewport(0.8), 0.8);
        assert!(
            affectors
                .iter()
                .all(|affector| !affector.matches_emitter(legacy, u64::MAX))
        );
        for follower in emitters
            .iter()
            .filter(|emitter| !emitter.follow_emitter.is_empty())
        {
            let source = follower
                .follow_source(emitters)
                .ok_or("missing local source")?;
            assert!(source.emitter_id.ends_with("/source"));
            assert_eq!(source.time_in_viewport(0.8), follower.time_in_viewport(0.8));
            assert_eq!(
                affectors
                    .iter()
                    .filter(|affector| affector.matches_emitter(source, u64::MAX))
                    .count(),
                1
            );
        }
        Ok(())
    }

    const SOURCE: &str = "examples/puzzle3d/particle_systems.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("ParticleSystemsDemo")?;
    let app = ParticleSystemsDemo::new();
    let weak = app.as_weak();
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing particle systems demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |native: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        Ok((
            native.render_animated(&mut gpu)?.to_vec(),
            interpreted.render_animated(&mut preview_gpu)?.to_vec(),
        ))
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let initial = loop {
        let (first, second) = render(&mut native, &mut interpreted)?;
        if [&native, &interpreted]
            .into_iter()
            .all(|frame| inputs(frame).is_some_and(|(emitters, _)| emitters.len() == 5))
        {
            assert!(
                first == second,
                "AOT and interpreted particle frames differ"
            );
            break first;
        }
        assert!(
            Instant::now() < deadline,
            "mounted particle system did not appear"
        );
    };
    for frame in [&native, &interpreted] {
        check(frame, &[(-1.6, 1.0), (1.6, 0.5)])?;
    }

    app.set_left_time(1.35);
    dynamic.set("left-time", Value::Float(1.35))?;
    let (advanced, interpreted_pixels) = render(&mut native, &mut interpreted)?;
    assert!(advanced == interpreted_pixels && advanced != initial);
    for frame in [&native, &interpreted] {
        check(frame, &[(-1.6, 1.35), (1.6, 0.5)])?;
    }

    app.set_right_x(2.1);
    dynamic.set("right-x", Value::Float(2.1))?;
    let (moved, interpreted_pixels) = render(&mut native, &mut interpreted)?;
    assert!(moved == interpreted_pixels && moved != advanced);
    for frame in [&native, &interpreted] {
        check(frame, &[(-1.6, 1.35), (2.1, 0.5)])?;
    }

    app.set_right_active(false);
    dynamic.set("right-active", Value::Bool(false))?;
    let (unloaded, interpreted_pixels) = render(&mut native, &mut interpreted)?;
    assert!(unloaded == interpreted_pixels && unloaded != moved);
    for frame in [&native, &interpreted] {
        check(frame, &[(-1.6, 1.35)])?;
    }
    Ok(())
}

#[test]
fn declared_character_rides_a_kinematic_target_through_loader3d() -> TestResult {
    use character_controller_ui::CharacterControllerDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Point3D;

    const SOURCE: &str = "examples/puzzle3d/character_controller.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CharacterControllerDemo")?;
    let app = CharacterControllerDemo::new();
    let weak = app.as_weak();
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing character controller demo")?;
    let native_world = app.get_world();
    let Value::PhysicsWorld3D(interpreted_world) = dynamic.get("world")? else {
        return Err("missing interpreted world".into());
    };
    let worlds = [&native_world, &interpreted_world];
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    // A fixed-step batch may enqueue more shape hits than the preview
    // delivers in one frame. Drain exactly that batch before changing inputs.
    let mut render =
        |native: &mut PreviewScene, interpreted: &mut PreviewScene, hits: usize| -> TestResult<_> {
            let observer = weak.upgrade().ok_or("missing character controller demo")?;
            let expected = observer.get_hit_count() + i64::try_from(hits)?;
            for _ in 0..hits.max(1) {
                let frames = (
                    native.render_animated(&mut gpu)?.to_vec(),
                    interpreted.render_animated(&mut preview_gpu)?.to_vec(),
                );
                if observer.get_hit_count() == expected
                    && dynamic.get("hit-count")? == Value::Int(expected)
                {
                    return Ok(frames);
                }
                assert!(native.next_frame_delay().is_some());
                assert!(interpreted.next_frame_delay().is_some());
            }
            Err(format!("expected {expected} character hits on both backends").into())
        };
    let deadline = Instant::now() + Duration::from_secs(5);
    let handles = loop {
        let (first, second) = render(&mut native, &mut interpreted, 0)?;
        let handles = worlds.map(|world| {
            [
                world.body_by_id("platform"),
                world.body_by_id("rider"),
                world.joint_by_id("restraint"),
            ]
        });
        if handles.iter().flatten().all(|&handle| handle != 0) {
            assert!(first == second, "initial character images differ");
            break handles;
        }
        assert!(
            Instant::now() < deadline,
            "character entities never mounted: {handles:?}"
        );
    };
    for (world, [platform, rider, _]) in worlds.into_iter().zip(handles) {
        assert!(world.is_kinematic(platform));
        assert_eq!(world.advance(0.4, 40), 40);
        assert!(world.character_grounded(rider));
        assert_eq!(world.character_support(rider), platform);
    }
    assert_eq!(app.get_hit_count(), 0);
    let hits = native_world.character_hits(handles[0][1]);
    assert!(!hits.is_empty());
    let hit_count = i64::try_from(hits.len())?;
    let (settled, second) = render(&mut native, &mut interpreted, hits.len())?;
    assert!(settled == second);
    assert!(app.get_grounded());
    assert_eq!(dynamic.get("grounded")?, Value::Bool(true));
    assert_eq!(app.get_hit_count(), hit_count);
    assert_eq!(dynamic.get("hit-count")?, Value::Int(app.get_hit_count()));
    let expected = hits.last().ok_or("missing last character sweep hit")?;
    let last = app.get_last_hit();
    assert_eq!(last.body, expected.body);
    assert_eq!(last.position, expected.position);
    assert_eq!(last.normal, expected.normal);
    assert_eq!(last.impulse, expected.impulse);
    assert!(last.grounded);
    assert_eq!(last.rider, handles[0][1]);
    assert_eq!(last.support, handles[0][0]);
    assert_eq!(last.collisions, 4);
    let Value::Record(last) = dynamic.get("last-hit")? else {
        return Err("missing interpreted character report".into());
    };
    for (name, expected) in [
        (
            "body",
            Value::Int(hits.last().ok_or("missing character sweep hit")?.body),
        ),
        ("position", Value::Point3D(expected.position)),
        ("normal", Value::Vector3D(expected.normal)),
        ("impulse", Value::Vector3D(expected.impulse)),
        ("grounded", Value::Bool(true)),
        ("rider", Value::Int(handles[1][1])),
        ("support", Value::Int(handles[1][0])),
        ("collisions", Value::Int(4)),
    ] {
        assert_eq!(last.field(name), Some(&expected), "character report {name}");
    }
    render(&mut native, &mut interpreted, 0)?;
    assert_eq!(app.get_hit_count(), i64::try_from(hits.len())?);
    let starts = std::array::from_fn::<_, 2, _>(|index| worlds[index].position(handles[index][1]));

    app.set_platform_x(0.42);
    app.set_platform_yaw(20.0);
    dynamic.set("platform-x", Value::Float(0.42))?;
    dynamic.set("platform-yaw", Value::Float(20.0))?;
    let (queued, second) = render(&mut native, &mut interpreted, 0)?;
    assert!(
        queued == second && queued == settled,
        "target moved without a physics step"
    );
    for ((world, [platform, rider, joint]), beginning) in
        worlds.into_iter().zip(handles).zip(starts)
    {
        assert_eq!(world.body_by_id("platform"), platform);
        assert_eq!(world.joint_by_id("restraint"), joint);
        assert_eq!(world.position(platform).x, 0.0);
        assert!(world.step());
        assert!((world.position(platform).x - 0.42).abs() < 0.0002);
        assert!((world.rotation(platform).x - 20.0).abs() < 0.001);
        assert!(world.velocity(platform).x > 40.0);
        assert!((world.position(rider).x - beginning.x - 0.42).abs() < 0.03);
        assert_eq!(world.character_support(rider), platform);
    }
    let (moved, second) = render(
        &mut native,
        &mut interpreted,
        native_world.character_hits(handles[0][1]).len(),
    )?;
    assert!(moved == second && moved != settled);

    app.set_walking(true);
    dynamic.set("walking", Value::Bool(true))?;
    render(&mut native, &mut interpreted, 0)?;
    for (world, [platform, rider, joint]) in worlds.into_iter().zip(handles) {
        let before = world.position(rider).x;
        assert_eq!(world.advance(0.1, 10), 10);
        assert!(world.position(rider).x > before + 0.065);
        assert!(world.velocity(platform).x.abs() < 0.0001);
        assert_eq!(world.body_by_id("rider"), rider);
        assert_eq!(world.joint_by_id("restraint"), joint);
    }
    let (walked, second) = render(
        &mut native,
        &mut interpreted,
        native_world.character_hits(handles[0][1]).len(),
    )?;
    assert!(walked == second && walked != moved);
    for (frame, (world, [_, rider, _])) in [&native, &interpreted]
        .into_iter()
        .zip(worlds.into_iter().zip(handles))
    {
        let (root, _, _) = frame.inspect_frame().ok_or("missing character frame")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing character viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing prepared character model".into());
        };
        let center = model
            .map_position("rider/suit", "", Point3D::default())
            .ok_or("missing rider mesh")?;
        let actual = world.position(rider);
        assert!((center.x - actual.x).abs() < 0.0002 && (center.y - actual.y).abs() < 0.0002);
        assert!(
            model
                .inspection_nodes()
                .iter()
                .any(|node| node.kind == "CharacterController3D")
        );
    }

    app.set_report_hits(false);
    dynamic.set("report-hits", Value::Bool(false))?;
    render(&mut native, &mut interpreted, 0)?;
    let count = app.get_hit_count();
    let interpreted_count = dynamic.get("hit-count")?;
    for (world, [_, rider, _]) in worlds.into_iter().zip(handles) {
        assert_eq!(world.advance(0.02, 2), 2);
        assert!(world.character_hits(rider).is_empty());
    }
    let (reporting_off, second) = render(&mut native, &mut interpreted, 0)?;
    assert!(reporting_off == second);
    assert_eq!(app.get_hit_count(), count);
    assert_eq!(dynamic.get("hit-count")?, interpreted_count);

    app.set_show_controller(false);
    dynamic.set("show-controller", Value::Bool(false))?;
    let (unloaded, second) = render(&mut native, &mut interpreted, 0)?;
    assert!(unloaded == second && unloaded != reporting_off);
    for (world, [platform, _, joint]) in worlds.into_iter().zip(handles) {
        assert_eq!(world.body_by_id("rider"), 0);
        assert_eq!(world.body_by_id("platform"), platform);
        assert_eq!(world.joint_by_id("restraint"), joint);
    }
    Ok(())
}

#[test]
fn declared_physics_transitions_keep_order_and_retire_with_loader_mounts() -> TestResult {
    use physics_transitions_ui::PhysicsTransitionsDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Point3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/physics_transitions.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&prepared.module)?
        .create("PhysicsTransitionsDemo")?;
    let app = PhysicsTransitionsDemo::new();
    let weak = app.as_weak();
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing physics transition demo")?;
    let native_world = app.get_world();
    let Value::PhysicsWorld3D(interpreted_world) = dynamic.get("world")? else {
        return Err("missing interpreted world".into());
    };
    let worlds = [&native_world, &interpreted_world];
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut render = |native: &mut PreviewScene, interpreted: &mut PreviewScene| -> TestResult<_> {
        Ok((
            native.render_animated(&mut gpu)?.to_vec(),
            interpreted.render_animated(&mut preview_gpu)?.to_vec(),
        ))
    };
    let sensors = |frame: &PreviewScene| {
        let Some((window, _, _)) = frame.inspect_frame() else {
            return 0;
        };
        let Some(view) = window
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
        else {
            return 0;
        };
        match view.properties.get("model") {
            Some(xrack_runtime::PropertyRef::SceneObjects(model)) => model
                .inspection_nodes()
                .iter()
                .filter(|node| node.kind == "Trigger3D")
                .count(),
            _ => 0,
        }
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let initial = loop {
        let (first, second) = render(&mut native, &mut interpreted)?;
        if sensors(&native) == 2 && sensors(&interpreted) == 2 {
            assert!(first == second);
            break first;
        }
        assert!(Instant::now() < deadline, "portals never mounted");
    };
    let assert_trace = |app: &PhysicsTransitionsDemo, trace: &str| -> TestResult {
        assert_eq!(app.get_trace(), trace);
        assert_eq!(dynamic.get("trace")?, Value::String(trace.into()));
        Ok(())
    };
    let assert_contacts = |app: &PhysicsTransitionsDemo, trace: &str| -> TestResult {
        assert_eq!(app.get_contacts(), trace);
        assert_eq!(dynamic.get("contacts")?, Value::String(trace.into()));
        Ok(())
    };
    let launch = || {
        for world in worlds {
            let body = world.body_by_id("payload");
            assert!(world.reset_body(body, Point3D::new(-1.6, 0.0, 0.0), Vector3D::default()));
            assert!(world.set_linear_velocity(body, Vector3D::new(8.0, 0.0, 0.0)));
        }
    };
    let advance = |seconds, steps| {
        for world in worlds {
            assert_eq!(world.advance(seconds, steps), steps);
        }
    };

    launch();
    advance(0.2, 20);
    advance(0.2, 20);
    assert_trace(&app, "")?;
    let (passed, second) = render(&mut native, &mut interpreted)?;
    assert!(passed == second && passed != initial);
    assert_trace(&app, "LELXRERX")?;
    assert_eq!(app.get_last_payload(), native_world.body_by_id("payload"));
    assert_eq!(
        dynamic.get("last-payload")?,
        Value::Int(interpreted_world.body_by_id("payload"))
    );
    render(&mut native, &mut interpreted)?;
    assert_trace(&app, "LELXRERX")?;

    // Retire the left receiver while its entering event is still queued.
    launch();
    advance(0.14, 14);
    app.set_left_active(false);
    dynamic.set("left-active", Value::Bool(false))?;
    render(&mut native, &mut interpreted)?;
    assert_eq!(sensors(&native), 1);
    assert_eq!(sensors(&interpreted), 1);
    assert_trace(&app, "LELXRERX")?;
    advance(0.26, 26);
    render(&mut native, &mut interpreted)?;
    assert_trace(&app, "LELXRERXRERX")?;

    // A callback can invalidate the scene before the next transition is delivered.
    app.set_left_active(true);
    app.set_unload_on_enter(true);
    dynamic.set("left-active", Value::Bool(true))?;
    dynamic.set("unload-on-enter", Value::Bool(true))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while sensors(&native) != 2 || sensors(&interpreted) != 2 {
        assert!(Instant::now() < deadline, "left portal never remounted");
        render(&mut native, &mut interpreted)?;
    }
    launch();
    advance(0.4, 40);
    render(&mut native, &mut interpreted)?;
    assert_trace(&app, "LELXRERXRERXLERERX")?;
    assert!(!app.get_left_active());
    assert_eq!(dynamic.get("left-active")?, Value::Bool(false));
    assert_eq!(sensors(&native), 1);
    assert_eq!(sensors(&interpreted), 1);

    for world in worlds {
        let pad = world.body_by_id("pad");
        let weight = world.body_by_id("weight");
        assert!(world.set_contact_events(pad, true));
        assert!(world.set_contact_events(pad, false));
        assert!(world.set_linear_velocity(weight, Vector3D::new(0.0, -3.0, 0.0)));
    }
    advance(0.42, 42);
    for world in worlds {
        let pad = world.body_by_id("pad");
        let weight = world.body_by_id("weight");
        assert_eq!(
            world.contact_entered(pad),
            [weight],
            "weight pose={:?}",
            world.position(weight)
        );
    }
    assert_contacts(&app, "")?;
    render(&mut native, &mut interpreted)?;
    assert_contacts(&app, "E")?;
    assert_eq!(app.get_last_touch(), native_world.body_by_id("weight"));
    assert_eq!(
        dynamic.get("last-touch")?,
        Value::Int(interpreted_world.body_by_id("weight"))
    );
    for world in worlds {
        let weight = world.body_by_id("weight");
        assert!(world.reset_body(weight, Point3D::new(2.25, 0.5, 1.0), Vector3D::default()));
    }
    advance(0.04, 4);
    let (released, second) = render(&mut native, &mut interpreted)?;
    assert!(released == second);
    assert_contacts(&app, "EX")?;
    Ok(())
}

#[test]
fn path_followers_move_render_and_preserve_authored_pose_on_cycles() -> TestResult {
    use path_followers_ui::PathFollowersDemo;
    use xrack_runtime::{Point3D, Vector3D};

    const SOURCE: &str = "examples/puzzle3d/path_followers.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance =
        xrack_interpreter::Program::from_module(&module.module)?.create("PathFollowersDemo")?;
    let mut app = PathFollowersDemo::new();
    let mut native = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing path demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = |app: &mut PreviewScene,
                    live: &mut PreviewScene,
                    expected: [f64; 3],
                    expected_nose: [f64; 3]|
     -> TestResult<Vec<u8>> {
        let image = app.render(&mut gpu)?.to_vec();
        assert!(
            image == live.render(&mut preview_gpu)?,
            "path frames differ"
        );
        for scene in [&*app, &*live] {
            let (root, _, _) = scene.inspect_frame().ok_or("missing staged path scene")?;
            let view = root
                .children
                .iter()
                .find(|node| node.element_id() == Some("view"))
                .ok_or("missing path viewport")?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                view.properties.get("model")
            else {
                return Err("missing prepared paths".into());
            };
            let rail = model.named_row("bay/rail").ok_or("missing named path")?;
            let reference = model.node_reference(rail);
            assert!(!reference.is_empty());
            assert_eq!(model.path_length(&reference), 6.0);
            assert_eq!(
                model.path_position(&reference, 0.5),
                Some(Point3D::new(1.0, -1.0, 0.0))
            );
            for (name, expected) in [("body", expected), ("nose", expected_nose)] {
                let pose = model
                    .map_position(&format!("bay/runner/{name}"), "", Point3D::default())
                    .ok_or("missing follower object")?;
                for (actual, expected) in [pose.x, pose.y, pose.z].into_iter().zip(expected) {
                    assert!((actual - expected).abs() < 1e-5, "{name}: {pose:?}");
                }
            }
        }
        Ok(image)
    };
    let queries = |app: &mut PathFollowersDemo, distance, position, tangent| -> TestResult {
        assert_eq!(app.get_route_length(), distance);
        assert_eq!(app.get_sampled_position(), position);
        assert_eq!(app.get_sampled_tangent(), tangent);
        assert_eq!(instance.get("route-length")?, Value::Float(distance));
        assert_eq!(instance.get("sampled-position")?, Value::Point3D(position));
        assert_eq!(instance.get("sampled-tangent")?, Value::Vector3D(tangent));
        Ok(())
    };
    let start = draw(
        &mut native,
        &mut interpreted,
        [-2.0, -1.0, 0.12],
        [-1.72, -1.0, 0.12],
    )?;
    queries(
        &mut app,
        6.0,
        Point3D::new(-2.0, -1.0, 0.0),
        Vector3D::new(1.0, 0.0, 0.0),
    )?;
    app.set_guide(false);
    instance.set("guide", Value::Bool(false))?;
    let no_guide = draw(
        &mut native,
        &mut interpreted,
        [-2.0, -1.0, 0.12],
        [-1.72, -1.0, 0.12],
    )?;
    let with_guide = xrack_assets::decode_png(&start)?;
    let without_guide = xrack_assets::decode_png(&no_guide)?;
    assert_eq!(with_guide.size, [448, 314]);
    assert_eq!(without_guide.size, with_guide.size);
    let viewport_bytes = 448 * 244 * 4;
    assert!(
        with_guide.rgba[..viewport_bytes] != without_guide.rgba[..viewport_bytes],
        "the guide must produce visible pixels inside the viewport",
    );

    let guide_has_authored_color = (185..194).any(|y| {
        (170..245).any(|x| {
            let offset = (y * 448 + x) * 4;
            with_guide.rgba[offset..offset + 3]
                .iter()
                .zip([102, 207, 246])
                .all(|(actual, expected)| actual.abs_diff(expected) <= 4)
        })
    });
    assert!(
        guide_has_authored_color,
        "path guide lost its unlit cyan color"
    );

    app.set_progress(0.5);
    instance.set("progress", Value::Float(0.5))?;
    let middle = draw(
        &mut native,
        &mut interpreted,
        [1.0, -1.0, 0.12],
        [1.28, -1.0, 0.12],
    )?;
    assert_ne!(middle, no_guide);
    queries(
        &mut app,
        6.0,
        Point3D::new(1.0, -1.0, 0.0),
        Vector3D::new(1.0, 0.0, 0.0),
    )?;
    app.set_progress(1.2);
    instance.set("progress", Value::Float(1.2))?;
    draw(
        &mut native,
        &mut interpreted,
        [2.0, 1.0, 0.12],
        [2.0, 1.28, 0.12],
    )?;

    queries(
        &mut app,
        6.0,
        Point3D::new(2.0, 1.0, 0.0),
        Vector3D::new(0.0, 1.0, 0.0),
    )?;
    app.set_route("bay/runner/self-rail".into());
    instance.set("route", Value::String("bay/runner/self-rail".into()))?;
    draw(
        &mut native,
        &mut interpreted,
        [0.0, 0.0, 0.12],
        [0.0, 0.0, -0.16],
    )?;
    app.set_route("missing".into());
    instance.set("route", Value::String("missing".into()))?;
    draw(
        &mut native,
        &mut interpreted,
        [0.0, 0.0, 0.12],
        [0.0, 0.0, -0.16],
    )?;
    queries(
        &mut app,
        0.0,
        Point3D::new(-99.0, -99.0, -99.0),
        Vector3D::default(),
    )?;

    app.set_route("rail".into());
    instance.set("route", Value::String("rail".into()))?;
    app.set_loop_route(true);
    instance.set("loop-route", Value::Bool(true))?;
    app.set_curved(true);
    instance.set("curved", Value::Bool(true))?;
    let curved = native.render(&mut gpu)?.to_vec();
    assert!(curved == interpreted.render(&mut preview_gpu)?);
    let length = app.get_route_length();
    assert!(length > 6.0 + 20.0_f64.sqrt(), "{length}");
    let position = app.get_sampled_position();
    let tangent = app.get_sampled_tangent();
    queries(&mut app, length, position, tangent)?;
    app.set_progress(0.2);
    instance.set("progress", Value::Float(0.2))?;
    let wrapped = native.render(&mut gpu)?.to_vec();
    assert!(wrapped == interpreted.render(&mut preview_gpu)?);
    assert_ne!(
        curved, wrapped,
        "the progress slider reflects the unwrapped input"
    );
    queries(&mut app, length, position, tangent)?;
    assert!(instance.take_error().is_none());
    Ok(())
}

#[test]
fn animation_player_pauses_seeks_wraps_and_crossfades_in_both_backends() -> TestResult {
    use animation_player_ui::AnimationPlayerDemo;
    use std::time::{Duration, Instant};

    const SOURCE: &str = "examples/puzzle3d/animation_player.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module.module, SOURCE, None)?;
    let live = program.create("AnimationPlayerDemo")?;
    let mut app = AnimationPlayerDemo::new();
    app.set_auto_clock(false);
    live.set("auto-clock", Value::Bool(false))?;
    let mut native = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing animation demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let render = |native: &mut PreviewScene,
                  interpreted: &mut PreviewScene,
                  gpu: &mut Renderer,
                  preview_gpu: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let frame = native.render(gpu)?.to_vec();
        assert!(
            frame == interpreted.render(preview_gpu)?,
            "clip player frames differ"
        );
        Ok(frame)
    };

    let check = |app: &mut AnimationPlayerDemo,
                 clip: &str,
                 time: f64,
                 playing: bool,
                 finishes: i64|
     -> TestResult {
        assert_eq!(app.get_active_clip(), clip);
        assert_eq!(app.get_time(), time);
        assert_eq!(app.get_playing(), playing);
        assert_eq!(app.get_finishes(), finishes);
        assert_eq!(live.get("active-clip")?, Value::String(clip.into()));
        assert_eq!(live.get("time")?, Value::Float(time));
        assert_eq!(live.get("playing")?, Value::Bool(playing));
        assert_eq!(live.get("finishes")?, Value::Int(finishes));
        Ok(())
    };
    let blend = |app: &mut AnimationPlayerDemo, clip: &str, time: f64, alpha: f64| -> TestResult {
        assert_eq!(app.get_target_clip(), clip);
        assert_eq!(app.get_target_time(), time);
        assert_eq!(app.get_blend(), alpha);
        assert_eq!(live.get("target-clip")?, Value::String(clip.into()));
        assert_eq!(live.get("target-time")?, Value::Float(time));
        assert_eq!(live.get("blend")?, Value::Float(alpha));
        Ok(())
    };
    let play = |app: &mut AnimationPlayerDemo, clip: &str, expected| -> TestResult {
        assert_eq!(app.invoke_play(clip.into()), expected);
        assert_eq!(
            live.invoke("play", &[Value::String(clip.into())])?,
            Some(Value::Bool(expected)),
        );
        Ok(())
    };
    let tick = |app: &mut AnimationPlayerDemo, seconds| -> TestResult {
        app.invoke_advance(seconds);
        live.invoke("advance", &[Value::Float(seconds)])?;
        Ok(())
    };
    let transition = |app: &mut AnimationPlayerDemo, clip: &str, seconds| -> TestResult {
        assert!(app.invoke_transition_to(clip.into(), seconds));
        assert_eq!(
            live.invoke(
                "transition-to",
                &[Value::String(clip.into()), Value::Float(seconds)]
            )?,
            Some(Value::Bool(true)),
        );
        Ok(())
    };
    let speed = |app: &mut AnimationPlayerDemo, rate| -> TestResult {
        app.set_rate(rate);
        live.set("rate", Value::Float(rate))?;
        Ok(())
    };

    assert_eq!(app.get_clips().len(), 5);
    play(&mut app, "", true)?;
    check(&mut app, "Slide", 0.0, true, 0)?;
    assert_eq!(app.get_duration(), 1.0);
    assert_eq!(live.get("duration")?, Value::Float(1.0));
    let start = render(&mut native, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    tick(&mut app, 0.25)?;
    check(&mut app, "Slide", 0.25, true, 0)?;
    let moving = render(&mut native, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    let viewport = |png: &[u8]| -> TestResult<Vec<u8>> {
        let raster = xrack_assets::decode_png(png)?;
        assert_eq!(raster.size, [496, 338]);
        Ok(raster.rgba[496 * 40 * 4..496 * 225 * 4].to_vec())
    };
    assert!(
        viewport(&start)? != viewport(&moving)?,
        "the glTF mesh did not move"
    );

    app.invoke_pause();
    live.invoke("pause", &[])?;
    tick(&mut app, 0.5)?;
    check(&mut app, "Slide", 0.25, false, 0)?;
    app.invoke_seek(0.75);
    live.invoke("seek", &[Value::Float(0.75)])?;
    check(&mut app, "Slide", 0.75, false, 0)?;
    app.invoke_resume();
    live.invoke("resume", &[])?;
    tick(&mut app, 0.5)?;
    tick(&mut app, 0.5)?;
    check(&mut app, "Slide", 1.0, false, 1)?;
    assert_eq!(app.get_last_finished(), "Slide");
    assert_eq!(live.get("last-finished")?, Value::String("Slide".into()));

    speed(&mut app, -2.0)?;
    play(&mut app, "Slide", true)?;
    check(&mut app, "Slide", 1.0, true, 1)?;
    tick(&mut app, 0.125)?;
    check(&mut app, "Slide", 0.75, true, 1)?;
    tick(&mut app, 0.5)?;
    check(&mut app, "Slide", 0.0, false, 2)?;
    app.set_looping(true);
    live.set("looping", Value::Bool(true))?;
    speed(&mut app, -1.0)?;
    play(&mut app, "Slide", true)?;
    tick(&mut app, 2.25)?;
    check(&mut app, "Slide", 0.75, true, 2)?;
    play(&mut app, "does-not-exist", false)?;
    check(&mut app, "Slide", 0.75, true, 2)?;

    speed(&mut app, 1.0)?;
    app.invoke_seek(0.25);
    live.invoke("seek", &[Value::Float(0.25)])?;
    transition(&mut app, "Turn", 0.5)?;
    blend(&mut app, "Turn", 0.0, 0.0)?;
    tick(&mut app, 0.125)?;
    check(&mut app, "Slide", 0.375, true, 2)?;
    blend(&mut app, "Turn", 0.125, 0.25)?;
    let fading = render(&mut native, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert!(viewport(&moving)? != viewport(&fading)?);

    app.invoke_pause();
    live.invoke("pause", &[])?;
    tick(&mut app, 1.0)?;
    blend(&mut app, "Turn", 0.125, 0.25)?;
    let restored_player = program.create("AnimationPlayerDemo")?;
    restored_player.restore_preview_state(&live)?;
    for name in [
        "active-clip",
        "time",
        "playing",
        "target-clip",
        "target-time",
        "blend",
    ] {
        assert_eq!(restored_player.get(name)?, live.get(name)?, "{name}");
    }
    let mut restored_native = AnimationPlayerDemo::new();
    restored_native.set_playback(app.get_playback());
    assert_eq!(restored_native.get_active_clip(), "Slide");
    assert_eq!(restored_native.get_time(), 0.375);
    assert!(!restored_native.get_playing());
    assert_eq!(restored_native.get_finishes(), 0);
    blend(&mut restored_native, "Turn", 0.125, 0.25)?;
    transition(&mut app, "Step", 0.5)?;
    transition(&mut app, "Curve", 0.5)?;
    tick(&mut app, 0.625)?;
    check(&mut app, "Turn", 0.75, true, 2)?;
    blend(&mut app, "Curve", 0.25, 0.5)?;
    tick(&mut app, 0.5)?;
    check(&mut app, "Curve", 0.75, true, 2)?;
    blend(&mut app, "", 0.0, 0.0)?;
    assert_eq!(app.get_duration(), 2.0);

    transition(&mut app, "Slide", 1.0)?;
    app.invoke_seek(0.25);
    live.invoke("seek", &[Value::Float(0.25)])?;
    check(&mut app, "Curve", 0.25, true, 2)?;
    blend(&mut app, "", 0.0, 0.0)?;
    app.invoke_stop();
    live.invoke("stop", &[])?;
    check(&mut app, "Curve", 0.0, false, 2)?;

    app.set_auto_clock(true);
    live.set("auto-clock", Value::Bool(true))?;
    play(&mut app, "Slide", true)?;
    let now = Instant::now();
    for now in [now, now + Duration::from_millis(250)] {
        native.advance_at(&mut gpu, now);
        interpreted.advance_at(&mut preview_gpu, now);
    }
    check(&mut app, "Slide", 0.25, true, 2)?;
    let animated = native.draw_prepared(&mut gpu)?.to_vec();
    assert!(animated == interpreted.draw_prepared(&mut preview_gpu)?);
    assert!(live.take_error().is_none());

    app.set_auto_clock(false);
    live.set("auto-clock", Value::Bool(false))?;
    app.set_use_loaded_asset(true);
    live.set("use-loaded-asset", Value::Bool(true))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        native.render(&mut gpu)?;
        interpreted.render(&mut preview_gpu)?;
        if app.get_loader_status() == "ready"
            && live.get("loader-status")? == Value::String("ready".into())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "both MeshLoader3D assets will become ready"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    // A loader can finish after the frame above was rendered.
    render(&mut native, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    play(&mut app, "Curve", true)?;
    tick(&mut app, 0.5)?;
    check(&mut app, "Curve", 0.5, true, 2)?;
    render(&mut native, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert!(live.take_error().is_none());
    Ok(())
}

#[test]
fn swept_paths_render_pick_and_reuse_geometry_in_both_backends() -> TestResult {
    use path_sweep_ui::PathSweepDemo;
    use xrack_runtime::Color;

    const SOURCE: &str = "examples/puzzle3d/path_sweep.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance =
        xrack_interpreter::Program::from_module(&module.module)?.create("PathSweepDemo")?;
    let mut app = PathSweepDemo::new();
    let mut native = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing sweep demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<(Vec<u8>, [u64; 2])> {
        let frame = native.render(&mut gpu)?.to_vec();
        assert!(
            frame == interpreted.render(&mut preview_gpu)?,
            "swept mesh frames differ"
        );
        Ok((
            frame,
            [gpu.scene_mesh_uploads(), preview_gpu.scene_mesh_uploads()],
        ))
    };
    let hit = |app: &mut PathSweepDemo, strip: bool, tube: bool| -> TestResult {
        let strip_edge = app.get_strip_edge();
        let tube_end = app.get_tube_end();
        assert_eq!(strip_edge.valid, strip);
        assert_eq!(tube_end.valid, tube);
        if strip {
            assert_eq!(strip_edge.object_id, "strip");
        }
        if tube {
            assert_eq!(tube_end.object_id, "tube");
            assert!((tube_end.position.x + 2.0).abs() < 1e-5, "{tube_end:?}");
        }
        assert_eq!(instance.get("strip-edge")?, Value::Hit3D(strip_edge));
        assert_eq!(instance.get("tube-end")?, Value::Hit3D(tube_end));
        Ok(())
    };
    let (start, uploads) = draw()?;
    hit(&mut app, true, true)?;
    let length = app.get_path_distance();
    assert!(length > 5.4);
    assert_eq!(instance.get("path-distance")?, Value::Float(length));

    app.set_progress(0.75);
    instance.set("progress", Value::Float(0.75))?;
    let (moved, stable_uploads) = draw()?;
    assert_ne!(start, moved);
    assert_eq!(
        stable_uploads, uploads,
        "moving the follower reuploaded the sweep"
    );

    app.set_strip_color(Color(0xa5e879ff));
    instance.set("strip-color", Value::Color(Color(0xa5e879ff)))?;
    let (recolored, stable_uploads) = draw()?;
    assert_ne!(recolored, moved);
    assert_eq!(
        stable_uploads, uploads,
        "changing the material reuploaded the sweep"
    );

    app.set_strip_width(0.2);
    instance.set("strip-width", Value::Float(0.2))?;
    let (narrow, updated_uploads) = draw()?;
    hit(&mut app, false, true)?;
    assert!(
        updated_uploads
            .into_iter()
            .zip(uploads)
            .all(|(after, before)| after > before)
    );

    app.set_capped(false);
    instance.set("capped", Value::Bool(false))?;
    let (open, _) = draw()?;
    hit(&mut app, false, false)?;
    let with_caps = xrack_assets::decode_png(&narrow)?;
    let without_caps = xrack_assets::decode_png(&open)?;
    assert_eq!(with_caps.size, [496, 334]);
    let viewport_bytes = 496 * 246 * 4;
    assert!(
        with_caps.rgba[..viewport_bytes] != without_caps.rgba[..viewport_bytes],
        "open tube must change the viewport pixels",
    );

    app.set_closed_tube(true);
    instance.set("closed-tube", Value::Bool(true))?;
    let (closed, _) = draw()?;
    assert_ne!(open, closed);

    app.set_strip_width(0.6);
    instance.set("strip-width", Value::Float(0.6))?;
    let (wide, _) = draw()?;
    assert_eq!(app.get_strip_edge().object_id, "strip");
    app.set_guide_only(true);
    instance.set("guide-only", Value::Bool(true))?;
    let (guide, _) = draw()?;
    assert_ne!(wide, guide);
    assert!(!app.get_strip_edge().valid);
    assert_eq!(app.get_path_distance(), length);
    assert_eq!(instance.get("path-distance")?, Value::Float(length));
    assert!(instance.take_error().is_none());
    Ok(())
}

#[test]
fn editor_pose_projection_matches_between_aot_and_interpreter() -> TestResult {
    use transform_handles_ui::TransformHandlesDemo;
    use xrack_runtime::scene3d::inspect_scene_transform;

    const SOURCE: &str = "examples/puzzle3d/transform_handles.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance =
        xrack_interpreter::Program::from_module(&module.module)?.create("TransformHandlesDemo")?;
    let mut native = PreviewScene::new(Box::new(TransformHandlesDemo::new()));
    let mut interpreted = PreviewScene::new(Box::new(instance));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    assert!(native.render(&mut gpu)? == interpreted.render(&mut preview_gpu)?);
    let selection = |scene: &PreviewScene| -> TestResult<_> {
        let (root, _, _) = scene.inspect_frame().ok_or("missing rendered scene")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing editor viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing editor model".into());
        };
        let row = model
            .named_row("carrier/body")
            .ok_or("missing editable body")?;
        let gizmo = inspect_scene_transform(view, [520.0, 282.0], u32::try_from(row)?)
            .ok_or("missing projected gizmo")?;
        let pivot = model
            .map_position("carrier/body/pin", "", xrack_runtime::Point3D::default())
            .ok_or("missing pivot marker")?;
        let input = xrack_runtime::scene3d::SceneInputView::for_view(view, [520.0, 282.0])
            .ok_or("missing viewport camera")?;
        let projected = input.camera.project(pivot).point;
        assert!((gizmo.origin.x.0 - projected.x.0).abs() < 1e-4);
        assert!((gizmo.origin.y.0 - projected.y.0).abs() < 1e-4);
        assert!(gizmo.quaternion_rotation);
        Ok(gizmo)
    };
    let a = selection(&native)?;
    let b = selection(&interpreted)?;
    assert_eq!(a.origin, b.origin);
    assert_eq!(a.yaw_horizontal, b.yaw_horizontal);
    for (u, v) in a.rotation_axes.into_iter().zip(b.rotation_axes) {
        assert_eq!(u.screen_delta, v.screen_delta);
        assert_eq!(u.perspective, v.perspective);
    }
    Ok(())
}

#[test]
fn projected_decals_clip_texture_and_capture_the_same_surface_in_both_backends() -> TestResult {
    use decals_ui::DecalDemo;
    use xrack_runtime::Color;

    const SOURCE: &str = "examples/puzzle3d/decals.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let instance = xrack_interpreter::Program::from_module(&module.module)?.create("DecalDemo")?;
    let mut app = DecalDemo::new();
    let mut native = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing decal demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<([[u8; 3]; 4], [u64; 2])> {
        let frame = native.render(&mut gpu)?;
        assert!(
            frame == interpreted.render(&mut preview_gpu)?,
            "decal frames differ"
        );
        let image = xrack_assets::decode_png(frame)?;
        assert_eq!(image.size, [480, 342]);
        let colors = [(176, 112), (304, 112), (176, 152), (304, 152)].map(|(x, y)| {
            let i = (y * 480 + x) * 4;
            [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
        });
        Ok((
            colors,
            [gpu.scene_mesh_uploads(), preview_gpu.scene_mesh_uploads()],
        ))
    };
    let close = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 4),
            "{actual:?} vs {expected:?}"
        );
    };
    let gold = [252, 191, 85];
    let cyan = [104, 217, 252];
    let flat = [48, 68, 95];
    let ramp = [64, 87, 119];
    let (base, uploads) = draw()?;
    for (actual, expected) in base.into_iter().zip([gold, cyan, gold, ramp]) {
        close(actual, expected);
    }
    let hit = app.get_road_hit();
    assert!(hit.valid);
    assert_eq!(hit.object_id, "flat");
    assert_eq!(instance.get("road-hit")?, Value::Hit3D(hit));

    app.set_ramp_only(true);
    instance.set("ramp-only", Value::Bool(true))?;
    let (targeted, _) = draw()?;
    for (actual, expected) in targeted.into_iter().zip([flat, cyan, flat, ramp]) {
        close(actual, expected);
    }
    app.set_ramp_only(false);
    instance.set("ramp-only", Value::Bool(false))?;
    app.set_strict_angle(true);
    instance.set("strict-angle", Value::Bool(true))?;
    let (filtered, _) = draw()?;
    for (actual, expected) in filtered.into_iter().zip([gold, ramp, gold, ramp]) {
        close(actual, expected);
    }

    app.set_strict_angle(false);
    instance.set("strict-angle", Value::Bool(false))?;
    app.set_use_capture(true);
    instance.set("use-capture", Value::Bool(true))?;
    let (captured, _) = draw()?;
    for (actual, expected) in captured.into_iter().zip(base) {
        close(actual, expected);
    }
    app.set_use_capture(false);
    instance.set("use-capture", Value::Bool(false))?;
    let (_, before_color) = draw()?;
    app.set_texture_enabled(false);
    instance.set("texture-enabled", Value::Bool(false))?;
    app.set_mark_color(Color(0xe989a8ff));
    instance.set("mark-color", Value::Color(Color(0xe989a8ff)))?;
    let (colored, colored_uploads) = draw()?;
    for color in colored {
        close(color, [233, 137, 168]);
    }
    assert_eq!(
        colored_uploads, before_color,
        "a tint change reuploaded the projected mesh"
    );
    assert!(
        colored_uploads
            .into_iter()
            .zip(uploads)
            .all(|(now, initial)| now >= initial)
    );

    app.set_mark_x(1.1);
    instance.set("mark-x", Value::Float(1.1))?;
    let (moved, _) = draw()?;
    close(moved[0], flat);
    close(moved[1], [233, 137, 168]);
    assert!(instance.take_error().is_none());
    Ok(())
}

#[test]
fn planar_reflections_project_and_clip_the_same_surfaces_in_both_backends() -> TestResult {
    use planar_reflections_ui::PlanarReflectionDemo;
    use xrack_runtime::{Point3D, scene3d::SceneCamera};

    const SOURCE: &str = "examples/puzzle3d/planar_reflections.xr";
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module.module, SOURCE, None)?;
    let instance = program.create("PlanarReflectionDemo")?;
    let mut app = PlanarReflectionDemo::new();
    let mut native = PreviewScene::new(Box::new(
        app.as_weak().upgrade().ok_or("missing mirror demo")?,
    ));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<(xrack_assets::Raster, SceneCamera)> {
        let frame = native.render(&mut gpu)?;
        assert!(
            frame == interpreted.render(&mut preview_gpu)?,
            "reflective frames differ"
        );
        let image = xrack_assets::decode_png(frame)?;
        assert_eq!(image.size, [496, 338]);

        let (root, _, _) = native.inspect_frame().ok_or("missing mirror scene")?;
        let view = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("view"))
            .ok_or("missing mirror viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) =
            view.properties.get("scene-captures")
        else {
            return Err("missing reflection capture".into());
        };
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing reflection scene model".into());
        };
        let size = [496.0, 268.0];
        let viewer = SceneCamera::for_view(view, size).ok_or("missing viewing camera")?;
        let reflected = captures
            .get("mirror-color")
            .ok_or("missing mirror color")?
            .camera_for_view(Some(model), Some(viewer), view, "mirror-color", size)
            .ok_or("invalid reflection")?;
        assert_ne!(reflected.reverses_winding(), viewer.reverses_winding());
        Ok((image, reflected))
    };
    let color_at = |image: &xrack_assets::Raster, camera: SceneCamera, point: Point3D| {
        let pixel = camera.project(point).point;
        let x = pixel.x.0.round() as usize;
        let y = pixel.y.0.round() as usize;
        assert!(x < 496 && y < 268, "{pixel:?}");
        let offset = (y * 496 + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let warm = Point3D::new(1.35, 0.14, 1.1);
    let behind = Point3D::new(-0.48, 0.3, -0.9);
    let close = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 5),
            "{actual:?} vs {expected:?}"
        );
    };

    let (mirror, camera) = draw()?;
    assert!(camera.project(warm).inside);
    assert!(!camera.project(behind).inside);
    close(color_at(&mirror, camera, warm), [245, 170, 89]);
    app.set_show_reflection(false);
    instance.set("show-reflection", Value::Bool(false))?;
    let (dull, camera) = draw()?;
    close(color_at(&dull, camera, warm), [36, 55, 77]);

    app.set_show_capture(true);
    instance.set("show-capture", Value::Bool(true))?;
    let (captured, camera) = draw()?;
    close(color_at(&captured, camera, warm), [245, 170, 89]);
    close(color_at(&captured, camera, behind), [28, 49, 71]);

    app.set_show_capture(false);
    instance.set("show-capture", Value::Bool(false))?;
    app.set_show_reflection(true);
    instance.set("show-reflection", Value::Bool(true))?;
    app.set_eye_x(0.55);
    instance.set("eye-x", Value::Float(0.55))?;
    let (moved, camera) = draw()?;
    close(color_at(&moved, camera, warm), [245, 170, 89]);
    assert!(mirror.rgba != moved.rgba);

    app.set_tilt_mirror(true);
    instance.set("tilt-mirror", Value::Bool(true))?;
    let (tilted, camera) = draw()?;
    close(color_at(&tilted, camera, warm), [245, 170, 89]);
    assert!(tilted.rgba != moved.rgba);
    assert!(instance.take_error().is_none());
    Ok(())
}
