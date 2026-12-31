#![cfg(test)]

mod projects;
use xrack_game_editor as studio;
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
#[test]
fn distant_hierarchy_renders_children_in_world_space_with_coincident_map_pins()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{MapFile, WorldMap},
        scene::SceneTransform,
    };
    let root = std::env::temp_dir().join(format!("studio-distant-{}", std::process::id()));
    projects::create(&root, "empty")?;
    let path = root.join("scene.xrscene");
    let mut file = MapFile::new(&path);
    let _initial = file.load(|_| Ok(()))?;
    let mut map = WorldMap::new_scene()?;
    let base = map.place_3d(
        "camp",
        None,
        SceneTransform {
            yaw: 25.,
            ..SceneTransform::at([2048.125, 0., -1536.375])
        },
    )?;
    map.set_label(base, "Courtyard")?;
    let unit = map.place_3d(
        "spawn",
        Some(base),
        SceneTransform {
            yaw: 90.,
            ..SceneTransform::at([4., 0., -2.])
        },
    )?;
    map.set_label(unit, "Lookout")?;
    for (x, z, sx, sy, name) in [
        (-5., -3., 0.8, 1.4, "West tree"),
        (6., 3.5, 1.15, 1.85, "East tree"),
    ] {
        let tree = map.place_3d(
            "oak",
            Some(base),
            SceneTransform {
                scale_x: sx,
                scale_y: sy,
                scale_z: sx,
                ..SceneTransform::at([x, 0., z])
            },
        )?;
        map.set_label(tree, name)?;
    }
    let marker = map.place_3d("goal", Some(unit), SceneTransform::at([0., 2., -3.]))?;
    map.set_label(marker, "Marker")?;
    assert!(map.objects.iter().all(|p| p.at == map.objects[0].at));
    file.save(&map)?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let weak = app.as_weak();
    let mut viewport = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let frame = viewport.render_scaled(&mut renderer, 2.)?.to_vec();
    let mut ui = weak.upgrade().ok_or("missing editor")?;
    assert_eq!(ui.get_points().len(), 5);
    for row in ui.get_points() {
        let expected = map.world_pose(row.actor_key as u32)?.origin();
        assert!((row.x - expected.x).abs() < 1e-7 && (row.z - expected.z).abs() < 1e-7);
    }
    ui.invoke_send("tool".into(), 1., 0., 0., 0.);
    assert!(ui.get_rotation_rings() && ui.get_axis_visible());
    let rings = viewport.render_scaled(&mut renderer, 2.)?.to_vec();
    assert_ne!(frame, rings);
    if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
        std::fs::write(
            std::path::PathBuf::from(dir).join("native-rings.png"),
            &rings,
        )?;
    }
    let raster = xrack_assets::decode_png(&rings)?;
    let width = raster.size[0] as usize;
    let mut counts = [0usize; 3];
    for (index, pixel) in raster.rgba.chunks_exact(4).enumerate() {
        let (x, y) = (index % width, index / width);
        if x.abs_diff(1200) > 130 || y.abs_diff(740) > 130 {
            continue;
        }
        for (slot, tint) in [[255u8, 137, 117], [124, 245, 172], [128, 188, 255]]
            .into_iter()
            .enumerate()
        {
            if pixel
                .iter()
                .zip(tint)
                .all(|(channel, target)| channel.abs_diff(target) <= 4)
            {
                counts[slot] += 1;
            }
        }
    }
    assert!(
        counts.iter().all(|n| *n > 80),
        "Missing rotation axis: {counts:?}"
    );
    ui.invoke_send("tool".into(), 0., 0., 0., 0.);
    ui.invoke_edit_transform(1, "yaw".into(), "100".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    let moved = viewport.render_scaled(&mut renderer, 2.)?.to_vec();
    assert_ne!(frame, moved);
    ui.invoke_action("tools-open".into());
    ui.invoke_select_language("zh-CN".into());
    ui.set_pivot_x("2048.125".into());
    ui.set_pivot_z("-1536.375".into());
    ui.invoke_action("gizmo-pin".into());
    assert_eq!(ui.get_pivot_mode(), 3, "{}", ui.get_notice());
    {
        use xrack_runtime::Component;
        let windows = ui.secondary_windows().ok_or("editor tools missing")?;
        let mut tools = PreviewScene::new(windows[0].mount().ok_or("tools unavailable")?);
        for (tab, name) in [
            (1, "transform"),
            (3, "prefab"),
            (4, "sources"),
            (5, "resources"),
        ] {
            ui.set_tools_tab(tab);
            let rendered = tools.render_scaled(&mut renderer, 2.)?;
            if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
                std::fs::write(
                    std::path::PathBuf::from(dir).join(format!("native-{name}.png")),
                    rendered,
                )?;
            }
        }
    }
    if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join("native-hierarchy.png"), frame)?;
        std::fs::copy(&path, dir.join("native-hierarchy.xrscene"))?;
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn scene_editor_renders_both_views() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("studio-{}.xrscene", std::process::id()));
    let (app, _scope) = studio::open(&path, &[])?;
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let a = scene.render(&mut renderer)?.to_vec();
    {
        let mut editor = weak.upgrade().ok_or("editor was released")?;
        editor.set_hub(true);
        let english = scene.render(&mut renderer)?.to_vec();
        editor.invoke_select_language("zh-CN".into());
        let chinese = scene.render(&mut renderer)?.to_vec();
        assert_ne!(english, chinese);
        editor.invoke_select_language("en-US".into());
        assert_eq!(english, scene.render(&mut renderer)?);
        if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{dir}/hub-en.png"), english)?;
            std::fs::write(format!("{dir}/hub-zh.png"), chinese)?;
            // Presentation fixtures contain no real workstation paths.
            editor.set_recent_files(
                ["Harbor", "Summit", "Workshop", "Orchard"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| studio::studio_ui::RecentPlace {
                        key: i as i64,
                        label: label.into(),
                        location: format!("/Projects/{label}"),
                        pinned: i == 0,
                        available: i != 3,
                        recovery: i == 1,
                        project: i != 2,
                    })
                    .collect(),
            );
            editor.invoke_select_language("zh-CN".into());
            let populated = scene.render_scaled(&mut renderer, 2.)?;
            std::fs::write(format!("{dir}/project-center.png"), populated)?;
            editor.set_recent_files(Vec::new());
            editor.invoke_select_language("en-US".into());
        }
        editor.set_hub(false);
    }
    let (mut visual, _visual_scope) = studio::open(&path, &[])?;
    visual.invoke_send("select".into(), 1., 0., 0., 0.);
    visual.invoke_action("xr-open".into());
    visual.invoke_action("xr-create".into());
    assert!(visual.get_xr_attached(), "{}", visual.get_notice());
    let view = visual.as_weak();
    let mut canvas = PreviewScene::new(Box::new(visual));
    let graph = canvas.render(&mut renderer)?.to_vec();
    let mut view = view.upgrade().ok_or("released blueprint")?;
    view.invoke_action("xr-preview".into());
    assert!(
        !view.get_xr_hot().is_empty(),
        "{} / {}",
        view.get_notice(),
        view.get_xr_result()
    );
    let trace = canvas.render(&mut renderer)?.to_vec();
    assert_ne!(graph, trace);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/xr-graph.png"), graph)?;
        std::fs::write(format!("{dir}/xr-preview.png"), trace)?;
    }
    view.invoke_action("close-panel".into());
    view.invoke_action("properties".into());
    view.invoke_send("component".into(), 1., 0., 0., 0.);
    assert!(
        view.get_component_name().starts_with("Appearance"),
        "{}",
        view.get_component_name()
    );
    view.invoke_action("toggle-component".into());
    view.invoke_action("xr-open".into());
    view.set_xr_buffer(include_str!("samples/field-actor.xr").into());
    view.invoke_action("xr-apply".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_action("xr-preview".into());
    assert!(
        view.get_xr_result().contains("Appearance.yaw"),
        "{}",
        view.get_xr_result()
    );
    let output = canvas.render(&mut renderer)?.to_vec();
    view.set_xr_palette(true);
    view.invoke_action("xr-search".into());
    assert_eq!(view.get_xr_field_count(), 5);
    let fields = canvas.render(&mut renderer)?.to_vec();
    assert_ne!(fields, output);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/fields.png"), fields)?;
        std::fs::write(format!("{dir}/field-output.png"), output)?;
    }
    view.set_xr_palette(false);
    view.set_xr_buffer(include_str!("samples/events.xr").into());
    view.invoke_action("xr-apply".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_send("xr-select".into(), 2., 0., 0., 0.);
    view.set_xr_frame("2".into());
    view.invoke_action("xr-preview".into());
    assert!(
        view.get_xr_result().contains("resize(150)"),
        "{} / {}",
        view.get_xr_result(),
        view.get_notice()
    );
    let preview = canvas.render(&mut renderer)?.to_vec();
    view.set_xr_palette(true);
    view.set_xr_mode(1);
    view.invoke_action("xr-search".into());
    let methods = canvas.render(&mut renderer)?.to_vec();
    view.set_xr_mode(2);
    view.invoke_action("xr-search".into());
    let events = canvas.render(&mut renderer)?.to_vec();
    assert_ne!(methods, events);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/methods.png"), methods)?;
        std::fs::write(format!("{dir}/events.png"), events)?;
        std::fs::write(format!("{dir}/event-preview.png"), preview)?;
    }
    view.set_xr_mode(0);
    view.invoke_action("xr-search".into());
    for path in ["yaw", "scale"] {
        let row = view
            .get_xr_fields()
            .iter()
            .position(|f| f.path == path)
            .unwrap();
        view.invoke_send("xr-watch".into(), row as f64, 0., 0., 0.);
        assert!(view.get_xr_fields()[row].watching, "{}", view.get_notice());
    }
    view.set_xr_palette(false);
    view.invoke_send("xr-line".into(), 3., 0., 0., 0.);
    assert!(view.get_xr_marked(), "{}", view.get_notice());
    view.invoke_action("play".into());
    for _ in 0..50 {
        view.invoke_action("tick".into());
    }
    assert!(
        view.get_paused() && view.get_xr_hit(),
        "{}",
        view.get_notice()
    );
    let debug = canvas.render(&mut renderer)?.to_vec();
    view.invoke_action("xr-older".into());
    let history = canvas.render(&mut renderer)?.to_vec();
    assert_ne!(debug, history);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::copy(
            path.with_added_extension("layout"),
            format!("{dir}/workspace.layout"),
        )?;
        std::fs::write(format!("{dir}/breakpoint.png"), debug)?;
        std::fs::write(format!("{dir}/history.png"), history)?;
    }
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
    projects::create(&root, "arena")?;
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
    app.invoke_select_language("zh-CN".into());
    assert_ne!(record("level-zh")?, level);
    app.invoke_action("animation-view".into());
    // The heading and actor name occupy separate lines in the 1200px
    // reference window. Check actual text ink in both locales.
    for locale in ["zh-CN", "en-US"] {
        app.invoke_select_language(locale.into());
        let image = xrack_assets::decode_png(&record(&format!("heading-{locale}"))?)?;
        let onscreen = |y: usize| {
            let offset = (y * image.size[0] as usize + 258) * 4;
            image.rgba[offset..offset + 191 * 4]
                .chunks_exact(4)
                .filter(|p| p[0] >= 165 && p[1] >= 175 && p[2] >= 185)
                .count()
        };
        assert!(
            (134..161).map(onscreen).sum::<usize>() > 40,
            "Missing header in {locale}"
        );
    }
    app.invoke_action("close-panel".into());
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
    let shelf = record("shelf")?;
    assert_ne!(shelf, level);
    // Capture only the title line, between the colored preview rule and
    // the secondary type label. A blank line used to pass whole-frame checks.
    let shelf_pixels = xrack_assets::decode_png(&shelf)?;
    let ink = (254..269)
        .flat_map(|y| (16..99).map(move |x| (y * 1200 + x) * 4))
        .filter(|&offset| {
            shelf_pixels.rgba[offset..offset + 3]
                .iter()
                .all(|&c| c > 160)
        })
        .count();
    assert!(ink > 20, "Missing asset title ink ({ink} pixels)");
    app.invoke_pin_content(false);
    app.set_layout_menu(true);
    for (slot, name) in ["Scene editing", "Camera review", "Asset placement"]
        .iter()
        .enumerate()
    {
        app.set_layout_name((*name).into());
        app.invoke_preferences("rename-layout".into(), slot as i64);
        assert!(!app.get_failed(), "{}", app.get_notice());
    }
    assert_eq!(app.get_profiles().len(), 3);
    assert!(app.get_profiles().iter().all(|p| p.chosen));
    let layouts = record("layouts")?;
    assert_ne!(layouts, level);
    app.invoke_select_language("zh-CN".into());
    assert_ne!(record("layouts-zh")?, layouts);
    app.invoke_select_language("en-US".into());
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
    app.invoke_select_language("zh-CN".into());
    assert!(app.get_hero_info().contains("生命"));
    record("game-zh")?;
    app.invoke_select_language("en-US".into());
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
    assert!(app.get_graphics_info().contains("Paint"));
    assert!(app.get_frame_info().contains("Simulation"));
    assert!(app.get_frame_info().contains("Network I/O"));
    record("systems")?;
    app.invoke_action("render-graph".into());
    app.invoke_send("render-node".into(), 7., 0., 0., 0.);
    assert_eq!(app.get_panel(), 7, "{}", app.get_notice());
    assert!(app.get_graph_info().contains("Coverage mask"));
    assert!(
        app.get_graph_nodes()
            .iter()
            .any(|v| v.title == "Canvas and text" && !v.tag.ends_with(" 0 times"))
    );
    record("render-graph")?;
    app.invoke_action("rdg-capture".into());
    assert!(app.get_rdg().pending);
    record("render-graph-pending")?;
    app.invoke_action("rdg-poll".into());
    let capture = app.get_rdg();
    assert_eq!(capture.frame, 1);
    assert!(!capture.pending);
    assert!(capture.passes > 0 && capture.resources > 0);
    assert!(!capture.rows.is_empty());
    let passes = record("render-graph-passes")?;
    app.invoke_action("rdg-resources".into());
    assert!(app.get_rdg().show_resources);
    assert_ne!(passes, record("render-graph-resources")?);
    app.invoke_action("rdg-live".into());
    record("render-graph-live")?;
    app.invoke_action("rdg-poll".into());
    assert_eq!(app.get_rdg().frame, 2);
    assert!(app.get_rdg().pending);
    app.invoke_action("rdg-older".into());
    assert_eq!(app.get_rdg().frame, 1);
    assert!(!app.get_rdg().pending && !app.get_rdg().live);
    app.invoke_action("rdg-newer".into());
    assert_eq!(app.get_rdg().frame, 2);
    app.invoke_action("rdg-stages".into());
    assert!(!app.get_rdg().opened);
    assert_eq!(app.get_graph_nodes().len(), 9);
    app.invoke_action("rdg-capture".into());
    app.invoke_action("close-panel".into());
    assert!(!app.get_rdg().pending && !app.get_rdg().opened);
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
    projects::create(&root, "arena")?;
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
    projects::create(&root, "empty")?;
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
    projects::create(&project, "arena")?;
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
    editor.invoke_send("wb-tab".into(), 10., 0., 0., 0.);
    let texture = editor
        .get_work_lines()
        .iter()
        .find(|r| r.label.contains("Textures"))
        .ok_or("no texture parameter")?
        .key;
    editor.invoke_send("wb-mi-field".into(), texture as f64, 0., 0., 0.);
    let base = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    editor.invoke_action("wb-mi-image".into());
    assert!(editor.get_work_data().changed, "{}", editor.get_notice());
    let overridden = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    let pixels = (285..445)
        .flat_map(|y| (465..685).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let off = (y * base.size[0] as usize + x) * 4;
            base.rgba[off..off + 3] != overridden.rgba[off..off + 3]
        })
        .count();
    assert!(pixels > 500, "changed pixels: {pixels}");
    editor.invoke_action("wb-mi-apply".into());
    assert!(!editor.get_failed(), "{}", editor.get_notice());
    editor.invoke_action("wb-close".into());
    editor.invoke_send("select".into(), 1., 0., 0., 0.);
    paint_demo(&mut editor);
    editor.invoke_toggle_landscape();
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
    let (mut reopened, _editor_owner) = studio::open_project(&relocated, false)?;
    reopened.invoke_send("select".into(), 2., 0., 0., 0.);
    reopened.invoke_send("wb-tab".into(), 10., 0., 0., 0.);
    reopened.invoke_send("wb-mi-field".into(), texture as f64, 0., 0., 0.);
    assert!(
        reopened.get_work_data().changed
            && reopened.get_work_data().info.contains("ceramic_normal.png"),
        "{}",
        reopened.get_work_data().info
    );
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
fn authoring_panels_render_staged_changes_and_function_calls()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("author-gpu-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut editor, _scope) = studio::open(&root.join("scene.xrscene"), &[])?;
    editor.invoke_action("model".into());
    editor.invoke_send("select".into(), 1., 0., 0., 0.);
    editor.emit_commit_transform(1, "yaw".into(), "15".into());
    editor.invoke_action("prefab".into());
    editor.emit_commit_transform(1, "yaw".into(), "90".into());
    editor.emit_commit_transform(1, "scale".into(), "150".into());
    editor.invoke_send("select".into(), 2., 0., 0., 0.);
    editor.emit_commit_transform(2, "x".into(), "395".into());
    editor.invoke_send("select".into(), 3., 0., 0., 0.);
    editor.emit_commit_transform(3, "z".into(), "372".into());
    editor.invoke_send("select".into(), 1., 0., 0., 0.);
    editor.invoke_show_review("review-prefab".into());
    assert_eq!(editor.get_review_rows().len(), 4, "{}", editor.get_notice());
    let weak = editor.as_weak();
    let mut scene = PreviewScene::new(Box::new(editor));
    let prefab = scene.render(&mut renderer)?.to_vec();
    let mut app = weak.upgrade().ok_or("missing editor")?;
    app.invoke_action("review-close".into());
    app.invoke_action("multi".into());
    for id in [4, 5, 6, 7, 8] {
        app.invoke_send("select".into(), id as f64, 0., 0., 0.);
    }
    app.invoke_show_review("review-arrange".into());
    app.invoke_arrange(2);
    assert!(app.get_review_ready(), "{}", app.get_notice());
    let arrange = scene.render(&mut renderer)?.to_vec();
    assert_ne!(prefab, arrange);
    app.invoke_action("review-close".into());
    app.invoke_action("multi".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("samples/functions.xr").into());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("xr-preview".into());
    app.set_xr_palette(true);
    app.invoke_xr_category(3);
    app.invoke_send("xr-edit-function".into(), 0., 0., 0., 0.);
    assert_eq!(
        app.get_xr_expression(),
        "frame * 2 % 360",
        "{}",
        app.get_notice()
    );
    let functions = scene.render(&mut renderer)?.to_vec();
    let project = root.join("arena.xrgame");
    projects::create(&project, "arena")?;
    let (mut arena, _scope) = studio::open_project(&project, false)?;
    arena.invoke_open_drawer();
    arena.invoke_action("references".into());
    arena.invoke_show_review("review-model".into());
    arena.set_review_all(true);
    arena.invoke_send("review-target".into(), 0., 0., 0., 0.);
    assert!(arena.get_review_ready(), "{}", arena.get_notice());
    let mut gallery = PreviewScene::new(Box::new(arena));
    let models = gallery.render(&mut renderer)?.to_vec();
    assert_ne!(models, functions);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        for (name, image) in [
            ("prefab", prefab),
            ("arrange", arrange),
            ("models", models),
            ("functions", functions),
        ] {
            std::fs::write(format!("{dir}/{name}.png"), image)?;
        }
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn workbench_renders_real_assets_curves_links_and_preview_colliders()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xr-workbench-render-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let arena = dir.join("arena.xrscene");
    let mut terrain = xrack_game::map::WorldMap::from_scene(&std::fs::read(&arena)?)?;
    let mut fields = terrain.scene.components(1).cloned().unwrap_or_default();
    fields.insert(
        "SceneLight".into(),
        [
            ("energy".into(), "380".into()),
            ("radius_cm".into(), "900".into()),
        ]
        .into(),
    );
    terrain.set_components(1, fields)?;
    std::fs::write(arena, terrain.to_scene()?)?;
    let source = std::fs::read_to_string(dir.join("assets/prism.gltf"))?
        .replace("[-0.22,0.65,0]", "[-0.44,0.58,0]")
        .replace("[0.22,0.65,0]", "[0.44,0.58,0]");
    std::fs::write(dir.join("assets/donor.gltf"), source)?;
    let manifest = dir.join("assets.json");
    std::fs::write(&manifest,std::fs::read_to_string(&manifest)?.replacen(r#""assets": {"#,r#""assets": {"donor.gltf":{"file":"assets/donor.gltf","inputs":["assets/donor.gltf"],"revision":1},"#,1))?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("graph-material".into());
    app.invoke_action("graph-example".into());
    app.invoke_action("close-panel".into());
    app.invoke_open_workbench();
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut view = weak.upgrade().ok_or("workbench released")?;
    let mut frames = vec![];
    view.set_work_query(".Animator".into());
    view.invoke_action("wb-search".into());
    assert!(!view.get_work_rows().is_empty());
    frames.push(("search", scene.render(&mut renderer)?.to_vec()));
    view.set_work_query(String::new());
    view.invoke_action("wb-search".into());
    for (name, page) in [
        ("commands", 1),
        ("dependencies", 3),
        ("materials", 4),
        ("animation", 5),
        ("physics", 6),
    ] {
        view.invoke_send("wb-tab".into(), page as f64, 0., 0., 0.);
        assert_eq!(view.get_work_mode(), page, "{}", view.get_notice());
        if page == 3 {
            view.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
            view.invoke_action("wb-geometry".into());
            assert!(!view.get_failed(), "{}", view.get_notice());
            for _ in 0..400 {
                if !view.get_work_data().study_pending {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(8));
                view.invoke_action("wb-geometry-poll".into());
            }
            assert_eq!(
                view.get_work_data().study_rows.len(),
                4,
                "{}",
                view.get_notice()
            );
            view.invoke_send("wb-geometry-apply".into(), 0., 0., 0., 0.);
            assert!(view.get_failed() && view.get_work_data().gpu_kib == 0);
            view.invoke_send("wb-geometry-apply".into(), 1., 0., 0., 0.);
            assert_eq!(view.get_work_data().gpu_kib, 128, "{}", view.get_notice());
            view.invoke_action("wb-geometry-light".into());
            assert!(view.get_work_data().voxel, "{}", view.get_notice());
            frames.push(("geometry", scene.render(&mut renderer)?.to_vec()));
            view.invoke_action("wb-geometry-close".into());
        }
        if page == 4 {
            assert!(
                view.get_work_data().finish.valid,
                "{} / {}",
                view.get_notice(),
                view.get_work_data().info
            );
        }
        if page == 5 {
            assert!(
                !view.get_work_data().curve.is_empty(),
                "{}",
                view.get_work_data().info
            );
            let frame = scene.render(&mut renderer)?.to_vec();
            view.set_work_seconds(view.get_work_data().duration * 0.43);
            frames.push(("first", frame));
            assert_eq!(view.get_work_bones().len(), 6);
            let channel = view.get_work_bones()[0].track;
            view.invoke_send("wb-channel".into(), channel as f64, 0., 0., 0.);
            view.invoke_send("wb-axis".into(), 2., 0., 0., 0.);
            let before = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
            view.set_work_text("0.88".into());
            view.invoke_action("wb-key-set".into());
            assert!(!view.get_failed(), "{}", view.get_notice());
            let after = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
            // Same clock, camera and rig overlay. Only count the model area,
            // excluding the timeline, track labels and the status line.
            let changed = (260..460)
                .flat_map(|y| (440..714).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let i = (y * before.size[0] as usize + x) * 4;
                    before.rgba[i..i + 3] != after.rgba[i..i + 3]
                })
                .count();
            assert!(changed > 100, "only {changed} updated skin pixels");
        }
        if page == 6 {
            view.invoke_send("wb-radius".into(), 125., 0., 0., 0.);
        }
        let rendered = scene.render(&mut renderer)?.to_vec();
        if let Some((_, prev)) = frames.last() {
            assert!(prev != &rendered, "unchanged workbench view {name}");
        }
        frames.push((name, rendered));
        if page == 3 {
            view.invoke_action("wb-impact".into());
            assert!(view.get_work_data().review_import, "{}", view.get_notice());
            let review = scene.render(&mut renderer)?.to_vec();
            assert!(frames.last().is_some_and(|(_, before)| before != &review));
            frames.push(("reimport", review));
        }
    }
    view.invoke_send("wb-tab".into(), 5., 0., 0., 0.);
    let tip = view
        .get_work_bones()
        .iter()
        .find(|n| n.label == "Left tip")
        .ok_or("no tip")?
        .node;
    view.invoke_send("wb-bone".into(), tip as f64, 0., 0., 0.);
    let prior_quality = view.get_preview_quality();
    view.set_preview_quality(4);
    view.invoke_send("wb-rig-mode".into(), 2., 0., 0., 0.);
    view.set_work_seconds(0.25);
    let before = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    view.invoke_send("wb-rig-preview".into(), 0., 14., 9., 0.);
    assert!(!view.get_failed(), "{}", view.get_notice());
    let preview = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    let changed = |a: &xrack_assets::Raster, b: &xrack_assets::Raster| {
        (282..446)
            .flat_map(|y| (463..689).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let start = (y * a.size[0] as usize + x) * 4;
                a.rgba[start..start + 3] != b.rgba[start..start + 3]
            })
            .count()
    };
    assert!(changed(&before, &preview) > 100);
    view.invoke_send("wb-rig-bake".into(), 0., 14., 9., 0.);
    assert!(!view.get_failed(), "{}", view.get_notice());
    let baked = scene.render(&mut renderer)?.to_vec();
    assert_eq!(changed(&preview, &xrack_assets::decode_png(&baked)?), 0);
    let again = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    assert_eq!(changed(&preview, &again), 0);
    assert_eq!(view.get_preview_quality(), 4);
    view.set_preview_quality(prior_quality);
    frames.push(("rig", baked));
    view.invoke_action("wb-control-foot".into());
    let right = view
        .get_work_bones()
        .iter()
        .find(|n| n.label == "Right tip")
        .ok_or("tip missing")?
        .node;
    view.invoke_send("wb-bone".into(), right as f64, 0., 0., 0.);
    view.invoke_action("wb-control-foot".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_action("wb-control-preview".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.set_work_rig_open(true);
    view.invoke_send("wb-control-match".into(), 0., 0., 0., 0.);
    view.invoke_action("wb-control-contacts".into());
    assert_eq!(view.get_work_data().foot_count, 2, "{}", view.get_notice());
    view.invoke_action("wb-control-balance".into());
    assert_eq!(view.get_work_data().balance_cm, 10);
    frames.push(("contacts", scene.render(&mut renderer)?.to_vec()));
    view.set_work_rig_open(false);
    view.invoke_action("wb-pin".into());
    {
        use xrack_runtime::Component;
        let windows = view.secondary_windows().ok_or("no child registration")?;
        assert_eq!(windows.len(), 1);
        let mut pin = PreviewScene::new(windows[0].mount().ok_or("mount failed")?);
        frames.push(("independent", pin.render(&mut renderer)?.to_vec()));
        windows[0].closed();
    }
    view.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    view.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.);
    view.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
    view.set_work_seconds(0.15);
    let center = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    view.invoke_send("wb-space-pad".into(), 0., 0.3, 0.47, 0.);
    let blended = scene.render(&mut renderer)?.to_vec();
    assert!(changed(&center, &xrack_assets::decode_png(&blended)?) > 100);
    frames.push(("blend", blended));
    view.invoke_action("wb-space-free".into());
    view.invoke_action("wb-space-add".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_send("wb-pick".into(), 3., 0., 0., 0.);
    view.invoke_send("wb-space-pad".into(), 0., -0.45, 0.56, 0.);
    view.invoke_action("wb-space-add".into());
    view.invoke_send("wb-pick".into(), 1., 0., 0., 0.);
    view.invoke_send("wb-space-pad".into(), 0., 0.18, 0.31, 0.);
    assert_eq!(view.get_work_lines().len(), 7);
    frames.push(("triangles", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("wb-space-apply".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_action("wb-space-tree".into());
    view.invoke_send("wb-space-slot".into(), 2., 0., 0., 0.);
    view.invoke_action("wb-space-split".into());
    view.invoke_send("wb-space-slot".into(), 4., 0., 0., 0.);
    view.invoke_send("wb-space-pad".into(), 0., 0.5, 0., 0.);
    view.set_work_seconds(0.19);
    let two = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    view.invoke_send("wb-pick".into(), 2., 0., 0., 0.);
    assert_eq!(view.get_work_data().mix.layers.snapshot().len(), 1);
    let tree = scene.render(&mut renderer)?.to_vec();
    assert!(changed(&two, &xrack_assets::decode_png(&tree)?) > 60);
    frames.push(("blend-tree", tree.clone()));
    view.invoke_action("wb-space-mask".into());
    view.invoke_action("wb-space-mask".into());
    assert!(
        !view.get_work_data().mix.layers.snapshot()[0]
            .root_node
            .is_empty()
    );
    let masked = scene.render(&mut renderer)?.to_vec();
    assert!(
        changed(
            &xrack_assets::decode_png(&tree)?,
            &xrack_assets::decode_png(&masked)?
        ) > 30
    );
    frames.push(("bone-mask", masked));
    view.set_work_canvas(true);
    let canvas = scene.render(&mut renderer)?.to_vec();
    assert!(
        changed(
            &xrack_assets::decode_png(&tree)?,
            &xrack_assets::decode_png(&canvas)?
        ) > 1000
    );
    frames.push(("tree-canvas", canvas));
    view.invoke_action("wb-doc-pin".into());
    view.set_work_documents_open(true);
    frames.push(("documents", scene.render(&mut renderer)?.to_vec()));
    view.set_work_documents_open(false);
    view.set_work_canvas(false);
    view.invoke_action("wb-space-apply".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.set_work_side(2);
    frames.push(("docked", scene.render(&mut renderer)?.to_vec()));
    view.set_work_side(0);
    view.invoke_action("wb-close".into());
    view.invoke_send("select".into(), 2., 0., 0., 0.);
    view.invoke_open_workbench();
    view.invoke_send("wb-tab".into(), 8., 0., 0., 0.);
    view.invoke_send("wb-map-input".into(), 1., 0., 0., 0.);
    view.invoke_send("wb-map-weight".into(), 80., 0., 0., 0.);
    view.invoke_action("wb-map-root".into());
    assert!(view.get_work_data().transfer_root, "{}", view.get_notice());
    assert!(view.get_work_data().info.contains("root translation"));
    view.set_work_seconds(0.4);
    assert!(
        !view.get_work_data().warning,
        "{}",
        view.get_work_data().info
    );
    view.invoke_action("wb-map-apply".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    frames.push(("mapping", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("wb-close".into());
    view.invoke_send("select".into(), 1., 0., 0., 0.);
    view.invoke_action("model".into());
    view.invoke_open_drawer();
    view.set_content_filter(1);
    view.set_batch_mode(true);
    view.invoke_action("content-search".into());
    view.invoke_action("batch-all".into());
    assert!(view.get_batch_count() > 0, "{}", view.get_notice());
    frames.push(("batch", scene.render(&mut renderer)?.to_vec()));
    view.set_batch_mode(false);
    view.set_content_filter(0);
    view.set_drawer(false);
    view.invoke_action("film-open".into());
    view.invoke_action("film-record".into());
    view.invoke_action("film-add".into());
    let x = view.get_film_x().parse::<f64>()?;
    view.invoke_send("film-seek".into(), 120., 0., 0., 0.);
    view.set_film_x((x + 5.).to_string());
    view.set_film_yaw("160".into());
    view.invoke_action("film-record".into());
    view.invoke_send("film-select".into(), 1., 2., 0., 0.);
    view.set_film_clip("Travel".into());
    view.invoke_action("film-record".into());
    view.invoke_send("film-seek".into(), 82., 0., 0., 0.);
    view.set_film_clip("Cast".into());
    view.set_film_fade("12".into());
    view.invoke_action("film-record".into());
    view.invoke_send("film-select".into(), 1., 3., 90., 0.);
    view.set_film_code("32".into());
    view.invoke_action("film-record".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_send("select".into(), 2., 0., 0., 0.);
    view.invoke_send("film-seek".into(), 0., 0., 0., 0.);
    view.invoke_action("film-add".into());
    view.invoke_send("film-select".into(), 0., 0., 120., 0.);
    view.invoke_nav("truck".into(), 0, 115., 26., 0., 0.);
    view.invoke_action("film-record".into());
    view.invoke_action("film-autoplay".into());
    view.invoke_send("film-duration".into(), 150., 0., 0., 0.);
    view.invoke_send("film-select".into(), 1., 2., 87., 0.);
    assert_eq!(view.get_film_lanes().len(), 7);
    assert_eq!(view.get_points()[0].target_clip, "Cast");
    frames.push(("cinematic", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("film-range-toggle".into());
    view.invoke_action("film-range-all".into());
    view.invoke_send("film-range-mark".into(), 0., 72., 0., 0.);
    view.invoke_action("film-range-loop".into());
    assert_eq!(view.get_film_lane_count(), 7, "{}", view.get_notice());
    frames.push(("sequencer", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("film-range-toggle".into());
    view.invoke_action("film-close".into());
    view.invoke_send("select".into(), 1., 0., 0., 0.);
    view.invoke_action("graph-material".into());
    view.invoke_send("graph-node".into(), 3., 0., 0., 0.);
    let full = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    let original = view.get_program_text();
    view.set_node_solo(true);
    view.invoke_action("graph-preview-node".into());
    assert!(view.get_node_finish().valid, "{}", view.get_notice());
    assert_eq!(original, view.get_program_text());
    let shot = scene.render(&mut renderer)?.to_vec();
    let solo = xrack_assets::decode_png(&shot)?;
    let pixels = (252..410)
        .flat_map(|y| (272..435).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let k = (y * full.size[0] as usize + x) * 4;
            full.rgba[k..k + 3] != solo.rgba[k..k + 3]
        })
        .count();
    assert!(pixels > 700, "changed preview pixels {pixels}");
    frames.push(("material-node", shot));
    view.set_node_solo(false);
    view.invoke_send("graph-node".into(), 2., 0., 0., 0.);
    view.invoke_send("graph-value".into(), 2., 0., 5., 0.);
    view.set_function_open(true);
    view.set_function_name("Pattern · Dual grid".into());
    view.invoke_action("mf-store".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    for n in [10., 15., 5.] {
        view.invoke_send("graph-value".into(), 2., 0., n, 0.);
        view.invoke_action("mf-publish".into());
        assert!(!view.get_failed(), "{}", view.get_notice());
    }
    assert!(view.get_function_version().starts_with("v4"));
    view.invoke_action("mf-previous".into());
    view.invoke_send("graph-value".into(), 2., 0., 8., 0.);
    view.invoke_send("graph-node".into(), 3., 0., 0., 0.);
    frames.push(("material-functions", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("mf-link-wrap".into());
    assert_eq!(view.get_graph_nodes().len(), 6, "{}", view.get_notice());
    let nested = scene.render(&mut renderer)?.to_vec();
    let baked = xrack_assets::decode_png(&nested)?;
    let altered = (252..410)
        .flat_map(|y| (272..435).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let k = (y * full.size[0] as usize + x) * 4;
            full.rgba[k..k + 3] != baked.rgba[k..k + 3]
        })
        .count();
    assert!(
        altered > 700,
        "expected a different nested pattern, changed {altered}"
    );
    frames.push(("inlined", nested));
    view.set_function_open(true);
    view.invoke_action("mf-open".into());
    assert!(view.get_function_version().contains("1 references"));
    frames.push(("function-reference", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("close-panel".into());
    view.invoke_action("plugin".into());
    view.invoke_send("plugin-command".into(), 1., 0., 0., 0.);
    view.invoke_action("plugin-preview".into());
    assert!(view.get_plugin_staged(), "{}", view.get_notice());
    frames.push(("extensions", scene.render(&mut renderer)?.to_vec()));
    view.invoke_send("plugin-command".into(), 3., 0., 0., 0.);
    view.invoke_send("plugin-input".into(), 22., 0., 0., 0.);
    view.invoke_send("plugin-parameter".into(), 1., 0., 0., 0.);
    view.invoke_action("plugin-preview".into());
    assert!(view.get_plugin_staged(), "{}", view.get_notice());
    frames.push(("plugin-tools", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("plugin-cancel".into());
    view.invoke_action("package-open".into());
    let tools = dir.join("terrain-kit.json");
    view.set_package_path(tools.to_string_lossy().into_owned());
    for (version, text) in [
        (1, include_str!("samples/kit-1.json")),
        (2, include_str!("samples/kit-2.json")),
    ] {
        std::fs::write(&tools, text)?;
        view.invoke_action("package-check".into());
        assert!(view.get_package_pending(), "{}", view.get_notice());
        view.invoke_action("package-install".into());
        assert!(!view.get_failed(), "{}", view.get_notice());
        if let Ok(output) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::write(format!("{output}/kit-{version}.json"), text)?;
        }
    }
    std::fs::write(&tools, include_str!("samples/kit-traversal.json"))?;
    view.invoke_action("package-check".into());
    assert!(view.get_package_pending(), "{}", view.get_notice());
    view.invoke_action("package-install".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    assert!(
        view.get_package_dependencies()
            .contains("xrack.terrain-kit")
    );
    frames.push(("packages", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("package-close".into());
    view.invoke_action("close-panel".into());
    view.invoke_action("animation-view".into());
    view.invoke_action("graph-open".into());
    view.invoke_action("graph-enable".into());
    view.invoke_action("wb-state-open".into());
    assert!(view.get_work_data().state_bound, "{}", view.get_notice());
    view.invoke_action("wb-space-apply".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    frames.push(("state-blend", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("wb-close".into());
    view.invoke_action("animation-view".into());
    view.invoke_action("graph-open".into());
    view.invoke_action("graph-wire".into());
    view.set_edge_editor(true);
    view.invoke_send("graph-probe".into(), 1., 15., 0., 0.);
    assert!(view.get_probe_active(), "{}", view.get_notice());
    frames.push(("transition", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("graph-probe-clear".into());
    view.invoke_action("motion-break".into());
    view.invoke_action("play".into());
    view.invoke_action("tick".into());
    assert!(view.get_paused(), "{}", view.get_notice());
    frames.push(("motion", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("motion-break".into());
    view.invoke_action("stop".into());
    view.invoke_action("close-panel".into());
    view.invoke_send("select".into(), 2., 0., 0., 0.);
    view.invoke_send("wb-tab".into(), 10., 0., 0., 0.);
    let index = view
        .get_work_lines()
        .iter()
        .position(|v| v.label.contains("Red"))
        .ok_or("no instance color")?;
    view.invoke_send("wb-mi-field".into(), index as f64, 0., 0., 0.);
    view.invoke_send("wb-mi-set".into(), 214., 0., 0., 0.);
    assert!(view.get_work_data().changed, "{}", view.get_notice());
    let tinted = scene.render(&mut renderer)?.to_vec();
    view.invoke_action("wb-mi-compare".into());
    let original = scene.render(&mut renderer)?.to_vec();
    assert!(
        changed(
            &xrack_assets::decode_png(&tinted)?,
            &xrack_assets::decode_png(&original)?
        ) > 100
    );
    frames.push(("instance", tinted));
    view.invoke_action("wb-mi-compare".into());
    view.invoke_action("wb-mi-apply".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_action("wb-close".into());
    view.invoke_send("select".into(), 1., 0., 0., 0.);
    view.invoke_send("wb-tab".into(), 9., 0., 0., 0.);
    view.invoke_send("wb-fx-add".into(), 2., 0., 0., 0.);
    view.invoke_send("wb-fx-add".into(), 3., 0., 0., 0.);
    view.set_work_seconds(0.08);
    let initial = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    view.set_work_seconds(0.64);
    let effects = scene.render(&mut renderer)?.to_vec();
    assert!(changed(&initial, &xrack_assets::decode_png(&effects)?) > 100);
    frames.push(("particles", effects));
    view.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    view.set_work_fx_graph(true);
    for k in [0., 1., 5., 9.] {
        view.invoke_send("wb-fx-node-add".into(), k, 0., 0., 0.);
        assert!(!view.get_failed(), "{}", view.get_notice());
    }
    assert_eq!(view.get_work_data().fx_nodes.len(), 4);
    frames.push(("fx-nodes", scene.render(&mut renderer)?.to_vec()));
    view.set_work_fx_graph(false);
    view.invoke_action("wb-fx-apply".into());
    assert_eq!(view.get_effects().len(), 3, "{}", view.get_notice());
    view.invoke_action("wb-close".into());
    view.invoke_toggle_landscape();
    view.set_ground_tool(12);
    view.set_hardness(50);
    view.set_brush_strength(15);
    view.invoke_send("paint-ground".into(), 123., 160., 185., 143.);
    assert!(!view.get_failed(), "{}", view.get_notice());
    frames.push(("sculpt", scene.render(&mut renderer)?.to_vec()));
    view.set_paint_stack(true);
    view.set_paint_power(95);
    for (material, y) in [(1., 194.), (4., 146.)] {
        view.invoke_send("paint-layer-new".into(), material, 0., 0., 0.);
        view.invoke_send("paint-ground".into(), 120., y + 14., 228., y);
        assert!(!view.get_failed(), "{}", view.get_notice());
    }
    assert_eq!(view.get_paint_rows().len(), 2);
    frames.push(("paint", scene.render(&mut renderer)?.to_vec()));
    view.set_paint_stack(false);
    view.invoke_landscape_tool(1);
    view.set_biome(1);
    view.set_plant_radius(49);
    view.set_density(43);
    view.invoke_send("paint-foliage".into(), 120., 155., 228., 146.);
    assert!(view.get_plant_count() > 0, "{}", view.get_notice());
    frames.push(("vegetation", scene.render(&mut renderer)?.to_vec()));
    view.set_ground_mode(2);
    view.invoke_action("world-all".into());
    let tiles = view.get_region_tiles();
    for (i, j, name) in [(0, 18, "West gate"), (13, tiles.len() - 1, "East grove")] {
        let a = &tiles[i];
        let b = &tiles[j];
        view.invoke_send(
            "world-select".into(),
            a.x + 2.,
            a.y + 2.,
            b.x + 2.,
            b.y + 2.,
        );
        view.set_world_set_name(name.into());
        view.invoke_action("world-set-save".into());
        assert!(!view.get_failed(), "{}", view.get_notice());
    }
    view.invoke_action("world-set-load".into());
    assert_eq!(view.get_world_filter(), 5);
    view.invoke_action("world-quality".into());
    assert!(
        view.get_stream_quality().contains("7 × 7"),
        "{}",
        view.get_notice()
    );
    view.invoke_action("world-light".into());
    assert_eq!(view.get_indirect_mode(), 1);
    frames.push(("world-mask", scene.render(&mut renderer)?.to_vec()));
    view.set_world_saved(true);
    frames.push(("regions", scene.render(&mut renderer)?.to_vec()));
    view.set_world_saved(false);
    view.invoke_action("world-all".into());
    view.invoke_toggle_landscape();
    let gi = scene.render(&mut renderer)?.to_vec();
    let lit = xrack_assets::decode_png(&gi)?;
    frames.push(("lighting", gi));
    view.invoke_toggle_landscape();
    view.set_ground_mode(2);
    view.invoke_action("world-light".into());
    view.invoke_action("world-light".into());
    view.invoke_toggle_landscape();
    assert_eq!(view.get_indirect_mode(), 0);
    let neutral = xrack_assets::decode_png(scene.render(&mut renderer)?)?;
    let changed = (165..550)
        .flat_map(|y| (300..870).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let k = (y * neutral.size[0] as usize + x) * 4;
            lit.rgba[k..k + 3] != neutral.rgba[k..k + 3]
        })
        .count();
    assert!(changed > 300, "indirect light pixels {changed}");
    view.invoke_toggle_landscape();
    view.set_ground_mode(2);
    view.invoke_action("world-light".into());
    view.invoke_toggle_landscape();
    view.invoke_preferences("tabs".into(), 0);
    view.invoke_dock(1, 2, 1.);
    view.invoke_dock(3, 3, 1.);
    view.set_right_ratio(0.45);
    for _ in 0..300 {
        view.invoke_action("world-poll".into());
        if !view.get_mesh_pending() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    assert!(
        view.get_mesh_instances() > 0,
        "active meshes {} / {}",
        view.get_mesh_status(),
        view.get_notice()
    );
    for _ in 0..3 {
        scene.render(&mut renderer)?;
        view.invoke_action("world-poll".into());
    }
    assert!(
        view.get_mesh_draws() > 0,
        "missing GPU draw: {}",
        view.get_mesh_status()
    );
    assert!(view.get_voxel_updates() > 0, "no voxel updates");
    assert_eq!(view.get_scene_lamps().len(), 1);
    frames.push(("workspace", scene.render(&mut renderer)?.to_vec()));
    view.invoke_select_language("zh-CN".into());
    frames.push(("workspace-zh", scene.render(&mut renderer)?.to_vec()));
    view.invoke_select_language("en-US".into());
    view.invoke_dock(3, 4, 1.);
    view.invoke_dock(1, 4, 1.);
    view.set_float_x(0.76);
    view.set_float_width(338.);
    assert_eq!(view.get_float_active(), 1);
    frames.push(("float", scene.render(&mut renderer)?.to_vec()));
    view.invoke_dock(0, 4, 1.);
    view.invoke_dock(0, -2, 0.);
    view.invoke_dock(3, -1, 0.);
    view.invoke_dock(3, -3, 0.);
    assert!(view.get_tiled_float(), "{}", view.get_notice());
    frames.push(("tiled", scene.render(&mut renderer)?.to_vec()));
    view.invoke_dock(3, -4, 0.);
    view.invoke_dock(0, 0, 0.);
    view.invoke_dock(1, 2, 1.);
    view.invoke_dock(3, 3, 1.);
    view.invoke_preferences("tabs".into(), 0);
    {
        use xrack_runtime::Component;
        view.invoke_action("tools-open".into());
        view.invoke_action("gizmo-local".into());
        let windows = view.secondary_windows().ok_or("tools missing")?;
        let mut tools =
            PreviewScene::new(windows[0].mount().ok_or("failed to mount tools window")?);
        assert!(view.get_history_rows().len() > 3);
        let mut screenshots = Vec::new();
        for (tab, title) in [
            (0, "transactions"),
            (1, "gizmo"),
            (2, "extension-panel"),
            (3, "prefab-resources"),
        ] {
            view.set_tools_tab(tab);
            view.invoke_action("ext-refresh".into());
            screenshots.push(tools.render(&mut renderer)?.to_vec());
            frames.push((title, screenshots.last().unwrap().clone()));
        }
        assert_ne!(screenshots[0], screenshots[1]);
        assert_ne!(screenshots[1], screenshots[2]);
        assert_ne!(screenshots[2], screenshots[3]);
        assert!(!view.get_extension_items().is_empty());
        windows[0].closed();
        view.set_tools_open(false);
        view.invoke_action("layer-open".into());
        for (id, name) in [(2., "Watch patrol"), (3., "Defense"), (1., "Hero FX")] {
            view.invoke_send("select".into(), id, 0., 0., 0.);
            view.set_layer_name(name.into());
            view.invoke_action("layer-new".into());
            assert!(!view.get_failed(), "{}", view.get_notice());
        }
        let w = view.secondary_windows().ok_or("missing layer window")?;
        let mut layers = PreviewScene::new(w[0].mount().ok_or("no layer mount")?);
        frames.push(("data-layers", layers.render(&mut renderer)?.to_vec()));
        view.set_layer_name("Outpost".into());
        view.invoke_send("layer-choose".into(), 0., 0., 0., 0.);
        view.invoke_action("layer-compose".into());
        assert!(!view.get_failed(), "{}", view.get_notice());
        view.invoke_action("layer-preview".into());
        assert!(
            view.get_layer_review().contains("→"),
            "{}",
            view.get_notice()
        );
        frames.push(("layer-preview", layers.render(&mut renderer)?.to_vec()));
        view.invoke_action("undo".into());
        assert_eq!(view.get_layer_rows().len(), 3);
        w[0].closed();
        view.set_layers_open(false);
        view.invoke_action("details-open".into());
        view.set_details_search("Appearance".into());
        view.invoke_action("details-filter".into());
        if let Some(row) = view
            .get_details_rows()
            .iter()
            .find(|row| row.label.contains("Yaw"))
        {
            view.invoke_send("details-select".into(), row.key as f64, 0., 0., 0.);
        }
        assert!(view.get_details_active());
        let w = view.secondary_windows().ok_or("missing details window")?;
        let mut details = PreviewScene::new(w[0].mount().ok_or("no inspector mount")?);
        frames.push(("details", details.render(&mut renderer)?.to_vec()));
        w[0].closed();
        view.set_details_open(false);
        view.invoke_action("lab-open".into());
        view.invoke_action("lab-start".into());
        assert!(view.get_lab_active(), "{}", view.get_lab_message());
        view.set_lab_lag(4);
        view.set_lab_loss(20);
        view.set_lab_input_lag(2);
        view.set_lab_uplink_loss(60);
        view.set_lab_jitter(4);
        view.invoke_send("lab-instance".into(), 1., 0., 0., 0.);
        view.invoke_action("lab-possess".into());
        view.invoke_send("lab-input".into(), 1., 0., 0., 0.);
        for i in 0..96 {
            if i == 25 || i == 51 {
                view.invoke_action("lab-connect".into());
            }
            if i == 58 {
                view.invoke_send("lab-input".into(), 0., 0., 0., 0.);
            }
            view.invoke_action("lab-step".into());
        }
        assert_eq!(view.get_lab_frame(), 96, "{}", view.get_lab_message());
        assert!(view.get_lab_bytes() > 0 && view.get_lab_dropped() > 0);
        let w = view.secondary_windows().ok_or("missing lab window")?;
        let mut lab = PreviewScene::new(w[0].mount().ok_or("no lab mount")?);
        frames.push(("play-lab", lab.render(&mut renderer)?.to_vec()));
        assert_eq!(view.get_lab_rejoins(), 1);
        view.invoke_action("lab-export".into());
        if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::copy(view.get_lab_capture(), format!("{dir}/network.csv"))?;
        }
        w[0].closed();
        view.invoke_action("lab-close".into());
    }

    view.invoke_action("save".into());
    assert!(!view.get_failed(), "{}", view.get_notice());

    {
        use xrack_runtime::Component;
        view.set_profile_open(true);
        view.invoke_action("play".into());
        assert!(view.get_playing(), "{}", view.get_notice());
        for _ in 0..16 {
            view.invoke_action("step".into());
            scene.render(&mut renderer)?;
            renderer.poll_viewport_gpu_timing();
        }
        view.invoke_action("profile-freeze".into());
        assert!(!view.get_profile_bars().is_empty());
        let windows = view.secondary_windows().ok_or("no profiler registration")?;
        assert_eq!(windows.len(), 1);
        let mut trace = PreviewScene::new(windows[0].mount().ok_or("no profiler")?);
        frames.push(("profile", trace.render(&mut renderer)?.to_vec()));
        assert!(
            view.get_profile_view().contains("Paint"),
            "{}",
            view.get_profile_view()
        );
        view.invoke_action("profile-export".into());
        assert!(!view.get_failed(), "{}", view.get_notice());
        if let Ok(target) = std::env::var("IRONWOOD_CAPTURE") {
            for name in ["frames.csv", "systems.csv", "viewport.csv"] {
                std::fs::copy(
                    std::path::Path::new(&view.get_profile_path()).join(name),
                    std::path::Path::new(&target).join(name),
                )?;
            }
        }
        windows[0].closed();
        view.invoke_action("stop".into());
    }
    // Gravity uses the flat scene. The entry scene has sculpted terrain.
    view.invoke_send("open-scene".into(), 0., 0., 0., 0.);
    // Create both bodies through the same commands as a local edit session.
    for id in [9, 8] {
        view.invoke_send("select".into(), f64::from(id), 0., 0., 0.);
        view.invoke_open_workbench();
        view.invoke_send("wb-tab".into(), 6., 0., 0., 0.);
        if id == 8 {
            let target = view
                .get_work_rows()
                .iter()
                .position(|r| r.key == 9)
                .ok_or("missing joint target")?;
            view.invoke_send("wb-pick".into(), target as f64, 0., 0., 0.);
            view.invoke_action("wb-gravity".into());
            view.invoke_send("wb-spherical".into(), 1., 0., 0., 0.);
        }
        view.invoke_action("wb-apply".into());
        assert!(!view.get_failed(), "{}", view.get_notice());
        view.invoke_action("wb-close".into());
    }
    assert!(!view.get_joint_path().is_empty());
    let x = view.get_axis_x() + view.get_axes()[0].dx;
    let y = view.get_axis_y() + view.get_axes()[0].dy;
    let before = view.get_joint_path();
    view.invoke_send("canvas".into(), x, y, x + 40., y);
    assert_ne!(before, view.get_joint_path());
    frames.push(("joint", scene.render(&mut renderer)?.to_vec()));
    view.invoke_send("open-scene".into(), 1., 0., 0., 0.);
    view.invoke_send("select".into(), 1., 0., 0., 0.);
    view.invoke_action("xr-open".into());
    view.invoke_action("xr-create".into());
    view.set_xr_palette(true);
    view.invoke_xr_category(1);
    let method = view
        .get_xr_fields()
        .iter()
        .find(|r| r.path == "via-skill-target-turn-by")
        .ok_or("missing method")?
        .slot;
    view.invoke_send("xr-call".into(), method as f64, 0., 0., 0.);
    view.set_xr_palette(true);
    view.invoke_xr_category(2);
    let event = view
        .get_xr_fields()
        .iter()
        .find(|r| r.path == "via-skill-target-ready")
        .ok_or("missing event")?
        .slot;
    view.invoke_send("xr-subscribe".into(), event as f64, 0., 0., 0.);
    assert!(!view.get_failed(), "{}", view.get_notice());
    frames.push(("route", scene.render(&mut renderer)?.to_vec()));
    view.set_xr_component_name("PatrolTurn".into());
    view.invoke_action("xr-publish".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.set_xr_shelf(true);
    frames.push(("library", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("xr-unique".into());
    let template = view.get_xr_source().replace(
        "let angle = frame * 2 % 360;",
        "let speed = 2; let angle = frame * speed % 360;",
    );
    view.set_xr_buffer(template);
    view.invoke_action("xr-apply".into());
    view.invoke_action("xr-bp-open".into());
    view.set_bp_name("Spinner".into());
    view.invoke_action("xr-bp-create".into());
    assert_eq!(view.get_bp_params().len(), 1, "{}", view.get_notice());
    view.invoke_action("xr-bp-param".into());
    view.set_bp_value("5".into());
    view.set_bp_name("Fast".into());
    view.invoke_action("xr-bp-derive".into());
    view.invoke_action("xr-bp-mount".into());
    view.invoke_action("xr-bp-param".into());
    view.set_bp_value("6".into());
    view.invoke_action("xr-bp-override".into());
    assert!(!view.get_failed(), "{}", view.get_notice());
    frames.push(("project", scene.render(&mut renderer)?.to_vec()));
    view.set_asset_shelf(false);
    view.set_xr_shelf(false);
    view.set_xr_palette(false);
    view.invoke_send("xr-select".into(), 2., 0., 0., 0.);
    view.set_xr_rule_source("tick".into());
    view.set_xr_rule_limit("3".into());
    view.set_xr_rule_every("2".into());
    view.invoke_action("xr-rule-apply".into());
    assert!(view.get_xr_marked(), "{}", view.get_notice());
    // Finish the selection change before opening the condition form for it.
    scene.render(&mut renderer)?;
    view.set_xr_editing_rule(view.get_xr_key());
    frames.push(("break-filter", scene.render(&mut renderer)?.to_vec()));
    assert_eq!(view.get_xr_editing_rule(), view.get_xr_key());
    view.set_xr_editing_rule(-1);
    view.invoke_action("play".into());
    for _ in 0..4 {
        view.invoke_action("tick".into());
    }
    assert!(
        view.get_paused() && view.get_xr_hit(),
        "{} {}",
        view.get_notice(),
        view.get_xr_rule_summary()
    );
    frames.push(("break-hit", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("xr-pin-sample".into());
    view.invoke_action("xr-older".into());
    assert!(view.get_xr_baseline(), "{}", view.get_notice());
    frames.push(("compare-trace", scene.render(&mut renderer)?.to_vec()));
    view.invoke_action("stop".into());

    capture_material_diagnostics(&dir, &mut renderer, &mut frames)?;
    capture_remote_sessions(&dir, &mut renderer, &mut frames)?;
    if let Ok(output) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::copy(
            dir.join("materials.json"),
            format!("{output}/materials.json"),
        )?;
        let layout = dir.join(".xrack-recovery.layout");
        if layout.is_file() {
            std::fs::copy(layout, format!("{output}/workspace.json"))?;
        }
        std::fs::copy(dir.join("assets.json"), format!("{output}/assets.json"))?;
        std::fs::copy(
            dir.join("assets/donor.gltf"),
            format!("{output}/donor.gltf"),
        )?;
        std::fs::copy(dir.join("arena.xrscene"), format!("{output}/arena.xrscene"))?;
        std::fs::copy(
            dir.join("blueprints.json"),
            format!("{output}/blueprints.json"),
        )?;
        for (name, frame) in frames {
            std::fs::write(format!("{output}/{name}.png"), frame)?;
        }
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

fn capture_material_diagnostics(
    dir: &std::path::Path,
    renderer: &mut Renderer,
    frames: &mut Vec<(&'static str, Vec<u8>)>,
) -> Result<(), Box<dyn std::error::Error>> {
    // Keep material diagnostics independent of the shared function fixture.
    {
        let sample = dir.join("packed-preview");
        projects::create(&sample, "arena")?;
        let (mut p, _scope) = studio::open_project(&sample, false)?;
        p.invoke_send("select".into(), 1., 0., 0., 0.);
        p.invoke_action("model".into());
        p.invoke_action("graph-material".into());
        p.invoke_action("graph-example".into());
        let weak = p.as_weak();
        let mut preview = PreviewScene::new(Box::new(p));
        let mut p = weak.upgrade().ok_or("material view missing")?;
        let pixels = xrack_assets::decode_png(preview.render(renderer)?)?;
        for k in [9., 10., 11., 12., 0.] {
            p.invoke_send("graph-new".into(), k, 0., 0., 0.);
        }
        for (from, to) in [(1., 6.), (6., 7.), (1., 5.), (5., 9.)] {
            p.invoke_send("graph-connect".into(), from, to, 0., 0.);
            assert!(!p.get_failed(), "{from} -> {to} {}", p.get_notice());
        }
        p.invoke_send("graph-node".into(), 9., 0., 0., 0.);
        for (index, value) in [(1., 141.), (2., 66.)] {
            p.invoke_send("graph-value".into(), 9., index, value, 0.);
        }
        p.invoke_action("graph-layout".into());
        let graph = preview.render(renderer)?.to_vec();
        let output = xrack_assets::decode_png(&graph)?;
        let changes = (252..410)
            .flat_map(|y| (272..435).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = (y * pixels.size[0] as usize + x) * 4;
                pixels.rgba[i..i + 3] != output.rgba[i..i + 3]
            })
            .count();
        assert!(changes > 100, "PBR pixels {changes}");
        // Restrict the check to the sphere. A failed hook renders gray
        // fallback pixels, which still differ from the original material.
        let colored = (282..395)
            .flat_map(|y| (299..401).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = (y * output.size[0] as usize + x) * 4;
                output.rgba[i].abs_diff(output.rgba[i + 2]) > 14
            })
            .count();
        assert!(
            colored > 1000,
            "material lost color on the sphere ({colored})"
        );
        frames.push(("pbr", graph));
        // A change to the red channel can change visibility but never albedo.
        let mut channel_pixels =
            |mode: i64, red: f64| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
                p.invoke_send("graph-node".into(), 9., 0., 0., 0.);
                p.set_swatch_view(mode);
                p.invoke_send("graph-value".into(), 9., 0., red, 0.);
                assert!(!p.get_failed(), "{}", p.get_notice());
                let img = xrack_assets::decode_png(preview.render(renderer)?)?;
                let mut crop = Vec::new();
                for y in 306..376 {
                    let start = (y * img.size[0] as usize + 318) * 4;
                    crop.extend_from_slice(&img.rgba[start..start + 280]);
                }
                Ok(crop)
            };
        assert_eq!(channel_pixels(2, 0.)?, channel_pixels(2, 255.)?);
        assert_eq!(channel_pixels(5, 0.)?, channel_pixels(5, 255.)?);
        let dark = channel_pixels(1, 0.)?;
        let bright = channel_pixels(1, 255.)?;
        assert!(dark.as_chunks::<4>().0.iter().all(|c| c[0] < 4));
        assert!(bright.as_chunks::<4>().0.iter().all(|c| c[0] > 245));
        assert_ne!(channel_pixels(0, 0.)?, channel_pixels(0, 255.)?);
        p.set_swatch_view(1);
        frames.push(("ao", preview.render(renderer)?.to_vec()));
        p.set_swatch_view(0);
        p.set_show_program(true);
        p.invoke_action("material-log".into());
        assert_eq!(p.get_material_diagnostics().len(), 9, "{}", p.get_notice());
        assert!(p.get_finish_info().contains("ORM"));
        frames.push(("shader", preview.render(renderer)?.to_vec()));
        p.invoke_action("save".into());
        assert!(!p.get_failed(), "{}", p.get_notice());
        if let Ok(path) = std::env::var("IRONWOOD_CAPTURE") {
            std::fs::copy(
                sample.join("arena.xrscene"),
                std::path::Path::new(&path).join("pbr.xrscene"),
            )?;
        }
    }

    Ok(())
}

fn capture_remote_sessions(
    dir: &std::path::Path,
    renderer: &mut Renderer,
    frames: &mut Vec<(&'static str, Vec<u8>)>,
) -> Result<(), Box<dyn std::error::Error>> {
    // Exercise the actual socket client in player mode, using the saved
    // project including its layered terrain, particle stack and state tree.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    // The local futures own complete Studio sessions across await points.
    // Keep them pinned on the heap while the renderer remains on this thread.
    let players = Box::pin(async {
        let server = studio::PlayServer::bind(dir, "127.0.0.1:0".parse()?, None).await?;
        let addr = server.address()?;
        let task = tokio::task::spawn_local(server.run());
        let (mut client, scope) = studio::join_play(dir, addr, None, None).await?;
        let (_viewer, _observer) = studio::join_play(dir, addr, None, None).await?;
        client.set_remote_panel(true);
        client.invoke_send("canvas".into(), 0., 0., 440., 240.);
        client.invoke_send("canvas".into(), 0., 0., 470., 240.);
        for _ in 0..24 {
            tokio::time::sleep(std::time::Duration::from_millis(23)).await;
            client.invoke_action("tick".into());
        }
        client.invoke_action("remote-rollback".into());
        for _ in 0..65 {
            tokio::time::sleep(std::time::Duration::from_millis(18)).await;
            client.invoke_action("tick".into());
            if client.get_verified_rollbacks() + client.get_replay_fallbacks() > 0 {
                break;
            }
        }
        assert!(client.get_player() && client.get_playing());
        assert!(!client.get_failed(), "{}", client.get_notice());
        assert!(
            client.get_remote_info().contains("2 players"),
            "{}",
            client.get_remote_info()
        );
        task.abort();
        Ok::<_, Box<dyn std::error::Error>>((client, scope))
    });
    let (client, _connection) = local.block_on(&rt, players)?;
    let mut remote = PreviewScene::new(Box::new(client));
    frames.push(("remote-play", remote.render(renderer)?.to_vec()));
    let merge_review = Box::pin(async {
        let folder = dir.join("collaboration");
        projects::create(&folder, "empty")?;
        let mut host =
            studio::Authority::open("127.0.0.1:0".parse()?, &folder.join("scene.xrscene")).await?;
        let addr = host.address()?;
        let server = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
        });
        let (mut first, _first) = studio::join(addr, folder.join("first.xrscene"), &[]).await?;
        let (mut second, scope) = studio::join(addr, folder.join("second.xrscene"), &[]).await?;
        first.invoke_send("move".into(), 1., 0., 0., 0.);
        second.invoke_send("move".into(), -1., 0., 0., 0.);
        for _ in 0..100 {
            first.invoke_action("sync-tick".into());
            if !first.get_dirty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        for _ in 0..100 {
            second.invoke_action("sync-tick".into());
            if second.get_conflict() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        second.invoke_action("resolve-open".into());
        assert!(second.get_resolve_open(), "{}", second.get_notice());
        second.invoke_action("resolve-local".into());
        server.abort();
        Ok::<_, Box<dyn std::error::Error>>((second, scope))
    });
    let (review, _owner) = local.block_on(&rt, merge_review)?;
    let mut merge = PreviewScene::new(Box::new(review));
    frames.push(("merge", merge.render(renderer)?.to_vec()));

    Ok(())
}

fn tile_obj() -> Result<String, std::fmt::Error> {
    use std::fmt::Write;
    // Continuous, untextured rigid surface with enough triangles to force
    // the native importer to choose a streamed budget.
    let mut grid = String::new();
    const SIDE: usize = 20;
    for z in 0..=SIDE {
        for x in 0..=SIDE {
            writeln!(grid, "v {x} 0 {z}")?;
        }
    }
    for z in 0..SIDE {
        for x in 0..SIDE {
            let k = z * (SIDE + 1) + x + 1;
            writeln!(grid, "f {k} {} {}", k + SIDE + 1, k + 1)?;
            writeln!(grid, "f {} {} {}", k + 1, k + SIDE + 1, k + SIDE + 2)?;
        }
    }
    Ok(grid)
}

#[test]
fn paged_model_mounts_on_gpu_and_falls_back_without_double_drawing()
-> Result<(), Box<dyn std::error::Error>> {
    let project = std::env::temp_dir().join(format!("studio-streamed-{}", std::process::id()));
    projects::create(&project, "arena")?;
    std::fs::write(project.join("assets/beacon.obj"), tile_obj()?)?;
    let (mut view, _scope) = studio::open_project(&project, false)?;
    view.invoke_action("model".into());
    view.invoke_send("select".into(), 4., 0., 0., 0.);
    view.invoke_action("camera-focus".into());
    view.invoke_open_workbench();
    view.invoke_send("wb-tab".into(), 3., 0., 0., 0.);
    view.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    view.invoke_action("wb-geometry".into());
    for _ in 0..1000 {
        if !view.get_work_data().study_pending {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        view.invoke_action("wb-geometry-poll".into());
    }
    let rows = view.get_work_data().study_rows.snapshot();
    let slot = rows
        .iter()
        .position(|r| r.chosen && r.label.contains("streaming"))
        .unwrap_or_else(|| {
            panic!(
                "expected streamable grid: {:?}",
                rows.iter().map(|r| &r.label).collect::<Vec<_>>()
            )
        });
    view.invoke_send("wb-geometry-apply".into(), slot as f64, 0., 0., 0.);
    assert!(!view.get_failed(), "{}", view.get_notice());
    view.invoke_action("wb-close".into());
    for _ in 0..800 {
        if !view.get_mesh_pending() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(6));
        view.invoke_action("world-poll".into());
    }
    assert!(
        view.get_paged_instances() > 0,
        "{} {}",
        view.get_mesh_status(),
        view.get_notice()
    );
    assert_eq!(
        view.get_paged_instances(),
        view.get_points().iter().filter(|p| p.gpu_active).count() as i64
    );
    let weak = view.as_weak();
    let mut surface = PreviewScene::new(Box::new(view));
    let mut view = weak.upgrade().ok_or("scene unavailable")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for _ in 0..8 {
        surface.render(&mut renderer)?;
        view.invoke_action("world-poll".into());
    }
    assert!(view.get_mesh_draws() > 0, "{}", view.get_mesh_status());
    assert!(view.get_mesh_status().is_empty());
    if let Ok(folder) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(
            format!("{folder}/streaming.png"),
            surface.render(&mut renderer)?,
        )?;
        std::fs::write(
            format!("{folder}/mesh.csv"),
            format!(
                "draws,instances,uploads\n{},{},{}\n",
                view.get_mesh_draws(),
                view.get_paged_instances(),
                view.get_mesh_uploads()
            ),
        )?;
    }
    view.invoke_action("undo".into());
    assert!(view.get_world_extensions().is_empty());
    assert!(!view.get_points().iter().any(|p| p.gpu_active));
    surface.render(&mut renderer)?;
    std::fs::remove_dir_all(project)?;
    Ok(())
}

// Exercise a real multi-model scene switch even when a separate installed
// project is unavailable. Reuse the same assertions for distribution checks.
fn create_stream_test(root: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::fs;
    use xrack_game::{
        authoring::GeometryBudget,
        map::WorldMap,
        scenes::SceneCatalog,
        terrain::{Surface, Terrain},
    };
    projects::create(root, "arena")?;
    let assets = root.join("assets.json");
    let mut db = xrack_assets::AssetDatabase::from_manifest(&fs::read(&assets)?)?;
    // Two connected material regions, each with an independent texture and
    // page table. Keep one small, fully resident band next to a streamed
    // region and continuous UVs at their material seam.
    let mut mesh = String::from("mtllib tile.mtl\n");
    for z in 0..=20 {
        for x in 0..=20 {
            mesh.push_str(&format!(
                "v {x} 0 {z}\nvt {} {}\n",
                x as f32 / 20.,
                z as f32 / 20.
            ));
        }
    }
    for z in 0..20 {
        if z == 0 {
            mesh.push_str("usemtl slate\n");
        }
        if z == 2 {
            mesh.push_str("usemtl stone\n");
        }
        for x in 0..20 {
            let k = z * 21 + x + 1;
            for [a, b, c] in [[k, k + 21, k + 1], [k + 1, k + 21, k + 22]] {
                mesh.push_str(&format!("f {a}/{a} {b}/{b} {c}/{c}\n"));
            }
        }
    }
    fs::write(root.join("assets/tile.obj"), mesh)?;
    fs::write(
        root.join("assets/tile.mtl"),
        "newmtl slate\nKd 1 1 1\nmap_Kd slate.png\nnewmtl stone\nKd 1 1 1\nmap_Kd stone.png\n",
    )?;
    for (name, color) in [("slate", [92u8, 154, 170]), ("stone", [179u8, 161, 111])] {
        let mut pixels = Vec::new();
        for y in 0..256 {
            for x in 0..256 {
                let line = (x + 32 * ((y / 32) % 2)) % 64 < 3 || y % 32 < 3;
                let grain = ((x * 17 + y * 7 + x * y) % 18) as u8;
                pixels.extend(color.map(|v| if line { v / 2 } else { v + grain }));
                pixels.push(255);
            }
        }
        xrack_assets::write_rgba_png(
            fs::File::create(root.join(format!("assets/{name}.png")))?,
            [256, 256],
            &pixels,
        )?;
    }
    db.register(
        "tile.obj",
        "assets/tile.obj".into(),
        [
            "assets/tile.mtl".into(),
            "assets/slate.png".into(),
            "assets/stone.png".into(),
        ]
        .into(),
    )?;
    fs::write(assets, db.manifest()?)?;
    let scenes = root.join("scenes.json");
    let mut catalog = SceneCatalog::decode(&fs::read(&scenes)?)?;
    catalog.add("motion")?;
    catalog.add("stream")?;
    fs::write(scenes, catalog.encode()?)?;

    let mut stream = WorldMap::new([32, 20], [32, 32])?;
    stream.place("spawn", [489, 330])?;
    for z in 0..7 {
        for x in 0..11 {
            let at = [201 + 59 * x, 138 + 59 * z];
            stream.place("tile.obj", at)?;
            if x % 2 == 0 && z % 2 == 0 {
                stream.place("beacon.obj", at)?;
            }
        }
    }
    for model in ["tile.obj", "beacon.obj"] {
        stream.scene.gpu_models.insert(
            model.into(),
            GeometryBudget {
                kib: 128,
                voxel: true,
            },
        );
    }
    fs::write(root.join("stream.xrscene"), stream.to_scene()?)?;

    let mut motion = WorldMap::new([32, 20], [32, 32])?;
    let actor = motion.place("spawn", [210, 320])?;
    motion.set_components(
        actor,
        [
            ("Animator".into(), Default::default()),
            (
                "Visual".into(),
                [("model".into(), "prism.gltf".into())].into(),
            ),
            (
                "Appearance".into(),
                [("yaw".into(), "0".into()), ("scale".into(), "170".into())].into(),
            ),
            (
                "RootMotion".into(),
                [
                    ("clip".into(), "Travel".into()),
                    ("duration_ms".into(), "480".into()),
                    ("samples.len".into(), "2".into()),
                    ("samples[0].x".into(), "0".into()),
                    ("samples[0].z".into(), "0".into()),
                    ("samples[1].x".into(), "840".into()),
                    ("samples[1].z".into(), "0".into()),
                ]
                .into(),
            ),
            (
                "CharacterMotor".into(),
                [
                    ("radius".into(), "0.25".into()),
                    ("segment".into(), "0.3".into()),
                ]
                .into(),
            ),
        ]
        .into(),
    )?;
    let wall = motion.place("gate", [408, 320])?;
    motion.set_components(
        wall,
        [(
            "Collider".into(),
            [
                ("$version".into(), "2".into()),
                ("shape".into(), "box".into()),
                ("radius".into(), "85".into()),
                ("bounce".into(), "0".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    motion.scene.terrain = Some(Terrain::sample(
        [36, 20],
        100,
        |[x, _]| ((x + 10.) * 11.).clamp(-60., 90.).round() as i16,
        |_| Surface::Grass,
    )?);
    fs::write(root.join("motion.xrscene"), motion.to_scene()?)?;
    Ok(())
}

#[test]
fn generated_package_preserves_viewport_registrations_and_physics()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::scenes::SceneCatalog;
    let fixture = std::env::var_os("XRACK_CAPTURE_STUDIO");
    let mut folder = std::env::temp_dir().join(format!("studio-mixed-{}", std::process::id()));
    if let Some(root) = &fixture {
        folder = root.into()
    } else {
        create_stream_test(&folder)?;
    }
    let catalog = SceneCatalog::decode(&std::fs::read(folder.join("scenes.json"))?)?;
    let slot = |name: &str| {
        catalog
            .names()
            .iter()
            .position(|s| s == name)
            .map(|i| i as f64)
            .ok_or("missing test scene")
    };
    let output = std::env::var_os("IRONWOOD_CAPTURE").map(std::path::PathBuf::from);
    let (mut app, _scope) = studio::open_project(&folder, false)?;
    app.invoke_send("open-scene".into(), slot("stream")?, 0., 0., 0.);
    app.invoke_action("model".into());
    assert!(
        app.get_scene_label().starts_with("stream"),
        "{}",
        app.get_notice()
    );
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut view = weak.upgrade().ok_or("missing level")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for _ in 0..500 {
        if view.get_mesh_instances() >= 101 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
        view.invoke_action("world-poll".into());
    }
    assert_eq!(
        view.get_mesh_instances(),
        101,
        "{} {}",
        view.get_mesh_status(),
        view.get_notice()
    );
    assert_eq!(view.get_paged_instances(), 77);
    assert_eq!(view.get_gpu_surfaces(), 3);
    assert_eq!(view.get_gpu_textures(), 2);
    assert_eq!(
        view.get_light_cascades(),
        if fixture.is_none() { 3 } else { 2 }
    );
    if fixture.is_none()
        && let Some(dir) = &output
    {
        for f in ["tile.obj", "tile.mtl", "slate.png", "stone.png"] {
            std::fs::copy(folder.join("assets").join(f), dir.join(f))?;
        }
    }
    let mut csv = "frame,instances,paged,draws,uploads,volume_updates,material_batches,virtual_albedos,tile_uploads,cascades\n".to_string();
    use std::fmt::Write;
    for i in 0..18 {
        scene.render(&mut renderer)?;
        view.invoke_action("world-poll".into());
        writeln!(
            csv,
            "{i},{},{},{},{},{},{},{},{},{}",
            view.get_mesh_instances(),
            view.get_paged_instances(),
            view.get_mesh_draws(),
            view.get_mesh_uploads(),
            view.get_voxel_updates(),
            view.get_gpu_surfaces(),
            view.get_gpu_textures(),
            view.get_texture_uploads(),
            view.get_light_cascades()
        )?;
    }
    assert!(
        view.get_voxel_updates() > 0 && view.get_mesh_draws() > 0,
        "{} {csv}",
        view.get_mesh_status()
    );
    assert!(
        view.get_texture_uploads() > 0 && view.get_mesh_uploads() > 0,
        "{csv}"
    );
    if let Some(output) = &output {
        std::fs::write(output.join("live-geometry.csv"), csv)?;
        std::fs::write(
            output.join("live-geometry.png"),
            scene.render(&mut renderer)?,
        )?;
    }
    view.invoke_send("open-scene".into(), slot("motion")?, 0., 0., 0.);
    assert!(view.get_scene_label().starts_with("motion"));
    assert!(view.get_world_extensions().is_empty());
    assert_eq!(view.get_gpu_textures(), 0);
    assert_eq!(view.get_light_cascades(), 0);
    view.invoke_action("model".into());
    view.invoke_action("play".into());
    let first = view.get_points()[0].clone();
    for _ in 0..93 {
        view.invoke_action("tick".into());
    }
    assert!(!view.get_failed(), "{}", view.get_notice());
    let end = view.get_points()[0].clone();
    assert!(
        end.x > first.x + 1. && end.base_y > first.base_y + 0.09,
        "{:?} -> {:?}",
        (first.x, first.base_y),
        (end.x, end.base_y)
    );
    let image = scene.render(&mut renderer)?;
    if let Some(output) = output {
        std::fs::write(output.join("grade.png"), image)?;
    }
    if fixture.is_none() {
        std::fs::remove_dir_all(folder)?;
    }
    Ok(())
}

#[test]
fn studio_workspace_renders_named_layouts_and_mixed_edits_at_native_density()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-workspace-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    ui.invoke_action("model".into());
    ui.invoke_select_language("zh-CN".into());
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    let window = ui.as_weak();
    let mut scene = PreviewScene::new(Box::new(ui));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = window.upgrade().ok_or("Missing Studio")?;
    let mut capture = |name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let frame = scene.render_scaled(&mut renderer, 2.)?.to_vec();
        if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("workspace-{name}.png")),
                &frame,
            )?;
        }
        Ok(frame)
    };
    for (id, name) in [
        (0, "Scene editing"),
        (1, "Camera review"),
        (2, "Asset placement"),
    ] {
        ui.invoke_preset(id);
        ui.set_layout_name(name.into());
        ui.invoke_preferences("create-layout".into(), 0);
        assert!(!ui.get_failed(), "{}", ui.get_notice());
    }
    assert_eq!(ui.get_profiles().len(), 3);
    ui.set_layout_menu(true);
    let layouts = capture("presets")?;
    ui.invoke_preferences("restore".into(), 0);
    if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
        std::fs::copy(
            root.join(".xrack-recovery.layout"),
            std::path::PathBuf::from(dir).join("named.layout"),
        )?;
    }
    assert!(!ui.get_layout_menu());
    assert!(!ui.get_dirty());
    let level = capture("level")?;
    assert_ne!(layouts, level);
    for (field, value) in [
        ("enable-3d", ""),
        ("x", "-3.125"),
        ("y", "1.75"),
        ("roll", "17.5"),
        ("scale_x", "1.25"),
        ("scale_z", "0.8"),
    ] {
        ui.invoke_edit_transform(1, field.into(), value.into());
        assert!(!ui.get_failed(), "{}", ui.get_notice());
    }
    assert_eq!(ui.get_axes_input().len(), 9);
    assert_ne!(level, capture("spatial")?);
    for _ in 0..6 {
        ui.invoke_action("undo".into());
    }
    assert!(!ui.get_dirty());
    ui.invoke_edit_transform(1, "yaw".into(), "72".into());
    ui.invoke_send("select".into(), 2., 0., 0., 0.);
    ui.invoke_edit_transform(2, "yaw".into(), "32".into());
    ui.invoke_action("multi".into());
    ui.invoke_send("select".into(), 1., 0., 0., 0.);
    if !ui.get_properties() {
        ui.invoke_action("properties".into());
    }
    for _ in 0..60 {
        if ui.get_component_name().starts_with("Appearance") {
            break;
        }
        ui.invoke_send("component".into(), 1., 0., 0., 0.);
    }
    assert!(ui.get_fields().iter().any(|f| f.mixed && f.key == "yaw"));
    let view = capture("inspector")?;
    ui.set_modified_only(true);
    ui.invoke_action("filter-fields".into());
    assert!(ui.get_fields().iter().all(|f| f.modified));
    assert_ne!(view, capture("overrides")?);
    ui.invoke_select_language("en-US".into());
    capture("overrides-en")?;
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn terrain_pattern_panel_renders_the_rule_and_variant_preview()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    let root = std::env::temp_dir().join(format!("terrain-studio-{}", std::process::id()));
    projects::create(&root, "empty")?;
    let image = root.join("Estuary.png");
    // A procedural shoreline sheet keeps the visual check independent of
    // external artwork and of the desktop display scale.
    let palette = [
        [44, 113, 144, 255],
        [65, 151, 166, 255],
        [127, 204, 191, 255],
        [235, 213, 151, 255],
        [161, 190, 102, 255],
        [99, 159, 94, 255],
        [68, 132, 85, 255],
        [43, 94, 79, 255],
    ];
    let mut pixels = Vec::new();
    for y in 0..96i32 {
        for x in 0..160i32 {
            let (u, v) = (x % 32, y % 32);
            let variant = x / 32 + 5 * (y / 32);
            let h = match variant % 5 {
                0 => v - 15,
                1 => u - 15,
                2 => v + u - 30,
                3 => v - u,
                _ => 14 - ((u - 16).pow(2) + (v - 16).pow(2)) / 16,
            } + ((u * 13 + v * 7 + variant) % 7) / 3;
            let shade = (u * 9 + v * 3 + variant * 17 + u * v) % 23;
            let index = match h {
                ..=-5 => {
                    if shade < 2 {
                        1
                    } else {
                        0
                    }
                }
                -4..=-2 => 1,
                -1 => 2,
                0..=2 => 3,
                3..=4 => 4,
                _ => {
                    if shade < 3 {
                        4
                    } else if shade > 19 {
                        7
                    } else {
                        5 + (y / 32 % 2) as usize
                    }
                }
            };
            pixels.extend(palette[index]);
        }
    }
    xrack_assets::write_rgba_png(std::fs::File::create(&image)?, [160, 96], &pixels)?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    app.set_tile_edit(true);
    app.invoke_action("atlas-open".into());
    app.invoke_load_textures(vec![image.display().to_string()]);
    let start = Instant::now();
    while app.get_import_busy() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
        app.invoke_action("import-poll".into());
    }
    for (verb, n) in [
        ("atlas-cols", 5),
        ("atlas-rows", 3),
        ("atlas-apply", 0),
        ("atlas-pattern-open", 0),
        ("atlas-pattern-seed", 17),
        ("atlas-pattern-weight", 3),
        ("atlas-first", 2),
        ("atlas-pattern-add", 0),
        ("atlas-first", 7),
        ("atlas-pattern-variant", -1),
    ] {
        app.invoke_send(verb.into(), f64::from(n), 0., 0., 0.);
        assert!(!app.get_failed(), "{verb} {}", app.get_notice());
    }
    for (bit, cycles) in [(1, 7), (2, 6), (64, 1), (128, 2)] {
        for _ in 0..cycles {
            app.invoke_send("atlas-pattern-side".into(), f64::from(bit), 0., 0., 0.);
        }
    }
    let weak = app.as_weak();
    let mut viewport = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let frame = viewport.render_scaled(&mut renderer, 2.)?.to_vec();
    let mut app = weak.upgrade().ok_or("Missing editor")?;
    assert_eq!(app.get_atlas_form().north, 7);
    app.invoke_action("atlas-pattern-back".into());
    assert_ne!(frame, viewport.render_scaled(&mut renderer, 2.)?);
    if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE")
        .or_else(|| std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR"))
    {
        std::fs::write(
            std::path::PathBuf::from(dir).join("terrain-patterns.png"),
            frame,
        )?;
    }
    Ok(())
}

#[test]
fn viewport_quality_previews_change_rendering_and_restore_the_project()
-> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("quality-{}.xrscene", std::process::id()));
    let (mut app, _scope) = studio::open(&path, &[])?;
    app.set_preview(true);
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let initial = scene.render(&mut gpu)?.to_vec();
    for level in [1, 2, 3, 4, 0] {
        let mut ui = weak.upgrade().ok_or("preview closed")?;
        ui.set_preview_quality(level);
        let before = gpu.scene_draw_stats();
        let image = scene.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.ray_frames > before.ray_frames,
            level == 4,
            "level {level}"
        );
        assert_eq!(
            after.screen_indirect_resolves > before.screen_indirect_resolves,
            matches!(level, 2 | 3),
            "level {level}"
        );
        if level == 0 {
            assert!(image == initial);
        }
    }
    Ok(())
}
