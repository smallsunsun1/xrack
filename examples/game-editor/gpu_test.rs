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
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    assert!(app.get_finish().valid, "{}", app.get_notice());
    let swatch = record("surface")?;
    app.invoke_preferences("tabs".into(), 0);
    assert!(app.get_tabbed());
    app.invoke_dock(3, 0, 1.);
    assert_eq!(app.get_left_active(), 3);
    app.invoke_action("close-panel".into());
    assert_ne!(record("docked")?, level);
    let portable = root.join("export.xrgame");
    let source = app.get_program_text();
    app.invoke_request_file("export-as".into(), portable.to_string_lossy().into_owned());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(!portable.join(".xrack-recovery.layout").exists());
    app.invoke_dock(0, -1, 0.);
    app.invoke_action("graph-material".into());
    let texture = xrack_assets::decode_png(&swatch)?;
    let colors_in = |img: &xrack_assets::Raster,
                     range_x: std::ops::Range<usize>,
                     range_y: std::ops::Range<usize>| {
        let (mut gold, mut blue) = (0usize, 0usize);
        for y in range_y {
            for x in range_x.clone() {
                let i = (y * img.size[0] as usize + x) * 4;
                let (r, b) = (img.rgba[i], img.rgba[i + 2]);
                gold += usize::from(r > b.saturating_add(52));
                blue += usize::from(b > r.saturating_add(52));
            }
        }
        (gold, blue)
    };
    let (gold, blue) = colors_in(&texture, 259..446, 265..450);
    assert!(
        gold > 200 && blue > 200,
        "missing procedural pattern {gold} / {blue}"
    );
    app.set_show_program(true);
    assert_ne!(record("shader")?, swatch);
    app.set_show_program(false);
    app.invoke_action("close-panel".into());
    let painted = record("surface-scene")?;
    assert!(app.get_points()[0].surface.valid);
    let [mx, my] = [
        app.get_points()[0].screen_x as usize + 240,
        app.get_points()[0].screen_y as usize + 130,
    ];
    let before = xrack_assets::decode_png(&level)?;
    let after = xrack_assets::decode_png(&painted)?;
    let (scene_gold, scene_blue) = colors_in(&after, mx - 36..mx + 36, my - 46..my + 24);
    assert!(
        scene_gold > 6 && scene_blue > 6,
        "missing pattern in level {scene_gold} / {scene_blue}"
    );
    let mut changed = 0;
    for y in my - 46..my + 24 {
        for x in mx - 36..mx + 36 {
            let i = (y * before.size[0] as usize + x) * 4;
            if before.rgba[i..i + 3] != after.rgba[i..i + 3] {
                changed += 1;
            }
        }
    }
    assert!(
        changed > 80,
        "material did not change the object: {changed}"
    );
    app.invoke_preferences("tabs".into(), 0);
    app.invoke_action("undo".into());
    assert!(!app.get_finish().valid && !app.get_dirty());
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
    app.invoke_preferences("restore".into(), 0);
    app.invoke_preferences("tabs".into(), 0);
    app.invoke_dock(3, 0, 1.);
    app.invoke_preferences("save".into(), 2);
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
    // The player rebuilds its own WGSL from the exported graph, with no
    // references to the editor window or the live preview material.
    let (mut player, _player_scope) = studio::open_project(&portable, true)?;
    player.set_player(true);
    assert_eq!(player.get_program_text(), source);
    assert!(player.get_points()[0].surface.valid);
    let marker = player.get_points()[0].clone();
    let mut launched = PreviewScene::new(Box::new(player));
    let play_frame = launched.render(&mut renderer)?.to_vec();
    let image = xrack_assets::decode_png(&play_frame)?;
    let scale = (image.size[0] as f64 / 720.).min(image.size[1] as f64 / 480.);
    let cx = (image.size[0] as f64 * 0.5 + (marker.screen_x - 360.) * scale) as usize;
    let cy = (image.size[1] as f64 * 0.5 + (marker.screen_y - 240.) * scale) as usize;
    let (gold, blue) = colors_in(&image, cx - 55..cx + 55, cy - 65..cy + 15);
    assert!(
        gold > 8 && blue > 8,
        "missing material in player {gold} / {blue}"
    );
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        let target = std::path::Path::new(&dir).join("Arena.xrgame");
        if !target.exists() {
            // Captures can live on a volume other than the test temp directory.
            let (mut saved, _scope) = studio::open_project(&portable, false)?;
            saved.invoke_request_file("export-as".into(), target.to_string_lossy().into_owned());
            assert!(!saved.get_failed(), "{}", saved.get_notice());
        }
        std::fs::write(format!("{dir}/arena-surface-player.png"), play_frame)?;
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn vegetation_is_instanced_in_editor_and_player_views() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("groves-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = weak.upgrade().ok_or("no editor")?;
    let mut shot = |key: &str| -> Result<_, Box<dyn std::error::Error>> {
        let bytes = scene.render(&mut renderer)?.to_vec();
        if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{dir}/arena-{key}.png"), &bytes)?;
        }
        Ok(xrack_assets::decode_png(&bytes)?)
    };
    let blank = shot("grove-before")?;
    paint_demo(&mut app);
    assert!(app.get_plant_count() > 100, "{}", app.get_plant_count());
    assert!(app.get_forest().len() >= 3);
    let added = shot("foliage")?;
    let mut changed = 0;
    for y in 194..435 {
        for x in 245..954 {
            let i = (y * blank.size[0] as usize + x) * 4;
            if blank.rgba[i..i + 3] != added.rgba[i..i + 3] {
                changed += 1;
            }
        }
    }
    assert!(changed > 5000, "too few changed pixels: {changed}");
    app.invoke_landscape_tool(2);
    app.invoke_send("world-select".into(), 102., 79., 322., 184.);
    app.invoke_action("world-only".into());
    assert!(app.get_proxy_count() > 0 && app.get_visible_plants() > 0);
    shot("partition")?;
    app.invoke_toggle_landscape();
    let far = shot("proxies")?;
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(2);
    app.invoke_action("world-proxies".into());
    app.invoke_toggle_landscape();
    let hidden = shot("culled")?;
    assert_ne!(far.rgba, hidden.rgba);
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(2);
    app.invoke_action("world-all".into());
    app.invoke_toggle_landscape();
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_toggle_quad();
    shot("forest-quad")?;
    app.invoke_toggle_quad();
    app.invoke_send("tool".into(), 3., 0., 0., 0.);
    app.invoke_send("canvas".into(), 320., 240., 262., 167.);
    app.invoke_send("tool".into(), 0., 0., 0., 0.);
    app.invoke_action("projection".into());
    app.invoke_action("camera-focus".into());
    app.invoke_toggle_immersive();
    shot("forest-view")?;
    app.invoke_toggle_immersive();
    app.invoke_action("camera-reset".into());
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    assert!(app.get_finish().valid);
    app.invoke_action("close-panel".into());
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        let target = std::path::Path::new(&dir).join("Forest.xrgame");
        if !target.exists() {
            app.invoke_request_file("export-as".into(), target.to_string_lossy().into_owned());
            assert!(!app.get_failed(), "{}", app.get_notice());
        }
    }
    app.invoke_action("play".into());
    assert!(app.get_playing() && app.get_visible_plants() > 0);
    shot("grove-play")?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn dense_grass_uses_multiple_instance_tables_without_spawning_actors()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("dense-foliage-{}", std::process::id()));
    studio::create_project(&root, "empty")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.set_clean_view(true);
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let empty = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    let mut app = weak.upgrade().ok_or("no editor")?;
    let actors = app.get_tree().len();
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(1);
    app.set_plant_radius(320);
    app.set_density(90);
    app.set_species(2);
    app.set_plant_scale(60);
    app.invoke_send("paint-foliage".into(), 76., 240., 644., 240.);
    app.invoke_toggle_landscape();
    let count = app.get_plant_count();
    let tables = app.get_forest();
    assert!(count > 15_000, "{} {count}", app.get_notice());
    assert_eq!(app.get_tree().len(), actors);
    assert_eq!(tables.len(), (count as usize).div_ceil(4096));
    assert!(tables.iter().all(|g| g.table.count() <= 4096));
    assert_eq!(tables.iter().map(|g| g.table.count()).sum::<i64>(), count);
    let bytes = scene.render(&mut renderer)?;
    let dense = xrack_assets::decode_png(bytes)?;
    let changed = (265..935)
        .flat_map(|x| (235..495).map(move |y| (x + y * 1200) * 4))
        .filter(|&i| dense.rgba[i..i + 3] != empty.rgba[i..i + 3])
        .count();
    println!(
        "{count} grass instances in {} tables, {changed} changed viewport pixels",
        tables.len()
    );
    assert!(changed > 10_000);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/arena-dense.png"), bytes)?;
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn png_material_survives_paging_and_relocation() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("xrack-looks-{}", std::process::id()));
    let project = root.join("Arena.xrgame");
    std::fs::create_dir(&root)?;
    studio::create_project(&project, "arena")?;
    let mut inputs = Vec::new();
    for (normal, name) in [(false, "ceramic.png"), (true, "ceramic_normal.png")] {
        let path = root.join(name);
        let mut rgba = Vec::new();
        for y in 0i32..128 {
            for x in 0i32..128 {
                let x = (x + (y / 32 % 2) * 32) % 64;
                let dy = y % 32;
                let color = if normal {
                    [
                        if x < 6 {
                            30
                        } else if x > 57 {
                            222
                        } else {
                            128
                        },
                        if dy < 5 {
                            24
                        } else if dy > 26 {
                            235
                        } else {
                            128
                        },
                        228,
                        255,
                    ]
                } else if x <= 2 || dy <= 2 {
                    [16, 32, 51, 255]
                } else if (x - 31).abs() + (dy - 16).abs() * 2 < 19 {
                    [243, 169, 48, 255]
                } else {
                    [37, 118, 192, 255]
                };
                rgba.extend_from_slice(&color);
            }
        }
        xrack_assets::write_rgba_png(std::fs::File::create(&path)?, [128, 128], &rgba)?;
        inputs.push(path.to_string_lossy().into_owned());
    }
    let (mut ui, _scope) = studio::open_project(&project, false)?;
    ui.invoke_action("model".into());
    ui.invoke_action("graph-material".into());
    ui.invoke_load_textures(inputs.clone());
    for _ in 0..400 {
        if !ui.get_import_busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(6));
        ui.invoke_action("import-poll".into());
    }
    assert_eq!(ui.get_texture_count(), 2, "{}", ui.get_notice());
    ui.invoke_action("graph-textured".into());
    assert!(ui.get_finish().valid, "{}", ui.get_notice());
    assert!(ui.get_finish().map("normal-map").is_valid());
    assert!(ui.get_program_text().contains("material_texture("));
    assert!(!ui.get_program_text().contains("ceramic"));
    let weak = ui.as_weak();
    let mut scene = PreviewScene::new(Box::new(ui));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut editor = weak.upgrade().ok_or("no editor")?;
    let first = scene.render(&mut renderer)?.to_vec();
    let pixels = xrack_assets::decode_png(&first)?;
    let mut gold = 0;
    let mut blue = 0;
    for y in 265..450 {
        for x in 259..446 {
            let offset = (y * pixels.size[0] as usize + x) * 4;
            let r = pixels.rgba[offset];
            let b = pixels.rgba[offset + 2];
            if r > b.saturating_add(50) {
                gold += 1;
            }
            if b > r.saturating_add(50) {
                blue += 1;
            }
        }
    }
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/arena-texture.png"), &first)?;
    }
    assert!(
        gold > 80 && blue > 500,
        "texture not sampled: gold={gold}, blue={blue}"
    );
    editor.invoke_send("graph-value".into(), 2., 2., 1., 0.);
    let rotated = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    let changes = (260..445)
        .flat_map(|x| (265..450).map(move |y| (y * 1200 + x) * 4))
        .filter(|&i| pixels.rgba[i..i + 3] != rotated.rgba[i..i + 3])
        .count();
    assert!(changes > 1000, "unchanged UVs {changes}");
    editor.invoke_action("undo".into());
    editor.invoke_action("graph-copy".into());
    editor.invoke_send("select".into(), 2., 0., 0., 0.);
    editor.invoke_action("graph-material".into());
    editor.invoke_action("graph-instance".into());
    editor.invoke_send("graph-value".into(), 1., 2., 112., 0.);
    assert_eq!(editor.get_parent_material(), 1, "{}", editor.get_notice());
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(
            format!("{dir}/arena-linked.png"),
            scene.render(&mut renderer)?,
        )?;
    }
    editor.invoke_action("close-panel".into());
    editor.invoke_send("select".into(), 1., 0., 0., 0.);
    paint_demo(&mut editor);
    editor.invoke_toggle_landscape();
    editor.invoke_action("flow-open".into());
    editor.invoke_action("flow-example".into());
    assert!(editor.get_script_attached(), "{}", editor.get_notice());
    editor.invoke_action("close-panel".into());
    editor.invoke_action("save-all".into());
    assert!(!editor.get_failed(), "{}", editor.get_notice());
    for path in inputs {
        std::fs::remove_file(path)?;
    }
    let bundle = root.join("player");
    studio::build_project(&project, &bundle, true)?;
    let relocated = root.join("moved");
    std::fs::rename(bundle.join("content.xrgame"), &relocated)?;
    studio::check_project(&relocated, 5)?;
    let (mut ui, _owner) = studio::open_project(&relocated, true)?;
    assert_eq!(ui.get_texture_count(), 2);
    assert!(ui.get_points()[0].surface.map("normal-map").is_valid());
    assert!(ui.get_points()[1].surface.map("normal-map").is_valid());
    assert_eq!(ui.get_plant_count(), 1056);
    for _ in 0..400 {
        if ui.get_scenery_pending() == 0 && ui.get_world_pending() == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        ui.invoke_action("world-poll".into());
    }
    assert_eq!(ui.get_scenery_error(), "");
    assert!(ui.get_high_tiles() > 0 && !ui.get_static_ids().is_empty());
    let mut scene = PreviewScene::new(Box::new(ui));
    let frame = scene.render(&mut renderer)?;
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/arena-cell-player.png"), frame)?;
        let dest = std::path::Path::new(&dir).join("Texture.xrgame");
        if !dest.exists() {
            studio::build_project(&project, &dest, false)?;
        }
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

