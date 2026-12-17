use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
#[test]
fn scene_editor_renders_both_views() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("studio-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&path, &[])?;
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let a = scene.render(&mut renderer)?.to_vec();
    let (mut editor, _road_scope) = studio::open(&path, &[])?;
    editor.invoke_action("flat".into());
    editor.invoke_send("select".into(), 1., 0., 0., 0.);
    editor.invoke_action("road".into());
    editor.invoke_send("select".into(), 4., 0., 0., 0.);
    assert!(!editor.get_lane_lines().is_empty());
    let road_weak = editor.as_weak();
    let mut road_scene = PreviewScene::new(Box::new(editor));
    let roads = road_scene.render(&mut renderer)?.to_vec();
    assert_ne!(a, roads);
    let mut editor = road_weak.upgrade().ok_or("road view released")?;
    editor.invoke_action("undo".into());
    editor.invoke_action("districts".into());
    assert!(editor.get_lane_lines().is_empty() && editor.get_cell_lines().is_empty());
    drop(editor);
    weak.upgrade().ok_or("released")?.set_preview(true);
    let b = scene.render(&mut renderer)?.to_vec();
    assert_ne!(a, b);
    let mut ui = weak.upgrade().ok_or("released")?;
    ui.invoke_action("model".into());
    ui.invoke_action("properties".into());
    for _ in 0..2 {
        ui.invoke_send("adjust".into(), 1., 1., 0., 0.);
    }
    ui.invoke_send("adjust".into(), 2., 1., 0., 0.);
    ui.invoke_action("colliders".into());
    ui.invoke_send("component".into(), 1., 0., 0., 0.);
    ui.invoke_send("tool".into(), 1., 0., 0., 0.);
    ui.invoke_send("adjust".into(), 0., 1., 0., 0.);
    ui.invoke_send("adjust".into(), 0., 1., 0., 0.);
    let tools = scene.render(&mut renderer)?.to_vec();
    assert_eq!(ui.get_points()[0].yaw, 30.);
    assert!(ui.get_colliders());
    ui.invoke_send("component".into(), 1., 0., 0., 0.);
    ui.invoke_action("toggle-component".into());
    for _ in 0..4 {
        ui.invoke_send("adjust".into(), 1., 1., 0., 0.);
    }
    ui.invoke_action("play".into());
    ui.invoke_action("step".into());
    assert!(ui.get_playing() && ui.get_paused());
    let c = scene.render(&mut renderer)?.to_vec();
    assert_ne!(b, c);
    ui.invoke_action("pause".into());
    ui.set_player(true);
    let d = scene.render(&mut renderer)?.to_vec();
    assert_ne!(c, d);
    ui.set_player(false);
    ui.invoke_action("stop".into());
    ui.invoke_send("tool".into(), 0., 0., 0., 0.);
    ui.invoke_action("colliders".into());
    ui.invoke_send("select".into(), 11., 0., 0., 0.);
    ui.invoke_send("component".into(), 1., 0., 0., 0.);
    assert!(ui.get_patrol());
    ui.invoke_action("waypoint".into());
    for [x, z] in [
        [194., 181.],
        [305., 181.],
        [378., 255.],
        [323., 344.],
        [157., 344.],
    ] {
        ui.invoke_send("canvas".into(), x, z, x, z);
    }
    ui.invoke_action("waypoint".into());
    assert_eq!(ui.get_knots().len(), 5);
    let waypoint = scene.render(&mut renderer)?.to_vec();
    ui.invoke_send("field-page".into(), 1., 0., 0., 0.);
    ui.invoke_send("adjust".into(), 1., 1., 0., 0.);
    let patrol = scene.render(&mut renderer)?.to_vec();
    assert_ne!(waypoint, patrol);
    let map =
        std::path::PathBuf::from(std::env::var_os("XRACK_TEST_MAP").ok_or("missing patrol map")?);
    let model =
        std::path::PathBuf::from(std::env::var_os("XRACK_TEST_MODEL").ok_or("missing model")?);
    let (mut demo, _scope) = studio::open(&map, &[model])?;
    demo.invoke_action("model".into());
    demo.invoke_send("select".into(), 11., 0., 0., 0.);
    demo.invoke_action("properties".into());
    demo.invoke_send("component".into(), 3., 0., 0., 0.);
    assert_eq!(demo.get_points().iter().filter(|p| p.file).count(), 2);
    assert_eq!(demo.get_knots().len(), 5);
    let start = demo.get_points()[10].clone();
    let follower = demo.get_points()[11].clone();
    let weak = demo.as_weak();
    let mut sample = PreviewScene::new(Box::new(demo));
    let route = sample.render(&mut renderer)?.to_vec();
    let mut demo = weak.upgrade().ok_or("missing sample scene")?;
    demo.invoke_action("play".into());
    demo.set_player(true);
    for _ in 0..15 {
        demo.invoke_action("tick".into());
    }
    assert_eq!(demo.get_points()[11].x, follower.x);
    for _ in 15..50 {
        demo.invoke_action("tick".into());
    }
    assert!(demo.get_points()[11].x > follower.x);
    let moved = demo.get_points()[10].clone();
    assert!(((moved.x - start.x).hypot(moved.z - start.z) - 4.).abs() < 1e-6);
    let running = sample.render(&mut renderer)?.to_vec();
    demo.set_player(false);
    demo.invoke_action("live".into());
    demo.invoke_action("catalog".into());
    demo.invoke_send("adjust".into(), 1., 1., 0., 0.);
    assert!(demo.get_live() && demo.get_paused());
    assert_eq!(demo.get_fields()[1].value, "5");
    let live = sample.render(&mut renderer)?.to_vec();
    assert_ne!(running, live);
    demo.invoke_send("select".into(), 12., 0., 0., 0.);
    demo.invoke_send("component".into(), 1., 0., 0., 0.);
    assert_eq!(demo.get_fields()[0].value, "delay");
    let behavior = sample.render(&mut renderer)?.to_vec();
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/sample-behavior.png"), behavior)?;
        std::fs::write(format!("{dir}/sample-live.png"), live)?;
        std::fs::write(format!("{dir}/sample-editor.png"), route)?;
        std::fs::write(format!("{dir}/sample-player.png"), running)?;
        std::fs::write(format!("{dir}/studio-waypoint.png"), waypoint)?;
        std::fs::write(format!("{dir}/studio-patrol.png"), patrol)?;
        std::fs::write(format!("{dir}/studio-2d.png"), a)?;
        std::fs::write(format!("{dir}/studio-roads.png"), roads)?;
        std::fs::write(format!("{dir}/studio-3d.png"), b)?;
        std::fs::write(format!("{dir}/studio-tools.png"), tools)?;
        std::fs::write(format!("{dir}/studio-play.png"), c)?;
        std::fs::write(format!("{dir}/studio-player.png"), d)?;
    }
    Ok(())
}