fn paint_demo(app: &mut studio_ui::Studio) {
    app.invoke_toggle_landscape();
    app.invoke_landscape_tool(1);
    app.set_mirror_brush(true);
    for (species, scale, r, density, start, end) in [
        (0, 98, 57, 82, [73., 107.], [255., 127.]),
        (1, 92, 68, 68, [441., 104.], [664., 147.]),
        (3, 86, 48, 72, [112., 179.], [235., 186.]),
        (2, 89, 49, 65, [185., 161.], [354., 125.]),
        (2, 104, 42, 57, [520., 170.], [642., 186.]),
        (0, 108, 40, 96, [448., 137.], [515., 130.]),
    ] {
        app.set_species(species);
        app.set_plant_scale(scale);
        app.set_plant_radius(r);
        app.set_density(density);
        app.invoke_send("paint-foliage".into(), start[0], start[1], end[0], end[1]);
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
}

#[test]
fn script_graph_and_paused_call_stack_render_on_gpu() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("script-graph-{}", std::process::id()));
    studio::create_project(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut frame = |key: &str| -> Result<_, Box<dyn std::error::Error>> {
        let bytes = scene.render(&mut renderer)?.to_vec();
        if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{dir}/arena-{key}.png"), &bytes)?;
        }
        Ok(xrack_assets::decode_png(&bytes)?)
    };
    let mut app = weak.upgrade().ok_or("no editor")?;
    app.invoke_action("flow-open".into());
    frame("script-start")?;
    app.invoke_action("flow-example".into());
    app.invoke_action("save-all".into());
    app.invoke_action("flow-break".into());
    let graph = frame("script")?;
    app.set_script_menu(true);
    frame("script-add")?;
    app.set_script_menu(false);
    app.invoke_action("play".into());
    for _ in 0..25 {
        app.invoke_action("tick".into());
    }
    assert_eq!(app.get_script_cursor(), 4, "{}", app.get_notice());
    let paused = frame("script-stop")?;
    app.invoke_action("flow-into".into());
    app.invoke_action("flow-into".into());
    assert_eq!(app.get_script_cursor(), 7);
    assert!(app.get_script_stack().contains("ApplyYaw"));
    let stepped = frame("script-step")?;
    let changed = |a: &xrack_assets::Raster,
                   b: &xrack_assets::Raster,
                   xs: std::ops::Range<usize>,
                   ys: std::ops::Range<usize>| {
        xs.flat_map(|x| ys.clone().map(move |y| (x + y * a.size[0] as usize) * 4))
            .filter(|&i| a.rgba[i..i + 3] != b.rgba[i..i + 3])
            .count()
    };
    assert!(changed(&graph, &paused, 975..1195, 82..622) > 1000);
    assert!(changed(&paused, &stepped, 250..938, 230..543) > 300);
    app.invoke_action("flow-continue".into());
    assert!(!app.get_paused());
    app.invoke_action("close-panel".into());
    assert_eq!(app.get_points()[0].yaw, 45.);
    frame("script-live")?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}