#[test]
fn arena_renders_graph_clips_and_profile_from_the_running_world()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("arena-preview-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    ui.invoke_action("model".into());
    let weak = ui.as_weak();
    let mut scene = PreviewScene::new(Box::new(ui));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = weak.upgrade().ok_or("released")?;
    let mut record = |name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let image = scene.render(&mut renderer)?.to_vec();
        renderer.poll_viewport_gpu_timing();
        if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{dir}/arena-{name}.png"), &image)?;
        }
        Ok(image)
    };
    assert!(app.get_scene_label().starts_with("arena"));
    let level = record("level")?;
    app.invoke_preferences("save".into(), 0);
    app.invoke_preferences("mark".into(), 0);
    app.invoke_toggle_quad();
    app.invoke_preferences("save".into(), 1);
    assert_eq!(app.get_projections().len(), 3);
    let mosaic = record("quad")?;
    assert_ne!(mosaic, level);
    let pixels = xrack_assets::decode_png(&mosaic)?;
    for (x, y) in [(240usize, 130usize), (600, 130), (240, 370), (600, 370)] {
        let mut colors = std::collections::BTreeSet::new();
        for sy in (y + 35..y + 225).step_by(3) {
            for sx in (x + 10..x + 350).step_by(3) {
                let start = (sy * pixels.size[0] as usize + sx) * 4;
                colors.insert(&pixels.rgba[start..start + 3]);
            }
        }
        assert!(
            colors.len() > 16,
            "empty scene in quadrant at {x}, {y}: {}",
            colors.len()
        );
    }
    app.invoke_toggle_quad();
    app.invoke_pin_content(true);
    app.invoke_preferences("save".into(), 2);
    assert!(app.get_shelf());
    assert_ne!(record("shelf")?, level);
    app.invoke_pin_content(false);
    app.set_layout_menu(true);
    assert!(app.get_profiles().iter().all(|p| p.chosen));
    assert_ne!(record("layouts")?, level);
    app.set_layout_menu(false);
    app.set_hub(true);
    assert_ne!(level, record("files")?);
    app.set_hub(false);
    app.invoke_open_drawer();
    assert!(app.get_drawer() && app.get_content_items().len() >= 7);
    app.invoke_preferences("star".into(), app.get_content_key());
    assert!(app.get_starred());
    let drawer = record("drawer")?;
    assert_ne!(level, drawer);
    app.invoke_action("references".into());
    assert!(app.get_viewing_references() && app.get_usage_rows().len() >= 2);
    assert_ne!(drawer, record("references")?);
    app.invoke_open_drawer();
    app.invoke_toggle_immersive();
    assert!(app.get_immersive());
    assert_ne!(level, record("immersive")?);
    app.invoke_toggle_immersive();
    app.invoke_send("panel".into(), 1., 0., 0., 0.);
    app.invoke_send("browse-asset".into(), 1., 0., 0., 0.);
    assert!(
        app.get_asset_details().contains("Travel"),
        "{}",
        app.get_asset_details()
    );
    record("project")?;
    app.invoke_action("close-panel".into());
    app.invoke_send("tool".into(), 3., 0., 0., 0.);
    app.invoke_send("canvas".into(), 302., 244., 240., 185.);
    app.invoke_send("tool".into(), 0., 0., 0., 0.);
    app.invoke_send("zoom".into(), 1., 0., 0., 0.);
    let camera_frame = record("camera")?;
    app.invoke_preferences("mark".into(), 1);
    app.invoke_movie("open".into());
    app.invoke_movie("record".into());
    for (frame, delta) in [(90., 74.), (180., -155.), (270., 100.)] {
        app.invoke_seek_track(frame);
        app.invoke_nav("truck".into(), 0, delta, 0., 0., 0.);
        app.invoke_movie("record".into());
    }
    assert_eq!(app.get_track_keys(), vec![0, 90, 180, 270]);
    assert_ne!(camera_frame, record("sequence")?);
    app.invoke_movie("restore".into());
    app.invoke_preferences("restore".into(), 1);
    assert!(app.get_quad());
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::copy(
            root.join(".xrack-recovery.layout"),
            std::path::Path::new(&dir).join("arena.layout"),
        )?;
    }
    app.invoke_preferences("restore".into(), 0);
    assert!(!app.get_quad());
    app.invoke_toggle_landscape();
    app.set_brush_radius(6);
    app.set_ground_tool(7);
    app.invoke_send("paint-ground".into(), 182., 234., 509., 293.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.set_ground_tool(0);
    app.invoke_send("paint-ground".into(), 211., 160., 391., 142.);
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_ne!(camera_frame, record("landscape")?);
    app.invoke_action("undo".into());
    app.invoke_action("undo".into());
    app.invoke_toggle_landscape();
    assert!(!app.get_dirty());
    app.invoke_action("camera-reset".into());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    app.invoke_send("panel".into(), 2., 0., 0., 0.);
    app.invoke_action("graph-open".into());
    app.invoke_action("graph-enable".into());
    assert!(app.get_graph_attached(), "{}", app.get_notice());
    let pixels = xrack_assets::decode_png(&record("decision-graph")?)?;
    for (x, y) in [
        (430usize, 325usize),
        (430, 367),
        (430, 412),
        (646, 276),
        (646, 358),
        (646, 440),
    ] {
        let colored = (y - 14..=y + 14).any(|row| {
            let offset = (row * pixels.size[0] as usize + x) * 4;
            let rgba = &pixels.rgba[offset..offset + 4];
            rgba[1] > 100 && rgba[2] > 100 && rgba[1] > rgba[0]
        });
        assert!(colored, "missing graph wire near {x}, {y}");
    }
    app.invoke_action("animation-view".into());
    app.invoke_action("graph-open".into());
    app.invoke_action("graph-enable".into());
    assert!(app.get_graph_attached(), "{}", app.get_notice());
    app.invoke_action("graph-wire".into());
    record("state-graph")?;
    app.invoke_action("close-panel".into());
    app.invoke_action("undo".into());
    app.invoke_action("undo".into());
    app.invoke_action("play".into());
    assert!(app.get_has_skill());
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    for _ in 0..10 {
        app.invoke_action("tick".into());
    }
    let before = record("before")?;
    assert!(
        app.get_view_sample().valid,
        "viewport did not publish sample revision {} (preview {})",
        app.get_sample_revision(),
        app.get_preview()
    );
    app.invoke_action("cast".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    for _ in 0..3 {
        app.invoke_action("tick".into());
    }
    let points = app.get_points();
    assert!(points[1].health < 1.);
    assert_eq!(points[0].target_clip, "Cast");
    assert!(points[0].guard >= 15);
    assert!(points[0].blend > 0. && points[0].blend < 1.);
    assert_eq!(points[1].target_clip, "Hurt");
    assert_ne!(before, record("game")?);
    app.invoke_send("panel".into(), 2., 0., 0., 0.);
    assert_eq!(app.get_rules().len(), 3);
    assert!(app.get_rules()[2].running);
    record("tree")?;
    app.invoke_action("animation-view".into());
    assert_eq!(app.get_pose(), "Hurt");
    record("motion")?;
    app.invoke_send("panel".into(), 3., 0., 0., 0.);
    app.invoke_action("step".into());
    assert!(
        app.get_timings().contains("logic.decide"),
        "{}",
        app.get_timings()
    );
    assert!(
        app.get_event_log().contains("Damage"),
        "{}",
        app.get_event_log()
    );
    assert!(app.get_graphics_info().contains("绘制"));
    assert!(app.get_frame_info().contains("模拟"));
    assert!(app.get_frame_info().contains("网络收发"));
    record("systems")?;
    app.invoke_action("render-graph".into());
    app.invoke_send("render-node".into(), 7., 0., 0., 0.);
    assert_eq!(app.get_panel(), 7, "{}", app.get_notice());
    assert!(app.get_graph_info().contains("覆盖率遮罩"));
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|v| v.title == "画布与文字" && !v.tag.ends_with(" 0 次"))
    );
    record("render-graph")?;
    app.invoke_action("close-panel".into());
    app.set_player(true);
    record("player")?;
    app.invoke_send("scene-change".into(), 1., 0., 0., 0.);
    assert!(app.get_scene_label().starts_with("scene"));
    assert!(!app.get_has_skill());
    assert_eq!(app.get_recent(), "");
    std::fs::remove_dir_all(root)?;
    Ok(())
}
